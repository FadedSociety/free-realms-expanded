use super::application_handler;

#[test]
fn player_radial_requests_have_a_known_handler() {
    let mut select = vec![26, 0, 19, 0];
    select.extend([0u8; 16]);
    assert_eq!(application_handler(&select), "player_radial");
    // StopInspect is u16 149 + u8 2: three bytes, no u16 sub-opcode.
    assert_eq!(application_handler(&[149, 0, 2]), "player_radial");
    // Neighbouring traffic keeps its handler.
    assert_eq!(application_handler(&[26, 0, 10, 0]), "npc_interaction");
    assert_eq!(
        application_handler(&[149, 0, 3]),
        "gameplay.handle_in_world"
    );
}

#[test]
fn trade_requests_are_forwarded_to_the_binary() {
    // W163: the six client trade senders (sub 3 reply, 6 accept, 7 cancel, 8 lock, 9 item,
    // 10 coins). Server-only subs and a bare header stay unknown.
    for sub in [3u8, 6, 7, 8, 9, 10] {
        assert_eq!(application_handler(&[0x3b, 0, sub, 1, 0, 0, 0]), "trade");
    }
    assert_eq!(
        application_handler(&[0x3b, 0, 5, 1, 0, 0, 0]),
        "gameplay.handle_in_world"
    );
    assert_eq!(application_handler(&[0x3b, 0]), "gameplay.handle_in_world");
}

#[test]
fn chat_settings_requests_are_forwarded_to_the_binary() {
    // W173: 26/18 bubble colour, 26/32 channel on, 26/33 channel off.
    for sub in [18u8, 32, 33] {
        assert_eq!(
            application_handler(&[26, 0, sub, 0, 0, 0, 0, 0]),
            "chat_settings"
        );
    }
    assert_eq!(
        application_handler(&[26, 0, 34, 0]),
        "gameplay.handle_in_world"
    );
}

fn head(family: u16, sub: u16) -> Vec<u8> {
    [family.to_le_bytes(), sub.to_le_bytes()].concat()
}

#[test]
fn handled_requests_carry_their_handler_names() {
    // W174: these reach their handlers inside gameplay.rs; a refusal that sends nothing must
    // not be logged as an unknown message.
    for (family, sub, label) in [
        (42, 6, "item_bar"),
        (42, 9, "item_bar"),
        (42, 15, "item_use"),
        (42, 16, "item_use"),
        (26, 24, "recipe_book"),
        (26, 13, "class_selection"),
        (36, 12, "combat"),
        (41, 122, "encounter"),
        (41, 109, "encounter"),
        (34, 6, "derby"),
        (56, 0, "warp"),
        (58, 0, "warp"),
        (90, 0, "warp"),
        (122, 0, "warp"),
        (141, 1, "matchmaking"),
        (141, 3, "matchmaking"),
        (141, 6, "matchmaking"),
        (141, 13, "matchmaking"),
        (41, 129, "matchmaking"),
    ] {
        let mut body = head(family, sub);
        body.extend([0u8; 8]);
        assert_eq!(application_handler(&body), label, "{family}/{sub}");
    }
    // T007: family 101 has a one-byte subtype; 101/9 carries a u32 lobby type.
    assert_eq!(application_handler(&[101, 0, 9, 3, 0, 0, 0]), "matchmaking");
    for sub in [1, 2, 3, 5] {
        assert_eq!(application_handler(&[101, 0, sub, 0]), "game_room", "101/{sub}");
    }
    assert_eq!(
        application_handler(&[101, 0, 4, 0]),
        "gameplay.handle_in_world"
    );
    // 167 carries a service byte and a one-byte sub: 1/2 Play and 1/4 Refresh only.
    assert_eq!(application_handler(&[167, 0, 1, 4]), "activity_portal");
    assert_eq!(application_handler(&[53, 0, 4, 0, 0, 0, 0, 1]), "pets");
    assert_eq!(application_handler(&[53, 0, 6, 1, 0, 0, 0, b'A']), "pets");
    assert_eq!(application_handler(&[53, 0, 24, 2, 0, 0, 0]), "pets");
    assert_eq!(application_handler(&[39, 0, 37, 1, 0, 0, 0]), "card_game");
    assert_eq!(application_handler(&[39, 0, 14, 1, 0, 0, 0]), "minigame_movie");
    assert_eq!(application_handler(&[39, 0, 25, 1, 0, 0, 0]), "minigame_tutorial");
    assert_eq!(application_handler(&[39, 0, 26, 1, 0, 0, 0]), "minigame_tutorial");
    assert_eq!(application_handler(&[94, 0, 3, 0, 1, 0, 0, 0]), "ship_combat");
    assert_eq!(
        application_handler(&[53, 0, 19, 1, 0, 0, 0, 0, 0, 0, 0]),
        "pets"
    );
    assert_eq!(application_handler(&[53, 0, 28, 1]), "pets");
    assert_eq!(
        application_handler(&[53, 0, 32, 0, 0, 0, 0, 0, 0, 0, 0]),
        "pets"
    );
    assert_eq!(
        application_handler(&[53, 0, 0xff, 0xff]),
        "gameplay.handle_in_world"
    );
    assert_eq!(
        application_handler(&[167, 0, 1, 2, 0, 0, 0, 0]),
        "activity_portal"
    );
    assert_eq!(
        application_handler(&[167, 0, 1, 1]),
        "gameplay.handle_in_world"
    );
    assert_eq!(
        application_handler(&[167, 0, 2, 4]),
        "gameplay.handle_in_world"
    );
}

#[test]
fn telemetry_and_benign_requests_are_a_named_quiet_list() {
    // W174 (R): accepted, answered with nothing, never stored or relayed.
    let mut metrics = head(105, 1);
    metrics.extend([0u8; 146]);
    assert_eq!(application_handler(&metrics), "client_metrics");
    // 109 is two strings after the opcode, no sub-opcode: any first byte is the same message.
    for first in [17u8, 18, 19, 20, 25] {
        assert_eq!(application_handler(&[109, 0, first, 0, 0, 0]), "client_log");
    }
    // 194 has a one-byte sub (2 and 3 in the traces).
    assert_eq!(
        application_handler(&[194, 0, 2, 1, 0, 0, 0]),
        "ui_telemetry"
    );
    assert_eq!(application_handler(&[194, 0, 3, 5, 0]), "ui_telemetry");
    // 193/1 is the client's AnnouncementDataRequestPacket; 193/2 and 193/4 are server sends.
    assert_eq!(application_handler(&[193, 0, 1]), "announcements_request");
    assert_eq!(
        application_handler(&[193, 0, 2]),
        "gameplay.handle_in_world"
    );
    assert_eq!(
        application_handler(&[193, 0, 4]),
        "gameplay.handle_in_world"
    );
    // Bare family 16 (two bytes) is the exit notice (R); anything longer stays unknown.
    assert_eq!(application_handler(&[16, 0]), "client_exit_notice");
    assert_eq!(application_handler(&[16, 0, 0]), "gameplay.handle_in_world");
    assert_eq!(
        application_handler(&[16, 0, 0, 0]),
        "gameplay.handle_in_world"
    );
    assert_eq!(application_handler(&head(26, 20)), "free_interaction");
    assert_eq!(application_handler(&head(26, 26)), "profile_notice");
    assert_eq!(application_handler(&head(26, 37)), "profile_notice");
}

#[test]
fn coin_store_and_marketplace_siblings_are_merchant_traffic() {
    // W172: the five login-time Marketplace requests and the Coin Store siblings are
    // understood requests, so a silent refusal must not log as an unknown message.
    for sub in [1u8, 3, 10, 12, 14, 16, 18, 20, 22, 25, 27, 38, 43] {
        assert_eq!(application_handler(&[66, 0, sub, 0]), "merchant");
    }
    for sub in [2u8, 4, 5, 8, 12, 14] {
        assert_eq!(application_handler(&[165, 0, sub, 0]), "merchant");
    }
    // Unrelated neighbours stay unknown (6 is the server-to-client completion).
    assert_eq!(
        application_handler(&[165, 0, 6, 0]),
        "gameplay.handle_in_world"
    );
    assert_eq!(
        application_handler(&[66, 0, 11, 0]),
        "gameplay.handle_in_world"
    );
}

#[test]
fn real_unknowns_still_stand_out() {
    // Neighbours of the quiet list and families nothing routes.
    for (family, sub) in [
        (104, 1),
        (106, 1),
        (192, 1),
        (195, 1),
        (777, 1),
        (0xffff, 0xffff),
    ] {
        let mut body = head(family, sub);
        body.extend([0u8; 8]);
        assert_eq!(
            application_handler(&body),
            "gameplay.handle_in_world",
            "{family}/{sub}"
        );
    }
}
