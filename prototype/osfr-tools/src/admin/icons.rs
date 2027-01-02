//! Item icons for the GM panel (`GET /admin/icon/<item_id>`), read from the server operator's
//! client install and never stored in the repository.
//!
//! An item definition's fourth field is its icon *image set*. `Resources/Images/ImageSetMappings.txt` gives the set's image id per kind
//! and `Images.txt` the image's file name, a `.dds` inside the `Assets_NNN.pack` files. The pack
//! directory and DDS readers follow this project's Rust client (`client-rs` `fr-formats`
//! `pack.rs` and `dds.rs`, AGPL-3.0), cut down to what an icon needs: the top mip, decoded to RGBA
//! and written as a PNG.
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

// Kinds 5..=10 in ImageSetTypes.txt: small, medium, large, and their three tint masks.
type Sizes = [Option<Entry>; 6];
const PREFERRED: [usize; 3] = [1, 2, 0];
const MAX_TILE_BYTES: u32 = 4 * 1024 * 1024;
const MAX_ICON_BYTES: u32 = 512 * 1024;
const ICON_SIDE: usize = 64; // comfortably under the browse route's 64 KiB per PNG, even as noise
const MAX_CACHED: usize = 2048;
const MAX_NAME: usize = 256;
const MAX_ENTRIES: usize = 250_000;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Art {
    set: u32,
    tint: Option<[u8; 3]>,
}

struct Picture {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    mask: Option<Vec<u8>>,
}

#[derive(Default)]
struct Cache {
    pngs: HashMap<Art, Arc<[u8]>>,
    order: VecDeque<Art>,
    // Adjacent catalogue rows are often a whole run of dyes of the same clothing.
    last: Option<(u32, bool, Picture)>,
}

#[derive(Clone, Copy)]
struct Entry {
    pack: usize,
    offset: u32,
    len: u32,
}

#[derive(Default)]
struct Index {
    items: HashMap<i32, Art>,
    sets: HashMap<u32, Sizes>,
    packs: Vec<PathBuf>,
    /// Lower-case file name -> where it lives; the first pack that has a name wins.
    entries: HashMap<String, Entry>,
}

/// The install's icons, indexed on first use and cached as PNG bytes.
pub struct Icons {
    install: PathBuf,
    content: Option<PathBuf>,
    index: OnceLock<Index>,
    cache: Mutex<Cache>,
    /// Zone name -> its whole map picture and the world box it covers.
    maps: Mutex<HashMap<String, Option<ZoneMap>>>,
}

/// A zone's map as one PNG, north up, and the world box `[min_x, min_z, max_x, max_z]` it covers.
pub type ZoneMap = (Arc<[u8]>, [f32; 4]);

impl Icons {
    /// `install` is the client folder (`FreeRealms.exe`, `Resources/`, the packs); `content` the
    /// gateway's content folder, whose item tables name each item's icon.
    pub fn new(install: PathBuf, content: Option<PathBuf>) -> Self {
        Self {
            install,
            content,
            index: OnceLock::new(),
            cache: Mutex::default(),
            maps: Mutex::new(HashMap::new()),
        }
    }

    /// The item's icon as a PNG, or `None` when the item, its image or the file is missing.
    pub fn png(&self, item_id: i32) -> Option<Arc<[u8]>> {
        let index = self.index.get_or_init(|| self.build());
        let art = *index.items.get(&item_id)?;
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(png) = cache.pngs.get(&art) {
            return Some(Arc::clone(png));
        }
        let dyed = art.tint.is_some();
        if !matches!(&cache.last, Some((set, masked, _)) if *set == art.set && *masked == dyed) {
            cache.last = Some((art.set, dyed, index.picture(art.set, dyed)?));
        }
        let picture = &cache.last.as_ref()?.2;
        let png: Arc<[u8]> = encode_png(
            picture.width, picture.height, &picture.rgba, picture.mask.as_deref().zip(art.tint),
        ).into();
        if cache.pngs.len() == MAX_CACHED && let Some(old) = cache.order.pop_front() {
            cache.pngs.remove(&old);
        }
        cache.order.push_back(art);
        cache.pngs.insert(art, Arc::clone(&png));
        Some(png)
    }

    /// A zone's map tiles from `<zone>_TileInfo.txt` in the packs, read the way this project's
    /// Rust client reads them (`client-rs` `fr-ui` `minimap.rs`); empty for a zone with no map.
    pub fn map_tiles(&self, zone: &str) -> Vec<MapTile> {
        if zone.is_empty() || !zone.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Vec::new();
        }
        let index = self.index.get_or_init(|| self.build());
        let Some(list) = index.read(&format!("{zone}_TileInfo.txt")) else {
            return Vec::new();
        };
        String::from_utf8_lossy(&list)
            .lines()
            .filter_map(|line| {
                let mut fields = line.split('\t').map(str::trim);
                let name = fields.next().filter(|name| !name.is_empty())?.to_owned();
                let mut number = || fields.next()?.parse::<f32>().ok().filter(|n| n.is_finite());
                let (x, _y, z, width, height) = (number()?, number()?, number()?, number()?, number()?);
                (width > 0.0 && height > 0.0).then_some(MapTile { name, x, z, width, height })
            })
            .collect()
    }

    /// The zone's whole map in one picture, north (+x) up and east (+z) right as the game's map
    /// lays its tiles, at most `side` pixels on its longer edge, each pixel sampled from the tile
    /// under it; made on first use and kept. `None` for a zone with no map.
    pub fn zone_map(&self, zone: &str, side: u32) -> Option<ZoneMap> {
        let key = zone.to_ascii_lowercase();
        // ponytail: the lock is held while a map is made (seconds, once per zone), so the panel's
        // 2 s polls wait for the one picture instead of each making it; per-zone slots if that ever matters.
        let mut maps = self.maps.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(made) = maps.get(&key) {
            return made.clone();
        }
        let made = self.compose(zone, side);
        maps.insert(key, made.clone());
        made
    }

    fn compose(&self, zone: &str, side: u32) -> Option<ZoneMap> {
        let tiles = self.map_tiles(zone);
        let index = self.index.get_or_init(|| self.build());
        let low = |pick: fn(&MapTile) -> f32| tiles.iter().map(pick).reduce(f32::min);
        let high = |pick: fn(&MapTile) -> f32| tiles.iter().map(pick).reduce(f32::max);
        let (min_x, max_x) = (low(|t| t.x)?, high(|t| t.x + t.height)?);
        let (min_z, max_z) = (low(|t| t.z)?, high(|t| t.z + t.width)?);
        let per_metre = side as f32 / (max_x - min_x).max(max_z - min_z);
        let (width, height) = (
            ((max_z - min_z) * per_metre).ceil().clamp(1.0, side as f32) as usize,
            ((max_x - min_x) * per_metre).ceil().clamp(1.0, side as f32) as usize,
        );
        let mut rgba = vec![0u8; width * height * 4];
        for tile in &tiles {
            let Some((tw, th, pixels)) = index.read(&tile.name).and_then(|bytes| decode_dds(&bytes, 1024)) else {
                continue;
            };
            let (tw, th) = (tw as usize, th as usize);
            if tw == 0 || th == 0 || pixels.len() < tw * th * 4 {
                continue;
            }
            // Picture rows and columns whose middles fall in the tile.
            let span = |from: f32, to: f32, end: usize| {
                let first = (from * per_metre - 0.5).ceil().max(0.0) as usize;
                first..((to * per_metre - 0.5).ceil().max(0.0) as usize).min(end)
            };
            let rows = span(max_x - (tile.x + tile.height), max_x - tile.x, height);
            for row in rows {
                let wx = max_x - (row as f32 + 0.5) / per_metre;
                let ty = (((tile.x + tile.height - wx) / tile.height * th as f32) as usize).min(th - 1);
                for col in span(tile.z - min_z, tile.z + tile.width - min_z, width) {
                    let wz = min_z + (col as f32 + 0.5) / per_metre;
                    let tx = (((wz - tile.z) / tile.width * tw as f32) as usize).min(tw - 1);
                    let (from, to) = ((ty * tw + tx) * 4, (row * width + col) * 4);
                    rgba[to..to + 4].copy_from_slice(&pixels[from..from + 4]);
                }
            }
        }
        let png = encode_png(width as u32, height as u32, &rgba, None);
        Some((Arc::from(png), [min_x, min_z, max_x, max_z]))
    }

    /// A missing or damaged part leaves its lookups empty, not the whole panel unusable.
    fn build(&self) -> Index {
        let mut index = Index::default();
        let mut budget = MAX_ENTRIES;
        for prefix in ["Assets", "AssetsW"] {
            // Like the client, tolerate holes in a partly streamed install.
            let mut misses = 0;
            for number in 0..1000 {
                if budget == 0 || misses == 3 {
                    break;
                }
                let path = self.install.join(format!("{prefix}_{number:03}.pack"));
                let Ok(mut file) = File::open(&path) else {
                    misses += 1;
                    continue;
                };
                misses = 0;
                let pack = index.packs.len();
                let read = read_directory(&mut file, &mut budget, |name, offset, len| {
                    index.entries.entry(name).or_insert(Entry { pack, offset, len });
                });
                if let Err(error) = read {
                    eprintln!("admin icons: {}: {error}", path.display());
                }
                index.packs.push(path);
            }
        }
        let resources = self.install.join("Resources");
        index.load_sets(&resources.join("Images"));
        if let Some(inventory) = self.content.as_deref()
            .and_then(|dir| crate::inventory::Inventory::load(dir, None).ok())
        {
            let tints = tint_colors(&text_file(&resources.join("Tints.xml"), 256 * 1024));
            index.load_items(&inventory, &tints);
        }
        index
    }
}

impl Index {
    fn load_sets(&mut self, images: &Path) {
        let mut files = HashMap::new();
        let mut names = text_file(&images.join("Images.txt"), 8 << 20);
        names.make_ascii_lowercase();
        for line in names.lines().take(100_000) {
            let mut fields = line.split('^').map(str::trim);
            let Some(id) = fields.next().and_then(|s| s.parse::<u32>().ok()) else { continue };
            let Some(name) = fields.next().filter(|s| s.len() <= MAX_NAME) else { continue };
            // These are deliberately generic stand-ins, not pictures of the item. Let the
            // panel illustrate missing art instead of presenting "undefined" as an original.
            if !matches!(name, "undefined.dds" | "none.dds")
                && !name.starts_with("icon_item_placeholder_")
                && name.ends_with(".dds")
                && let Some(entry) = self.entries.get(name).filter(|e| e.len <= MAX_ICON_BYTES)
            {
                files.insert(id, *entry);
            }
        }
        drop(names);
        for line in text_file(&images.join("ImageSetMappings.txt"), 4 << 20).lines().take(100_000) {
            let mut fields = line.split('^');
            let mut number = || fields.next()?.trim().parse::<u32>().ok();
            if let (Some(set), Some(kind @ 5..=10), Some(id)) = (number(), number(), number())
                && set != 0 && let Some(entry) = files.get(&id)
            {
                self.sets.entry(set).or_default()[(kind - 5) as usize] = Some(*entry);
            }
        }
        self.sets.retain(|_, sizes| sizes[..3].iter().any(Option::is_some));
    }

    fn load_items(&mut self, inventory: &crate::inventory::Inventory, tints: &HashMap<i32, [u8; 3]>) {
        let mut originals = HashMap::new();
        let mut missing = Vec::new();
        for (id, name, icon) in inventory.definition_rows() {
            let Some(row) = inventory.admin_item_details(id, None) else { continue };
            let identity = (name, row.item_type, row.category, row.class, row.slot);
            let tint = tints.get(&row.icon_tint).copied();
            let set = pc_set(id, name, icon);
            if let Some(sizes) = self.sets.get(&set) {
                // Multiple real sets for the same name are ambiguous. Never choose by row order.
                if icon > 0 {
                    originals.entry(identity).and_modify(|old| {
                        if *old != set { *old = 0; }
                    }).or_insert(set);
                }
                self.items.insert(id, art(set, sizes, tint));
            } else if name > 0 && name != 1114 && matches!(icon, 0 | 519 | 526 | 6351) {
                // PC collection pieces, wolves and fixtures have duplicate definitions with
                // the real art. Never join on a blank name, nor across item kinds or slots.
                missing.push((id, identity, tint));
            }
        }
        for (id, identity, tint) in missing {
            if let Some(&set) = originals.get(&identity)
                && set != 0 && let Some(sizes) = self.sets.get(&set)
            {
                self.items.insert(id, art(set, sizes, tint));
            }
        }
    }

    fn picture(&self, set: u32, dyed: bool) -> Option<Picture> {
        let sizes = self.sets.get(&set)?;
        let decode = |entry: Option<Entry>| decode_dds(&self.bytes(entry?)?, 256);
        // Prefer a complete size/mask pair over showing a white garment for every dye.
        let mut plain = None;
        for size in PREFERRED {
            if plain.is_some() && sizes[size + 3].is_none() { continue; }
            let Some((width, height, rgba)) = decode(sizes[size]) else { continue };
            if !rgba.chunks_exact(4).any(|pixel| pixel[3] != 0) { continue; }
            let mask = if dyed {
                decode(sizes[size + 3]).filter(|(w, h, _)| (*w, *h) == (width, height))
                    .map(|(_, _, mask)| mask)
            } else {
                None
            };
            let picture = Picture { width, height, rgba, mask };
            if !dyed || picture.mask.is_some() {
                return Some(picture.thumbnail());
            }
            plain.get_or_insert(picture);
        }
        plain.map(Picture::thumbnail)
    }

    fn read(&self, file: &str) -> Option<Vec<u8>> {
        self.bytes(*self.entries.get(&file.to_ascii_lowercase())?)
    }

    fn bytes(&self, entry: Entry) -> Option<Vec<u8>> {
        let mut pack = File::open(self.packs.get(entry.pack)?).ok()?;
        pack.seek(SeekFrom::Start(u64::from(entry.offset))).ok()?;
        let mut bytes = vec![0; entry.len as usize];
        pack.read_exact(&mut bytes).ok()?;
        Some(bytes)
    }
}

/// One picture of a zone's map and the world square it covers: its south-west corner at world
/// (`x`, `z`), `height` metres along +x (north) and `width` along +z (east).
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct MapTile {
    pub name: String,
    pub x: f32,
    pub z: f32,
    pub width: f32,
    pub height: f32,
}

fn art(set: u32, sizes: &Sizes, tint: Option<[u8; 3]>) -> Art {
    let tint = tint.filter(|rgb| *rgb != [255; 3] && (0..3).any(|i| sizes[i].is_some() && sizes[i + 3].is_some()));
    Art { set, tint }
}

// Housing's repair_tray_display and PC ImageSets.txt vanity-pet art. Guard each by both
// item and NameId so an unrelated custom definition keeps its own icon.
fn pc_set(id: i32, name: i32, icon: i32) -> u32 {
    match (id, name, icon) {
        (2713, 5121, 0) => 8746,
        (3067, 6655, 0) => 6438,
        (3068, 6656, 0) => 6433,
        (3069, 6657, 0) => 6444,
        (16887, 6179, 6351) => 6815,
        (17529, 18553, 0) => 8853, // Dove
        (17530, 5393, 0) => 8441, // Eagle
        (17535, 118963, 0) => 6892, // Black Widow
        (17537, 2047, 0) => 6081, // Butterfly
        (17558, 2046, 0) => 6090, // Toad
        _ => icon.max(0) as u32,
    }
}

fn text_file(path: &Path, limit: usize) -> String {
    let Ok(file) = File::open(path) else { return String::new() };
    let mut text = String::new();
    if file.take(limit as u64 + 1).read_to_string(&mut text).is_err() || text.len() > limit {
        return String::new();
    }
    if text.starts_with('\u{feff}') { text.remove(0); }
    text
}

/// The PC file has one self-closing TintVal per line, with normalized RGB attributes.
fn tint_colors(text: &str) -> HashMap<i32, [u8; 3]> {
    text.lines().filter_map(|line| {
        let fields = line.trim().strip_prefix("<TintVal ")?;
        let attr = |key: &str| fields.split_ascii_whitespace()
            .find_map(|s| s.strip_prefix(key)?.strip_suffix('"'));
        let color = |key| {
            let value: f32 = attr(key)?.parse().ok()?;
            (0.0..=1.0).contains(&value).then(|| (value * 255.0).round() as u8)
        };
        let id = attr("id=\"")?.parse().ok()?;
        (id > 0).then_some((id, [color("r=\"")?, color("g=\"")?, color("b=\"")?]))
    }).collect()
}

fn be32(reader: &mut impl Read) -> io::Result<u32> {
    let mut raw = [0; 4];
    reader.read_exact(&mut raw)?;
    Ok(u32::from_be_bytes(raw))
}

/// One pack's directory: a forward chain of blocks (next block offset, entry count, then per
/// entry a length-prefixed name, offset, length and CRC-32, all big-endian).
fn read_directory(
    source: &mut (impl Read + Seek),
    budget: &mut usize,
    mut found: impl FnMut(String, u32, u32),
) -> io::Result<()> {
    let invalid = |what| io::Error::new(io::ErrorKind::InvalidData, what);
    let len = source.seek(SeekFrom::End(0))?;
    let mut block = 0u64;
    let mut reader = BufReader::with_capacity(16 << 10, source);
    let mut scratch = [0; MAX_NAME];
    for _ in 0..4096 {
        reader.seek(SeekFrom::Start(block))?;
        let next = u64::from(be32(&mut reader)?);
        let count = be32(&mut reader)? as usize;
        if count > 4096 || count > *budget {
            return Err(invalid("pack directory size"));
        }
        *budget -= count;
        for _ in 0..count {
            let name_len = be32(&mut reader)? as usize;
            let name = scratch.get_mut(..name_len).ok_or_else(|| invalid("pack entry name length"))?;
            reader.read_exact(name)?;
            let (offset, size, _crc) = (be32(&mut reader)?, be32(&mut reader)?, be32(&mut reader)?);
            if size > MAX_TILE_BYTES || u64::from(offset) + u64::from(size) > len {
                continue;
            }
            name.make_ascii_lowercase();
            let Ok(name) = std::str::from_utf8(name) else { continue };
            if name.ends_with("_tileinfo.txt") || (size >= 128 && name.ends_with(".dds")) {
                // The shipped entree_24 has a stray space before its size suffix.
                let key = match name.rsplit_once('_') {
                    Some((stem, suffix @ ("32.dds" | "64.dds" | "128.dds"))) if stem.ends_with(' ') =>
                        format!("{}_{suffix}", stem.trim_end()),
                    _ => name.to_owned(),
                };
                found(key, offset, size);
            }
        }
        if next == 0 {
            return Ok(());
        }
        if next <= block || next >= len {
            return Err(invalid("pack block chain"));
        }
        block = next;
    }
    Err(invalid("pack block chain"))
}

fn rgb565(c: u16) -> [u8; 3] {
    let (r, g, b) = (u32::from(c >> 11), u32::from((c >> 5) & 63), u32::from(c & 31));
    [((r * 527 + 23) >> 6) as u8, ((g * 259 + 33) >> 6) as u8, ((b * 527 + 23) >> 6) as u8]
}

/// The top mip of a DDS file as RGBA: DXT1, DXT3, DXT5 or plain 32-bit BGRA/RGBA by masks.
fn decode_dds(bytes: &[u8], max_side: u32) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.get(..4) != Some(b"DDS ") || crate::le::u32(bytes, 4) != Some(124) {
        return None;
    }
    let (height, width) = (crate::le::u32(bytes, 12)?, crate::le::u32(bytes, 16)?);
    if !(1..=max_side).contains(&width) || !(1..=max_side).contains(&height) {
        return None;
    }
    let (flags, four_cc, bits) = (crate::le::u32(bytes, 80)?, bytes.get(84..88)?, crate::le::u32(bytes, 88)?);
    let data = bytes.get(128..)?;
    let (w, h) = (width as usize, height as usize);
    if flags & 4 == 0 {
        // Plain pixels: only the 32-bit layouts icons use.
        let masks = [crate::le::u32(bytes, 92)?, crate::le::u32(bytes, 96)?, crate::le::u32(bytes, 100)?, crate::le::u32(bytes, 104)?];
        if bits != 32 {
            return None;
        }
        let channel = |value: u32, mask: u32, absent: u8| {
            if mask == 0 {
                return absent;
            }
            let shift = mask.trailing_zeros();
            (u64::from((value & mask) >> shift) * 255 / u64::from(mask >> shift)) as u8
        };
        let pixels = data.get(..w * h * 4)?;
        let mut out = vec![0u8; pixels.len()];
        for (pixel, out) in pixels.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
            let value = u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]);
            out.copy_from_slice(&[
                channel(value, masks[0], 0),
                channel(value, masks[1], 0),
                channel(value, masks[2], 0),
                channel(value, masks[3], 255),
            ]);
        }
        return Some((width, height, out));
    }
    let block_len = match four_cc {
        b"DXT1" => 8,
        b"DXT3" | b"DXT5" => 16,
        _ => return None,
    };
    let across = w.div_ceil(4);
    let blocks = data.get(..across * h.div_ceil(4) * block_len)?;
    let mut out = vec![0u8; w * h * 4];
    for (index, block) in blocks.chunks_exact(block_len).enumerate() {
        let (bx, by) = (index % across * 4, index / across * 4);
        let colour = &block[block_len - 8..];
        let (c0, c1) = (
            u16::from_le_bytes([colour[0], colour[1]]),
            u16::from_le_bytes([colour[2], colour[3]]),
        );
        let (a, b) = (rgb565(c0), rgb565(c1));
        let mix = |wa: u16, wb: u16| -> [u8; 4] {
            let m = |x: u8, y: u8| ((u16::from(x) * wa + u16::from(y) * wb) / (wa + wb)) as u8;
            [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2]), 255]
        };
        let palette = if block_len == 8 && c0 <= c1 {
            [[a[0], a[1], a[2], 255], [b[0], b[1], b[2], 255], mix(1, 1), [0; 4]]
        } else {
            [[a[0], a[1], a[2], 255], [b[0], b[1], b[2], 255], mix(2, 1), mix(1, 2)]
        };
        let picks = u32::from_le_bytes([colour[4], colour[5], colour[6], colour[7]]);
        let mut ramp = [block[0], block[1], 0, 0, 0, 0, 0, 255];
        let mut alpha_bits = 0u64;
        if four_cc == b"DXT5" {
            let (a0, a1) = (u16::from(block[0]), u16::from(block[1]));
            let steps = if a0 > a1 { 7 } else { 5 };
            for i in 1..steps {
                ramp[i as usize + 1] = (((steps - i) * a0 + i * a1) / steps) as u8;
            }
            alpha_bits = block[2..8].iter().rev().fold(0u64, |bits, byte| (bits << 8) | u64::from(*byte));
        }
        for k in 0..16 {
            let (x, y) = (bx + k % 4, by + k / 4);
            if x >= w || y >= h {
                continue;
            }
            let mut pixel = palette[((picks >> (2 * k)) & 3) as usize];
            match four_cc {
                b"DXT3" => pixel[3] = ((block[k / 2] >> (4 * (k % 2))) & 15) * 17,
                b"DXT5" => pixel[3] = ramp[((alpha_bits >> (3 * k)) & 7) as usize],
                _ => {}
            }
            out[(y * w + x) * 4..][..4].copy_from_slice(&pixel);
        }
    }
    Some((width, height, out))
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend(kind);
    out.extend(data);
    let crc = crate::portrait_upload::crc32(&out[start..]);
    out.extend(crc.to_be_bytes());
}

impl Picture {
    /// Shrink the large-only sets in place. Weight colours by coverage so the transparent
    /// white border of a DDS cannot bleed into a dark sleeve.
    fn thumbnail(mut self) -> Self {
        let (w, h) = (self.width as usize, self.height as usize);
        let step = w.max(h).div_ceil(ICON_SIDE);
        if step == 1 { return self; }
        let mut to = 0;
        for y in (0..h).step_by(step) {
            for x in (0..w).step_by(step) {
                let mut color = [0u32; 3];
                let (mut alpha, mut mask, mut count) = (0u32, 0u32, 0u32);
                for row in y..(y + step).min(h) {
                    for col in x..(x + step).min(w) {
                        let from = (row * w + col) * 4;
                        let a = u32::from(self.rgba[from + 3]);
                        for (c, sum) in color.iter_mut().enumerate() {
                            *sum += u32::from(self.rgba[from + c]) * a;
                        }
                        if let Some(bytes) = &self.mask { mask += u32::from(bytes[from + 3]); }
                        alpha += a;
                        count += 1;
                    }
                }
                for (c, sum) in color.into_iter().enumerate() {
                    self.rgba[to + c] = (sum / alpha.max(1)) as u8;
                }
                self.rgba[to + 3] = ((alpha + count / 2) / count) as u8;
                if let Some(bytes) = &mut self.mask { bytes[to + 3] = (mask / count) as u8; }
                to += 4;
            }
        }
        self.rgba.truncate(to);
        if let Some(mask) = &mut self.mask { mask.truncate(to); }
        self.width = w.div_ceil(step) as u32;
        self.height = h.div_ceil(step) as u32;
        self
    }
}

/// An 8-bit RGBA PNG. The PC mask's alpha controls the dye, not the item's opacity.
fn encode_png(width: u32, height: u32, rgba: &[u8], dye: Option<(&[u8], [u8; 3])>) -> Vec<u8> {
    let stride = width as usize * 4;
    let mut raw = Vec::with_capacity((stride + 1) * height as usize);
    for (y, row) in rgba.chunks_exact(stride).enumerate() {
        raw.push(0);
        raw.extend_from_slice(row);
        if let Some((mask, tint)) = dye {
            let start = raw.len() - stride;
            for (x, pixel) in raw[start..].chunks_exact_mut(4).enumerate() {
                let a = u32::from(mask[y * stride + x * 4 + 3]);
                for c in 0..3 {
                    let factor = 65025 - a * (255 - u32::from(tint[c]));
                    pixel[c] = ((u32::from(pixel[c]) * factor + 32512) / 65025) as u8;
                }
            }
        }
    }
    let mut header = width.to_be_bytes().to_vec();
    header.extend(height.to_be_bytes());
    header.extend([8, 6, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    png_chunk(&mut out, b"IHDR", &header);
    let level = if width.max(height) <= ICON_SIDE as u32 { 1 } else { 6 };
    png_chunk(&mut out, b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&raw, level));
    png_chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4x4 DXT1 file: red and blue endpoints, picks 0..3 along the first row.
    fn dxt1() -> Vec<u8> {
        let mut file = b"DDS ".to_vec();
        for value in [124, 0, 4, 4, 0, 0, 1] {
            file.extend(u32::to_le_bytes(value));
        }
        file.resize(76, 0);
        file.extend(32u32.to_le_bytes());
        file.extend(4u32.to_le_bytes());
        file.extend(b"DXT1");
        file.resize(128, 0);
        file.extend([0x00, 0xf8, 0x1f, 0x00, 0b1110_0100, 0, 0, 0]);
        file
    }

    fn pack(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut pack = 0u32.to_be_bytes().to_vec();
        pack.extend((entries.len() as u32).to_be_bytes());
        let mut offset = 8 + entries.iter().map(|(name, _)| 16 + name.len()).sum::<usize>();
        for (name, bytes) in entries {
            pack.extend((name.len() as u32).to_be_bytes());
            pack.extend(name.as_bytes());
            pack.extend((offset as u32).to_be_bytes());
            pack.extend((bytes.len() as u32).to_be_bytes());
            pack.extend(0u32.to_be_bytes());
            offset += bytes.len();
        }
        for (_, bytes) in entries { pack.extend_from_slice(bytes); }
        pack
    }

    fn pixels(png: &[u8]) -> Vec<u8> {
        let idat = png.windows(4).position(|w| w == b"IDAT").unwrap();
        let length = u32::from_be_bytes(png[idat - 4..idat].try_into().unwrap()) as usize;
        let crc = crate::portrait_upload::crc32(&png[idat..idat + 4 + length]);
        assert_eq!(png[idat + 4 + length..idat + 8 + length], crc.to_be_bytes());
        miniz_oxide::inflate::decompress_to_vec_zlib(&png[idat + 4..idat + 4 + length]).unwrap()
    }

    #[test]
    fn a_pack_icon_decodes_to_a_valid_png() {
        let root = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("admin-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let images = root.join("Resources").join("Images");
        std::fs::create_dir_all(&images).unwrap();
        std::fs::write(images.join("Images.txt"),
            "\u{feff}70^Icon_32.dds^0^\r\n71^Bad.dds^\n72^Mask.dds^\n73^undefined.dds^\n").unwrap();
        std::fs::write(images.join("ImageSetMappings.txt"),
            "7^6^71^\r\n7^5^70^\r\n7^8^72^\n8^5^73^\n9^8^72^\n").unwrap();
        let file = dxt1();
        let data = pack(&[
            ("icon _32.DDS", &file), ("bad.dds", &file[..128]), ("mask.dds", &file),
            ("undefined.dds", &file),
        ]);
        std::fs::write(root.join("AssetsW_002.pack"), data).unwrap();
        let icons = Icons::new(root.clone(), None);
        let mut index = icons.build();
        let art = Art { set: 7, tint: None };
        index.items.insert(5, art);
        index.items.insert(6, art);
        index.items.insert(7, Art { set: 7, tint: Some([0, 255, 255]) });
        assert!(index.picture(8, false).is_none(), "no fake undefined art");
        assert!(index.picture(9, true).is_none(), "a mask alone is not an icon");
        assert!(icons.index.set(index).is_ok());
        let png = icons.png(5).expect("fall back from corrupt medium to small");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[16..24], [0, 0, 0, 4, 0, 0, 0, 4], "4 by 4");
        let raw = pixels(&png);
        assert_eq!(raw.len(), 4 * 17);
        assert_eq!(&raw[..17], [0, 255, 0, 0, 255, 0, 0, 255, 255, 170, 0, 85, 255, 85, 0, 170, 255]);
        assert!(Arc::ptr_eq(&png, &icons.png(6).unwrap()), "same picture shared");
        let tinted = pixels(&icons.png(7).unwrap());
        assert_eq!(&tinted[..9], [0, 0, 0, 0, 255, 0, 0, 255, 255]);
        assert!(icons.png(8).is_none(), "never borrow a different image set");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn compressed_icon_alpha_is_decoded_at_partial_block_edges() {
        let mut file = dxt1();
        file[16..20].copy_from_slice(&3u32.to_le_bytes());
        file[84..88].copy_from_slice(b"DXT3");
        file.splice(128..128, [0x80, 0xff, 0, 0, 0, 0, 0, 0]);
        let (_, _, rgba) = decode_dds(&file, 256).unwrap();
        assert_eq!(rgba.len(), 3 * 4 * 4);
        assert_eq!([rgba[3], rgba[7], rgba[11], rgba[15]], [0, 136, 255, 0]);
        file[84..88].copy_from_slice(b"DXT5");
        // Endpoints 20 <= 40: picks 6 and 7 are transparent and opaque; pick 2 is 24.
        file[128..132].copy_from_slice(&[20, 40, 0xbe, 0]);
        let (_, _, rgba) = decode_dds(&file, 256).unwrap();
        assert_eq!([rgba[3], rgba[7], rgba[11]], [0, 255, 24]);
        file.pop();
        assert!(decode_dds(&file, 256).is_none());
    }

    #[test]
    fn a_dye_only_changes_masked_color_and_preserves_coverage() {
        let tints = tint_colors(
            "<TintVal id=\"21\" r=\"1\" g=\"0.5\" b=\"0\" />\n<TintVal id=\"22\" r=\"NaN\" g=\"0\" b=\"1\" />",
        );
        assert!(!tints.contains_key(&22));
        let png = encode_png(2, 1, &[255, 255, 255, 90, 3, 4, 5, 200],
            Some((&[255, 255, 255, 255, 0, 0, 0, 0], tints[&21])));
        assert_eq!(pixels(&png), [0, 255, 128, 0, 90, 3, 4, 5, 200]);
    }

    #[test]
    fn large_icons_fit_browse_and_do_not_bleed_transparent_rgb() {
        let mut rgba = vec![0; 256 * 256 * 4];
        for p in rgba.chunks_exact_mut(4) { p.copy_from_slice(&[255, 255, 255, 0]); }
        rgba[..4].copy_from_slice(&[0, 0, 200, 255]);
        let pic = Picture { width: 256, height: 256, rgba, mask: None }.thumbnail();
        assert_eq!((pic.width, pic.height), (64, 64));
        assert_eq!(&pic.rgba[..4], [0, 0, 200, 16]);
        let mut file = dxt1();
        file[16..20].copy_from_slice(&257u32.to_le_bytes());
        file.resize(128 + 65 * 8, 0);
        assert!(decode_dds(&file, 256).is_none());
        assert!(decode_dds(&file, 1024).is_some(), "map tiles retain their own limit");
    }

    #[test]
    fn malformed_directories_are_bounded_and_invalid_entries_do_not_hide_valid_neighbors() {
        let mut data = pack(&[("bad.dds", &dxt1()), ("good.dds", &dxt1())]);
        data[19..23].copy_from_slice(&u32::MAX.to_be_bytes());
        let mut found = Vec::new();
        let mut budget = 2;
        read_directory(&mut io::Cursor::new(&data), &mut budget, |name, _, _| found.push(name)).unwrap();
        assert_eq!(found, ["good.dds"]);
        assert!(read_directory(&mut io::Cursor::new(&data), &mut budget, |_, _, _| {}).is_err());
    }

    #[test]
    fn original_art_overrides_require_both_the_expected_name_and_legacy_set() {
        assert_eq!(pc_set(16887, 6179, 6351), 6815);
        assert_eq!(pc_set(16887, 99, 6351), 6351);
        assert_eq!(pc_set(16887, 6179, 731), 731);
        assert_eq!(pc_set(17529, 18553, 0), 8853);
        assert_eq!(pc_set(17529, 0, 0), 0);
    }
}
