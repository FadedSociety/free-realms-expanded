//! The incidental casualties on the Medic's route are not the fighting escorts.
use super::*;
use crate::harvest_nodes::medic_patient;

pub(super) fn personal(node_type: &str) -> bool {
    node_type == "quest-weapon-crate-q3090032" || medic_patient(node_type)
}

pub(super) fn pickup(game: &Gameplay, node_type: &str, target: u64, out: &mut Outcome) -> bool {
    if !personal(node_type) {
        return true;
    }
    // Global.Text 76179/81 both say "As a medic". Missing Patrol shows the
    // interaction with the individual private (Lym1bCP6xsE, 52-54s).
    let (fight, thanks) = if node_type == INJURED_BIXIE {
        (13_003, None)
    } else if node_type.starts_with("quest-vale-private-") {
        (13_052, Some(130_645)) // Tubtom's thanks, 14s.
    } else {
        (13_050, Some(130_696)) // Wounded Chugawug Soldier's reply, following 130695.
    };
    let run = game.encounter.as_ref().and_then(|e| e.state().active.as_ref());
    if run.is_none_or(|r| r.encounter_id != fight)
        || game.profiles.as_ref().is_none_or(|p| p.active() != 11)
    {
        out.replies.push(chat::system("You must be a Medic on this mission."));
        return false;
    }
    if medic_patient(node_type) {
        let Some(position) = game.npc_table().and_then(|v| v.actor_position(target)) else {
            return false;
        };
        treat(target, position, thanks, out);
    }
    true
}

fn treat(target: u64, position: [f32; 3], thanks: Option<i32>, out: &mut Outcome) {
    // (R) Show 4901's red crosses and com_get_up on the patient. Only the
    // two patrol quests have a recorded Chugawug reply.
    out.replies.push(crate::abilities::effect_packets::encode_play_composite_effect(
        target, 15_255, position,
    ));
    out.replies.push(crate::encounter::animation(target, 1, true));
    out.replies.push(crate::encounter::animation(target, 1403, false));
    if let Some(line) = thanks {
        out.replies.push(chat::notice(line, 1));
    }
}

pub(super) fn finish(node_type: &str, target: u64, out: &mut Outcome) {
    if !medic_patient(node_type) {
        return;
    }
    // (R) Leave time for com_get_up on screen. The site is already spent on
    // the server. Only defer this patient's 35/3, not the rest of a stage diff.
    for packet in &mut out.replies {
        if packet.len() == 31 && packet.starts_with(&[35, 0, 3, 0, 1, 0])
            && packet[6..14] == target.to_le_bytes()
        {
            packet[15..19].copy_from_slice(&1600_i32.to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_aid_raises_only_the_patient_before_departure() {
        let mut out = Outcome::default();
        let at = [227.0, 31.4, 161.0];
        treat(20, at, Some(130_696), &mut out);
        let removal = crate::pets::pet_removal_packet;
        out.replies.extend([removal(21), removal(20)]);
        finish("quest-wounded-chugawug-q3090032", 20, &mut out);
        assert_eq!(out.replies[0], crate::abilities::effect_packets::encode_play_composite_effect(20, 15_255, at));
        assert_eq!(out.replies[1], crate::encounter::animation(20, 1, true));
        assert_eq!(out.replies[2], crate::encounter::animation(20, 1403, false));
        assert_eq!(out.replies[3], chat::notice(130_696, 1));
        assert_eq!(out.replies[4], removal(21));
        assert!(i32::from_le_bytes(out.replies[5][15..19].try_into().unwrap()) > 0);
    }
}
