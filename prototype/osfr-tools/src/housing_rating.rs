//! Housing directory wire format. The gateway resolves the shared directory; the standalone
//! `gameplay::housing` session can still answer the T517 entry probe without a directory.
//!
//! Family 174 uses a **u8** subtype: the header reader `0x00c833b0` reads an i16 family and then
//! one u8 subtype, and the base constructor `0x00aa5ca0` stores family 174 plus the caller's
//! subtype (`0x00aae280` passes 16, the reply constructor `0x00c856c0` passes 17). Never reuse
//! family 127's u16-subtype reader here.
//!
//! Client evidence (2014 client, checked with IDA):
//! * request constructor `0x00aae280`: IStrings at +0xc and +0x1c, the global u64 at +0x30;
//!   request writer `0x00abfe70` writes the header through `0x00aba870` (i16 family, u8 subtype),
//!   both strings through `0x00911c30` (u32 length plus UTF-8 bytes) and the u64s at +0x30 and
//!   +0x38. 2 + 1 + (4 + 7) + 4 + 8 + 8 = 34 bytes.
//! * reply reader `0x00c85530`: header through `0x00c833b0`, u64 correlation, then the list
//!   reader `0x00c84e90` (i32 count). Each record reader `0x00c83d90` reads three i32-length
//!   strings, an f32 at record +0x30, an i32 at +0x34 and two bools at +0x38/+0x39.
//! * The record's semantic labels (candidate id, owner name, house name) and the two request
//!   u64s' meanings (owner guid, correlation) are reconstructed (R); the field order is the
//!   client's.
//!
//! Server rules are stricter than the client's reader: strings are at most `MAX_STRING` bytes and
//! valid UTF-8, a negative length or count is refused, and the body must be consumed exactly.
use std::io;

/// Family opcode; base constructor `0x00aa5ca0` stores 174.
pub const FAMILY: u16 = 174;
/// 174/16 request subtype; request constructor `0x00aae280` passes 16.
pub const CANDIDATE_INFO_REQUEST: u8 = 16;
/// 174/17 reply subtype; reply constructor `0x00c856c0` passes 17.
pub const CANDIDATE_INFO_REPLY: u8 = 17;
/// The system string the housing request carries; dispatcher `0x00c869e0` falls back to it (R).
pub const HOUSING_SYSTEM: &str = "Housing";

/// Bound on every wire string here; longer strings are refused before a string allocation.
pub const MAX_STRING: usize = 256;

/// Every record of `0x00c83d90` needs at least three empty strings, an f32, an i32 and two bools.
const MIN_RECORD: usize = 3 * 4 + 4 + 4 + 1 + 1;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn header(subtype: u8) -> [u8; 3] {
    [FAMILY as u8, (FAMILY >> 8) as u8, subtype]
}

/// 174/16 `RatingPacketCandidateInfoRequest` as the client writer `0x00abfe70` lays it out.
#[derive(Clone, Debug, PartialEq)]
pub struct CandidateInfoRequest {
    /// System the request is about; the client sends `Housing` (writer `0x00abfe70` +0xc).
    pub system: String,
    /// Empty for My Houses (`00ac2a10`), decimal house id for zone data (`00ac36c0`).
    pub candidate_id: String,
    /// u64 at +0x30 (writer `0x00abfe70`); reconstructed as the owner guid (R).
    pub owner_guid: u64,
    /// u64 at +0x38 (writer `0x00abfe70`); the reply carries it back (R).
    pub correlation: u64,
}

impl CandidateInfoRequest {
    /// Decode one inner application packet: header, two strings, two u64s, no trailing bytes.
    pub fn decode(inner: &[u8]) -> Option<Self> {
        let mut reader = Reader::new(inner);
        if reader.u16()? != FAMILY || reader.u8()? != CANDIDATE_INFO_REQUEST {
            return None;
        }
        let request = Self {
            system: reader.string()?,
            candidate_id: reader.string()?,
            owner_guid: reader.u64()?,
            correlation: reader.u64()?,
        };
        reader.finish().then_some(request)
    }
}

/// One row of the 174/17 candidate list, in client reader `0x00c83d90` order.
#[derive(Clone, Debug, PartialEq)]
pub struct CandidateRatingInfo {
    /// First string (record reader `0x00c83d90` +4); reconstructed as the candidate id (R).
    pub candidate_id: String,
    /// Second string (record reader `0x00c83d90` +0x10); reconstructed as the owner name (R).
    pub owner_name: String,
    /// Third string (record reader `0x00c83d90` +0x20); reconstructed as the house name (R).
    pub house_name: String,
    /// f32 at +0x30 (record reader `0x00c83d90`); the dispatcher hands it to the UI as the rating.
    pub rating: f32,
    /// i32 at +0x34 (record reader `0x00c83d90`): the vote count.
    pub votes: i32,
    /// Bool at +0x38: the house is listed (R). Eligibility is a separate, per-viewer flag.
    pub has_rating: bool,
    /// Bool at +0x39 (record reader `0x00c83d90`): the player may vote.
    pub can_vote: bool,
}

/// 174/17 `RatingPacketCandidateInfoReply`: the echoed correlation and the candidate list.
#[derive(Clone, Debug, PartialEq)]
pub struct CandidateInfoReply {
    /// u64 after the header (reader `0x00c85530`); the request's second u64 (R).
    pub correlation: u64,
    /// i32-counted list (`0x00c84e90`); empty for an absent or private candidate.
    pub candidates: Vec<CandidateRatingInfo>,
}

impl CandidateInfoReply {
    /// Encode the inner application packet the client dispatcher `0x00c869e0` reads.
    pub fn encode_inner(&self) -> io::Result<Vec<u8>> {
        let mut out = header(CANDIDATE_INFO_REPLY).to_vec();
        out.extend_from_slice(&self.correlation.to_le_bytes());
        let count = i32::try_from(self.candidates.len())
            .map_err(|_| invalid("rating candidate count out of range"))?;
        out.extend_from_slice(&count.to_le_bytes());
        for candidate in &self.candidates {
            let strings = [
                &candidate.candidate_id,
                &candidate.owner_name,
                &candidate.house_name,
            ];
            for text in strings {
                if text.len() > MAX_STRING {
                    return Err(invalid("rating candidate string longer than 256 bytes"));
                }
                out.extend_from_slice(&(text.len() as i32).to_le_bytes());
                out.extend_from_slice(text.as_bytes());
            }
            out.extend_from_slice(&candidate.rating.to_le_bytes());
            out.extend_from_slice(&candidate.votes.to_le_bytes());
            out.push(u8::from(candidate.has_rating));
            out.push(u8::from(candidate.can_vote));
        }
        Ok(out)
    }

    /// Decode a reply body; the server only encodes replies, tests round-trip them through this.
    pub fn decode(inner: &[u8]) -> Option<Self> {
        let mut reader = Reader::new(inner);
        if reader.u16()? != FAMILY || reader.u8()? != CANDIDATE_INFO_REPLY {
            return None;
        }
        let correlation = reader.u64()?;
        let count = usize::try_from(reader.i32()?).ok()?;
        // A count the remaining body cannot hold is refused before the allocation.
        if count > reader.remaining() / MIN_RECORD {
            return None;
        }
        let mut candidates = Vec::with_capacity(count);
        for _ in 0..count {
            candidates.push(CandidateRatingInfo {
                candidate_id: reader.string()?,
                owner_name: reader.string()?,
                house_name: reader.string()?,
                rating: reader.f32()?,
                votes: reader.i32()?,
                has_rating: reader.bool()?,
                can_vote: reader.bool()?,
            });
        }
        reader.finish().then_some(Self {
            correlation,
            candidates,
        })
    }
}

/// The four Housing Lua requests sent through `00ac9340`. Mode meanings are reconstructed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browse {
    Popular,
    Friends,
    New,
}

/// Housing only. No identity, owner name, comment or snapshot supplied by the client is
/// authoritative. Identifiers formatted by `00ac5250`, `00ac5b90` and `00ac6a00` are decimal.
#[derive(Debug, PartialEq)]
pub enum DirectoryRequest<'a> {
    Browse { mode: Browse, previous: Vec<u64> },
    Publish {
        house: u64,
        owner: u64,
        name: &'a str,
        description: &'a str,
        keywords: &'a str,
    },
    Remove { house: u64 },
    Vote { house: u64, voter: u64, stars: u8 },
    Search { correlation: u64, query: &'a str },
    Featured { correlation: u64 },
    Info {
        correlation: u64,
        owner: u64,
        house: Option<u64>,
    },
}

fn guid(value: &str) -> Option<u64> {
    if !value.as_bytes().first()?.is_ascii_digit() || value.starts_with('0') {
        return None;
    }
    value.parse().ok()
}

impl<'a> DirectoryRequest<'a> {
    /// Exact packet bodies; constructors `00aadab0`..`00aae280` and `00abd470`.
    pub fn decode(inner: &'a [u8]) -> Option<Self> {
        let mut r = Reader::new(inner);
        if r.u16()? != FAMILY {
            return None;
        }
        let sub = r.u8()?;
        // Only the search writer (`00ac1ae0`) puts the correlation before the system.
        let search = if sub == 12 { r.u64()? } else { 0 };
        if r.text()? != HOUSING_SYSTEM {
            return None;
        }
        let request = match sub {
            3 => {
                // 00ac9340 -> 00c857b0 formats the current 0x48-byte rating rows' house
                // guids; 00abd280 writes their hashes and strings. Not an access list.
                let mode = match r.i32()? {
                    0 | 1 => Browse::Popular,
                    2 => Browse::Friends,
                    3 => Browse::New,
                    _ => return None,
                };
                let count = usize::try_from(r.i32()?).ok()?;
                if count > crate::housing_native::MAX_COUNT || count > r.remaining() / 8 {
                    return None;
                }
                let mut previous = Vec::with_capacity(count);
                for _ in 0..count {
                    r.i32()?;
                    if let Some(house) = guid(r.text()?) {
                        previous.push(house);
                    }
                }
                if previous.len() != count {
                    previous.clear();
                }
                Self::Browse { mode, previous }
            }
            6 => {
                // 00abcfa0: seven strings interrupted by the owner guid after string four.
                let house = guid(r.text()?)?;
                let _owner_name = r.text()?;
                let name = r.text()?;
                let owner = r.u64()?;
                let _snapshot = r.text()?;
                Self::Publish {
                    house,
                    owner,
                    name,
                    description: r.text()?,
                    keywords: r.text()?,
                }
            }
            7 => Self::Remove { house: guid(r.text()?)? }, // 00ac1650
            8 => {
                // 00abd070: four strings, then the star value as an f32.
                let house = guid(r.text()?)?;
                let _comment = r.text()?;
                let voter = guid(r.text()?)?;
                let stars = r.f32()?;
                if !(1.0..=5.0).contains(&stars) || stars.fract() != 0.0 {
                    return None;
                }
                Self::Vote { house, voter, stars: stars as u8 }
            }
            12 => Self::Search { correlation: search, query: r.text()?.trim() },
            16 => {
                let id = r.text()?;
                Self::Info {
                    house: if id.is_empty() { None } else { Some(guid(id)?) },
                    owner: r.u64()?,
                    correlation: r.u64()?,
                }
            }
            20 => Self::Featured { correlation: r.u64()? }, // 00ac1770
            _ => return None,
        };
        r.finish().then_some(request)
    }
}

/// `00c84680` rejects a short `00c83410` read: u64 then bool, dispatched to
/// `Housing.VoteResponse` by `00c869e0`. Use the authenticated voter as correlation (R).
pub fn vote_reply(voter: u64, accepted: bool) -> Vec<u8> {
    let mut reply = Vec::with_capacity(12);
    reply.extend(header(18));
    reply.extend(voter.to_le_bytes());
    reply.push(u8::from(accepted));
    reply
}

/// Six-string rating row (`00c83a50`); unlike 174/17, the directory uses two floats.
#[derive(Default)]
pub struct DirectoryEntry<'a> {
    pub house: u64,
    pub property: i32,
    pub owner: u64,
    pub owner_name: &'a str,
    pub name: &'a str,
    pub keywords: &'a str,
    pub description: &'a str,
    pub rating: f32,
    pub votes: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Browse,
    Search,
    Featured,
}

/// The movie appends .dds and _thumb.dds to this stem. Use only shipped scene
/// pairs, never a client-provided path. Snow Days has no dedicated pair.
fn preview(property: i32) -> &'static str {
    match property {
        1 => "blackspore_lot",
        2 => "yacht_lot",
        3 => "bogshore_lot",
        4 => "briarfalls_lot",
        5 => "briarwood_lot",
        6 => "briarwoodtowers_lot",
        8 => "shroudedgladestairs_lot",
        9 => "shroudedglade_lot",
        10 => "lonelyisland_lot",
        14 => "seaside_lot",
        15 => "snowhillbatcave_lot",
        16 => "crystalmines_lot",
        17 => "shroudedgloam_lot",
        18 | 19 => "snowhill_lot",
        20 => "valestream_lot",
        21 => "wugachug_lot",
        22 => "blacksporeswamphouse_lot",
        24 => "apartment_home",
        25 => "condo_lot",
        26 => "largewilds_home",
        27 => "smallwilds_home",
        28 => "vipclub_lot",
        29 => "snowhilllodge_lot",
        _ => "",
    }
}

fn put_text(out: &mut Vec<u8>, value: &str) -> io::Result<()> {
    if value.len() > MAX_STRING {
        return Err(invalid("oversized housing directory string"));
    }
    out.extend_from_slice(&(value.len() as i32).to_le_bytes());
    out.extend_from_slice(value.as_bytes());
    Ok(())
}

/// `00c865a0` reads an indexed map and total, `00c864f0` a list; `00c82ad0`/`00c869e0`
/// carry one featured record, not a list. Field labels and ranking policy are reconstructed.
pub fn encode_page(
    page: Page,
    correlation: u64,
    entries: &[DirectoryEntry<'_>],
    total: usize,
) -> io::Result<Vec<u8>> {
    let sub = match page {
        Page::Browse => 5,
        Page::Search => 13,
        Page::Featured => 22,
    };
    let mut out = header(sub).to_vec();
    out.extend_from_slice(&correlation.to_le_bytes());
    put_text(&mut out, HOUSING_SYSTEM)?;
    let empty = DirectoryEntry::default();
    let rows = match page {
        Page::Featured if entries.is_empty() => std::slice::from_ref(&empty),
        Page::Featured => &entries[..1],
        _ => {
            let count = i32::try_from(entries.len()).map_err(|_| invalid("directory count"))?;
            out.extend_from_slice(&count.to_le_bytes());
            entries
        }
    };
    for (index, row) in rows.iter().enumerate() {
        if page == Page::Browse {
            out.extend_from_slice(&(index as i32).to_le_bytes());
        }
        if row.house == 0 {
            put_text(&mut out, "")?;
        } else {
            put_text(&mut out, &row.house.to_string())?;
        }
        put_text(&mut out, row.owner_name)?;
        put_text(&mut out, row.name)?;
        out.extend_from_slice(&row.owner.to_le_bytes());
        put_text(&mut out, preview(row.property))?;
        put_text(&mut out, row.keywords)?;
        put_text(&mut out, row.description)?;
        out.extend_from_slice(&row.rating.to_le_bytes());
        out.extend_from_slice(&(row.votes as f32).to_le_bytes());
    }
    if page == Page::Browse {
        let total = i32::try_from(total).map_err(|_| invalid("directory total"))?;
        out.extend_from_slice(&total.to_le_bytes());
    }
    Ok(out)
}

struct Reader<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, offset: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len() - self.offset
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.offset.checked_add(count)?;
        let bytes = self.data.get(self.offset..end)?;
        self.offset = end;
        Some(bytes)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn bool(&mut self) -> Option<bool> {
        match self.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn string(&mut self) -> Option<String> {
        self.text().map(str::to_owned)
    }

    fn text(&mut self) -> Option<&'a str> {
        let length = usize::try_from(self.i32()?).ok().filter(|&n| n <= MAX_STRING)?;
        std::str::from_utf8(self.take(length)?).ok()
    }

    fn finish(&self) -> bool {
        self.offset == self.data.len()
    }
}
