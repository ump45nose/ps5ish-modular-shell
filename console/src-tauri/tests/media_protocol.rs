use modular_shell_console::media_proto::{handle, MediaRegistry, MAX_CHUNK_BYTES};
use shell_core::ports::{AssetDescriptor, AssetKind};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use tauri::http::{Request, Response};

static NEXT: AtomicUsize = AtomicUsize::new(0);
const ORIGIN: &str = "http://tauri.localhost";
struct Fixture {
    root: PathBuf,
    asset: AssetDescriptor,
    registry: MediaRegistry,
    url: String,
}
impl Fixture {
    fn new(data: &[u8], kind: AssetKind, mime: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "media-protocol-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        let root = fs::canonicalize(root).unwrap();
        let path = root.join("media");
        fs::write(&path, data).unwrap();
        let asset = AssetDescriptor {
            canonical_path: path,
            allowed_root: root.clone(),
            kind,
            mime: mime.into(),
        };
        let registry = MediaRegistry::default();
        let url = registry.register(asset.clone()).unwrap();
        Self {
            root,
            asset,
            registry,
            url,
        }
    }
    fn request(
        &self,
        method: &str,
        path: &str,
        range: Option<&str>,
        origin: Option<&str>,
    ) -> Response<Vec<u8>> {
        let mut request = Request::builder().method(method).uri(path);
        if let Some(range) = range {
            request = request.header("range", range);
        }
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        handle(
            &self.registry,
            request.body(Vec::new()).unwrap(),
            "main",
            ORIGIN,
        )
    }
    fn path(&self) -> &str {
        self.url.strip_prefix("ms-media://localhost").unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn range_and_head_contract() {
    let data: Vec<u8> = (0..MAX_CHUNK_BYTES + 123)
        .map(|i| (i % 251) as u8)
        .collect();
    let f = Fixture::new(&data, AssetKind::Video, "video/mp4");
    let first = f.request("GET", f.path(), None, None);
    assert_eq!(first.status(), 206);
    assert_eq!(first.body().len(), MAX_CHUNK_BYTES);
    assert_eq!(
        first.headers()["content-range"],
        format!("bytes 0-{}/{}", MAX_CHUNK_BYTES - 1, data.len())
    );
    let second = f.request(
        "GET",
        f.path(),
        Some(&format!("bytes={MAX_CHUNK_BYTES}-")),
        None,
    );
    assert_eq!(second.body(), &data[MAX_CHUNK_BYTES..]);
    let suffix = f.request("GET", f.path(), Some("bytes=-3"), None);
    assert_eq!(suffix.body(), &data[data.len() - 3..]);
    for value in [
        "bytes=9-2",
        "bytes=999999999999999999999999999-",
        "bytes=0-1,2-3",
        "bytes=-0",
        "other=0-1",
    ] {
        let r = f.request("GET", f.path(), Some(value), None);
        assert_eq!(r.status(), 416, "{value}");
        assert_eq!(
            r.headers()["content-range"],
            format!("bytes */{}", data.len())
        );
    }
    let head = f.request("HEAD", f.path(), Some("bytes=2-6"), None);
    assert_eq!(head.status(), 206);
    assert_eq!(head.headers()["content-length"], "5");
    assert!(head.body().is_empty());
}

#[test]
fn sources_ids_revoke_and_empty() {
    let f = Fixture::new(b"", AssetKind::Video, "video/mp4");
    assert_eq!(f.request("GET", f.path(), None, None).status(), 200);
    assert_eq!(
        f.request("GET", f.path(), Some("bytes=0-"), None).status(),
        416
    );
    assert_eq!(
        f.request("GET", f.path(), None, Some("http://evil.example"))
            .status(),
        403
    );
    let bad_referrer = Request::builder()
        .uri(f.path())
        .header("referer", "http://evil.example/page")
        .body(Vec::new())
        .unwrap();
    assert_eq!(
        handle(&f.registry, bad_referrer, "main", ORIGIN).status(),
        403
    );
    let wrong_webview = Request::builder().uri(f.path()).body(Vec::new()).unwrap();
    assert_eq!(
        handle(&f.registry, wrong_webview, "other", ORIGIN).status(),
        403
    );
    assert_eq!(
        f.request("GET", &format!("{}?x=1", f.path()), None, None)
            .status(),
        404
    );
    assert_eq!(f.request("GET", "/%2e%2e/x", None, None).status(), 404);
    assert_eq!(f.request("POST", f.path(), None, None).status(), 405);
    assert_eq!(
        f.request("OPTIONS", f.path(), None, Some(ORIGIN)).headers()["access-control-allow-origin"],
        ORIGIN
    );
    assert_eq!(f.registry.register(f.asset.clone()).unwrap(), f.url);
    f.registry.revoke_by_asset(&f.asset).unwrap();
    assert_eq!(f.request("GET", f.path(), None, None).status(), 404);
}

#[test]
fn images_are_complete_and_limited() {
    let png = four_k_png();
    assert!(png.len() > MAX_CHUNK_BYTES);
    let f = Fixture::new(&png, AssetKind::Png, "image/png");
    let r = f.request("GET", f.path(), None, None);
    assert_eq!(r.status(), 200);
    assert_eq!(r.body(), &png);
    let oversized = Fixture::new(
        &vec![42; modular_shell_console::media_proto::MAX_IMAGE_BYTES + 1],
        AssetKind::Png,
        "image/png",
    );
    assert_eq!(
        oversized
            .request("GET", oversized.path(), None, None)
            .status(),
        413
    );
}

fn png_chunk(png: &mut Vec<u8>, kind: &[u8; 4], content: &[u8]) {
    png.extend_from_slice(&(content.len() as u32).to_be_bytes());
    png.extend_from_slice(kind);
    png.extend_from_slice(content);
    let mut crc = !0u32;
    for b in kind.iter().chain(content) {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    png.extend_from_slice(&(!crc).to_be_bytes());
}

fn four_k_png() -> Vec<u8> {
    // Valid 3840 × 2160 grayscale PNG using uncompressed zlib blocks.
    let mut pixels = Vec::with_capacity(3841 * 2160);
    for _ in 0..2160 {
        pixels.push(0);
        pixels.extend(std::iter::repeat_n(127u8, 3840));
    }
    let mut zlib = vec![0x78, 0x01];
    let chunks = pixels.chunks(65535);
    let count = chunks.len();
    for (i, block) in chunks.enumerate() {
        zlib.push(u8::from(i + 1 == count));
        let length = block.len() as u16;
        zlib.extend_from_slice(&length.to_le_bytes());
        zlib.extend_from_slice(&(!length).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &pixels {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend_from_slice(&3840u32.to_be_bytes());
    header.extend_from_slice(&2160u32.to_be_bytes());
    header.extend_from_slice(&[8, 0, 0, 0, 0]);
    png_chunk(&mut png, b"IHDR", &header);
    png_chunk(&mut png, b"IDAT", &zlib);
    png_chunk(&mut png, b"IEND", &[]);
    png
}

fn decode_base64(input: &str) -> Vec<u8> {
    let mut result = Vec::new();
    let (mut bits, mut count) = (0u32, 0u8);
    for c in input.bytes().take_while(|&c| c != b'=') {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => panic!("invalid fixture"),
        };
        bits = (bits << 6) | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            result.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    result
}

#[test]
fn real_4k_mp4_is_served_in_bounded_seekable_chunks() {
    let mut mp4 = decode_base64(FOUR_K_MP4);
    let free_size = (MAX_CHUNK_BYTES + 16) as u32;
    mp4.extend_from_slice(&free_size.to_be_bytes());
    mp4.extend_from_slice(b"free");
    mp4.resize(mp4.len() + free_size as usize - 8, 0);
    let f = Fixture::new(&mp4, AssetKind::Video, "video/mp4");
    let first = f.request("GET", f.path(), None, None);
    assert_eq!(first.status(), 206);
    assert_eq!(first.body(), &mp4[..MAX_CHUNK_BYTES]);
    let next = f.request(
        "GET",
        f.path(),
        Some(&format!("bytes={MAX_CHUNK_BYTES}-")),
        None,
    );
    assert_eq!(next.status(), 206);
    assert_eq!(next.body(), &mp4[MAX_CHUNK_BYTES..]);
    let seek = f.request("GET", f.path(), Some("bytes=31-63"), None);
    assert_eq!(seek.body(), &mp4[31..64]);
}

#[test]
fn descriptor_outside_its_root_is_rejected() {
    let f = Fixture::new(b"data", AssetKind::Video, "video/mp4");
    let other = Fixture::new(b"else", AssetKind::Video, "video/mp4");
    let mut escaped = f.asset.clone();
    escaped.allowed_root = other.root.clone();
    assert!(f.registry.register(escaped).is_err());
}

#[test]
fn hls_rewrites_children_and_resumes_large_segment() {
    let f = Fixture::new(b"placeholder", AssetKind::Video, "video/mp4");
    let directory = f.root.join("package");
    fs::create_dir_all(directory.join("sub")).unwrap();
    fs::write(directory.join("init.mp4"), b"init").unwrap();
    let data = vec![0x65; MAX_CHUNK_BYTES + 731];
    fs::write(directory.join("sub/part.ts"), &data).unwrap();
    fs::write(
        directory.join("sub/nested.m3u8"),
        b"#EXTM3U\n#EXTINF:1,\npart.ts\n",
    )
    .unwrap();
    let playlist = directory.join("trailer.m3u8");
    fs::write(&playlist, b"#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:5,\nsub/part.ts\n#EXT-X-STREAM-INF:BANDWIDTH=1200\nsub/nested.m3u8\n").unwrap();
    let descriptor = AssetDescriptor {
        canonical_path: playlist,
        allowed_root: f.root.clone(),
        kind: AssetKind::Hls,
        mime: "application/vnd.apple.mpegurl".into(),
    };
    let url = f.registry.register(descriptor.clone()).unwrap();
    let path = url.strip_prefix("ms-media://localhost").unwrap();
    let response = f.request("GET", path, None, None);
    assert_eq!(response.status(), 200);
    let text = std::str::from_utf8(response.body()).unwrap();
    assert!(!text.contains("sub/part.ts"));
    let init = text
        .lines()
        .nth(1)
        .unwrap()
        .strip_prefix("#EXT-X-MAP:URI=\"ms-media://localhost")
        .unwrap()
        .strip_suffix('"')
        .unwrap();
    assert_eq!(f.request("GET", init, None, None).body(), b"init");
    let segment = text
        .lines()
        .nth(3)
        .unwrap()
        .strip_prefix("ms-media://localhost")
        .unwrap();
    let first = f.request("GET", segment, None, None);
    assert_eq!(first.status(), 206);
    assert_eq!(first.body().len(), MAX_CHUNK_BYTES);
    let tail = f.request(
        "GET",
        segment,
        Some(&format!("bytes={MAX_CHUNK_BYTES}-")),
        None,
    );
    assert_eq!(tail.status(), 206);
    assert_eq!(tail.body(), &data[MAX_CHUNK_BYTES..]);
    let nested = text
        .lines()
        .nth(5)
        .unwrap()
        .strip_prefix("ms-media://localhost")
        .unwrap();
    let nested_response = f.request("GET", nested, None, None);
    let nested_text = std::str::from_utf8(nested_response.body()).unwrap();
    assert_eq!(
        nested_text.lines().nth(2).unwrap(),
        format!("ms-media://localhost{segment}")
    );
    let head = f.request("HEAD", path, None, None);
    assert_eq!(
        head.headers()["content-length"],
        response.body().len().to_string()
    );
    assert!(head.body().is_empty());
    f.registry.revoke_by_id(&url).unwrap();
    assert_eq!(f.request("GET", path, None, None).status(), 404);
    assert_eq!(f.request("GET", segment, None, None).status(), 404);
    assert_eq!(f.request("GET", nested, None, None).status(), 404);
}

#[test]
fn game_asset_sync_preserves_shared_handles_and_revokes_removed_resources() {
    let f = Fixture::new(b"old", AssetKind::Video, "video/mp4");
    let new_path = f.root.join("replacement");
    fs::write(&new_path, b"new").unwrap();
    let mut replacement = f.asset.clone();
    replacement.canonical_path = new_path;
    let new_url = f.registry.register(replacement).unwrap();
    // Both games initially share the old URL; one changes to a new URL.
    f.registry
        .sync_game_assets(
            [f.url.as_str(), f.url.as_str()],
            [f.url.as_str(), new_url.as_str()],
        )
        .unwrap();
    assert_eq!(f.request("GET", f.path(), None, None).status(), 200);
    // Once the last game drops the old URL, it is revoked.
    f.registry
        .sync_game_assets([f.url.as_str(), new_url.as_str()], [new_url.as_str()])
        .unwrap();
    assert_eq!(f.request("GET", f.path(), None, None).status(), 404);
    let new_path = new_url.strip_prefix("ms-media://localhost").unwrap();
    assert_eq!(f.request("GET", new_path, None, None).body(), b"new");
    f.registry.sync_game_assets([new_url.as_str()], []).unwrap();
    assert_eq!(f.request("GET", new_path, None, None).status(), 404);
}

#[test]
fn asset_revocation_covers_different_projections_and_replacement() {
    let f = Fixture::new(b"old", AssetKind::Png, "image/png");
    let mut hero = f.asset.clone();
    hero.kind = AssetKind::Hero;
    let hero_url = f.registry.register(hero).unwrap();
    f.registry.revoke_by_asset(&f.asset).unwrap();
    assert_eq!(f.request("GET", f.path(), None, None).status(), 404);
    let hero_path = hero_url.strip_prefix("ms-media://localhost").unwrap();
    assert_eq!(f.request("GET", hero_path, None, None).status(), 404);
    fs::write(&f.asset.canonical_path, b"new").unwrap();
    let new_url = f.registry.register(f.asset.clone()).unwrap();
    assert_ne!(new_url, f.url);
    let new_path = new_url.strip_prefix("ms-media://localhost").unwrap();
    assert_eq!(f.request("GET", new_path, None, None).body(), b"new");
}

#[test]
fn media_transaction_rolls_back_failed_persistence_and_commits_replacement() {
    let f = Fixture::new(b"image", AssetKind::Png, "image/png");
    let mut failed_url = String::new();
    let failure = f
        .registry
        .transaction(|tx| {
            failed_url = tx.register(f.asset.clone(), true).unwrap();
            tx.sync_game_assets([f.url.as_str()], [failed_url.as_str()]);
            Err::<(), _>("persistence failed")
        })
        .unwrap();
    assert_eq!(failure, Err("persistence failed"));
    assert_eq!(f.request("GET", f.path(), None, None).status(), 200);
    let failed_path = failed_url.strip_prefix("ms-media://localhost").unwrap();
    assert_eq!(f.request("GET", failed_path, None, None).status(), 404);

    let new_url = f
        .registry
        .transaction(|tx| {
            let url = tx.register(f.asset.clone(), true)?;
            assert_ne!(url, f.url);
            tx.sync_game_assets([f.url.as_str(), f.url.as_str()], [url.as_str()]);
            Ok::<_, &'static str>(url)
        })
        .unwrap()
        .unwrap();
    assert_eq!(f.request("GET", f.path(), None, None).status(), 404);
    let new_path = new_url.strip_prefix("ms-media://localhost").unwrap();
    assert_eq!(f.request("GET", new_path, None, None).status(), 200);
}

#[test]
fn transaction_keeps_shared_old_generation_until_last_reference_is_removed() {
    let f = Fixture::new(b"image", AssetKind::Png, "image/png");
    let new_url = f
        .registry
        .transaction(|tx| {
            let url = tx.register(f.asset.clone(), true)?;
            tx.sync_game_assets(
                [f.url.as_str(), f.url.as_str()],
                [f.url.as_str(), url.as_str()],
            );
            Ok::<_, &'static str>(url)
        })
        .unwrap()
        .unwrap();
    assert_eq!(f.request("GET", f.path(), None, None).status(), 200);
    f.registry.revoke_by_id(&f.url).unwrap();
    let new_path = new_url.strip_prefix("ms-media://localhost").unwrap();
    assert_eq!(f.request("GET", new_path, None, None).status(), 200);
}

#[test]
fn transaction_asset_revoke_is_atomic_across_shared_and_distinct_kinds() {
    let f = Fixture::new(b"image", AssetKind::Png, "image/png");
    let mut hero = f.asset.clone();
    hero.kind = AssetKind::Hero;
    let hero_url = f.registry.register(hero).unwrap();
    assert_eq!(f.registry.register(f.asset.clone()).unwrap(), f.url);
    let hero_path = hero_url.strip_prefix("ms-media://localhost").unwrap();
    let failed = f
        .registry
        .transaction(|tx| {
            tx.revoke_by_asset(&f.asset);
            Err::<(), _>("save failed")
        })
        .unwrap();
    assert_eq!(failed, Err("save failed"));
    assert_eq!(f.request("GET", f.path(), None, None).status(), 200);
    assert_eq!(f.request("GET", hero_path, None, None).status(), 200);
    f.registry
        .transaction(|tx| {
            tx.revoke_by_asset(&f.asset);
            Ok::<_, &'static str>(())
        })
        .unwrap()
        .unwrap();
    assert_eq!(f.request("GET", f.path(), None, None).status(), 404);
    assert_eq!(f.request("GET", hero_path, None, None).status(), 404);
}

#[test]
fn transaction_asset_revoke_cascades_hls_and_discards_staged_package() {
    let f = Fixture::new(b"unrelated", AssetKind::Video, "video/mp4");
    let playlist = f.root.join("trailer.m3u8");
    let segment = f.root.join("segment.ts");
    fs::write(&playlist, b"#EXTM3U\n#EXTINF:1,\nsegment.ts\n").unwrap();
    fs::write(&segment, b"segment").unwrap();
    let hls = AssetDescriptor {
        canonical_path: playlist,
        allowed_root: f.root.clone(),
        kind: AssetKind::Hls,
        mime: "application/vnd.apple.mpegurl".into(),
    };
    let url = f.registry.register(hls.clone()).unwrap();
    assert_eq!(f.registry.register(hls.clone()).unwrap(), url);
    let path = url.strip_prefix("ms-media://localhost").unwrap();
    let response = f.request("GET", path, None, None);
    let child_url = std::str::from_utf8(response.body())
        .unwrap()
        .lines()
        .nth(2)
        .unwrap();
    let child_path = child_url.strip_prefix("ms-media://localhost").unwrap();
    let child = AssetDescriptor {
        canonical_path: segment,
        allowed_root: f.root.clone(),
        kind: AssetKind::Video,
        mime: "video/mp2t".into(),
    };
    let failed = f
        .registry
        .transaction(|tx| {
            tx.revoke_by_asset(&child);
            Err::<(), _>("save failed")
        })
        .unwrap();
    assert_eq!(failed, Err("save failed"));
    assert_eq!(f.request("GET", path, None, None).status(), 200);
    assert_eq!(f.request("GET", child_path, None, None).status(), 200);
    let staged_url = f
        .registry
        .transaction(|tx| {
            let staged_url = tx.register(hls.clone(), true)?;
            tx.revoke_by_asset(&child);
            Ok::<_, &'static str>(staged_url)
        })
        .unwrap()
        .unwrap();
    assert_eq!(f.request("GET", path, None, None).status(), 404);
    assert_eq!(f.request("GET", child_path, None, None).status(), 404);
    let staged_path = staged_url.strip_prefix("ms-media://localhost").unwrap();
    assert_eq!(f.request("GET", staged_path, None, None).status(), 404);
    assert_eq!(f.request("GET", f.path(), None, None).body(), b"unrelated");
}

#[test]
fn hls_rejects_remote_escape_encoded_and_unsupported_references() {
    let f = Fixture::new(b"placeholder", AssetKind::Video, "video/mp4");
    let package = f.root.join("package");
    fs::create_dir(&package).unwrap();
    let path = package.join("main.m3u8");
    let descriptor = AssetDescriptor {
        canonical_path: path.clone(),
        allowed_root: f.root.clone(),
        kind: AssetKind::Hls,
        mime: "application/vnd.apple.mpegurl".into(),
    };
    for reference in [
        "https://evil.test/a.ts",
        "../outside.ts",
        "%2e%2e/outside.ts",
        "/root.ts",
        "file.txt",
        "dir\\part.ts",
        "part.ts?token=1",
    ] {
        fs::write(&path, format!("#EXTM3U\n{reference}\n")).unwrap();
        assert!(
            f.registry.register(descriptor.clone()).is_err(),
            "{reference}"
        );
    }
    fs::write(
        &path,
        "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"https://evil.test/key\"\n",
    )
    .unwrap();
    assert!(f.registry.register(descriptor).is_err());
}

#[test]
fn hls_rejects_reparse_target_outside_package() {
    let f = Fixture::new(b"placeholder", AssetKind::Video, "video/mp4");
    let package = f.root.join("package");
    fs::create_dir(&package).unwrap();
    let outside = f.root.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("part.ts"), b"external").unwrap();
    let junction = package.join("redirect");
    let created = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", "New-Item -ItemType Junction -Path $env:HLS_TEST_LINK -Target $env:HLS_TEST_TARGET -ErrorAction Stop | Out-Null"])
        .env("HLS_TEST_LINK", &junction)
        .env("HLS_TEST_TARGET", &outside)
        .status().unwrap();
    assert!(created.success());
    let path = package.join("main.m3u8");
    fs::write(&path, "#EXTM3U\nredirect/part.ts\n").unwrap();
    let descriptor = AssetDescriptor {
        canonical_path: path,
        allowed_root: f.root.clone(),
        kind: AssetKind::Hls,
        mime: "application/vnd.apple.mpegurl".into(),
    };
    assert!(f.registry.register(descriptor).is_err());
    fs::remove_dir(junction).unwrap();
}

#[test]
fn hls_rejects_a_playlist_tree_over_the_total_work_budget() {
    let f = Fixture::new(b"placeholder", AssetKind::Video, "video/mp4");
    let package = f.root.join("large-package");
    fs::create_dir(&package).unwrap();
    let comment = "x".repeat(1_100_000);
    for index in 0..9 {
        let next = if index < 8 {
            format!("{}.m3u8\n", index + 1)
        } else {
            String::new()
        };
        fs::write(
            package.join(format!("{index}.m3u8")),
            format!("#EXTM3U\n#{comment}\n{next}"),
        )
        .unwrap();
    }
    let descriptor = AssetDescriptor {
        canonical_path: package.join("0.m3u8"),
        allowed_root: f.root.clone(),
        kind: AssetKind::Hls,
        mime: "application/vnd.apple.mpegurl".into(),
    };
    assert_eq!(
        f.registry.register(descriptor),
        Err("playlist budget exceeded")
    );
}

#[test]
fn removed_file_is_not_served_from_an_old_open_handle() {
    let f = Fixture::new(b"data", AssetKind::Video, "video/mp4");
    fs::remove_file(&f.asset.canonical_path).unwrap();
    assert_eq!(f.request("GET", f.path(), None, None).status(), 404);
}

// One H.264 frame, 3840 × 2160, stored with fast-start metadata.
const FOUR_K_MP4: &str = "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AwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAHFQ==";
