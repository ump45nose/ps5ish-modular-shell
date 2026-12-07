use shell_core::{error::*, news::*, ports::*};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

fn parse(items: serde_json::Value) -> Vec<NewsArticle> {
    parse_steam_news(
        &serde_json::to_vec(&serde_json::json!({"appnews":{"newsitems":items}})).unwrap(),
    )
    .unwrap()
}

fn article(contents: &str) -> NewsArticle {
    parse(serde_json::json!([{"gid":"1","date":1,"feed_type":1,"contents":contents}])).remove(0)
}

#[test]
fn official_news_sorted_deduplicated_and_capped() {
    let mut items: Vec<_> = (1..=14)
        .map(|n| serde_json::json!({"gid":n.to_string(),"date":n,"feed_type":1}))
        .collect();
    items.extend([
        serde_json::json!({"gid":"press","date":99,"feed_type":0,"feedname":"pcgamer"}),
        serde_json::json!({"gid":"14","date":50,"feedname":"steam_community_announcements","title":"Latest &amp; best"}),
        serde_json::json!({"gid":"bad","date":-1,"feed_type":1}),
        serde_json::json!({"gid":"","date":100,"feed_type":1}),
    ]);
    let news = parse(items.into());
    assert_eq!(news.len(), 10);
    assert_eq!(news[0].id, "14");
    assert_eq!(news[0].title, "Latest & best");
    assert_eq!(news[0].published_at_secs, 50);
    assert_eq!(news[9].id, "5");
    assert!(news
        .windows(2)
        .all(|pair| pair[0].published_at_secs > pair[1].published_at_secs));
    assert!(parse_steam_news(b"{}").is_err());
    assert!(parse_steam_news(b"invalid").is_err());
}

#[test]
fn mixed_markup_entities_and_embedded_noise_are_cleaned() {
    let news = article(concat!(
        "[h1]One[/h1]<h2>Two</h2>[h3]Three[/h3]<h1>Four</h1>[h2]Five[/h2]<h3>Six</h3>",
        "[list][*]a[*][b]b[/b][/list]<ol><li>c</li><li>d</li></ol>",
        "[quote]q[/quote]<blockquote>r</blockquote>",
        "<p>[b]Bold[/b] [i]italic[/i] [u]under[/u] [url=https://example.invalid]link[/url] ",
        "<a href='https://example.invalid'>anchor</a><br> &amp; &nbsp; &euro; &#x4e16;&#30028;</p><div>Second</div>",
        "[previewyoutube]noise[/previewyoutube]<script>noise<iframe>noise</script>",
        "<iframe>noise</iframe><style>noise</style><p>After & raw &amp; clean</p>"
    ));
    let mut expected: Vec<_> = ["One", "Two", "Three", "Four", "Five", "Six"]
        .into_iter()
        .map(|text| NewsBlock::Heading { text: text.into() })
        .collect();
    expected.extend([
        NewsBlock::List {
            items: vec!["a".into(), "b".into()],
        },
        NewsBlock::List {
            items: vec!["c".into(), "d".into()],
        },
        NewsBlock::Quote { text: "q".into() },
        NewsBlock::Quote { text: "r".into() },
        NewsBlock::Paragraph {
            text: "Bold italic under link anchor & € 世界".into(),
        },
        NewsBlock::Paragraph {
            text: "Second".into(),
        },
        NewsBlock::Paragraph {
            text: "After & raw & clean".into(),
        },
    ]);
    assert_eq!(news.blocks, expected);
    assert_eq!(news.summary, "Bold italic under link anchor & € 世界");
    assert_eq!(article(&"好".repeat(150)).summary, "好".repeat(140));
    assert_eq!(
        article("Fixed [Windows] crash in [DX12] mode [b]now[/b]").summary,
        "Fixed [Windows] crash in [DX12] mode now"
    );
}

#[test]
fn images_require_safe_hosts_and_stop_at_six() {
    for url in [
        "http://clan.fastly.steamstatic.com/a.png",
        "https://evil.invalid/a.png",
        "https://clan.fastly.steamstatic.com.evil.invalid/a.png",
        "https://user@clan.fastly.steamstatic.com/a.png",
        "https://@clan.fastly.steamstatic.com/a.png",
        "https://clan.fastly.steamstatic.com:444/a.png",
        "https://clan.fastly.steamstatic.com/../a.png",
        "https://clan.fastly.steamstatic.com/%2E%2e/a.png",
        "https://clan.fastly.steamstatic.com/a%5cb.png",
    ] {
        assert!(normalize_news_image_url(url).is_none(), "{url}");
    }
    let mut contents = String::from("[img]https://evil.invalid/a.png[/img][img]{STEAM_CLAN_IMAGE}/1/a.png[/img]<img src='https://shared.fastly.steamstatic.com/b.jpg?a=1&amp;b=2#fragment' alt='A &amp; B'>");
    for n in 0..7 {
        contents.push_str(&format!(
            "[img]https://clan.akamai.steamstatic.com/{n}.png[/img]"
        ));
    }
    let images: Vec<_> = article(&contents)
        .blocks
        .into_iter()
        .filter(|block| matches!(block, NewsBlock::Image { .. }))
        .collect();
    assert_eq!(images.len(), 6);
    assert_eq!(
        images[0],
        NewsBlock::Image {
            url: "https://clan.fastly.steamstatic.com/images/1/a.png".into(),
            alt: None
        }
    );
    assert_eq!(
        images[1],
        NewsBlock::Image {
            url: "https://shared.fastly.steamstatic.com/b.jpg?a=1&b=2".into(),
            alt: Some("A & B".into())
        }
    );
}

#[derive(Default)]
struct Fs {
    bytes: Mutex<Option<Vec<u8>>>,
    failure: Mutex<Option<ErrorCode>>,
}
impl StorageFs for Fs {
    fn read_limited(&self, path: &Path, limit: usize) -> PortResult<Vec<u8>> {
        assert_eq!(path, Path::new("data/cache/news/42.json"));
        if let Some(code) = *self.failure.lock().unwrap() {
            return Err(CoreError::new(code, "fixture failure", false));
        }
        let bytes = self
            .bytes
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "missing", false))?;
        if bytes.len() > limit {
            return Err(CoreError::new(ErrorCode::Corrupt, "oversized", false));
        }
        Ok(bytes)
    }
    fn replace_synced_atomic(&self, path: &Path, bytes: &[u8]) -> PortResult<()> {
        assert_eq!(path, Path::new("data/cache/news/42.json"));
        *self.bytes.lock().unwrap() = Some(bytes.into());
        Ok(())
    }
    fn list_dir(&self, _: &Path, _: Option<&str>, _: usize) -> PortResult<DirectoryPage> {
        unreachable!()
    }
    fn canonicalize(&self, _: &Path) -> PortResult<PathBuf> {
        unreachable!()
    }
    fn rename_same_volume(&self, _: &Path, _: &Path) -> PortResult<()> {
        unreachable!()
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

#[test]
fn cache_ttl_corruption_and_io_errors() {
    let fs = Fs::default();
    let root = Path::new("data");
    assert_eq!(
        load_cached_news(&fs, root, "42", 100).unwrap(),
        NewsCacheLookup::Missing
    );
    let items = vec![article(
        "<p>Cached</p>[img]{STEAM_CLAN_IMAGE}/1/a.png[/img]",
    )];
    save_cached_news(&fs, root, "42", 100, &items).unwrap();
    assert_eq!(
        load_cached_news(&fs, root, "42", 100 + NEWS_TTL_SECS - 1).unwrap(),
        NewsCacheLookup::Fresh {
            fetched_at_secs: 100,
            items: items.clone()
        }
    );
    for now in [99, 100 + NEWS_TTL_SECS] {
        assert_eq!(
            load_cached_news(&fs, root, "42", now).unwrap(),
            NewsCacheLookup::Stale {
                fetched_at_secs: 100,
                items: items.clone()
            }
        );
    }
    let original = fs.bytes.lock().unwrap().clone().unwrap();
    for bytes in [
        b"broken".to_vec(),
        b"{}".to_vec(),
        vec![b'x'; 4 * 1024 * 1024 + 1],
    ] {
        *fs.bytes.lock().unwrap() = Some(bytes);
        assert_eq!(
            load_cached_news(&fs, root, "42", 100).unwrap(),
            NewsCacheLookup::Missing
        );
    }
    let mut invalid: serde_json::Value = serde_json::from_slice(&original).unwrap();
    invalid["schema"] = 2.into();
    *fs.bytes.lock().unwrap() = Some(serde_json::to_vec(&invalid).unwrap());
    assert_eq!(
        load_cached_news(&fs, root, "42", 100).unwrap(),
        NewsCacheLookup::Missing
    );
    invalid["schema"] = 1.into();
    invalid["items"][0]["blocks"][1]["url"] = "https://evil.invalid/image.png".into();
    *fs.bytes.lock().unwrap() = Some(serde_json::to_vec(&invalid).unwrap());
    assert_eq!(
        load_cached_news(&fs, root, "42", 100).unwrap(),
        NewsCacheLookup::Missing
    );
    for code in [ErrorCode::AccessDenied, ErrorCode::Io, ErrorCode::FileBusy] {
        *fs.failure.lock().unwrap() = Some(code);
        assert_eq!(
            load_cached_news(&fs, root, "42", 100).unwrap_err().code,
            code
        );
    }
    assert_eq!(
        load_cached_news(&fs, root, "../42", 100).unwrap_err().code,
        ErrorCode::InvalidArgument
    );
}
