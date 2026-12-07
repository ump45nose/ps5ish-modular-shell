use shell_core::{
    catalog::{reconcile_scan, Catalog},
    error::{CoreError, ErrorCode},
    ids::GameId,
    ports::{
        AssetDescriptor, DirectoryEntry, DirectoryPage, EventSink, FileChange, InstalledApp,
        InstalledAppsInspector, Platform, PortResult, StorageFs, Subscription, VerifiedMediaFile,
    },
    scanners::{self, *},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "shell-scanners-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn write(&self, p: &str, s: &str) {
        let p = self.0.join(p);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    }
    fn dir(&self, p: &str) {
        fs::create_dir_all(self.0.join(p)).unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn err(e: std::io::Error) -> CoreError {
    CoreError::new(
        match e.kind() {
            std::io::ErrorKind::NotFound => ErrorCode::NotFound,
            std::io::ErrorKind::PermissionDenied => ErrorCode::AccessDenied,
            _ => ErrorCode::Io,
        },
        "fixture I/O",
        false,
    )
}
struct Disk {
    deny: Option<PathBuf>,
}
impl Disk {
    fn ok() -> Self {
        Self { deny: None }
    }
    fn check(&self, p: &Path) -> PortResult<()> {
        if self.deny.as_ref().is_some_and(|d| p.starts_with(d)) {
            Err(CoreError::new(ErrorCode::AccessDenied, "denied", false))
        } else {
            Ok(())
        }
    }
}
impl StorageFs for Disk {
    fn read_limited(&self, p: &Path, limit: usize) -> PortResult<Vec<u8>> {
        self.check(p)?;
        let bytes = fs::read(p).map_err(err)?;
        if bytes.len() > limit {
            return Err(CoreError::new(ErrorCode::Corrupt, "too large", false));
        }
        Ok(bytes)
    }
    fn list_dir(&self, p: &Path, cursor: Option<&str>, limit: usize) -> PortResult<DirectoryPage> {
        self.check(p)?;
        let mut all: Vec<_> = fs::read_dir(p)
            .map_err(err)?
            .map(|e| {
                let e = e.unwrap();
                DirectoryEntry {
                    is_dir: e.file_type().unwrap().is_dir(),
                    path: e.path(),
                }
            })
            .collect();
        all.sort_by(|a, b| a.path.cmp(&b.path));
        let start = cursor.map(|s| s.parse::<usize>().unwrap()).unwrap_or(0);
        let end = (start + limit).min(all.len());
        Ok(DirectoryPage {
            path: p.into(),
            parent: p.parent().map(Path::to_path_buf),
            entries: all[start..end].to_vec(),
            next_cursor: (end < all.len()).then(|| end.to_string()),
        })
    }
    fn canonicalize(&self, p: &Path) -> PortResult<PathBuf> {
        self.check(p)?;
        fs::canonicalize(p).map_err(err)
    }
    fn replace_synced_atomic(&self, _: &Path, _: &[u8]) -> PortResult<()> {
        unreachable!()
    }
    fn rename_same_volume(&self, _: &Path, _: &Path) -> PortResult<()> {
        unimplemented!()
    }
    fn remove_file(&self, _: &Path) -> PortResult<()> {
        unreachable!()
    }
    fn watch(&self, _: &[PathBuf], _: EventSink<FileChange>) -> PortResult<Box<dyn Subscription>> {
        unreachable!()
    }
    fn open_media(&self, _: &AssetDescriptor) -> PortResult<Box<dyn VerifiedMediaFile>> {
        unreachable!()
    }
}
fn acf(id: &str, dir: &str, flags: &str, extra: &str) -> String {
    format!("\u{feff}\"AppState\" {{ \"appid\" \"{id}\" \"name\" \"Game {id}\" \"installdir\" \"{dir}\" \"StateFlags\" \"{flags}\" {extra} }}")
}
#[test]
fn vdf_manifest_and_download_bounds() {
    let v=vdf::parse("\u{feff}// comment\n\"LibraryFolders\" { \"0\" \"D:\\\\Games\" \"1\" { \"PATH\" \"C:\\q\\\"foo\" } }").unwrap();
    assert_eq!(
        v.get("LIBRARYFOLDERS").unwrap().string("0"),
        Some("D:\\Games")
    );
    assert_eq!(
        v.get("libraryfolders")
            .unwrap()
            .get("1")
            .unwrap()
            .string("path"),
        Some("C:\\q\"foo")
    );
    assert!(vdf::parse("\"a\" { \"b\" \"c\"").is_err());
    assert!(vdf::parse_lenient("\"a\" { \"b\" \"c\"").1.is_some());
    for id in ["+1", "-1", " 1", "0", "1 "] {
        assert!(parse_steam_manifest(&acf(id, "Game", "4", "")).is_err());
    }
    for path in ["../escape", "C:\\escape", "\\escape", "a/../b"] {
        assert!(parse_steam_manifest(&acf("1", path, "4", "")).is_err());
    }
    let m=parse_steam_manifest(&acf("1","Game","4","\"BytesDownloaded\" \"0\" \"BytesToDownload\" \"18446744073709551615\" \"SizeOnDisk\" \"bad\"")).unwrap();
    assert_eq!(m.bytes_downloaded, Some(0));
    assert_eq!(m.bytes_to_download, Some(u64::MAX));
    assert_eq!(m.size_on_disk, None);
    let item = DownloadItem {
        game_id: GameId("steam:1".into()),
        kind: DownloadKind::Install,
        state: "observed".into(),
        downloaded_bytes: Some(0),
        total_bytes: Some(0),
        bytes_per_second: None,
        eta_seconds: None,
    };
    assert_eq!(item.percent(), None);
    let mut next = item.clone();
    next.total_bytes = Some(100);
    next.downloaded_bytes = Some(40);
    let measured = next.clone().with_previous(&item, 2.0, true);
    assert_eq!(measured.bytes_per_second, Some(20.0));
    assert_eq!(measured.eta_seconds, Some(3));
    assert_eq!(
        item.clone()
            .with_previous(&next, 1.0, true)
            .bytes_per_second,
        None
    );
    assert_eq!(next.with_previous(&item, 1.0, false).bytes_per_second, None);
}
#[test]
fn steam_libraries_partial_assets_and_owned() {
    let f = Fixture::new();
    f.dir("steamapps/common/Game");
    f.dir("extra/steamapps/common/Game2");
    f.write("appcache/librarycache/1/hash/library_600x900.jpg", "image");
    let root = f.0.to_string_lossy().replace('\\', "\\\\");
    let extra = f.0.join("extra").to_string_lossy().replace('\\', "\\\\");
    f.write(
        "steamapps/libraryfolders.vdf",
        &format!("\"libraryfolders\" {{ \"0\" \"{root}\" \"1\" {{ \"path\" \"{extra}\" }} }}"),
    );
    f.write(
        "steamapps/appmanifest_1.acf",
        &acf("1", "Game", "4", "\"SizeOnDisk\" \"9000000000\""),
    );
    f.write(
        "extra/steamapps/appmanifest_1.acf",
        &acf("1", "Game2", "4", ""),
    );
    f.write(
        "extra/steamapps/appmanifest_2.acf",
        &acf(
            "2",
            "Game2",
            "0",
            "\"BytesDownloaded\" \"0\" \"BytesToDownload\" \"99\"",
        ),
    );
    f.write(
        "steamapps/appmanifest_228980.acf",
        &acf("228980", "Game", "4", ""),
    );
    let fs = Disk::ok();
    let mut batch = scan_steam(&fs, &f.0);
    assert_eq!(
        batch.completeness,
        Completeness::Complete,
        "{:?}",
        batch.diagnostics
    );
    assert_eq!(batch.games.len(), 2);
    assert!(batch
        .games
        .iter()
        .find(|g| g.source_id == "1")
        .unwrap()
        .assets
        .contains_key("cover"));
    assert_eq!(batch.downloads[0].downloaded_bytes, Some(0));
    merge_owned(
        &mut batch,
        &[
            OwnedGame {
                app_id: "3".into(),
                name: "Owned".into(),
            },
            OwnedGame {
                app_id: "1".into(),
                name: "Other".into(),
            },
        ],
    )
    .unwrap();
    assert_eq!(batch.games.len(), 3);
    assert!(
        !batch
            .games
            .iter()
            .find(|g| g.source_id == "3")
            .unwrap()
            .installed
    );
    let mut catalog = Catalog::default();
    reconcile_scan(&mut catalog, Platform::Steam, true, batch.games.clone()).unwrap();
    f.write("steamapps/appmanifest_bad.acf", "broken");
    fs::remove_file(f.0.join("steamapps/appmanifest_1.acf")).unwrap();
    fs::remove_file(f.0.join("extra/steamapps/appmanifest_1.acf")).unwrap();
    let mut partial = scan_steam(&fs, &f.0);
    assert_eq!(partial.completeness, Completeness::Partial);
    merge_owned(
        &mut partial,
        &[OwnedGame {
            app_id: "1".into(),
            name: "Owned".into(),
        }],
    )
    .unwrap();
    reconcile_scan(
        &mut catalog,
        Platform::Steam,
        partial.is_complete(),
        partial.games,
    )
    .unwrap();
    assert!(catalog.facts[&GameId("steam:1".into())].installed);
    let denied = scan_steam(
        &Disk {
            deny: Some(f.0.clone()),
        },
        &f.0,
    );
    assert_eq!(denied.completeness, Completeness::Failed);
}
#[test]
fn epic_filters_and_missing_catalog_id() {
    let f = Fixture::new();
    let base = |id: &str, app: &str, extra: &str| {
        format!(
            r#"{{"DisplayName":"Game","AppName":"{app}","InstallLocation":"C:\\Games","LaunchExecutable":"game.exe","CatalogNamespace":"space","CatalogItemId":"{id}",{extra}}}"#
        )
    };
    f.write(
        "a.item",
        &base("id", "App", "\"bIsApplication\":true, // legacy comment\n"),
    );
    f.write("b.item", &base("dlc", "DLC", "\"MainGameAppName\":\"App\""));
    f.write("c.item", &base("engine", "UE_5", "\"bIsApplication\":true"));
    f.write(
        "d.item",
        &base("pending", "App2", "\"bIsIncompleteInstall\":true"),
    );
    f.write("e.item", &base("", "App3", "\"bIsApplication\":true"));
    let b = scan_epic(&Disk::ok(), &f.0);
    assert_eq!(b.games.len(), 1);
    assert_eq!(b.games[0].id.0, "epic:id");
    assert_eq!(b.completeness, Completeness::Partial);
    assert!(b.diagnostics.iter().any(|d| d.contains("CatalogItemId")));
}
struct Apps(Vec<InstalledApp>);
impl InstalledAppsInspector for Apps {
    fn list_current_user_apps(&self) -> PortResult<Vec<InstalledApp>> {
        Ok(self.0.clone())
    }
}
#[test]
fn xbox_xml_selection_and_path_boundary() {
    let f = Fixture::new();
    f.dir("Game/Content");
    f.write("outside.png", "bad");
    f.write("Game/Content/cover.png", "ok");
    let xml = r#"<Game><Identity Name="Publisher.Game"/><ShellVisuals DefaultDisplayName="ms-resource:Name" Square480x480Logo="../../outside.png" Square150x150Logo="cover.png"/><ExecutableList><Executable Id="Dev" Name="dev.exe" IsDevOnly="true"/><Executable Id="Console" TargetDeviceFamily="Xbox"/><Executable Id="Missing" Name="other.exe" TargetDeviceFamily="PC"/><Executable Id="PC" Name="game.exe" TargetDeviceFamily="PC"/></ExecutableList></Game>"#;
    f.write("Game/Content/MicrosoftGame.config", xml);
    let apps = Apps(vec![InstalledApp {
        package_family: "Publisher.Game_abc".into(),
        install_location: Some(f.0.join("Game")),
        display_name: "Fallback".into(),
        aumids: vec!["Publisher.Game_abc!PC".into()],
    }]);
    let b = scan_xbox(&Disk::ok(), &apps, &[]);
    assert_eq!(
        b.completeness,
        Completeness::Complete,
        "{:?}",
        b.diagnostics
    );
    assert_eq!(b.games[0].id.0, "xbox:Publisher.Game_abc!PC");
    assert_eq!(b.games[0].title, "Fallback");
    assert!(b.games[0].assets["cover"].ends_with("cover.png"));
    f.write(
        "Game/Content/MicrosoftGame.config",
        &format!("<!DOCTYPE Game [<!ENTITY x SYSTEM 'file:///secret'>]>{xml}"),
    );
    assert_eq!(
        scan_xbox(&Disk::ok(), &apps, &[]).completeness,
        Completeness::Partial
    );
    f.write(
        "Game/Content/MicrosoftGame.config",
        "<Game><Identity Name=\"x\"/>",
    );
    assert_eq!(
        scan_xbox(&Disk::ok(), &apps, &[]).completeness,
        Completeness::Partial
    );
}
#[test]
fn local_budget_browsing_and_candidate_revalidation() {
    let f = Fixture::new();
    for path in [
        "Game/game.exe",
        "Game/setup.exe",
        "Game/crashhandler.exe",
        "Game/vcredist.exe",
        "Game/deep/other.exe",
    ] {
        f.write(path, "");
    }
    let fs = Disk::ok();
    let root = f.0.join("Game");
    let page = browse_dir(&fs, &root, None, 256).unwrap();
    assert!(page.entries.iter().any(|e| e.path.ends_with("game.exe")));
    assert!(!page.entries.iter().any(|e| e.path.ends_with("setup.exe")));
    let scan = scan_local(&fs, &root, "scan-a", 0, 100).unwrap();
    assert_eq!(scan.completeness, Completeness::Partial);
    assert_eq!(scan.candidates.len(), 1);
    let id = scan.candidates[0].candidate_id.clone();
    assert!(scanners::validate_candidate(&fs, &scan, &id).is_ok());
    assert!(scanners::validate_candidate(&fs, &scan, "scan-b:0").is_err());
    fs::remove_file(root.join("game.exe")).unwrap();
    assert!(scanners::validate_candidate(&fs, &scan, &id).is_err());
    assert_eq!(
        scan_local(&fs, &root, "scan-b", 10, 1)
            .unwrap()
            .completeness,
        Completeness::Partial
    );
}
