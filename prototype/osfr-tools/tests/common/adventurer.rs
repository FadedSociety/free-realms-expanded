use osfr_tools::identity::{Attachment, CharacterIdentity, NativeCreation};
use serde_json::Value;
use std::{fs, path::Path};

pub fn identity(content: &Path) -> CharacterIdentity {
    let raw: Value =
        serde_json::from_slice(&fs::read(content.join("inventory.json")).unwrap()).unwrap();
    let piece = |id: i64, tint: i32| {
        let d = raw["definitions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["id"] == id)
            .expect("creation clothing definition");
        Attachment {
            definition: id as i32,
            model_name: d["model"].as_str().unwrap().into(),
            texture_alias: d["texture"].as_str().unwrap().into(),
            tint_alias: d["tint_alias"].as_str().unwrap().into(),
            tint_id: tint,
            composite_effect_id: 0,
            slot: d["slot"].as_i64().unwrap() as i32,
        }
    };
    CharacterIdentity {
        guid: 1,
        first_name: "Ari".into(),
        last_name: "Vale".into(),
        model: 1,
        head: "head.adr".into(),
        hair: "hair.adr".into(),
        model_customization: String::new(),
        face_paint: "none".into(),
        skin_tone: "skin".into(),
        eye_color: 262,
        hair_color: 116,
        gender: 2,
        creation: NativeCreation {
            first_name: "Ari".into(),
            last_name: "Vale".into(),
            temporary_first_name: String::new(),
            temporary_last_name: String::new(),
            choices: [0; 21],
        },
        // Creation clothes: chest, legs, feet.
        attachments: vec![piece(199, 241), piece(76504, 253), piece(76505, 241)],
    }
}
