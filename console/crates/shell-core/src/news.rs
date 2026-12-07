//! Steam announcements, sanitized content blocks and a disposable six-hour cache.
use crate::{error::CoreError, error::ErrorCode, ports::StorageFs};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

pub const NEWS_TTL_SECS: u64 = 6 * 60 * 60;
const SIZE_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NewsBlock {
    Heading { text: String },
    Paragraph { text: String },
    List { items: Vec<String> },
    Quote { text: String },
    Image { url: String, alt: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewsArticle {
    pub id: String,
    pub title: String,
    pub author: String,
    pub published_at_secs: u64,
    pub feed_label: String,
    pub summary: String,
    pub blocks: Vec<NewsBlock>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewsCacheLookup {
    Missing,
    Fresh {
        fetched_at_secs: u64,
        items: Vec<NewsArticle>,
    },
    Stale {
        fetched_at_secs: u64,
        items: Vec<NewsArticle>,
    },
}

#[derive(Serialize, Deserialize)]
struct Cache {
    schema: u32,
    fetched_at_secs: u64,
    items: Vec<NewsArticle>,
}

/// Shared by parsing, cache loading and the HTTP adapter. The result is a source URL,
/// never a URL that can be exposed directly to the UI.
pub fn normalize_news_image_url(value: &str) -> Option<String> {
    let value = value.trim().replace(
        "{STEAM_CLAN_IMAGE}",
        "https://clan.fastly.steamstatic.com/images",
    );
    let authority = value.split_once("://")?.1.split(['/', '?', '#']).next()?;
    if authority.contains('@') || value.chars().any(char::is_control) {
        return None;
    }
    let path = value
        .split_once("://")?
        .1
        .split_once('/')
        .map_or("", |(_, p)| p);
    let path = path
        .split(['?', '#'])
        .next()?
        .to_ascii_lowercase()
        .replace("%2e", ".")
        .replace("%2f", "/");
    if value.contains('\\')
        || path.contains("%5c")
        || path.split('/').any(|p| p == "." || p == "..")
    {
        return None;
    }
    let mut url = url::Url::parse(&value).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port_or_known_default() != Some(443)
        || !matches!(
            url.host_str()?,
            "clan.fastly.steamstatic.com"
                | "clan.akamai.steamstatic.com"
                | "clan.cloudflare.steamstatic.com"
                | "shared.fastly.steamstatic.com"
                | "shared.akamai.steamstatic.com"
                | "store.fastly.steamstatic.com"
                | "store.akamai.steamstatic.com"
                | "cdn.akamai.steamstatic.com"
                | "steamuserimages-a.akamaihd.net"
        )
    {
        return None;
    }
    url.set_fragment(None);
    Some(url.into())
}

fn decode_entities(input: &str) -> String {
    let mut output = String::new();
    let mut remaining = input;
    while let Some(start) = remaining.find('&') {
        output.push_str(&remaining[..start]);
        remaining = &remaining[start..];
        let end = remaining.as_bytes()[1..]
            .iter()
            .take(40)
            .position(|b| !b.is_ascii_alphanumeric() && *b != b'#')
            .map(|end| end + 1)
            .filter(|&end| remaining.as_bytes()[end] == b';');
        if let Some(end) = end {
            let entity = &remaining[..=end];
            output.push_str(
                &quick_xml::escape::unescape_with(entity, quick_xml::escape::resolve_html5_entity)
                    .unwrap_or_else(|_| entity.into()),
            );
            remaining = &remaining[end + 1..];
        } else {
            output.push('&');
            remaining = &remaining[1..];
        }
    }
    output.push_str(remaining);
    output
}

fn text(input: &str) -> String {
    decode_entities(input)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

struct Tag<'a> {
    name: String,
    attributes: &'a str,
    closing: bool,
    html: bool,
    empty: bool,
}

fn tag_at(input: &str) -> Option<(Tag<'_>, usize)> {
    let html = input.starts_with('<');
    let start_char = if html { '<' } else { '[' };
    let end_char = if html { '>' } else { ']' };
    let mut quote = None;
    let end = input.char_indices().skip(1).find_map(|(i, c)| {
        if html && (c == '\'' || c == '"') {
            if quote == Some(c) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(c);
            }
        }
        ((c == end_char || c == start_char) && quote.is_none()).then_some(i)
    })?;
    if input.as_bytes()[end] != end_char as u8 {
        return None;
    }
    let raw = input[1..end].trim();
    let closing = raw.starts_with('/');
    let raw = raw.trim_start_matches('/');
    let name_end = raw
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '*')
        .unwrap_or(raw.len());
    if name_end == 0 {
        return None;
    }
    let name = raw[..name_end].to_ascii_lowercase();
    if !html
        && !"h1 h2 h3 quote blockquote list ul ol * li p div br img b i u url \
             previewyoutube iframe script style object video audio embed"
            .split_ascii_whitespace()
            .any(|known| known == name)
    {
        return None;
    }
    Some((
        Tag {
            name,
            attributes: raw[name_end..].trim(),
            closing,
            html,
            empty: raw.ends_with('/'),
        },
        end + 1,
    ))
}

fn attribute<'a>(mut attributes: &'a str, name: &str) -> Option<&'a str> {
    while !attributes.is_empty() {
        attributes = attributes.trim_start();
        let end = attributes
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(attributes.len());
        let key = &attributes[..end];
        attributes = attributes[end..].trim_start();
        if !attributes.starts_with('=') {
            if end == 0 {
                break;
            }
            continue;
        }
        attributes = attributes[1..].trim_start();
        let (value, rest) = if let Some(quote) = attributes
            .chars()
            .next()
            .filter(|c| *c == '\'' || *c == '"')
        {
            let tail = &attributes[1..];
            let end = tail.find(quote).unwrap_or(tail.len());
            (&tail[..end], tail.get(end + 1..).unwrap_or(""))
        } else {
            let end = attributes
                .find(char::is_whitespace)
                .unwrap_or(attributes.len());
            (&attributes[..end], &attributes[end..])
        };
        if key.eq_ignore_ascii_case(name) {
            return Some(value);
        }
        attributes = rest;
    }
    None
}

#[derive(Default)]
struct Cleaner {
    blocks: Vec<NewsBlock>,
    pending: String,
    contexts: Vec<String>,
    lists: Vec<Vec<String>>,
    images: usize,
}

impl Cleaner {
    fn flush(&mut self) {
        let value = text(&std::mem::take(&mut self.pending));
        if value.is_empty() {
            return;
        }
        if let Some(items) = self.lists.last_mut() {
            items.push(value);
            return;
        }
        self.blocks
            .push(match self.contexts.last().map(String::as_str) {
                Some("h1" | "h2" | "h3") => NewsBlock::Heading { text: value },
                Some("quote" | "blockquote") => NewsBlock::Quote { text: value },
                _ => NewsBlock::Paragraph { text: value },
            });
    }

    fn image(&mut self, source: &str, alt: Option<&str>) {
        if self.images >= 6 {
            return;
        }
        if let Some(url) = normalize_news_image_url(&decode_entities(source)) {
            self.flush();
            self.blocks.push(NewsBlock::Image {
                url,
                alt: alt.map(text).filter(|s| !s.is_empty()),
            });
            self.images += 1;
        }
    }

    fn tag(&mut self, tag: &Tag<'_>) {
        match tag.name.as_str() {
            "h1" | "h2" | "h3" | "quote" | "blockquote" => {
                self.flush();
                if tag.closing {
                    if let Some(pos) = self.contexts.iter().rposition(|name| name == &tag.name) {
                        self.contexts.truncate(pos);
                    }
                } else {
                    self.contexts.push(tag.name.clone());
                }
            }
            "list" | "ul" | "ol" => {
                self.flush();
                if tag.closing {
                    if let Some(items) = self.lists.pop().filter(|items| !items.is_empty()) {
                        self.blocks.push(NewsBlock::List { items });
                    }
                } else {
                    self.lists.push(Vec::new());
                }
            }
            "*" | "li" | "p" | "div" => self.flush(),
            "br" => self.pending.push(' '),
            "img" if tag.html && !tag.closing => {
                if let Some(source) = attribute(tag.attributes, "src") {
                    self.image(source, attribute(tag.attributes, "alt"));
                }
            }
            _ => {}
        }
    }
}

fn clean_content(input: &str) -> Vec<NewsBlock> {
    let mut cleaner = Cleaner::default();
    let mut rest = input;
    let mut noise = None::<String>;
    let mut image = None::<String>;
    while !rest.is_empty() {
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |end| &rest[end + 3..]);
            continue;
        }
        if rest.starts_with(['<', '[']) {
            if let Some((tag, consumed)) = tag_at(rest) {
                rest = &rest[consumed..];
                if let Some(name) = noise.as_ref() {
                    if tag.closing && &tag.name == name {
                        noise = None;
                    }
                    continue;
                }
                let embedded = matches!(
                    tag.name.as_str(),
                    "previewyoutube"
                        | "iframe"
                        | "script"
                        | "style"
                        | "object"
                        | "video"
                        | "audio"
                        | "embed"
                );
                if embedded {
                    if !tag.closing && !tag.empty && tag.name != "embed" {
                        noise = Some(tag.name.clone());
                    }
                    continue;
                }
                if !tag.html && tag.name == "img" {
                    if tag.closing {
                        if let Some(source) = image.take() {
                            cleaner.image(&source, None);
                        }
                    } else {
                        image = Some(String::new());
                    }
                } else if image.is_none() {
                    cleaner.tag(&tag);
                }
                continue;
            }
        }
        let next = rest
            .char_indices()
            .skip(1)
            .find(|(_, c)| matches!(c, '<' | '[' | '\n'))
            .map_or(rest.len(), |(i, _)| i);
        let piece = &rest[..next];
        if noise.is_none() {
            if let Some(image) = image.as_mut() {
                image.push_str(piece);
            } else {
                if piece.starts_with('\n') {
                    cleaner.flush();
                }
                cleaner.pending.push_str(piece);
            }
        }
        rest = &rest[next..];
    }
    cleaner.flush();
    for items in cleaner.lists.into_iter().filter(|items| !items.is_empty()) {
        cleaner.blocks.push(NewsBlock::List { items });
    }
    cleaner.blocks
}

pub fn parse_steam_news(bytes: &[u8]) -> Result<Vec<NewsArticle>, CoreError> {
    let corrupt = || CoreError::new(ErrorCode::Corrupt, "Invalid Steam news response", false);
    if bytes.len() > SIZE_LIMIT {
        return Err(corrupt());
    }
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| corrupt())?;
    let raw = value
        .pointer("/appnews/newsitems")
        .and_then(|v| v.as_array())
        .ok_or_else(corrupt)?;
    let mut items: Vec<_> = raw
        .iter()
        .filter(|v| {
            v["feed_type"].as_u64() == Some(1)
                || v["feedname"].as_str() == Some("steam_community_announcements")
        })
        .filter_map(|v| {
            let id = v["gid"].as_str()?.trim();
            if id.is_empty() {
                return None;
            }
            let blocks = clean_content(v["contents"].as_str().unwrap_or(""));
            let summary = blocks
                .iter()
                .find_map(|block| match block {
                    NewsBlock::Paragraph { text } => Some(text.chars().take(140).collect()),
                    _ => None,
                })
                .unwrap_or_default();
            Some(NewsArticle {
                id: id.into(),
                title: text(v["title"].as_str().unwrap_or("")),
                author: text(v["author"].as_str().unwrap_or("")),
                published_at_secs: v["date"].as_u64()?,
                feed_label: text(v["feedlabel"].as_str().unwrap_or("")),
                summary,
                blocks,
            })
        })
        .collect();
    items.sort_by_key(|item| std::cmp::Reverse(item.published_at_secs));
    let mut seen = BTreeSet::new();
    items.retain(|item| seen.insert(item.id.clone()));
    items.truncate(10);
    Ok(items)
}

fn cache_path(data_root: &Path, app_id: &str) -> Result<std::path::PathBuf, CoreError> {
    if !app_id.bytes().all(|b| b.is_ascii_digit()) || !app_id.parse::<u64>().is_ok_and(|id| id > 0)
    {
        return Err(CoreError::new(
            ErrorCode::InvalidArgument,
            "Invalid Steam app ID",
            false,
        ));
    }
    Ok(data_root.join("cache/news").join(format!("{app_id}.json")))
}

pub fn load_cached_news(
    fs: &dyn StorageFs,
    data_root: &Path,
    app_id: &str,
    now_secs: u64,
) -> Result<NewsCacheLookup, CoreError> {
    let bytes = match fs.read_limited(&cache_path(data_root, app_id)?, SIZE_LIMIT) {
        Ok(bytes) => bytes,
        Err(e) if matches!(e.code, ErrorCode::NotFound | ErrorCode::Corrupt) => {
            return Ok(NewsCacheLookup::Missing)
        }
        Err(e) => return Err(e),
    };
    let Ok(cache) = serde_json::from_slice::<Cache>(&bytes) else {
        return Ok(NewsCacheLookup::Missing);
    };
    if cache.schema != 1 || cache.items.len() > 10 {
        return Ok(NewsCacheLookup::Missing);
    }
    let mut ids = BTreeSet::new();
    for item in &cache.items {
        if item.id.trim().is_empty() || !ids.insert(&item.id) || item.summary.chars().count() > 140
        {
            return Ok(NewsCacheLookup::Missing);
        }
        let mut images = 0;
        for block in &item.blocks {
            let valid = match block {
                NewsBlock::Image { url, .. } => {
                    images += 1;
                    images <= 6 && normalize_news_image_url(url).as_deref() == Some(url.as_str())
                }
                NewsBlock::Heading { text }
                | NewsBlock::Paragraph { text }
                | NewsBlock::Quote { text } => !text.trim().is_empty(),
                NewsBlock::List { items } => {
                    !items.is_empty() && items.iter().all(|text| !text.trim().is_empty())
                }
            };
            if !valid {
                return Ok(NewsCacheLookup::Missing);
            }
        }
    }
    let Cache {
        fetched_at_secs,
        items,
        ..
    } = cache;
    Ok(
        if now_secs
            .checked_sub(fetched_at_secs)
            .is_some_and(|age| age < NEWS_TTL_SECS)
        {
            NewsCacheLookup::Fresh {
                fetched_at_secs,
                items,
            }
        } else {
            NewsCacheLookup::Stale {
                fetched_at_secs,
                items,
            }
        },
    )
}

pub fn save_cached_news(
    fs: &dyn StorageFs,
    data_root: &Path,
    app_id: &str,
    fetched_at_secs: u64,
    items: &[NewsArticle],
) -> Result<(), CoreError> {
    let path = cache_path(data_root, app_id)?;
    let bytes = serde_json::to_vec(&Cache {
        schema: 1,
        fetched_at_secs,
        items: items.to_vec(),
    })
    .map_err(|_| CoreError::new(ErrorCode::Corrupt, "Unable to serialize news cache", false))?;
    if bytes.len() > SIZE_LIMIT {
        return Err(CoreError::new(
            ErrorCode::InvalidArgument,
            "News cache exceeds size limit",
            false,
        ));
    }
    fs.replace_synced_atomic(&path, &bytes)
}
