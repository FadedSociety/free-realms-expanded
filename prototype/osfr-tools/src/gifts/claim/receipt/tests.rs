use super::*;
use crate::{character_store::CharacterState, gameplay::Gameplay, gifts::claim, redeem_codes::Code};

const ACCOUNT: u64 = 20;
const GUID: u64 = 23;
const ITEM: i32 = 10401;

struct Realm(PathBuf);

impl Realm {
    fn new(tag: &str, items: Vec<(i32, u32)>) -> Self {
        let dir = std::env::temp_dir().join(format!("osfr-receipt-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let realm = Self(dir.join("accounts.json"));
        let mut codes = Codes::load(&codes_path(&realm.0)).unwrap();
        codes.codes.insert("PRIZE".into(), Code {
            enabled: true,
            coins: 37,
            items,
            bound: Some(ACCOUNT),
            per_character: 1,
            ..Code::default()
        });
        codes.save(&codes_path(&realm.0)).unwrap();
        realm
    }

    fn codes(&self) -> Codes {
        Codes::load(&codes_path(&self.0)).unwrap()
    }

    fn save(&self) -> PathBuf {
        self.0.with_file_name("23.json")
    }

    fn snapshot(&self, game: &Gameplay) -> Snapshot {
        Snapshot {
            character: CharacterState { guid: GUID, zone_id: 1, position: [0.; 3], rotation: [0.; 3] },
            gameplay: Some(game.state()),
            pets: None,
        }
    }
}

impl Drop for Realm {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0.parent().unwrap());
    }
}

fn login() -> Gameplay {
    Gameplay::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release"), None).unwrap()
}

#[test]
fn frx_268_coin_save_failure_and_disconnect_allow_retry_without_restart() {
    let realm = Realm::new("coins", vec![]);
    let mut game = login();
    let before = realm.snapshot(&game);
    game_store::save(&realm.save(), &before).unwrap();
    let coins = game.inventory_state().coins;
    assert!(claim::redeem(&realm.0, ACCOUNT, &mut game, GUID, "prize", 1).changed);
    assert_eq!(realm.codes().codes["PRIZE"].uses, 0, "not spent during staging");
    let settlement = game.take_gift_settlement().unwrap();
    let mut invalid = realm.snapshot(&game);
    invalid.character.position[0] = f32::NAN;
    assert!(settlement.commit(&realm.save(), &invalid).is_err());
    drop(game);
    assert_eq!(realm.codes().codes["PRIZE"].uses, 0, "the debit was undone");
    let saved = game_store::load_or_create(&realm.save(), before.character).unwrap();
    assert_eq!(saved.gameplay.unwrap().inventory.coins, coins);

    let mut retry = login();
    assert!(claim::redeem(&realm.0, ACCOUNT, &mut retry, GUID, "PRIZE", 2).changed);
    let settlement = retry.take_gift_settlement().unwrap();
    settlement.commit(&realm.save(), &realm.snapshot(&retry)).unwrap();
    assert!(!claim::redeem(&realm.0, ACCOUNT, &mut retry, GUID, "PRIZE", 3).changed);
    assert_eq!(retry.inventory_state().coins, coins + 37);
    assert_eq!(realm.codes().codes["PRIZE"].redeemed[&GUID], 1);
}

#[test]
fn frx_268_delayed_inbox_survives_disconnect_and_replays_cannot_pay_twice() {
    let realm = Realm::new("items", vec![(ITEM, 1)]);
    let mut game = login();
    let path = box_path(&realm.0, ACCOUNT);
    gifts::deliver(&realm.0, ACCOUNT + 1, gifts::Parcel {
        key: None, name: "Other".into(), items: vec![(ITEM, 1)], coins: 0,
        from: "Server".into(), note: String::new(), via: gifts::Via::Staff, character: None,
    }).unwrap();
    let mut text = crate::chat::local_request("realm   redeem\tprize");
    let character = realm.snapshot(&game).character;
    let response = claim::intercept(Some((&realm.0, ACCOUNT)), &mut game, &text, &character, 1).unwrap();
    assert!(response.packets.iter().any(|p| p.starts_with(&[108, 0, 2, 0, 1])));
    assert!(gifts::take_delivered(&realm.0).contains(&(ACCOUNT + 1)));
    drop(game);
    let waiting = || gifts::load(&path).unwrap().pending.into_iter().filter(|p| p.via == gifts::Via::Code);
    let id = waiting().next().unwrap().claim_id();
    let mut game = login();
    text = crate::chat::local_request("!redeem PRIZE");
    claim::intercept(Some((&realm.0, ACCOUNT)), &mut game, &text, &character, 2).unwrap();
    assert_eq!(waiting().count(), 1);
    let listed = claim::refresh(&realm.0, ACCOUNT, &game, GUID);
    assert!(listed.packet.windows(8).any(|bytes| bytes == id.to_le_bytes()));
    let coins = game.inventory_state().coins;
    let count = |game: &Gameplay| game.inventory_state().items.iter()
        .filter(|row| row.definition_id == ITEM).map(|row| row.count).sum::<u32>();
    let before = count(&game);
    let request = |game: &mut Gameplay, ids: &[u64]| claim::claim(&realm.0, ACCOUNT, game, GUID, 42, ids, 3).unwrap();
    assert!(!request(&mut game, &[id, id]).changed);
    assert!(request(&mut game, &[id]).changed);
    assert_eq!(waiting().count(), 1, "still waiting until the character saves");
    let settlement = game.take_gift_settlement().unwrap();
    let mut invalid = realm.snapshot(&game);
    invalid.character.position[0] = f32::NAN;
    assert!(settlement.commit(&realm.save(), &invalid).is_err());
    assert_eq!(waiting().next().unwrap().claim_id(), id);
    drop(game);
    let mut retry = login();
    assert!(request(&mut retry, &[id]).changed);
    let settlement = retry.take_gift_settlement().unwrap();
    settlement.commit(&realm.save(), &realm.snapshot(&retry)).unwrap();
    assert_eq!(waiting().count(), 0);
    assert!(!request(&mut retry, &[id]).changed);
    assert_eq!(count(&retry), before + 1);
    assert_eq!(retry.inventory_state().coins, coins + 37);
    assert_eq!(realm.codes().codes["PRIZE"].uses, 1);
}

#[test]
fn frx_268_rejected_inbox_delivery_does_not_spend_the_code() {
    let realm = Realm::new("refused", vec![(ITEM, 1)]);
    let mut game = login();
    let path = box_path(&realm.0, ACCOUNT);
    let parcel = gifts::Parcel {
        key: None, name: "Waiting".into(), items: vec![(ITEM, 1)], coins: 0,
        from: "Server".into(), note: String::new(), via: gifts::Via::Staff, character: None,
    };
    gifts::update(&path, |inbox| {
        for _ in 0..gifts::MAX_PENDING {
            gifts::push(inbox, parcel.clone(), 1)?;
        }
        Ok(())
    }).unwrap();
    claim::redeem(&realm.0, ACCOUNT, &mut game, GUID, "PRIZE", 1);
    assert_eq!(realm.codes().codes["PRIZE"].uses, 0);
    gifts::update(&path, |inbox| Ok(inbox.pending.pop())).unwrap();
    claim::redeem(&realm.0, ACCOUNT, &mut game, GUID, "PRIZE", 2);
    assert_eq!(realm.codes().codes["PRIZE"].uses, 1);
    assert_eq!(gifts::load(&path).unwrap().pending.iter().filter(|row| row.via == gifts::Via::Code).count(), 1);
}

#[test]
fn frx_268_stale_claim_cannot_overwrite_an_incoming_gift() {
    let realm = Realm::new("concurrent", vec![(ITEM, 1)]);
    let mut game = login();
    claim::redeem(&realm.0, ACCOUNT, &mut game, GUID, "PRIZE", 1);
    let path = box_path(&realm.0, ACCOUNT);
    let waiting = gifts::load(&path).unwrap();
    let id = waiting.pending.iter().find(|p| p.via == gifts::Via::Code).unwrap().claim_id();
    assert!(claim::claim(&realm.0, ACCOUNT, &mut game, GUID, 1, &[id], 2).unwrap().changed);
    let settlement = game.take_gift_settlement().unwrap();
    let new = gifts::deliver(&realm.0, ACCOUNT, gifts::Parcel {
        key: None, name: "Late".into(), items: vec![(ITEM, 1)], coins: 0,
        from: "Server".into(), note: String::new(), via: gifts::Via::Staff, character: None,
    }).unwrap();
    assert!(settlement.commit(&realm.save(), &realm.snapshot(&game)).is_err());
    assert!(!realm.save().exists());
    let inbox = gifts::load(&path).unwrap();
    assert!(inbox.pending.iter().any(|p| p.id == new));
    assert!(inbox.pending.iter().any(|p| p.claim_id() == id));
    let _ = gifts::take_delivered(&realm.0);
}

fn letter(coins: u32) -> mail::Letter {
    mail::Letter {
        from: "Staff".into(),
        subject: "Prize".into(),
        body: "For you".into(),
        attachments: mail::Attachments { coins, items: vec![(ITEM, 1)] },
    }
}

#[test]
fn frx_161_concurrent_claims_recheck_the_letter_and_preserve_later_mail() {
    let realm = Realm::new("mail-race", vec![]);
    let path = mail::mailbox_path(&realm.0, GUID);
    let gift = letter(37);
    mail::deliver(&path, &gift, &mail::LIMITS).unwrap();
    let mut game = login();
    let before = realm.snapshot(&game);
    let save = realm.save();
    game_store::save(&save, &before).unwrap();
    let request = crate::chat::local_request("realm mail claim 1");
    let stage = |game: &mut Gameplay| {
        mail::chat::intercept(
            &mut mail::chat::Slot::default(), Some(&realm.0), game, &request, &before.character, 1,
        ).unwrap().changed
    };
    assert!(stage(&mut game));
    assert!(!stage(&mut game), "a second packet in the bundle must not replace the claim");
    let pending = game.take_gift_settlement().unwrap();
    let paid = realm.snapshot(&game);
    assert!(!mail::load(&path).unwrap().messages[0].claimed);
    let other = realm.0.with_file_name("other.json");
    let mut wrong = before.clone();
    wrong.character.guid += 1;
    game_store::save(&other, &wrong).unwrap();
    assert!(pending.clone().commit(&other, &paid).is_err());
    assert_eq!(game_store::read_snapshot(&other).unwrap(), wrong);
    assert!(pending.clone().commit(&save, &wrong).is_err());

    let late = letter(19);
    mail::deliver(&path, &late, &mail::LIMITS).unwrap();
    let contender = pending.clone();
    let won = std::thread::scope(|scope| {
        let first = scope.spawn(|| contender.commit(&save, &paid).is_ok());
        let second = pending.commit(&save, &paid).is_ok();
        [first.join().unwrap(), second]
    });
    assert_eq!(won.into_iter().filter(|&success| success).count(), 1);
    let mailbox = mail::load(&path).unwrap();
    assert!(mailbox.messages[0].claimed && mailbox.messages[0].read);
    assert_eq!(mailbox.messages[1].attachments, late.attachments);
    assert!(mailbox.messages[1].unclaimed() && !mailbox.messages[1].read);
    assert_eq!(game_store::read_snapshot(&save).unwrap(), paid);
    assert_eq!(game.inventory_state().coins, before.gameplay.unwrap().inventory.coins + 37);
}

#[test]
fn frx_161_restart_undoes_only_unpaid_mail_and_keeps_newer_inventory() {
    let realm = Realm::new("mail-restart", vec![]);
    let store = &realm.0;
    let path = mail::mailbox_path(store, GUID);
    let journal = gifts::gifts_dir(store).join(JOURNAL);
    let save = realm.save();
    let gift = letter(37);
    mail::deliver(&path, &gift, &mail::LIMITS).unwrap();
    mail::deliver(&path, &letter(19), &mail::LIMITS).unwrap();
    let waiting = mail::load(&path).unwrap();
    let mut game = login();
    game_store::save(&save, &realm.snapshot(&game)).unwrap();
    let undo = Undo {
        payout: Payout::Character(GUID),
        prior: fingerprint(&save).unwrap(),
        changes: vec![Change::mail(store, GUID, 1, &gift.attachments).unwrap()],
    };
    let crash_after_debit = || {
        gifts::write_json(&journal, &undo).unwrap();
        replace_bytes(&path, &undo.changes[0].bytes).unwrap();
    };
    let startup = || recover(store, |_| save.clone()).unwrap();
    crash_after_debit();
    assert!(mail::delete(&path, 1).is_err());
    assert!(mail::deliver(&path, &letter(10), &mail::LIMITS).is_err());
    startup();
    startup();
    assert_eq!(mail::load(&path).unwrap(), waiting);

    crash_after_debit();
    game.mail_grant(37, &gift.attachments.items, 1).unwrap();
    game_store::save(&save, &realm.snapshot(&game)).unwrap();
    game.mail_grant(5, &[], 2).unwrap();
    let later = realm.snapshot(&game);
    game_store::save(&save, &later).unwrap();
    startup();
    startup();
    let after = mail::load(&path).unwrap();
    assert!(after.messages[0].claimed && after.messages[0].read);
    assert_eq!(after.messages[1], waiting.messages[1]);
    let stale = Settlement::mail(store, GUID, 1, gift.attachments);
    assert!(stale.commit(&save, &later).is_err());
    assert_eq!(game_store::read_snapshot(&save).unwrap(), later);
}

#[test]
fn frx_268_interrupted_debit_recovers_only_if_unpaid_and_never_overwrites_newer_work() {
    let realm = Realm::new("recover", vec![]);
    let store = &realm.0;
    let codes_file = codes_path(store);
    let journal = gifts::gifts_dir(store).join(JOURNAL);
    let mut codes = realm.codes();
    codes.redeem_for("PRIZE", GUID, ACCOUNT, false, 0).unwrap();
    let used = codes.encoded().unwrap();
    let undo = Undo {
        payout: Payout::Character(GUID),
        prior: None,
        changes: vec![Change::new(store, Debit::Codes, used.clone()).unwrap()],
    };
    let crash = || {
        gifts::write_json(&journal, &undo).unwrap();
        replace_bytes(&codes_file, &used).unwrap();
    };
    let startup = || recover(store, |_| realm.save());
    crash();
    assert!(codes.save(&codes_file).is_err(), "an unresolved debit must block other writers");
    startup().unwrap();
    startup().unwrap();
    assert_eq!(realm.codes().codes["PRIZE"].uses, 0);

    crash();
    codes.codes.get_mut("PRIZE").unwrap().enabled = false;
    replace_bytes(&codes_file, &codes.encoded().unwrap()).unwrap();
    assert!(startup().is_err());
    assert!(journal.exists());
    assert!(!realm.codes().codes["PRIZE"].enabled);
    replace_bytes(&codes_file, &used).unwrap();
    startup().unwrap();

    crash();
    let mut game = login();
    game.gift_grant(37, &[], 1).unwrap();
    let mut paid = realm.snapshot(&game);
    game_store::save(&realm.save(), &paid).unwrap();
    paid.character.position[0] = 10.;
    game_store::save(&realm.save(), &paid).unwrap();
    startup().unwrap();
    assert_eq!(realm.codes().codes["PRIZE"].uses, 1);
    let saved = game_store::load_or_create(&realm.save(), paid.character).unwrap();
    assert_eq!(saved.character.position[0], 10.);
}
