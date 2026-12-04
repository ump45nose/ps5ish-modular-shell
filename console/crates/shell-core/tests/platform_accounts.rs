use serde_json::json;
use shell_core::{accounts::*, trophies::Tier, CoreError, ErrorCode};

#[test]
fn psn_native_trophies_tokens_profile_and_titles() {
    assert_eq!(
        parse_psn_npsso_json(br#"{"npsso":"secret"}"#).unwrap(),
        "secret"
    );
    assert_eq!(
        parse_psn_npsso_input(br#"{"npsso":"secret1234567890"}"#).unwrap(),
        "secret1234567890"
    );
    assert_eq!(
        parse_psn_npsso_input(b"  abcd1234EFGH5678ijkl9012MNOP3456  ").unwrap(),
        "abcd1234EFGH5678ijkl9012MNOP3456"
    );
    assert_eq!(
        parse_psn_npsso_input(b"npsso=abcd1234EFGH5678ijkl9012MNOP3456").unwrap(),
        "abcd1234EFGH5678ijkl9012MNOP3456"
    );
    assert!(parse_psn_npsso_input(b"short").is_err());
    assert!(parse_psn_npsso_input(b"has spaces in token 123456").is_err());
    let token = parse_psn_token_response(
        br#"{"access_token":"secret","refresh_token":"refresh","expires_in":3600}"#,
    )
    .unwrap();
    assert_eq!(
        (
            token.access_token.as_str(),
            token.refresh_token.as_deref(),
            token.expires_in
        ),
        ("secret", Some("refresh"), 3600)
    );
    assert!(!format!("{token:?}").contains("secret"));
    let profile = parse_psn_profile(br#"{"profile":{"accountId":"123","onlineId":"Player","avatarUrls":[{"avatarUrl":"https://psn.test/a.png"}]}}"#).unwrap();
    assert_eq!(
        (profile.account_id.as_str(), profile.display_name.as_str()),
        ("123", "Player")
    );
    assert!(profile.avatar_url.is_some());
    let titles = parse_psn_trophy_titles(br#"{"trophyTitles":[{"npCommunicationId":"NPWR12345_00","trophyTitleName":"Game","trophyTitleIconUrl":"https://psn.test/cover.png","trophyTitlePlatform":"PS5"}]}"#).unwrap();
    assert_eq!(titles[0].title_id, "NPWR12345_00");
    let rows: Vec<_> = ["platinum", "gold", "silver", "bronze"].into_iter().enumerate().map(|(id, tier)| json!({"trophyId":id,"trophyType":tier,"trophyName":tier,"earned":true,"earnedDateTime":"2026-11-01T00:00:00Z","trophyEarnedRate":"4.5","trophyIconUrl":"https://psn.test/icon.png"})).collect();
    let details =
        parse_psn_trophy_details(&serde_json::to_vec(&json!({"trophies":rows})).unwrap()).unwrap();
    assert!(details.platinum_awarded);
    assert_eq!(
        details.platinum_awarded_at.unwrap().timestamp_millis(),
        1_793_491_200_000
    );
    assert_eq!(
        details.items.iter().map(|i| i.tier).collect::<Vec<_>>(),
        [Tier::Gold, Tier::Silver, Tier::Bronze]
    );
    assert!(details.items.iter().all(|i| i.unlocked
        && i.unlocked_at == Some(1_793_491_200_000)
        && i.global_percent == Some(4.5)
        && i.icon_url().is_some()));
    assert!(
        parse_psn_trophy_details(br#"{"trophies":[{"trophyId":1,"trophyType":"other"}]}"#).is_err()
    );
}

#[test]
fn xbox_redirect_auth_profile_history_and_tiers() {
    let token = parse_xbox_redirect_fragment(b"https://login.live.com/oauth20_desktop.srf#access_token=a%2Bb&refresh_token=r&expires_in=3600").unwrap();
    assert_eq!(token.access_token.as_deref(), Some("a+b"));
    assert_eq!(
        (token.refresh_token.as_deref(), token.expires_in),
        (Some("r"), Some(3600))
    );
    assert_eq!(
        parse_xbox_redirect_fragment(b"?code=code-123")
            .unwrap()
            .code
            .as_deref(),
        Some("code-123")
    );
    for fragment in [
        b"#access_token=%xx".as_slice(),
        b"#access_token=%FF",
        b"#code=a&code=b",
        b"#access_token=%0A",
    ] {
        assert_eq!(
            parse_xbox_redirect_fragment(fragment).unwrap_err().code,
            ErrorCode::Corrupt
        );
    }
    let auth = parse_xbox_auth_response(br#"{"Token":"secret","NotAfter":"2026-11-29T00:00:00Z","DisplayClaims":{"xui":[{"uhs":"hash","xid":"123"}]}}"#).unwrap();
    assert_eq!(
        (
            auth.token.as_str(),
            auth.user_hash.as_str(),
            auth.xuid.as_deref()
        ),
        ("secret", "hash", Some("123"))
    );
    assert!(!format!("{auth:?}").contains("secret"));
    let profile = parse_xbox_profile(br#"{"profileUsers":[{"id":"123","settings":[{"id":"Gamertag","value":"Player"},{"id":"GameDisplayPicRaw","value":"https://xbox.test/a.png"}]}]}"#).unwrap();
    assert_eq!(profile.display_name, "Player");
    let games = parse_xbox_title_history(br#"{"titles":[{"titleId":42,"name":"Game","titleType":"Game","serviceConfigId":"scid"},{"titleId":3,"name":"App","titleType":"App"},{"titleId":"99","name":"PC Game","type":"Game","displayImage":"http://store-images.s-microsoft.com/image/a.png","achievement":{"currentAchievements":5,"totalGamerscore":1000}},{"titleId":"100","name":"Empty App","type":"Game","achievement":{"currentAchievements":0,"totalAchievements":0,"totalGamerscore":0}}]}"#).unwrap();
    assert_eq!(games.len(), 2);
    assert_eq!(games[0].title_id.as_str(), "42");
    assert_eq!(games[1].title_id.as_str(), "99");
    assert_eq!(
        games[1].cover_url.as_deref(),
        Some("https://store-images.s-microsoft.com/image/a.png")
    );
    let cases = [
        (Some(4.99), 0),
        (Some(5.0), 0),
        (Some(20.0), 0),
        (Some(20.01), 100),
        (None, 50),
        (None, 20),
        (None, 19),
    ];
    let rows: Vec<_> = cases.iter().enumerate().map(|(id, (rarity, score))| json!({"id":id,"name":"Achievement","progressState":"Achieved","progression":{"timeUnlocked":"2026-11-01T00:00:00Z"},"rarity":{"currentPercentage":rarity},"rewards":[{"type":"Gamerscore","value":score.to_string()}],"mediaAssets":[{"type":"Icon","url":"https://xbox.test/i.png"}]})).collect();
    let items =
        parse_xbox_achievements(&serde_json::to_vec(&json!({"achievements":rows})).unwrap())
            .unwrap();
    assert_eq!(
        items.iter().map(|i| i.tier).collect::<Vec<_>>(),
        [
            Tier::Gold,
            Tier::Silver,
            Tier::Silver,
            Tier::Bronze,
            Tier::Gold,
            Tier::Silver,
            Tier::Bronze
        ]
    );
    assert!(items
        .iter()
        .all(|i| i.unlocked && i.unlocked_at.is_some() && i.icon_url().is_some()));
    let err = parse_xbox_auth_response(
        br#"{"XErr":2148916233,"Message":"secret https://private.test/token"}"#,
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::AccessDenied);
    assert!(!err.message.contains("secret") && !err.message.contains("https"));
}

#[test]
fn epic_redirect_token_library_filter_and_xp_rarity() {
    for input in [br#"{"authorizationCode":"code-123"}"#.as_slice(), b"https://www.epicgames.com/id/api/redirect?authorizationCode=code-123", br#"<html><script src="https://epic.test"></script><pre>{"authorizationCode":"code-123"}</pre></html>"#] { assert_eq!(parse_epic_redirect_code(input).unwrap(), "code-123"); }
    let token = parse_epic_token_response(br#"{"access_token":"secret","refresh_token":"refresh","expires_in":3600,"account_id":"abc","displayName":"Player"}"#).unwrap();
    assert_eq!(
        (token.account_id.as_str(), token.display_name.as_deref()),
        ("abc", Some("Player"))
    );
    assert!(!format!("{token:?}").contains("secret"));
    let rows: Vec<_> = ["games", "addons/dlc", "soundtracks", "games"].into_iter().map(|category| json!({"appName":"app","namespace":"ns","catalogItemId":"catalog","title":"Game","categories":[{"path":category}]})).collect();
    let games =
        parse_epic_library_items(&serde_json::to_vec(&json!({"records":rows})).unwrap()).unwrap();
    assert_eq!(
        (
            games.len(),
            games[0].app_name.as_str(),
            games[0].name.as_str()
        ),
        (1, "app", "Game")
    );
    assert_eq!(
        parse_epic_library_items(
            br#"[{"appName":"bonus","namespace":"ns","catalogItemId":"c1","title":"Cyberpunk 2077 Bonus Content"},{"appName":"main","namespace":"ns","catalogItemId":"c2","title":"Cyberpunk 2077"}]"#
        )
        .unwrap()
        .iter()
        .map(|g| (g.app_name.as_str(), g.name.as_str()))
        .collect::<Vec<_>>(),
        vec![("main", "Cyberpunk 2077")]
    );
    assert_eq!(
        parse_epic_library_items(
            br#"[{"appName":"app","namespace":"ns","catalogItemId":"catalog"}]"#
        )
        .unwrap()[0]
            .name,
        "app"
    );
    let cases = [
        (Some(4.99), 0),
        (Some(5.0), 0),
        (Some(20.0), 0),
        (Some(20.01), 100),
        (None, 100),
        (None, 50),
        (None, 49),
    ];
    let rows: Vec<_> = cases.iter().enumerate().map(|(id, (rarity, xp))| json!({"achievementId":id,"name":"Achievement","unlockTime":1793491200,"rarity":rarity,"xp":xp})).collect();
    let items =
        parse_epic_achievements(&serde_json::to_vec(&json!({"achievements":rows})).unwrap())
            .unwrap();
    assert_eq!(
        items.iter().map(|i| i.tier).collect::<Vec<_>>(),
        [
            Tier::Gold,
            Tier::Silver,
            Tier::Silver,
            Tier::Bronze,
            Tier::Gold,
            Tier::Silver,
            Tier::Bronze
        ]
    );
    assert!(items
        .iter()
        .all(|i| i.unlocked_at == Some(1_793_491_200_000)));
    let locked = parse_epic_achievements(br#"{"achievements":[{"achievementId":"locked","name":"Locked","unlockTime":-1,"xp":100}]}"#).unwrap();
    assert!(!locked[0].unlocked && locked[0].unlocked_at.is_none());
    let realistic = parse_epic_achievements(
        &serde_json::to_vec(&json!({
            "achievements": [
                {
                    "achievementId": "CP77.ACT1",
                    "unlocked": false,
                    "unlockTime": "",
                    "unlockedDisplayName": "The Fool",
                    "lockedDisplayName": "",
                    "unlockedDescription": "Become a mercenary.\nWelcome to Night City.",
                    "lockedDescription": null,
                    "isHidden": false,
                    "xp": 50,
                    "rarity": ""
                },
                {
                    "achievementId": "CP77:SECRET",
                    "unlocked": false,
                    "unlockTime": "not-used-when-locked",
                    "unlockedDisplayName": "Hidden Ending",
                    "lockedDisplayName": null,
                    "isHidden": true,
                    "xp": 100
                }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(realistic.len(), 2);
    assert_eq!(realistic[0].api_name, "CP77.ACT1");
    assert_eq!(realistic[0].name, "The Fool");
    assert_eq!(
        realistic[0].description,
        "Become a mercenary.\nWelcome to Night City."
    );
    assert_eq!(realistic[1].name, "隐藏成就");
    assert!(!realistic[1].unlocked);
}

#[test]
fn xbox_and_psn_accept_multiline_descriptions_and_empty_optional_media() {
    let profile = parse_xbox_profile(
        br#"{"profileUsers":[{"id":"123","settings":[{"id":"Gamertag","value":"Player"},{"id":"GameDisplayPicRaw","value":""}]}]}"#,
    )
    .unwrap();
    assert!(profile.avatar_url.is_none());
    let xbox_items = parse_xbox_achievements(
        &serde_json::to_vec(&json!({
            "achievements": [{
                "id": "ach.1",
                "name": "Veteran",
                "description": "Finish Act 1.\r\nNo deaths.",
                "progressState": "NotStarted",
                "progression": {"timeUnlocked": ""},
                "mediaAssets": [{"type": "Icon", "url": ""}]
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(xbox_items[0].description, "Finish Act 1.\r\nNo deaths.");
    assert!(xbox_items[0].icon_url().is_none());
    let psn_details = parse_psn_trophy_details(
        &serde_json::to_vec(&json!({
            "trophies": [{
                "trophyId": 1,
                "trophyType": "bronze",
                "trophyName": "Explorer",
                "trophyDetail": "Line 1\nLine 2",
                "earned": false
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(psn_details.items[0].description, "Line 1\nLine 2");
}

#[test]
fn every_parser_is_bounded_and_errors_never_echo_response_content() {
    type Parser = fn(&[u8]) -> Result<(), CoreError>;
    let parsers: &[Parser] = &[
        |b| parse_psn_npsso_json(b).map(|_| ()),
        |b| parse_psn_token_response(b).map(|_| ()),
        |b| parse_psn_profile(b).map(|_| ()),
        |b| parse_psn_trophy_titles(b).map(|_| ()),
        |b| parse_psn_trophy_details(b).map(|_| ()),
        |b| parse_xbox_redirect_fragment(b).map(|_| ()),
        |b| parse_xbox_auth_response(b).map(|_| ()),
        |b| parse_xbox_profile(b).map(|_| ()),
        |b| parse_xbox_title_history(b).map(|_| ()),
        |b| parse_xbox_achievements(b).map(|_| ()),
        |b| parse_epic_redirect_code(b).map(|_| ()),
        |b| parse_epic_token_response(b).map(|_| ()),
        |b| parse_epic_library_items(b).map(|_| ()),
        |b| parse_epic_achievements(b).map(|_| ()),
    ];
    let oversized = vec![b'x'; 8 * 1024 * 1024 + 1];
    for parser in parsers {
        for bad in [
            oversized.as_slice(),
            b"broken secret https://private.test",
            b"\xff",
        ] {
            let err = parser(bad).unwrap_err();
            assert_eq!(err.code, ErrorCode::Corrupt);
            assert!(!err.message.contains("secret") && !err.message.contains("https"));
        }
    }
    assert_eq!(
        parse_epic_token_response(br#"{"errorCode":"invalid_grant","message":"secret"}"#)
            .unwrap_err()
            .code,
        ErrorCode::AccessDenied
    );
    assert!(parse_xbox_achievements(
        br#"{"achievements":[{"id":"1","name":"A","rarity":{"currentCategoryPercentage":101}}]}"#
    )
    .is_err());
    assert!(parse_epic_achievements(
        br#"{"achievements":[{"achievementId":"1","name":"A"},{"achievementId":"1","name":"B"}]}"#
    )
    .is_err());
}
