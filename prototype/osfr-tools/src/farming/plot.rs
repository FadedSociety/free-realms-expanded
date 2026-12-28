//! Factory snapshots and foundation deltas. `009e9d40` dispatches the two u16s
//! read by `009e0340`. These are inner application packets, not housing subtypes.

use super::ranks;

/// `FactoryPlots.txt`: Wilds (3) and Briarwood (5) share a one-metre grid.
const GRID_X: u32 = 1402 - 1360;
const GRID_Z: u32 = 774 - 728;
const FOUNDATION_BYTES: usize = 106;
const PLACEMENT_BYTES: usize = 48;
const KEYED_FOUNDATION_BYTES: usize = 8 + FOUNDATION_BYTES;
const EMPTY_PROPERTIES_BYTES: usize = 81;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Plant {
    pub(crate) blueprint: u32,
    /// Production points, not an ordinal: `01034240` selects the greatest
    /// threshold <= this value among rows with the same degraded flag.
    pub(crate) points: u32,
    /// Crop actor, looked up by `009db860` / `01057b00` for NPC tooltips.
    pub(crate) npc: u64,
    pub(crate) degraded: bool,
}

/// The client's factory dump (`009e1590`) distinguishes the foundation key,
/// the housing fixture, and the foundation actor from the crop on top of it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Foundation {
    pub(crate) guid: u64,
    pub(crate) fixture: u64,
    pub(crate) npc: u64,
    pub(crate) position: [f32; 4],
    pub(crate) depleted: bool,
    pub(crate) plant: Option<Plant>,
}

impl Foundation {
    // `009e6f00`: the embedded blueprint (`009e6690`) is present even on bare soil.
    fn write(&self, out: &mut Vec<u8>) {
        out.extend(self.guid.to_le_bytes());
        out.extend(1_u32.to_le_bytes()); // FactoryFoundations: farming dirt, fixture 10226
        let plant = self.plant.unwrap_or_default();
        out.extend(plant.blueprint.to_le_bytes());
        out.extend(plant.points.to_le_bytes());
        // Wire order is blueprint +08, +18 (crop actor), +10, +22, not memory order.
        out.extend(0_u64.to_le_bytes()); // R: unknown +08
        out.extend(plant.npc.to_le_bytes());
        out.extend(0_u64.to_le_bytes()); // R: unknown +10
        out.push(u8::from(plant.degraded));
        out.extend([0; 4 * 8]); // R: unknown +28, +30, +38, +40
        out.extend([0; 3 * 4]); // empty EffectTag list, SecondsStamp map, integer map
        out.extend(self.fixture.to_le_bytes());
        out.extend(self.npc.to_le_bytes());
        out.push(u8::from(self.depleted));
    }

    // `009e51c0` / `009e0d70`: moving a fixture removes its placement by
    // fixture GUID (`00ab0d60` / `009dd420`), not by the foundation key.
    fn write_placement(&self, out: &mut Vec<u8>) {
        // R: model 3416 spans +/-1 m. Exclude touching edges as in `00abb630`;
        // `01059820` visits both ends of the inclusive cell range without clipping.
        let x = self.position[0] - 1360.0;
        let z = self.position[2] - 728.0;
        out.extend(self.fixture.to_le_bytes());
        out.extend(((x - 1.0) as u32).min(GRID_X - 1).to_le_bytes());
        out.extend(((z - 1.0) as u32).min(GRID_Z - 1).to_le_bytes());
        out.extend(self.fixture.to_le_bytes());
        out.extend((x.ceil() as u32).min(GRID_X - 1).to_le_bytes());
        out.extend((z.ceil() as u32).min(GRID_Z - 1).to_le_bytes());
        for value in self.position {
            out.extend(value.to_le_bytes());
        }
    }
}

fn properties_size(foundations: &[Foundation]) -> usize {
    EMPTY_PROPERTIES_BYTES + foundations.len() * (KEYED_FOUNDATION_BYTES + PLACEMENT_BYTES)
}

/// The bare `009e9640` record shared by `127/28` (`00ac9dd0`) and `188/1`.
pub(crate) fn properties(house: u64, plot: u32, xp: u32, foundations: &[Foundation]) -> Vec<u8> {
    let mut out = Vec::with_capacity(properties_size(foundations));
    let rank = ranks::rank_for_xp(&ranks::FARM_RANKS_58, u64::from(xp));
    write_properties(&mut out, house, plot, xp, rank, foundations);
    out
}

fn write_properties(
    out: &mut Vec<u8>,
    house: u64,
    plot: u32,
    xp: u32,
    rank: u32,
    foundations: &[Foundation],
) {
    // `009e5290` / `009e0f60`: `01057e50` takes the maximum cumulative XP
    // across the experience nodes for the item cap. Category hash (00705bc0),
    // second node dword = rank and the factory identity = house are R.
    out.extend(1_u32.to_le_bytes());
    out.extend(0x220e_5031_u32.to_le_bytes());
    out.extend(7_u32.to_le_bytes());
    out.extend(b"FARMING");
    out.extend(xp.to_le_bytes());
    out.extend(rank.to_le_bytes());
    out.extend(house.to_le_bytes());

    // `009e8220` / `009e7880` / `009e75f0`: each map key precedes the
    // corresponding value's own id. `009e8aa0` needs both to apply a delta.
    out.extend(1_u32.to_le_bytes());
    out.extend(plot.to_le_bytes());
    out.extend(plot.to_le_bytes());
    let count = (foundations.len() as u32).to_le_bytes();
    out.extend(count);
    for foundation in foundations {
        out.extend(foundation.guid.to_le_bytes());
        foundation.write(out);
    }
    out.extend(0_u32.to_le_bytes()); // plot misfortune GUIDs
    out.extend(0_u64.to_le_bytes()); // R: unknown plot +230
    out.extend(count);
    for foundation in foundations {
        foundation.write_placement(out);
    }
    out.extend(GRID_Z.to_le_bytes()); // +23c before +238; index = x * GRID_Z + z
    out.extend(GRID_X.to_le_bytes());
    out.push(1); // R: grid changed, as set by `01059820`
    out.extend(0_u32.to_le_bytes()); // factory misfortune records
    out.push(0); // R: unknown factory +2144
}

fn take<'a, const N: usize>(bytes: &mut &'a [u8]) -> Option<&'a [u8; N]> {
    let (head, tail) = bytes.split_first_chunk()?;
    *bytes = tail;
    Some(head)
}

fn word(bytes: &mut &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(*take(bytes)?))
}

/// Validate the supported housing trailer without allocating from wire counts.
/// Only one farm plot, optional farming XP, no effect or misfortune records.
/// The caller owns any bytes following the properties (e.g. the `188/1` HUD).
pub(crate) fn properties_len(bytes: &[u8]) -> Option<usize> {
    let mut rest = bytes;
    match word(&mut rest)? {
        0 => {}
        1 => {
            take::<4>(&mut rest)?; // experience key
            if word(&mut rest)? != 7 || take::<7>(&mut rest)? != b"FARMING" {
                return None;
            }
            take::<8>(&mut rest)?; // XP, rank
        }
        _ => return None,
    }
    take::<8>(&mut rest)?; // house
    if word(&mut rest)? != 1 {
        return None;
    }
    let plot = word(&mut rest)?;
    if !matches!(plot, 3 | 5) || word(&mut rest)? != plot {
        return None;
    }
    let count = word(&mut rest)? as usize;
    if count > crate::housing_native::MAX_COUNT {
        return None;
    }
    let (rows, mut tail) = rest.split_at_checked(count * KEYED_FOUNDATION_BYTES)?;
    if word(&mut tail)? != 0 {
        return None;
    }
    take::<8>(&mut tail)?; // plot +230
    if word(&mut tail)? as usize != count {
        return None;
    }
    for row in rows.chunks_exact(KEYED_FOUNDATION_BYTES) {
        let (key, value) = row.split_at(8);
        if key != &value[..8]
            || value[8..12] != 1_u32.to_le_bytes()
            || value[44] > 1 // degraded
            || value[77..89] != [0; 12] // nested collection counts
            || value[105] > 1
        // depleted
        {
            return None;
        }
        let fixture = &value[89..97];
        let node_key = take::<8>(&mut tail)?;
        let min_x = word(&mut tail)?;
        let min_z = word(&mut tail)?;
        let object = take::<8>(&mut tail)?;
        let max_x = word(&mut tail)?;
        let max_z = word(&mut tail)?;
        if fixture != node_key
            || fixture != object
            || min_x > max_x
            || min_z > max_z
            || max_x >= GRID_X
            || max_z >= GRID_Z
        {
            return None;
        }
        for _ in 0..4 {
            if !f32::from_bits(word(&mut tail)?).is_finite() {
                return None;
            }
        }
    }
    if word(&mut tail)? != GRID_Z
        || word(&mut tail)? != GRID_X
        || take::<1>(&mut tail)?[0] > 1
        || word(&mut tail)? != 0
        || take::<1>(&mut tail)?[0] > 1
    {
        return None;
    }
    Some(bytes.len() - tail.len())
}

/// `009e9a70` reads the factory properties followed by two HUD dwords.
pub(crate) fn info(
    house: u64,
    plot: u32,
    xp: u32,
    rank: u32,
    foundations: &[Foundation],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + properties_size(foundations));
    out.extend([188, 0, 1, 0]);
    write_properties(&mut out, house, plot, xp, rank, foundations);
    // `009e9c50` -> `00c65430` -> `00c65480` -> FarmingSidePanel.setProgress:
    // the last dword sets _xscale directly. Both farms share the same XP ladder.
    let progress = ranks::progress(&ranks::FARM_RANKS_58, u64::from(xp));
    out.extend(rank.to_le_bytes());
    out.extend(progress.percent().to_le_bytes());
    out
}

/// `009e7d20` / `009e8aa0`: one unkeyed value, then the plot id for insertion.
pub(crate) fn update(plot: u32, foundation: &Foundation) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + FOUNDATION_BYTES);
    out.extend([188, 0, 16, 0]);
    foundation.write(&mut out);
    out.extend(plot.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOIL: Foundation = Foundation {
        guid: 0x1111_2222_3333_4444,
        fixture: 0x5555_6666_7777_8888,
        npc: 0x9999_aaaa_bbbb_cccc,
        position: [1401.0, 2.0, 773.0, 1.0],
        depleted: true,
        plant: None,
    };

    #[test]
    fn replacing_a_crop_with_fallow_soil_clears_the_tooltip_but_keeps_the_fixture() {
        let crop = Plant {
            blueprint: 1,
            points: 5400,
            npc: 0x1234_5678_9abc_def0,
            degraded: true,
        };
        let planted = Foundation {
            plant: Some(crop),
            depleted: false,
            ..SOIL
        };
        let delta = update(5, &planted);
        assert_eq!(&delta[..4], &[188, 0, 16, 0]);
        assert_eq!(&delta[4..12], &SOIL.guid.to_le_bytes());
        assert_eq!(&delta[16..20], &crop.blueprint.to_le_bytes());
        assert_eq!(&delta[20..24], &crop.points.to_le_bytes());
        assert_eq!(&delta[32..40], &crop.npc.to_le_bytes());
        assert_eq!(delta[48], 1);
        assert_eq!(delta[109], 0);
        let cleared = update(5, &SOIL);
        assert_eq!(&cleared[16..93], &[0; 77]);
        assert_eq!(&cleared[93..101], &SOIL.fixture.to_le_bytes());
        assert_eq!(&cleared[101..109], &SOIL.npc.to_le_bytes());
        assert_eq!(&cleared[109..], &[1, 5, 0, 0, 0]);
    }

    #[test]
    fn housing_properties_end_before_hud_and_reject_bad_lengths_flags_and_cells() {
        let empty = properties(7, 5, 540, &[]);
        assert_eq!(properties_len(&empty), Some(81));
        let packet = info(7, 3, 360, 2, &[SOIL]);
        let body = properties(7, 3, 360, &[SOIL]);
        assert_eq!(body, &packet[4..247]);
        assert_eq!(properties_len(&packet[4..]), Some(243));
        for n in 0..body.len() {
            assert_eq!(properties_len(&body[..n]), None, "truncated at {n}");
        }
        for (offset, value) in [
            (47, u32::MAX), // foundation count
            (59 + 77, 1),   // nonempty effect list
            (177, 0),       // missing placement
            (205, 42),      // max X outside grid
            (213, f32::NAN.to_bits()),
        ] {
            let mut invalid = body.clone();
            invalid[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            assert_eq!(properties_len(&invalid), None, "bad word at {offset}");
        }
        let mut invalid = body;
        invalid[59 + 105] = 2;
        assert_eq!(properties_len(&invalid), None);
    }

    #[test]
    fn snapshot_keys_placement_by_fixture_and_fits_the_last_grid_square() {
        let packet = info(7, 3, 360, 2, &[SOIL]);
        assert_eq!(&packet[..4], &[188, 0, 1, 0]);
        assert_eq!(&packet[23..27], &360_u32.to_le_bytes());
        assert_eq!(&packet[31..39], &7_u64.to_le_bytes());
        assert_eq!(&packet[43..55], &[3, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(&packet[55..63], &SOIL.guid.to_le_bytes());
        assert_eq!(&packet[63..169], &update(3, &SOIL)[4..110]);
        assert_eq!(&packet[185..193], &SOIL.fixture.to_le_bytes());
        assert_eq!(&packet[193..201], &[40, 0, 0, 0, 44, 0, 0, 0]);
        assert_eq!(&packet[201..209], &SOIL.fixture.to_le_bytes());
        assert_eq!(&packet[209..217], &[41, 0, 0, 0, 45, 0, 0, 0]);
        assert_eq!(&packet[233..241], &[46, 0, 0, 0, 42, 0, 0, 0]);
        assert_eq!(&packet[247..], &[2, 0, 0, 0, 50, 0, 0, 0]);
        let promoted = info(7, 5, 540, 3, &[]);
        assert_eq!(&promoted[85..], &[3, 0, 0, 0, 0, 0, 0, 0]);
    }
}
