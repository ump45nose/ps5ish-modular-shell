use serde_json::Value;
use std::collections::BTreeSet;

fn capability(source: &str, label: &str) -> BTreeSet<String> {
    let value: Value = serde_json::from_str(source).unwrap();
    assert_eq!(value["windows"], serde_json::json!([label]));
    assert!(value.get("remote").is_none());
    value["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn capabilities_match_the_stage_contract() {
    let main = capability(include_str!("../capabilities/main.json"), "main");
    let overlay = capability(include_str!("../capabilities/overlay.json"), "overlay");
    let contract = "get_app_snapshot library_refresh library_toggle_favorite library_set_hidden collections_upsert collections_delete collections_assign local_scan_folder local_browse_dir local_add_games session_launch_game session_focus_game session_close_game session_open_platform_overlay presentation_set_mode presentation_dismiss_celebration navigation_open_screen window_suspend_ack window_ready_ack gamepad_test_rumble settings_update notes_get notes_save power_action system_open_os_settings system_open_external_url trophies_get_game trophies_refresh trophies_get_cabinet trophies_get_archive trophies_preview_platinum notifications_list notifications_mark_read notifications_clear_read downloads_get_snapshot downloads_control storage_get_summary storage_uninstall game_config_get game_config_save display_list_capabilities display_apply audio_list_devices audio_set_output audio_set_volume perf_set_level captures_take_screenshot captures_list captures_set_home_wallpaper captures_set_game_background captures_delete";
    let commands: BTreeSet<String> = contract
        .split_whitespace()
        .map(|name| format!("allow-{}", name.replace('_', "-")))
        .collect();
    assert_eq!(commands.len(), 51);
    let core = ["core:event:allow-listen", "core:event:allow-unlisten"]
        .into_iter()
        .map(str::to_owned)
        .collect::<BTreeSet<_>>();
    let mut expected_main = commands.clone();
    expected_main.extend(core.clone());
    expected_main.insert("allow-debug-toggle-fullscreen".into());
    for name in [
        "system-recovery-get",
        "system-recovery-retry",
        "plugins-list",
        "plugins-set-enabled",
        "plugins-update-config",
        "plugins-run-media-sync",
        "media-plugin-launch",
        "media-plugin-wait-more",
        "media-plugin-cancel",
        "media-plugin-ack-exit",
        "media-plugin-state",
        "media-plugin-rediscover",
        "captures-import-wallpaper",
        "captures-adopt-game-wallpaper",
        "sync-get-status",
        "games-get-news",
        "games-get-dlc",
        "games-open-steam-store",
        "boot-media-import",
        "boot-media-reset",
    ] {
        let permission = format!("allow-{name}");
        assert!(!overlay.contains(&permission));
        let command = name.replace('-', "_");
        assert!(include_str!("../build.rs").contains(&format!("\"{command}\"")));
        expected_main.insert(permission);
    }
    assert_eq!(main, expected_main);
    let allowed = "get_app_snapshot presentation_set_mode presentation_dismiss_celebration navigation_open_screen window_suspend_ack window_ready_ack session_focus_game session_close_game session_open_platform_overlay gamepad_test_rumble settings_update notes_get notes_save power_action system_open_os_settings trophies_get_game trophies_refresh notifications_list notifications_mark_read downloads_get_snapshot audio_list_devices audio_set_output audio_set_volume perf_set_level captures_take_screenshot";
    let mut expected_overlay = allowed
        .split_whitespace()
        .map(|name| format!("allow-{}", name.replace('_', "-")))
        .collect::<BTreeSet<_>>();
    expected_overlay.extend(core);
    assert_eq!(overlay, expected_overlay);
    assert!(overlay.is_subset(&main));
    let build = include_str!("../build.rs");
    for permission in commands {
        let command = permission.strip_prefix("allow-").unwrap().replace('-', "_");
        assert!(
            build.contains(&format!("\"{command}\"")),
            "missing AppManifest command: {command}"
        );
    }
}

#[test]
fn navigation_accepts_only_the_packaged_origin() {
    for (url, expected) in [
        ("http://tauri.localhost/index.html", true),
        ("http://tauri.localhost.evil.test/index.html", false),
        ("http://tauri.localhost:1234/index.html", false),
        ("http://evil@tauri.localhost/index.html", false),
        ("https://example.com/", false),
        ("http://ms-media.localhost/asset", false),
        ("ms-media://localhost/asset", false),
        ("http://localhost:5173/", false),
    ] {
        assert_eq!(
            modular_shell_console::trusted_navigation(&tauri::Url::parse(url).unwrap()),
            expected,
            "{url}"
        );
    }
}

#[test]
fn steam_auth_navigation_is_separate_from_packaged_windows() {
    for url in [
        "https://store.steampowered.com/login/",
        "https://steamcommunity.com/",
        "https://login.steampowered.com/",
    ] {
        let url = tauri::Url::parse(url).unwrap();
        assert!(modular_shell_console::trusted_steam_auth_navigation(&url));
        assert!(!modular_shell_console::trusted_navigation(&url));
    }
    for url in [
        "http://store.steampowered.com/",
        "https://store.steampowered.com.evil.test/",
        "https://evil@steamcommunity.com/",
        "https://steamcommunity.com:444/",
        "http://tauri.localhost/",
    ] {
        assert!(!modular_shell_console::trusted_steam_auth_navigation(
            &tauri::Url::parse(url).unwrap()
        ));
    }
}

#[test]
fn implemented_command_handlers_are_registered() {
    let host = include_str!("../src/lib.rs");
    for (module, source) in [
        ("captures", include_str!("../src/commands/captures.rs")),
        ("downloads", include_str!("../src/commands/downloads.rs")),
        ("library", include_str!("../src/commands/library.rs")),
        ("news", include_str!("../src/commands/news.rs")),
        (
            "notifications",
            include_str!("../src/commands/notifications.rs"),
        ),
        ("power", include_str!("../src/commands/power.rs")),
        ("session", include_str!("../src/commands/session.rs")),
        ("settings", include_str!("../src/commands/settings.rs")),
        ("system", include_str!("../src/commands/system.rs")),
        ("trophies", include_str!("../src/commands/trophies.rs")),
    ] {
        for definition in source.split("#[tauri::command]").skip(1) {
            let definition = definition.trim_start();
            let name = definition
                .strip_prefix("pub fn ")
                .or_else(|| definition.strip_prefix("pub async fn "))
                .unwrap()
                .split('(')
                .next()
                .unwrap();
            assert!(
                host.contains(&format!("commands::{module}::{name}")),
                "unregistered handler: {module}::{name}"
            );
        }
    }
}
