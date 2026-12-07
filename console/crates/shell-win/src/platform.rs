//! Construction of the shared Windows platform ports.
use crate::{
    capture::WinCaptureBackend,
    display_audio::WinSystemControl,
    fs::WinStorageFs,
    gamepad::{NativeRoots, WinGamepadBackend},
    installed_apps::WinInstalledAppsInspector,
    network::WinNetworkBackend,
    perf::WinPerfBackend,
    process::{WinProcessInspector, WinProcessLauncher},
    registry::WinRegistryReader,
    session::WinSessionTracker,
    steam_http::SteamHttpClient,
    storage::WinStorageBackend,
    WinClock,
};
use shell_core::{
    error::PortError,
    ports::{PlatformPorts, PortResult},
};
use std::{path::PathBuf, sync::Arc};

/// Ordinary worker-thread ports; UI-thread WebView2 and window objects are separate.
pub struct WinPlatform {
    pub ports: PlatformPorts,
    /// Capabilities that are unavailable at construction time.
    pub diagnostics: Vec<PortError>,
}
impl WinPlatform {
    /// Shared adapters use the same filesystem and
    /// session tracker, so a capture observes the session started through `ports`.
    pub fn new(data_root: PathBuf, native_roots: NativeRoots) -> PortResult<Self> {
        Self::with_gamepad_enabled(data_root, native_roots, true)
    }
    pub fn with_gamepad_enabled(
        data_root: PathBuf,
        native_roots: NativeRoots,
        enable_sdl_gamepad: bool,
    ) -> PortResult<Self> {
        let storage = Arc::new(WinStorageFs::new(data_root.clone())?);
        let sessions = Arc::new(WinSessionTracker::default());
        let gamepad = WinGamepadBackend::with_gamepad_enabled(native_roots, enable_sdl_gamepad)?;
        let capture = WinCaptureBackend::new(data_root.clone(), storage.clone(), sessions.clone())?;
        let system_log =
            storage.open_append_log(&data_root.join("logs").join("system-events.log"))?;
        let steam_api = SteamHttpClient::new(storage.clone(), data_root)?;
        let perf_sessions = sessions.clone();
        let perf = WinPerfBackend::with_session_resolver(Arc::new(move |id| {
            perf_sessions.owned_process_ids(id)
        }));
        let ports = PlatformPorts {
            storage,
            registry: Arc::new(WinRegistryReader),
            launcher: Arc::new(WinProcessLauncher),
            processes: Arc::new(WinProcessInspector),
            installed_apps: Arc::new(WinInstalledAppsInspector),
            sessions,
            gamepad: Arc::new(gamepad),
            system: Arc::new(WinSystemControl::with_diagnostic_log(system_log)),
            network: Arc::new(WinNetworkBackend),
            perf: Arc::new(perf),
            capture: Arc::new(capture),
            storage_backend: Arc::new(WinStorageBackend),
            steam_api: Arc::new(steam_api),
            clock: Arc::new(WinClock::default()),
        };
        Ok(Self {
            ports,
            diagnostics: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    #[test]
    fn platform_assembles_shared_ports_with_persistent_storage() {
        let root = std::env::temp_dir().join(format!(
            "shell-platform-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let roots = NativeRoots {
            resource_root: root.clone(),
            executable_root: root.clone(),
        };
        let platform = WinPlatform::new(root.clone(), roots).unwrap();
        assert!(root.join("logs").join("system-events.log").is_file());
        let path = root.join("documents").join("settings.json");
        platform
            .ports
            .storage
            .replace_synced_atomic(&path, b"first")
            .unwrap();
        platform
            .ports
            .storage
            .replace_synced_atomic(&path, b"second")
            .unwrap();
        assert_eq!(
            platform.ports.storage.read_limited(&path, 32).unwrap(),
            b"second"
        );
        assert_eq!(
            std::fs::read(root.join("documents").join("settings.json.bak")).unwrap(),
            b"first"
        );
        drop(platform);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn optional_real_steam_library_scan() {
        let Some(steam) = std::env::var_os("MODULAR_SHELL_TEST_STEAM_ROOT") else {
            return;
        };
        let root = std::env::temp_dir().join(format!(
            "steam-scan-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let fs = WinStorageFs::new(root.clone()).unwrap();
        let scan = shell_core::scanners::scan_steam(&fs, std::path::Path::new(&steam));
        eprintln!(
            "Real Steam scan: {} games, {:?}, {} diagnostics",
            scan.games.len(),
            scan.completeness,
            scan.diagnostics.len()
        );
        assert!(!scan.games.is_empty());
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
}
