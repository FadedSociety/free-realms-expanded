use osfr_tools::npc_interaction::{self, NpcInteraction};
use osfr_tools::inventory::Inventory;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

fn content_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content")
}

fn inventory_content_dir() -> PathBuf {
    std::env::var_os("OSFR_VENDOR_CONTENT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("data/release")
        })
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("content file reads"))
        .unwrap_or_else(|error| panic!("{} parses: {error}", path.display()))
}

#[test]
fn vendor_stock_is_loadable_and_supported_by_content_evidence() {
    let content = content_dir();
    let startup_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../lab/content/startup-snapshot/startup.json");
    let startup = read_json(&startup_path);
    let catalogue_ids: BTreeSet<i64> = startup["catalogues"]["item_definitions"]
        .as_array()
        .expect("startup item catalogue is an array")
        .iter()
        .map(|row| row["id"].as_i64().expect("item ID is an integer"))
        .collect();

    let stores = read_json(&content.join("stores.json"));
    let prices: BTreeMap<i64, &Value> = stores["items"]
        .as_array()
        .expect("stores items are an array")
        .iter()
        .map(|row| {
            (
                row["item_id"]
                    .as_i64()
                    .expect("store item ID is an integer"),
                row,
            )
        })
        .collect();

    // The production loader also validates NPC references, vendor roles, unique IDs, and
    // prices; the role and the explicit vendors.json mapping together authorize stock.
    NpcInteraction::load(&content.join("npcs"), &content.join("stores.json"))
        .expect("vendor content loads through the production NPC loader");

    let mut npc_roles = BTreeMap::<u64, BTreeSet<String>>::new();
    for entry in fs::read_dir(content.join("npcs")).expect("NPC content directory reads") {
        let path = entry.expect("NPC directory entry reads").path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            let region = read_json(&path);
            for npc in region["records"]
                .as_array()
                .expect("NPC records are an array")
            {
                let id = npc["npc_id"].as_u64().expect("NPC ID is an integer");
                let roles = npc["roles"]
                    .as_array()
                    .expect("NPC roles are an array")
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                assert!(npc_roles.insert(id, roles).is_none(), "duplicate NPC {id}");
            }
        }
    }

    let vendor_data = read_json(&content.join("vendors.json"));
    let vendor_rows = vendor_data["vendors"]
        .as_array()
        .expect("resolved vendors are an array");
    let inventory = Inventory::load(&inventory_content_dir(), None)
        .expect("active package and item catalogue load");
    let fixed_sc = vendor_data["sc_merchants"].as_array().expect("fixed SC merchants");
    let [edwin] = fixed_sc.as_slice() else {
        panic!("expected Edwin's fixed Station Cash counter");
    };
    let edwin_id = edwin["npc_id"].as_u64().unwrap();
    assert_eq!(edwin_id, 9_500_000_473);
    assert_eq!(edwin["npc_name"], "Edwin");
    assert!(npc_roles[&edwin_id].contains("vendor"));
    let offers = edwin["offers"].as_array().expect("Edwin's paintings");
    assert_eq!(offers.len(), 29);
    let mut fixed_bundles = BTreeMap::new();
    let mut fixed_items = BTreeSet::new();
    for offer in offers {
        let bundle = offer["bundle_id"].as_u64().unwrap();
        let item = offer["item_id"].as_i64().unwrap();
        assert!(bundle > 0 && fixed_bundles.insert(bundle, item).is_none(), "bundle {bundle}");
        assert!(item > 0 && fixed_items.insert(item), "painting {item}");
        assert_eq!(offer["price_sc"], 99, "bundle {bundle}");
        assert_eq!(offer["member_sc"], 89, "bundle {bundle}");
    }
    assert_eq!(fixed_bundles.get(&5742), Some(&22968));
    // Five works were reissued for Cragara. Only the underlying grant is shared:
    // an order always names the bundle for the window where it was advertised.
    let mut reissues = BTreeMap::new();
    for offer in vendor_data["travelling_stock"].as_array().unwrap() {
        let bundle = offer["bundle_id"].as_u64().unwrap();
        let item = offer["item_id"].as_i64().unwrap();
        assert!(!fixed_bundles.contains_key(&bundle));
        if fixed_items.contains(&item) {
            reissues.insert(bundle, item);
        }
    }
    assert_eq!(reissues, BTreeMap::from([
        (50079, 22968), (50085, 22969), (50089, 22970), (50090, 22971), (50103, 22975),
    ]));
    let mut vendor_keys = BTreeSet::new();
    let mut item_rows = 0usize;
    let mut runtime_items = 0usize;
    let mut runtime_vendors = 0usize;

    for vendor in vendor_rows {
        let npc_id = vendor["npc_id"]
            .as_u64()
            .expect("vendor NPC ID is an integer");
        assert!(vendor_keys.insert(npc_id), "duplicate vendor {npc_id}");
        assert_eq!(
            npc_roles.get(&npc_id).map(|roles| roles.contains("vendor")),
            Some(true)
        );

        let items = vendor["items"]
            .as_array()
            .expect("vendor items are an array");
        let mut expected_runtime_ids = Vec::new();
        let mut seen_ids = BTreeSet::new();
        for item in items {
            item_rows += 1;
            let item_id = item["item_id"]
                .as_i64()
                .expect("mapped item ID is an integer");
            assert!(!fixed_items.contains(&item_id), "painting {item_id} in coin stock");
            // Any definition the runtime can grant counts: captured rows plus the
            // generated catalogue (W84/W88) that W118's stock draws on.
            assert!(
                catalogue_ids.contains(&item_id) || inventory.has_definition(item_id as i32),
                "item {item_id} is absent from the item catalogue"
            );
            assert!(
                seen_ids.insert(item_id),
                "duplicate item {item_id} for vendor {npc_id}"
            );
            assert!(
                item["source_tags"]
                    .as_array()
                    .is_some_and(|tags| !tags.is_empty())
            );
            assert_eq!(
                item["source_tags"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|tag| tag == "client"),
                true
            );
            assert!(item["stock_source"].is_object());
            assert!(item["item_source"]["name_id"].as_i64().is_some());
            assert!(item["item_source"]["english_text"].as_str().is_some());

            let has_store_price = prices.contains_key(&item_id);
            assert_eq!(item["runtime_eligible"].as_bool(), Some(has_store_price));
            if let Some(price) = prices.get(&item_id) {
                for field in [
                    "purchase_price_coins",
                    "member_price_coins",
                    "sell_price_coins",
                ] {
                    assert_eq!(
                        item[field], price[field],
                        "{field} mismatch for item {item_id}"
                    );
                }
                assert_eq!(item["price_source"]["kind"], "stores.json");
                expected_runtime_ids.push(item_id);
                runtime_items += 1;
            } else {
                for field in [
                    "purchase_price_coins",
                    "member_price_coins",
                    "sell_price_coins",
                ] {
                    assert!(item[field].is_null(), "unpriced item {item_id} has {field}");
                }
                assert!(item["price_source"].is_null());
            }
            assert!(item["member_only"].is_null() || item["member_only"].is_boolean());
        }

        let actual_ids: Vec<i64> = vendor["item_ids"]
            .as_array()
            .expect("runtime item_ids are an array")
            .iter()
            .map(|value| value.as_i64().expect("runtime item ID is an integer"))
            .collect();
        assert_eq!(
            actual_ids, expected_runtime_ids,
            "runtime list differs for NPC {npc_id}"
        );
        if !actual_ids.is_empty() {
            runtime_vendors += 1;
        }
    }

    // W118 is historical evidence, not the current set of unstocked vendors.
    let unresolved = read_json(&content.join("vendors_unresolved.json"));
    let unresolved_rows = unresolved["unresolved"]
        .as_array()
        .expect("unresolved vendor records are an array");
    let mut unresolved_keys = BTreeSet::new();
    for row in unresolved_rows {
        let npc_id = row["npc_id"]
            .as_u64()
            .expect("unresolved vendor NPC ID is an integer");
        assert!(
            unresolved_keys.insert(npc_id),
            "duplicate unresolved vendor {npc_id}"
        );
        // The historical inventory survey includes retired counters. A former seller
        // may remain as a quest giver but must not also have a live stock record.
        let roles = npc_roles.get(&npc_id).expect("surveyed NPC still has a source row");
        if !roles.contains("vendor") {
            assert!(!vendor_keys.contains(&npc_id));
            assert!(vendor_data["retired_vendors"].as_array().unwrap().iter().any(|r|
                r["npc_id"].as_u64() == Some(npc_id) && r["retirement"].as_str().is_some_and(|s| !s.is_empty())));
        }
        assert!(
            row["reason"]
                .as_str()
                .is_some_and(|reason| !reason.trim().is_empty())
        );
        for issue in row["unresolved_items"]
            .as_array()
            .expect("unresolved items are an array")
        {
            assert!(
                issue["reason"]
                    .as_str()
                    .is_some_and(|reason| !reason.trim().is_empty())
            );
            assert!(issue["status"].as_str().is_some());
        }
    }
    assert_eq!(unresolved_keys.len(), 192);

    let resolved_by_id: BTreeMap<u64, &Value> = vendor_rows
        .iter()
        .map(|vendor| {
            (
                vendor["npc_id"]
                    .as_u64()
                    .expect("vendor NPC ID is an integer"),
                vendor,
            )
        })
        .collect();
    let mut vendors_with_grantable_stock = 0usize;
    for npc_id in &unresolved_keys {
        let Some(vendor) = resolved_by_id.get(npc_id) else {
            continue;
        };
        let item_ids = vendor["item_ids"]
            .as_array()
            .expect("runtime item_ids are an array");
        if !item_ids.is_empty()
            && item_ids.iter().all(|value| {
                value
                    .as_i64()
                    .and_then(|id| i32::try_from(id).ok())
                    .is_some_and(|id| inventory.has_definition(id))
            })
        {
            vendors_with_grantable_stock += 1;
        }
    }

    let candidate_vendor_ids: BTreeSet<u64> = unresolved["unresolved_stock_claims"]
        .as_array()
        .expect("unresolved cross-source claims are an array")
        .iter()
        .flat_map(|claim| claim["candidate_npc_ids"].as_array().into_iter().flatten())
        .map(|value| value.as_u64().expect("candidate NPC ID is an integer"))
        .collect();
    assert!(
        candidate_vendor_ids
            .iter()
            .all(|id| unresolved_keys.contains(id))
    );

    let coverage = &vendor_data["coverage"];
    let stocked = npc_interaction::stocked_vendor_ids(&content).unwrap();
    assert!(vendor_keys.insert(edwin_id), "Edwin also appears as a coin vendor");
    // Separate physical counters share their source vendor's stock.
    for counters in vendor_data["vendor_counters"].as_object().into_iter().flat_map(|m| m.values()) {
        for id in counters.as_array().into_iter().flatten() {
            vendor_keys.insert(id.as_u64().expect("vendor counter NPC ID is an integer"));
        }
    }
    assert!(vendor_keys.is_subset(&stocked), "coin and fixed SC vendors must be indexed");
    for shelf in vendor_data["counter_stock"].as_array().unwrap() {
        assert!(!shelf["source"].as_str().unwrap().is_empty());
        for id in shelf["item_ids"].as_array().unwrap() {
            let item = id.as_i64().unwrap();
            assert!(inventory.has_definition(item as i32), "unknown counter item {item}");
            assert!(prices[&item]["purchase_price_coins"].as_u64().unwrap() > 0);
        }
        for actor in shelf["actors"].as_array().unwrap() {
            let guid = actor["spawn_guid"].as_u64().unwrap();
            assert!(vendor_keys.insert(guid) && stocked.contains(&guid), "counter {guid}");
        }
    }
    let stops = stocked.len() - vendor_keys.len();
    assert_eq!(stops, 6);
    for id in stocked.difference(&vendor_keys) {
        assert!(npc_roles[id].contains("vendor"), "missing travelling vendor {id}");
    }
    let unstocked = vendor_data["unstocked_vendors"].as_array().unwrap();
    for row in unstocked {
        assert!(!stocked.contains(&row["npc_id"].as_u64().unwrap()), "stocked exception {row}");
    }
    assert_eq!(coverage["coin_vendors"], runtime_vendors);
    assert_eq!(coverage["fixed_sc_vendors"], fixed_sc.len());
    assert_eq!(coverage["fixed_sc_offers"], offers.len());
    assert_eq!(coverage["travelling_merchant_stops"], stops);
    assert_eq!(coverage["vendors_with_item_ids"], stocked.len());
    assert_eq!(coverage["vendors_without_item_ids"], unstocked.len());
    assert_eq!(coverage["vendor_keys_total"], stocked.len() + unstocked.len());
    assert_eq!(coverage["items_resolved"].as_u64(), Some(item_rows as u64));
    assert_eq!(
        coverage["items_with_stores_price"].as_u64(),
        Some(runtime_items as u64)
    );
    assert_eq!(
        coverage["vendors_with_runtime_item_ids"].as_u64(),
        Some(runtime_vendors as u64)
    );
    assert_eq!(coverage["member_only_flags_recovered"].as_u64(), Some(0));
    println!(
        "vendor coverage: {} vendor keys; {} have runtime stock; {} fully grantable stock; {} mapped items ({} priced/runtime-ready, {} ambiguous, {} unmatched)",
        unresolved_keys.len(),
        runtime_vendors,
        vendors_with_grantable_stock,
        item_rows,
        runtime_items,
        coverage["items_ambiguous"].as_u64().unwrap_or_default(),
        coverage["items_unmatched"].as_u64().unwrap_or_default()
    );
}

/// Hygiene L114: the fixed-size client decoders read their fields through `osfr_tools::le`. A
/// valid frame decodes as before, and every truncation of it is refused instead of panicking.
#[test]
fn fixed_size_client_decoders_refuse_every_truncation() {
    use npc_interaction::{
        NpcInteractRequest, decode_dialogue_response_26_6, decode_npc_interact_26_8,
        decode_quest_end_reply_49_14, decode_quest_reply_49_2,
    };
    let interact = [26, 0, 8, 0, 9, 0, 0, 0, 0, 0, 0, 0, 1];
    let response = [26, 0, 6, 0, 0x2d, 1, 0, 0];
    let reply = [49, 0, 2, 0, 0, 0, 0xd5, 0xc6, 0x2d, 0, 1];
    let end = [49, 0, 14, 0, 0, 0, 0xd5, 0xc6, 0x2d, 0];
    let target = NpcInteractRequest {
        target: 9,
        trailing_flag: true,
    };
    assert_eq!(decode_npc_interact_26_8(&interact), Ok(target));
    assert_eq!(decode_dialogue_response_26_6(&response), Ok(301));
    assert_eq!(decode_quest_reply_49_2(&reply), Ok((0x2d_c6d5, true)));
    assert_eq!(decode_quest_end_reply_49_14(&end), Ok(0x2d_c6d5));
    for cut in 0..interact.len() {
        assert!(decode_npc_interact_26_8(&interact[..cut]).is_err());
    }
    for cut in 0..response.len() {
        assert!(decode_dialogue_response_26_6(&response[..cut]).is_err());
    }
    for cut in 0..reply.len() {
        assert!(decode_quest_reply_49_2(&reply[..cut]).is_err());
    }
    for cut in 0..end.len() {
        assert!(decode_quest_end_reply_49_14(&end[..cut]).is_err());
    }
}
