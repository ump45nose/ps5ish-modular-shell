use modular_shell_console::{
    trusted_epic_auth_navigation, trusted_psn_auth_navigation, trusted_xbox_auth_navigation,
};

#[test]
fn official_login_hosts_reject_transport_userinfo_ports_and_lookalikes() {
    type Policy = fn(&tauri::Url) -> bool;
    for (policy, hosts) in [
        (
            trusted_psn_auth_navigation as Policy,
            vec![
                "web.np.playstation.com",
                "www.playstation.com",
                "my.playstation.com",
                "my.support.playstation.com",
                "io.playstation.com",
                "account.sony.com",
                "www.account.sony.com",
                "my.account.sony.com",
                "ca.account.sony.com",
                "auth.api.sonyentertainmentnetwork.com",
                "id.sonyentertainmentnetwork.com",
            ],
        ),
        (
            trusted_xbox_auth_navigation as Policy,
            vec![
                "login.live.com",
                "login.microsoftonline.com",
                "login.microsoft.com",
                "account.live.com",
                "account.microsoft.com",
                "sisu.xboxlive.com",
                "xbox.com",
                "www.xbox.com",
            ],
        ),
        (
            trusted_epic_auth_navigation as Policy,
            vec![
                "www.epicgames.com",
                "epicgames.com",
                "accounts.epicgames.com",
                "id.epicgames.com",
                "store.epicgames.com",
            ],
        ),
    ] {
        for host in hosts {
            assert!(policy(&format!("https://{host}/login").parse().unwrap()));
            assert!(policy(
                &format!("https://{host}:443/login").parse().unwrap()
            ));
            for url in [
                format!("http://{host}/"),
                format!("https://user@{host}/"),
                format!("https://user:secret@{host}/"),
                format!("https://{host}:444/"),
                format!("https://{host}.evil.test/"),
            ] {
                assert!(!policy(&url.parse().unwrap()), "{url}");
            }
        }
        for url in [
            "https://evil.test/",
            "file:///C:/Windows/win.ini",
            "https://127.0.0.1/",
            "https://steamcommunity.com/",
        ] {
            assert!(!policy(&url.parse().unwrap()));
        }
    }
}

#[test]
fn older_trophy_dtos_default_to_steam_without_extra_fields() {
    use modular_shell_console::dto::{AccountProvider, CabinetGame, CabinetTrophy, TrophySetView};
    let game:CabinetGame=serde_json::from_value(serde_json::json!({"gameId":"steam:1","title":"Game","unlocked":0,"total":1,"platinum":false,"platinumAt":null})).unwrap();
    assert_eq!(game.platform, AccountProvider::Steam);
    assert_eq!(game.gold + game.silver + game.bronze, 0);
    assert!(game.cover.is_none());
    let set:TrophySetView=serde_json::from_value(serde_json::json!({"gameId":"steam:1","available":true,"source":"cache","fetchedAt":null,"stale":false,"unavailableReason":null,"items":[],"platinum":false})).unwrap();
    assert_eq!(set.platform, AccountProvider::Steam);
    assert!(set.title.is_none() && set.cover.is_none());
    let recent:CabinetTrophy=serde_json::from_value(serde_json::json!({"gameId":"steam:1","trophy":{"apiName":"one","name":"One","description":"","tier":"bronze","hidden":false,"unlocked":true,"unlockedAt":null,"globalPercent":null,"icon":null}})).unwrap();
    assert_eq!(recent.platform, AccountProvider::Steam);
    assert!(recent.game_title.is_none());
}
