//! Opaque handles and bounded reads for the `ms-media` protocol.
//!
//! Descriptors must come from the host's trusted asset indexes, never from IPC.
use shell_core::ports::{AssetDescriptor, AssetKind};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};
use tauri::http::{header, Request, Response};

pub const MAX_CHUNK_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_IMAGE_BYTES: usize = 24 * 1024 * 1024;
pub const MAX_ACTIVE_READS: usize = 4;
// Registration precomputes playlists for HEAD; bound both I/O and cached data.
pub const MAX_HLS_ASSETS: usize = 4096;
pub const MAX_HLS_PLAYLIST_WORK_BYTES: usize = 16 * 1024 * 1024;

#[link(name = "bcrypt")]
extern "system" {
    fn BCryptGenRandom(
        algorithm: *mut std::ffi::c_void,
        buffer: *mut u8,
        length: u32,
        flags: u32,
    ) -> i32;
}

fn random_id() -> Result<String, &'static str> {
    let mut bytes = [0u8; 16];
    // BCRYPT_USE_SYSTEM_PREFERRED_RNG; failure must not produce predictable handles.
    if unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            2,
        )
    } < 0
    {
        return Err("random generator unavailable");
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

struct Entry {
    descriptor: AssetDescriptor,
    owner: AssetDescriptor,
    owner_id: String,
    playlist: Option<Vec<u8>>,
    primary: bool,
}

type RegistryEntries = HashMap<String, Arc<Entry>>;

#[derive(Default)]
pub struct MediaRegistry {
    entries: Mutex<HashMap<String, Arc<Entry>>>,
    active: AtomicUsize,
}

impl MediaRegistry {
    /// Register only descriptors obtained from an already trusted index.
    pub fn register(&self, descriptor: AssetDescriptor) -> Result<String, &'static str> {
        self.transaction(|tx| tx.register(descriptor, false))?
    }

    /// Look up the verified descriptor for a currently registered media URL or ID.
    pub fn descriptor_for_url(&self, url: &str) -> Option<AssetDescriptor> {
        let id = media_id(url);
        let entries = self.entries.lock().ok()?;
        entries.get(id).map(|entry| entry.descriptor.clone())
    }

    /// Acquire after the coordinator writer; never acquire the coordinator inside `operation`.
    /// Registrations and removals become visible only if `operation` succeeds. The
    /// caller performs persistence in that closure before returning success.
    pub fn transaction<T, E>(
        &self,
        operation: impl FnOnce(&mut MediaTransaction<'_>) -> Result<T, E>,
    ) -> Result<Result<T, E>, &'static str> {
        let mut entries = self.entries.lock().map_err(|_| "registry unavailable")?;
        let mut tx = MediaTransaction {
            entries: &entries,
            staged: HashMap::new(),
            removed: HashSet::new(),
        };
        match operation(&mut tx) {
            Ok(result) => {
                let MediaTransaction {
                    staged, removed, ..
                } = tx;
                entries.retain(|_, entry| !removed.contains(&entry.owner_id));
                entries.extend(staged);
                Ok(Ok(result))
            }
            Err(error) => Ok(Err(error)),
        }
    }

    /// Revoke a canonical URL or its ID, including the entire owning HLS package.
    pub fn revoke_by_id(&self, id: &str) -> Result<(), &'static str> {
        let id = media_id(id);
        let mut entries = self.entries.lock().map_err(|_| "registry unavailable")?;
        if let Some(owner) = entries.get(id).map(|entry| entry.owner_id.clone()) {
            entries.retain(|_, entry| entry.owner_id != owner);
        }
        Ok(())
    }

    /// Revoke every registration for the file, even when projected with different kinds.
    pub fn revoke_by_asset(&self, descriptor: &AssetDescriptor) -> Result<(), &'static str> {
        let mut entries = self.entries.lock().map_err(|_| "registry unavailable")?;
        let owners: Vec<_> = entries
            .values()
            .filter(|entry| {
                entry.descriptor.canonical_path == descriptor.canonical_path
                    || entry.owner.canonical_path == descriptor.canonical_path
            })
            .map(|entry| entry.owner_id.clone())
            .collect();
        entries.retain(|_, entry| !owners.contains(&entry.owner_id));
        Ok(())
    }

    /// Synchronize complete, global game URL sets after a committed library refresh.
    /// A shared handle survives while present in `current`; unrelated registrations
    /// (such as capture previews) are not touched.
    pub fn sync_game_assets<'a>(
        &self,
        previous: impl IntoIterator<Item = &'a str>,
        current: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), &'static str> {
        self.transaction(|tx| {
            tx.sync_game_assets(previous, current);
            Ok::<_, &'static str>(())
        })??;
        Ok(())
    }

    fn acquire(&self) -> Option<Slot<'_>> {
        self.reserve()?;
        Some(Slot(&self.active))
    }
    fn reserve(&self) -> Option<()> {
        let mut active = self.active.load(Ordering::Acquire);
        loop {
            if active >= MAX_ACTIVE_READS {
                return None;
            }
            match self.active.compare_exchange_weak(
                active,
                active + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(()),
                Err(current) => active = current,
            }
        }
    }
}

/// Changes staged while holding the registry lock. Dropping it rolls back all changes.
pub struct MediaTransaction<'a> {
    entries: &'a HashMap<String, Arc<Entry>>,
    staged: HashMap<String, Arc<Entry>>,
    removed: HashSet<String>,
}

impl MediaTransaction<'_> {
    /// Stage revocation of all projections of the same file and their HLS packages.
    pub fn revoke_by_asset(&mut self, descriptor: &AssetDescriptor) {
        let matches = |entry: &Entry| {
            entry.descriptor.canonical_path == descriptor.canonical_path
                || entry.owner.canonical_path == descriptor.canonical_path
        };
        self.removed.extend(
            self.entries
                .values()
                .filter(|entry| matches(entry))
                .map(|entry| entry.owner_id.clone()),
        );
        let staged_owners: HashSet<_> = self
            .staged
            .values()
            .filter(|entry| matches(entry))
            .map(|entry| entry.owner_id.clone())
            .collect();
        self.staged
            .retain(|_, entry| !staged_owners.contains(&entry.owner_id));
    }

    pub fn register(
        &mut self,
        descriptor: AssetDescriptor,
        replace: bool,
    ) -> Result<String, &'static str> {
        if descriptor.allowed_root.parent().is_none() || !allowed_mime(&descriptor) {
            return Err("invalid media descriptor");
        }
        let file = shell_win::fs::open_media(&descriptor).map_err(|_| "cannot open media")?;
        if let Some((id, _)) = self
            .staged
            .iter()
            .find(|(_, e)| e.primary && e.owner == descriptor)
        {
            return Ok(format!("ms-media://localhost/{id}"));
        }
        if !replace {
            if let Some((id, _)) = self.entries.iter().find(|(_, e)| {
                e.primary && e.owner == descriptor && !self.removed.contains(&e.owner_id)
            }) {
                return Ok(format!("ms-media://localhost/{id}"));
            }
        }
        let id = unique_id(self.entries, &self.staged, &HashMap::new())?;
        if matches!(descriptor.kind, AssetKind::Hls) {
            let path = file.canonical_path().to_path_buf();
            let root = path.parent().ok_or("invalid playlist path")?.to_path_buf();
            if root.parent().is_none() {
                return Err("invalid playlist root");
            }
            let mut primary = descriptor.clone();
            primary.canonical_path = path;
            primary.allowed_root = root;
            self.staged.extend(
                prepare_hls(self.entries, &self.staged, &id, primary, descriptor)?
                    .into_iter()
                    .map(|(id, entry)| (id, Arc::new(entry))),
            );
        } else {
            self.staged.insert(
                id.clone(),
                Arc::new(Entry {
                    owner: descriptor.clone(),
                    owner_id: id.clone(),
                    descriptor,
                    playlist: None,
                    primary: true,
                }),
            );
        }
        Ok(format!("ms-media://localhost/{id}"))
    }

    /// Both iterators are complete global game URL sets, including shared references.
    pub fn sync_game_assets<'a>(
        &mut self,
        previous: impl IntoIterator<Item = &'a str>,
        current: impl IntoIterator<Item = &'a str>,
    ) {
        let previous: HashSet<_> = previous.into_iter().map(media_id).collect();
        let current: HashSet<_> = current.into_iter().map(media_id).collect();
        let retained: HashSet<_> = current
            .iter()
            .filter_map(|id| self.entries.get(*id))
            .map(|entry| entry.owner_id.clone())
            .collect();
        self.removed.extend(
            previous
                .difference(&current)
                .filter_map(|id| self.entries.get(*id))
                .map(|entry| entry.owner_id.clone())
                .filter(|owner| !retained.contains(owner)),
        );
    }
}

fn media_id(value: &str) -> &str {
    value.strip_prefix("ms-media://localhost/").unwrap_or(value)
}
struct Slot<'a>(&'a AtomicUsize);
impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

fn unique_id(
    existing: &HashMap<String, Arc<Entry>>,
    reserved: &HashMap<String, Arc<Entry>>,
    staged: &HashMap<String, Entry>,
) -> Result<String, &'static str> {
    loop {
        let id = random_id()?;
        if !existing.contains_key(&id) && !reserved.contains_key(&id) && !staged.contains_key(&id) {
            return Ok(id);
        }
    }
}

fn child_descriptor(
    parent: &AssetDescriptor,
    value: &str,
) -> Result<AssetDescriptor, &'static str> {
    if value.is_empty()
        || value
            .chars()
            .any(|c| c.is_control() || matches!(c, '%' | '?' | '#' | ':' | '\\'))
    {
        return Err("invalid playlist reference");
    }
    let mut path = parent
        .canonical_path
        .parent()
        .ok_or("invalid playlist path")?
        .to_path_buf();
    for component in Path::new(value).components() {
        match component {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            _ => return Err("invalid playlist reference"),
        }
    }
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .ok_or("invalid playlist reference")?
        .to_ascii_lowercase();
    let (kind, mime) = match extension.as_str() {
        "m3u8" => (AssetKind::Hls, "application/vnd.apple.mpegurl"),
        "ts" => (AssetKind::Video, "video/mp2t"),
        "m4s" => (AssetKind::Video, "video/iso.segment"),
        "mp4" => (AssetKind::Video, "video/mp4"),
        "aac" => (AssetKind::Soundtrack, "audio/aac"),
        "vtt" => (AssetKind::Video, "text/vtt"),
        _ => return Err("unsupported playlist reference"),
    };
    Ok(AssetDescriptor {
        canonical_path: path,
        allowed_root: parent.allowed_root.clone(),
        kind,
        mime: mime.into(),
    })
}

fn issue_child(
    value: &str,
    parent: &AssetDescriptor,
    owner: (&AssetDescriptor, &str),
    existing: (&RegistryEntries, &RegistryEntries),
    staged: &mut HashMap<String, Entry>,
    paths: &mut HashMap<PathBuf, String>,
    pending: &mut VecDeque<String>,
) -> Result<String, &'static str> {
    let child = child_descriptor(parent, value)?;
    if let Some(id) = paths.get(&child.canonical_path) {
        return Ok(format!("ms-media://localhost/{id}"));
    }
    if staged.len() >= MAX_HLS_ASSETS {
        return Err("playlist asset limit exceeded");
    }
    // This verifies the final path of the open handle, including reparse points.
    shell_win::fs::open_media(&child).map_err(|_| "cannot open playlist reference")?;
    let id = unique_id(existing.0, existing.1, staged)?;
    paths.insert(child.canonical_path.clone(), id.clone());
    if matches!(child.kind, AssetKind::Hls) {
        pending.push_back(id.clone());
    }
    staged.insert(
        id.clone(),
        Entry {
            descriptor: child,
            owner: owner.0.clone(),
            owner_id: owner.1.to_string(),
            playlist: None,
            primary: false,
        },
    );
    Ok(format!("ms-media://localhost/{id}"))
}

fn rewrite_hls_line<F>(line: &str, mut issue: F) -> Result<String, &'static str>
where
    F: FnMut(&str) -> Result<String, &'static str>,
{
    if !line.starts_with('#') {
        return if line.is_empty() {
            Ok(String::new())
        } else {
            issue(line)
        };
    }
    if line.starts_with("#EXT-X-DEFINE:") {
        return Err("playlist variables are unsupported");
    }
    let mut output = String::new();
    let mut rest = line;
    while let Some(index) = rest.find("URI=") {
        // URI is an attribute only when it starts an attribute list item.
        let prefix = rest[..index].trim_end();
        if !matches!(prefix.as_bytes().last(), Some(b':' | b',')) {
            return Err("unsupported playlist URI attribute");
        }
        output.push_str(&rest[..index + 4]);
        rest = &rest[index + 4..];
        let quoted = rest
            .strip_prefix('"')
            .ok_or("invalid playlist URI attribute")?;
        let end = quoted.find('"').ok_or("invalid playlist URI attribute")?;
        output.push('"');
        output.push_str(&issue(&quoted[..end])?);
        output.push('"');
        rest = &quoted[end + 1..];
    }
    output.push_str(rest);
    Ok(output)
}

fn prepare_hls(
    existing: &HashMap<String, Arc<Entry>>,
    reserved: &HashMap<String, Arc<Entry>>,
    id: &str,
    primary: AssetDescriptor,
    owner: AssetDescriptor,
) -> Result<HashMap<String, Entry>, &'static str> {
    let mut paths = HashMap::from([(primary.canonical_path.clone(), id.to_string())]);
    let mut pending = VecDeque::from([id.to_string()]);
    let mut staged = HashMap::from([(
        id.to_string(),
        Entry {
            descriptor: primary,
            owner: owner.clone(),
            owner_id: id.to_string(),
            playlist: None,
            primary: true,
        },
    )]);
    let mut playlist_work = 0usize;
    while let Some(current) = pending.pop_front() {
        let descriptor = staged
            .get(&current)
            .ok_or("invalid playlist")?
            .descriptor
            .clone();
        let file = shell_win::fs::open_media(&descriptor).map_err(|_| "cannot open playlist")?;
        if file.len() > MAX_CHUNK_BYTES as u64 {
            return Err("playlist exceeds size limit");
        }
        playlist_work = playlist_work
            .checked_add(file.len() as usize)
            .ok_or("playlist budget exceeded")?;
        if playlist_work > MAX_HLS_PLAYLIST_WORK_BYTES {
            return Err("playlist budget exceeded");
        }
        let bytes = file
            .read_at(0, file.len() as usize)
            .map_err(|_| "cannot read playlist")?;
        if bytes.len() != file.len() as usize {
            return Err("cannot read playlist");
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| "invalid playlist encoding")?
            .trim_start_matches('\u{feff}');
        if !text.starts_with("#EXTM3U") {
            return Err("invalid playlist");
        }
        let mut output = String::new();
        for raw in text.split_inclusive('\n') {
            let (line, ending) = if let Some(line) = raw.strip_suffix("\r\n") {
                (line, "\r\n")
            } else if let Some(line) = raw.strip_suffix('\n') {
                (line, "\n")
            } else {
                (raw, "")
            };
            let rewritten = rewrite_hls_line(line, |value| {
                issue_child(
                    value,
                    &descriptor,
                    (&owner, id),
                    (existing, reserved),
                    &mut staged,
                    &mut paths,
                    &mut pending,
                )
            })?;
            if output.len() + rewritten.len() + ending.len() > MAX_CHUNK_BYTES {
                return Err("rewritten playlist exceeds size limit");
            }
            output.push_str(&rewritten);
            output.push_str(ending);
        }
        playlist_work = playlist_work
            .checked_add(output.len())
            .ok_or("playlist budget exceeded")?;
        if playlist_work > MAX_HLS_PLAYLIST_WORK_BYTES {
            return Err("playlist budget exceeded");
        }
        staged.get_mut(&current).ok_or("invalid playlist")?.playlist = Some(output.into_bytes());
    }
    Ok(staged)
}

fn allowed_mime(d: &AssetDescriptor) -> bool {
    matches!(
        (&d.kind, d.mime.as_str()),
        (
            AssetKind::Cover | AssetKind::Hero | AssetKind::Logo | AssetKind::TrophyIcon,
            "image/png" | "image/jpeg" | "image/webp" | "image/gif"
        ) | (AssetKind::Png, "image/png")
            | (AssetKind::Video, "video/mp4" | "video/webm")
            | (AssetKind::Soundtrack, "audio/mpeg" | "audio/mp4")
            | (AssetKind::Hls, "application/vnd.apple.mpegurl")
    )
}

fn origin_of_referer(value: &str) -> Option<String> {
    let uri: tauri::http::Uri = value.parse().ok()?;
    Some(format!("{}://{}", uri.scheme_str()?, uri.authority()?))
}

fn trusted(request: &Request<Vec<u8>>, label: &str, origin: &str) -> bool {
    if !matches!(label, "main" | "overlay") {
        return false;
    }
    if request.headers().get_all(header::ORIGIN).iter().count() > 1
        || request.headers().get_all(header::REFERER).iter().count() > 1
    {
        return false;
    }
    if let Some(value) = request.headers().get(header::ORIGIN) {
        if value.to_str().ok() != Some(origin) {
            return false;
        }
    }
    if let Some(value) = request.headers().get(header::REFERER) {
        if value.to_str().ok().and_then(origin_of_referer).as_deref() != Some(origin) {
            return false;
        }
    }
    true
}

fn range(value: &str, len: u64) -> Option<(u64, u64)> {
    let value = value.strip_prefix("bytes=")?;
    if value.contains(',') || len == 0 {
        return None;
    }
    let (start, end) = value.split_once('-')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (start, end) = if start.is_empty() {
        if !digits(end) {
            return None;
        }
        let suffix: u64 = end.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        (len.saturating_sub(suffix), len - 1)
    } else {
        if !digits(start) {
            return None;
        }
        let start: u64 = start.parse().ok()?;
        let end = if end.is_empty() {
            len - 1
        } else {
            if !digits(end) {
                return None;
            }
            end.parse::<u64>().ok()?.min(len - 1)
        };
        if start >= len || end < start {
            return None;
        }
        (start, end)
    };
    Some((
        start,
        end.min(start.saturating_add(MAX_CHUNK_BYTES as u64 - 1)),
    ))
}

fn response(status: u16) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .body(Vec::new())
        .expect("static response")
}

/// Process one request. `origin` is the exact configured origin of the packaged UI.
pub fn handle(
    registry: &MediaRegistry,
    request: Request<Vec<u8>>,
    label: &str,
    origin: &str,
) -> Response<Vec<u8>> {
    if !trusted(&request, label, origin) {
        return response(403);
    }
    let Some(_slot) = registry.acquire() else {
        return cors(response(503), origin);
    };
    handle_reserved(registry, request, label, origin)
}

fn cors(mut response: Response<Vec<u8>>, origin: &str) -> Response<Vec<u8>> {
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        origin.parse().expect("configured origin"),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        "Content-Range, Accept-Ranges, Content-Length"
            .parse()
            .unwrap(),
    );
    headers.insert(header::VARY, "Origin".parse().unwrap());
    response
}

fn handle_reserved(
    registry: &MediaRegistry,
    request: Request<Vec<u8>>,
    label: &str,
    origin: &str,
) -> Response<Vec<u8>> {
    if !trusted(&request, label, origin) {
        return response(403);
    }
    cors(handle_trusted(registry, request), origin)
}

fn handle_trusted(registry: &MediaRegistry, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    let uri = request.uri();
    if let Some(authority) = uri.authority() {
        let accepted = matches!(
            (uri.scheme_str(), authority.as_str()),
            (Some("ms-media"), "localhost") | (Some("http"), "ms-media.localhost")
        );
        if !accepted {
            return response(404);
        }
    }
    if uri.query().is_some() {
        return response(404);
    }
    let id = uri.path().strip_prefix('/').unwrap_or("");
    if id.len() != 32
        || !id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return response(404);
    }
    let entry = match registry
        .entries
        .lock()
        .ok()
        .and_then(|entries| entries.get(id).cloned())
    {
        Some(entry) => entry,
        None => return response(404),
    };
    let method = request.method();
    if method == tauri::http::Method::OPTIONS {
        let mut r = response(204);
        let headers = r.headers_mut();
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            "GET, HEAD, OPTIONS".parse().unwrap(),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            "Range".parse().unwrap(),
        );
        return r;
    }
    if method != tauri::http::Method::GET && method != tauri::http::Method::HEAD {
        let mut r = response(405);
        r.headers_mut()
            .insert(header::ALLOW, "GET, HEAD, OPTIONS".parse().unwrap());
        return r;
    }
    let file = match shell_win::fs::open_media(&entry.descriptor) {
        Ok(file) => file,
        Err(error) => {
            use shell_core::error::ErrorCode;
            if matches!(error.code, ErrorCode::NotFound | ErrorCode::AccessDenied) {
                return response(404);
            }
            eprintln!("media open failed");
            return response(500);
        }
    };
    let len = entry
        .playlist
        .as_ref()
        .map_or_else(|| file.len(), |playlist| playlist.len() as u64);
    let image = entry.descriptor.mime.starts_with("image/");
    if image && len > MAX_IMAGE_BYTES as u64 {
        return response(413);
    }
    if request.headers().get_all(header::RANGE).iter().count() > 1 {
        let mut r = response(416);
        r.headers_mut().insert(
            header::CONTENT_RANGE,
            format!("bytes */{len}").parse().unwrap(),
        );
        return r;
    }
    let requested_range = request.headers().get(header::RANGE);
    let (status, start, end, size) = if let Some(raw) = requested_range {
        match raw.to_str().ok().and_then(|s| range(s, len)) {
            Some((start, end)) => (206, start, end, end - start + 1),
            None => {
                let mut r = response(416);
                r.headers_mut().insert(
                    header::CONTENT_RANGE,
                    format!("bytes */{len}").parse().unwrap(),
                );
                return r;
            }
        }
    } else if len == 0 {
        (200, 0, 0, 0)
    } else if !image && len > MAX_CHUNK_BYTES as u64 {
        (206, 0, MAX_CHUNK_BYTES as u64 - 1, MAX_CHUNK_BYTES as u64)
    } else {
        (200, 0, len - 1, len)
    };
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, entry.descriptor.mime.as_str())
        .header(header::CONTENT_LENGTH, size.to_string())
        .header(header::ACCEPT_RANGES, "bytes");
    if status == 206 {
        builder = builder.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    if method == tauri::http::Method::HEAD || size == 0 {
        return builder.body(Vec::new()).unwrap();
    }
    if let Some(playlist) = &entry.playlist {
        return builder
            .body(playlist[start as usize..(start + size) as usize].to_vec())
            .unwrap();
    }
    let mut body = Vec::with_capacity(size as usize);
    while body.len() < size as usize {
        let count = (size as usize - body.len()).min(MAX_CHUNK_BYTES);
        match file.read_at(start + body.len() as u64, count) {
            Ok(bytes) if bytes.len() == count => body.extend_from_slice(&bytes),
            _ => {
                eprintln!("media read failed");
                return response(500);
            }
        }
    }
    builder.body(body).unwrap()
}

/// Add this to the host builder after setting up the exact packaged-page origin.
pub fn register_protocol<R: tauri::Runtime>(
    builder: tauri::Builder<R>,
    registry: Arc<MediaRegistry>,
    origin: String,
) -> tauri::Builder<R> {
    builder.register_asynchronous_uri_scheme_protocol("ms-media", move |ctx, request, responder| {
        let registry = registry.clone();
        let origin = origin.clone();
        let label = ctx.webview_label().to_owned();
        // Acquire before spawning to avoid an unbounded set of waiting threads.
        if registry.reserve().is_none() {
            let result = if trusted(&request, &label, &origin) {
                cors(response(503), &origin)
            } else {
                response(403)
            };
            responder.respond(result);
            return;
        }
        // Keep the reservation until the worker and response have finished.
        let reservation = OwnedSlot(registry.clone());
        std::thread::spawn(move || {
            let _reservation = reservation;
            responder.respond(handle_reserved(&registry, request, &label, &origin));
        });
    })
}

struct OwnedSlot(Arc<MediaRegistry>);
impl Drop for OwnedSlot {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_pool_rejects_without_queueing_and_releases() {
        let registry = MediaRegistry::default();
        let slots: Vec<_> = (0..MAX_ACTIVE_READS)
            .map(|_| registry.acquire().unwrap())
            .collect();
        let request = Request::builder().uri("/none").body(Vec::new()).unwrap();
        assert_eq!(
            handle(&registry, request, "main", "http://tauri.localhost").status(),
            503
        );
        drop(slots);
        assert!(registry.acquire().is_some());
    }

    #[test]
    fn playlist_asset_budget_rejects_before_opening_another_file() {
        let descriptor = AssetDescriptor {
            canonical_path: PathBuf::from(r"C:\package\main.m3u8"),
            allowed_root: PathBuf::from(r"C:\package"),
            kind: AssetKind::Hls,
            mime: "application/vnd.apple.mpegurl".into(),
        };
        let mut staged = HashMap::new();
        for id in 0..MAX_HLS_ASSETS {
            staged.insert(
                format!("{id:032x}"),
                Entry {
                    descriptor: descriptor.clone(),
                    owner: descriptor.clone(),
                    owner_id: "owner".into(),
                    playlist: None,
                    primary: false,
                },
            );
        }
        assert_eq!(
            issue_child(
                "another.ts",
                &descriptor,
                (&descriptor, "owner"),
                (&HashMap::new(), &HashMap::new()),
                &mut staged,
                &mut HashMap::new(),
                &mut VecDeque::new()
            ),
            Err("playlist asset limit exceeded")
        );
    }
}
