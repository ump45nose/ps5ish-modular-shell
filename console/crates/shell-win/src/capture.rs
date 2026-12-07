//! Captures validated Windows displays or session windows without overwriting files.
use crate::{
    fs::{FileIdentity, GuardedNewFile, WinStorageFs},
    process::WinProcessInspector,
    session::WinSessionTracker,
};
use shell_core::{
    error::{ErrorCode, PortError},
    ids::{CaptureId, GameId, GameWindowToken},
    ports::{CaptureBackend, CaptureTarget, CapturedFiles, PortResult, ProcessInspector},
};
use std::{
    ffi::c_void,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};
use windows::{
    core::BOOL,
    Win32::{
        Devices::Display::*,
        Foundation::{HWND, LPARAM, RECT},
        Graphics::Gdi::*,
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindowDisplayAffinity, GetWindowRect, IsIconic, IsWindowVisible,
            WDA_EXCLUDEFROMCAPTURE, WDA_MONITOR,
        },
    },
};

fn err(code: ErrorCode, message: impl Into<String>) -> PortError {
    PortError::new(code, message, false)
}
fn win_error(action: &str) -> PortError {
    err(
        ErrorCode::Io,
        format!("{action}: {}", std::io::Error::last_os_error()),
    )
}
fn wide(value: &[u16]) -> String {
    String::from_utf16_lossy(&value[..value.iter().position(|v| *v == 0).unwrap_or(value.len())])
}
fn display_id(path: &DISPLAYCONFIG_PATH_INFO) -> String {
    format!(
        "{:08x}:{:08x}:{}",
        path.targetInfo.adapterId.HighPart, path.targetInfo.adapterId.LowPart, path.targetInfo.id
    )
}
fn display_rect(id: &str) -> PortResult<RECT> {
    use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
    for _ in 0..4 {
        let (mut pc, mut mc) = (0, 0);
        let rc = unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut pc, &mut mc) };
        if rc != ERROR_SUCCESS {
            return Err(err(
                ErrorCode::Io,
                format!("Size displays failed (Win32 {})", rc.0),
            ));
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); pc as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mc as usize];
        let rc = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut pc,
                paths.as_mut_ptr(),
                &mut mc,
                modes.as_mut_ptr(),
                None,
            )
        };
        if rc == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if rc != ERROR_SUCCESS {
            return Err(err(
                ErrorCode::Io,
                format!("Query displays failed (Win32 {})", rc.0),
            ));
        }
        paths.truncate(pc as usize);
        let path = paths
            .iter()
            .find(|p| display_id(p) == id)
            .ok_or_else(|| err(ErrorCode::NotFound, "Display is no longer active"))?;
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        let rc = unsafe { DisplayConfigGetDeviceInfo(&mut source.header) };
        if rc != 0 {
            return Err(err(
                ErrorCode::Io,
                format!("Query display source failed (Win32 {rc})"),
            ));
        }
        struct Find {
            name: String,
            rect: Option<RECT>,
        }
        unsafe extern "system" fn monitor(
            handle: HMONITOR,
            _: HDC,
            _: *mut RECT,
            data: LPARAM,
        ) -> BOOL {
            let find = unsafe { &mut *(data.0 as *mut Find) };
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if unsafe { GetMonitorInfoW(handle, (&mut info as *mut MONITORINFOEXW).cast()) }
                .as_bool()
                && wide(&info.szDevice).eq_ignore_ascii_case(&find.name)
            {
                find.rect = Some(info.monitorInfo.rcMonitor);
            }
            BOOL(1)
        }
        let mut find = Find {
            name: wide(&source.viewGdiDeviceName),
            rect: None,
        };
        if !unsafe {
            EnumDisplayMonitors(
                None,
                None,
                Some(monitor),
                LPARAM((&mut find as *mut Find) as isize),
            )
        }
        .as_bool()
        {
            return Err(win_error("Enumerate monitors"));
        }
        return find
            .rect
            .ok_or_else(|| err(ErrorCode::NotFound, "Display monitor is unavailable"));
    }
    Err(err(ErrorCode::Io, "Display topology changed repeatedly"))
}
fn is_protected(hwnd: HWND) -> PortResult<bool> {
    let mut affinity = 0;
    unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) }
        .map_err(|_| win_error("Read window capture affinity"))?;
    Ok(affinity == WDA_MONITOR.0 || affinity == WDA_EXCLUDEFROMCAPTURE.0)
}
fn reject_protected(hwnd: HWND) -> PortResult<()> {
    if is_protected(hwnd)? {
        Err(err(
            ErrorCode::AccessDenied,
            "Window is protected from capture",
        ))
    } else {
        Ok(())
    }
}
fn reject_protected_on_display(rect: RECT) -> PortResult<(usize, usize)> {
    struct Scan {
        rect: RECT,
        protected: bool,
        unknown: usize,
        checked: usize,
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        let scan = unsafe { &mut *(data.0 as *mut Scan) };
        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
            let mut r = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut r) }.is_err() {
                scan.unknown += 1;
            } else if r.left < scan.rect.right
                && r.right > scan.rect.left
                && r.top < scan.rect.bottom
                && r.bottom > scan.rect.top
            {
                scan.checked += 1;
                let mut affinity = 0;
                match unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) } {
                    Ok(()) if affinity == WDA_MONITOR.0 || affinity == WDA_EXCLUDEFROMCAPTURE.0 => {
                        scan.protected = true
                    }
                    Ok(()) => {}
                    Err(_) => scan.unknown += 1,
                }
            }
        }
        BOOL(1)
    }
    let mut scan = Scan {
        rect,
        protected: false,
        unknown: 0,
        checked: 0,
    };
    unsafe { EnumWindows(Some(each), LPARAM((&mut scan as *mut Scan) as isize)) }
        .map_err(|_| win_error("Enumerate windows"))?;
    if scan.protected {
        Err(err(
            ErrorCode::AccessDenied,
            "Display contains a protected window",
        ))
    } else if scan.unknown != 0 {
        Err(err(
            ErrorCode::Io,
            format!(
                "Cannot verify capture protection on {} overlapping windows",
                scan.unknown
            ),
        ))
    } else {
        Ok((scan.checked, scan.unknown))
    }
}
struct Frame {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}
struct Gdi {
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
}
impl Drop for Gdi {
    fn drop(&mut self) {
        unsafe {
            if !self.old.is_invalid() {
                SelectObject(self.memory, self.old);
            }
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            }
            if !self.memory.is_invalid() {
                let _ = DeleteDC(self.memory);
            }
            if !self.screen.is_invalid() {
                ReleaseDC(None, self.screen);
            }
        }
    }
}
fn capture_frame(rect: RECT) -> PortResult<Frame> {
    let width = rect
        .right
        .checked_sub(rect.left)
        .filter(|v| *v > 0 && *v <= 16384)
        .ok_or_else(|| err(ErrorCode::InvalidArgument, "Invalid capture width"))?;
    let height = rect
        .bottom
        .checked_sub(rect.top)
        .filter(|v| *v > 0 && *v <= 16384)
        .ok_or_else(|| err(ErrorCode::InvalidArgument, "Invalid capture height"))?;
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .filter(|v| *v <= 64 * 1024 * 1024)
        .ok_or_else(|| err(ErrorCode::InvalidArgument, "Capture is too large"))?;
    let mut gdi = Gdi {
        screen: unsafe { GetDC(None) },
        memory: HDC::default(),
        bitmap: HBITMAP::default(),
        old: HGDIOBJ::default(),
    };
    if gdi.screen.is_invalid() {
        return Err(win_error("Open desktop"));
    }
    gdi.memory = unsafe { CreateCompatibleDC(Some(gdi.screen)) };
    if gdi.memory.is_invalid() {
        return Err(win_error("Create capture context"));
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    gdi.bitmap =
        unsafe { CreateDIBSection(Some(gdi.screen), &info, DIB_RGB_COLORS, &mut bits, None, 0) }
            .map_err(|_| win_error("Allocate capture bitmap"))?;
    if bits.is_null() {
        return Err(err(ErrorCode::Io, "Capture bitmap has no pixels"));
    }
    gdi.old = unsafe { SelectObject(gdi.memory, HGDIOBJ(gdi.bitmap.0)) };
    if gdi.old.is_invalid() {
        return Err(win_error("Select capture bitmap"));
    }
    unsafe {
        BitBlt(
            gdi.memory,
            0,
            0,
            width,
            height,
            Some(gdi.screen),
            rect.left,
            rect.top,
            SRCCOPY | CAPTUREBLT,
        )
    }
    .map_err(|_| win_error("Capture composited screen"))?;
    if !unsafe { GdiFlush() }.as_bool() {
        return Err(win_error("Flush capture bitmap"));
    }
    let bgra = unsafe { std::slice::from_raw_parts(bits as *const u8, pixels * 4) };
    frame_from_bgra(width as u32, height as u32, bgra)
}
fn frame_from_bgra(width: u32, height: u32, bgra: &[u8]) -> PortResult<Frame> {
    if bgra.len() != width as usize * height as usize * 4 {
        return Err(err(ErrorCode::Corrupt, "Capture pixel size mismatch"));
    }
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for pixel in bgra.as_chunks::<4>().0 {
        rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
    }
    if rgb.iter().all(|v| *v == 0) {
        return Err(err(
            ErrorCode::AccessDenied,
            "Capture returned a completely black frame",
        ));
    }
    Ok(Frame { width, height, rgb })
}

fn png(frame: &Frame) -> PortResult<Vec<u8>> {
    let mut output = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut output, frame.width, frame.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| err(ErrorCode::Io, format!("PNG header: {e}")))?;
        writer
            .write_image_data(&frame.rgb)
            .map_err(|e| err(ErrorCode::Io, format!("PNG encoding: {e}")))?;
    }
    Ok(output)
}
fn resize_max(frame: &Frame, max_dim: u32) -> Frame {
    let max = frame.width.max(frame.height);
    if max <= max_dim {
        return Frame {
            width: frame.width,
            height: frame.height,
            rgb: frame.rgb.clone(),
        };
    }
    let width = (u64::from(frame.width) * u64::from(max_dim) / u64::from(max)).max(1) as u32;
    let height = (u64::from(frame.height) * u64::from(max_dim) / u64::from(max)).max(1) as u32;
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for y in 0..height {
        for x in 0..width {
            let sx = u64::from(x) * u64::from(frame.width) / u64::from(width);
            let sy = u64::from(y) * u64::from(frame.height) / u64::from(height);
            let i = ((sy * u64::from(frame.width) + sx) * 3) as usize;
            rgb.extend_from_slice(&frame.rgb[i..i + 3]);
        }
    }
    Frame { width, height, rgb }
}
fn thumbnail(frame: &Frame) -> Frame {
    resize_max(frame, 320)
}

/// Validate, decode, resize (max 512px) and re-encode a user avatar image to PNG.
pub fn encode_avatar_png(bytes: &[u8]) -> PortResult<Vec<u8>> {
    if bytes.is_empty() || bytes.len() > 12 * 1024 * 1024 {
        return Err(err(
            ErrorCode::InvalidArgument,
            "头像图片大小超出 12MB 限制",
        ));
    }
    if shell_core::plugins::validate_media_magic(bytes, shell_core::plugins::MediaMagic::Image)
        .is_none()
    {
        return Err(err(
            ErrorCode::InvalidArgument,
            "不支持的图片格式（仅支持 PNG、JPG、WEBP）",
        ));
    }
    let frame = decode_image_frame(bytes)?;
    let resized = resize_max(&frame, 512);
    png(&resized)
}

struct ComGuard(bool);
impl ComGuard {
    fn init(flags: windows::Win32::System::Com::COINIT) -> PortResult<Self> {
        use windows::Win32::{Foundation::RPC_E_CHANGED_MODE, System::Com::CoInitializeEx};
        let hr = unsafe { CoInitializeEx(None, flags) };
        if hr.is_ok() {
            Ok(Self(true))
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self(false))
        } else {
            Err(err(ErrorCode::Io, "无法初始化 Windows COM 组件"))
        }
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
}

/// Show a Windows native file picker restricted to PNG/JPG/WEBP images.
pub fn pick_wallpaper_file() -> PortResult<Option<PathBuf>> {
    pick_image_file("选择壁纸图片")
}

/// Show a Windows native file picker restricted to PNG/JPG/WEBP images with a custom title.
pub fn pick_image_file(title: &str) -> PortResult<Option<PathBuf>> {
    pick_file_with_filter(
        title,
        "图片文件 (*.png;*.jpg;*.jpeg;*.webp)",
        "*.png;*.jpg;*.jpeg;*.webp",
    )
}

/// Show a Windows native file picker restricted to supported boot videos (MP4/WebM).
pub fn pick_boot_video_file() -> PortResult<Option<PathBuf>> {
    pick_file_with_filter("选择启动视频", "视频文件 (*.mp4;*.webm)", "*.mp4;*.webm")
}

/// Show a Windows native file picker restricted to supported boot images (PNG/JPG/WebP).
pub fn pick_boot_image_file() -> PortResult<Option<PathBuf>> {
    pick_image_file("选择启动图片")
}

fn pick_file_with_filter(
    title: &str,
    filter_name: &str,
    filter_spec: &str,
) -> PortResult<Option<PathBuf>> {
    use windows::{
        core::{HRESULT, PCWSTR},
        Win32::{
            Foundation::ERROR_CANCELLED,
            System::Com::{
                CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
                COINIT_DISABLE_OLE1DDE,
            },
            UI::Shell::{
                Common::COMDLG_FILTERSPEC, FileOpenDialog, IFileOpenDialog, FOS_FILEMUSTEXIST,
                FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, SIGDN_FILESYSPATH,
            },
        },
    };
    let _com = ComGuard::init(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)?;
    let title_wide: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let filter_name_wide: Vec<u16> = filter_name.encode_utf16().chain(Some(0)).collect();
    let filter_spec_wide: Vec<u16> = filter_spec.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)
            .map_err(|_| err(ErrorCode::Io, "无法打开文件选择框"))?;
        let options = dialog
            .GetOptions()
            .map_err(|_| err(ErrorCode::Io, "无法配置配件选择框"))?;
        dialog
            .SetOptions(options | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST)
            .map_err(|_| err(ErrorCode::Io, "无法配置文件选择框"))?;
        dialog
            .SetTitle(PCWSTR(title_wide.as_ptr()))
            .map_err(|_| err(ErrorCode::Io, "无法设置文件选择框标题"))?;
        let filters = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(filter_name_wide.as_ptr()),
            pszSpec: PCWSTR(filter_spec_wide.as_ptr()),
        }];
        dialog
            .SetFileTypes(&filters)
            .map_err(|_| err(ErrorCode::Io, "无法设置文件筛选"))?;
        match dialog.Show(None) {
            Ok(()) => {}
            Err(e) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => return Ok(None),
            Err(_) => return Err(err(ErrorCode::Io, "文件选择框异常退出")),
        }
        let item = dialog
            .GetResult()
            .map_err(|_| err(ErrorCode::Io, "无法读取所选文件"))?;
        let display = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|_| err(ErrorCode::Io, "无法读取所选文件路径"))?;
        let path_str = display
            .to_string()
            .map_err(|_| err(ErrorCode::InvalidArgument, "无效的文件路径"))?;
        CoTaskMemFree(Some(display.0.cast()));
        Ok(Some(PathBuf::from(path_str)))
    }
}

fn decode_image_wic(bytes: &[u8]) -> PortResult<Frame> {
    use windows::Win32::{
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat24bppRGB, IWICImagingFactory,
            WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
        },
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED},
    };
    let _com = ComGuard::init(COINIT_MULTITHREADED)?;
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|_| err(ErrorCode::Io, "无法初始化图片解码器"))?;
        let stream = factory
            .CreateStream()
            .map_err(|_| err(ErrorCode::Io, "无法创建图片流"))?;
        stream
            .InitializeFromMemory(bytes)
            .map_err(|_| err(ErrorCode::Corrupt, "无法读取图片数据"))?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .map_err(|_| err(ErrorCode::Corrupt, "无法解码图片内容"))?;
        let frame = decoder
            .GetFrame(0)
            .map_err(|_| err(ErrorCode::Corrupt, "无法读取图片帧"))?;
        let (mut width, mut height) = (0u32, 0u32);
        frame
            .GetSize(&mut width, &mut height)
            .map_err(|_| err(ErrorCode::Corrupt, "无法获取图片尺寸"))?;
        if width == 0 || height == 0 || width > 16384 || height > 16384 {
            return Err(err(ErrorCode::InvalidArgument, "图片尺寸超出支持范围"));
        }
        let pixels = (width as usize)
            .checked_mul(height as usize)
            .filter(|v| *v <= 64 * 1024 * 1024)
            .ok_or_else(|| err(ErrorCode::InvalidArgument, "图片分辨率过大"))?;
        let converter = factory
            .CreateFormatConverter()
            .map_err(|_| err(ErrorCode::Io, "无法初始化图片像素转换器"))?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat24bppRGB,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|_| err(ErrorCode::Corrupt, "无法转换图片像素格式"))?;
        let stride = width
            .checked_mul(3)
            .ok_or_else(|| err(ErrorCode::InvalidArgument, "图片尺寸溢出"))?;
        let mut rgb = vec![0u8; pixels * 3];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut rgb)
            .map_err(|_| err(ErrorCode::Corrupt, "无法提取图片像素"))?;
        Ok(Frame { width, height, rgb })
    }
}

fn decode_png_fallback(bytes: &[u8]) -> PortResult<Frame> {
    use std::io::Cursor;
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|_| err(ErrorCode::Corrupt, "无法解码 PNG 图片"))?;
    let info = reader.info();
    let (width, height) = (info.width, info.height);
    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return Err(err(ErrorCode::InvalidArgument, "图片尺寸超出支持范围"));
    }
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .filter(|v| *v <= 64 * 1024 * 1024)
        .ok_or_else(|| err(ErrorCode::InvalidArgument, "图片分辨率过大"))?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| err(ErrorCode::Corrupt, "无效的 PNG 尺寸"))?;
    let mut buf = vec![0u8; buf_size];
    let frame_info = reader
        .next_frame(&mut buf)
        .map_err(|_| err(ErrorCode::Corrupt, "无法解码 PNG 帧"))?;
    let raw = &buf[..frame_info.buffer_size()];
    let mut rgb = Vec::with_capacity(pixels * 3);
    match frame_info.color_type {
        png::ColorType::Rgb => rgb.extend_from_slice(raw),
        png::ColorType::Rgba => {
            for px in raw.as_chunks::<4>().0 {
                rgb.extend_from_slice(&px[..3]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in raw {
                rgb.extend_from_slice(&[g, g, g]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for px in raw.as_chunks::<2>().0 {
                rgb.extend_from_slice(&[px[0], px[0], px[0]]);
            }
        }
        _ => return Err(err(ErrorCode::Corrupt, "不支持的 PNG 颜色格式")),
    }
    if rgb.len() != pixels * 3 {
        return Err(err(ErrorCode::Corrupt, "PNG 像素长度异常"));
    }
    Ok(Frame { width, height, rgb })
}

fn decode_image_frame(bytes: &[u8]) -> PortResult<Frame> {
    match decode_image_wic(bytes) {
        Ok(frame) => Ok(frame),
        Err(e) if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => decode_png_fallback(bytes).or(Err(e)),
        Err(e) => Err(e),
    }
}

fn valid_capture_id(id: &CaptureId) -> PortResult<()> {
    if id.0.is_empty()
        || id.0.len() > 100
        || !id
            .0
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(err(
            ErrorCode::InvalidArgument,
            "Capture ID has invalid characters",
        ));
    }
    Ok(())
}
fn named_path(root: &Path, id: &CaptureId, kind: &str, identity: FileIdentity) -> PathBuf {
    root.join("captures").join(format!(
        "{}.{}.{:08x}-{:016x}-{:016x}.png",
        id.0, kind, identity.volume, identity.index, identity.created
    ))
}
fn parse_identity(
    root: &Path,
    id: &CaptureId,
    kind: &str,
    path: &Path,
) -> PortResult<FileIdentity> {
    valid_capture_id(id)?;
    let filename = path
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or_else(|| err(ErrorCode::InvalidArgument, "Invalid capture path"))?;
    let prefix = format!("{}.{}.", id.0, kind);
    let encoded = filename
        .strip_prefix(&prefix)
        .and_then(|s| s.strip_suffix(".png"))
        .ok_or_else(|| {
            err(
                ErrorCode::InvalidArgument,
                "Capture filename does not match ID",
            )
        })?;
    let parts: Vec<_> = encoded.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 8 || parts[1].len() != 16 || parts[2].len() != 16 {
        return Err(err(ErrorCode::InvalidArgument, "Invalid capture identity"));
    }
    let volume = u32::from_str_radix(parts[0], 16)
        .map_err(|_| err(ErrorCode::InvalidArgument, "Invalid capture identity"))?;
    let index = u64::from_str_radix(parts[1], 16)
        .map_err(|_| err(ErrorCode::InvalidArgument, "Invalid capture identity"))?;
    let created = u64::from_str_radix(parts[2], 16)
        .map_err(|_| err(ErrorCode::InvalidArgument, "Invalid capture identity"))?;
    let identity = FileIdentity {
        volume,
        index,
        created,
    };
    if named_path(root, id, kind, identity) != path {
        return Err(err(
            ErrorCode::InvalidArgument,
            "Capture path is outside its directory",
        ));
    }
    Ok(identity)
}
fn remove_owned(files: &mut [GuardedNewFile]) -> Option<String> {
    let mut failures = Vec::new();
    for file in files {
        if let Err(error) = file.delete() {
            failures.push(error.message);
        }
    }
    (!failures.is_empty()).then(|| failures.join("; "))
}
/// Uses a root-anchored filesystem and the same session tracker as the platform.
pub struct WinCaptureBackend {
    root: PathBuf,
    fs: Arc<WinStorageFs>,
    sessions: Arc<WinSessionTracker>,
}
impl WinCaptureBackend {
    pub fn new(
        root: PathBuf,
        fs: Arc<WinStorageFs>,
        sessions: Arc<WinSessionTracker>,
    ) -> PortResult<Self> {
        if !root.is_absolute() {
            return Err(err(
                ErrorCode::InvalidArgument,
                "Data root must be absolute",
            ));
        }
        Ok(Self { root, fs, sessions })
    }
    fn session_window(
        &self,
        session: &shell_core::ids::SessionId,
    ) -> PortResult<(GameId, GameWindowToken)> {
        let (game, window) = self.sessions.capture_target(session)?;
        if !WinProcessInspector.validate_window(&window)? {
            return Err(err(ErrorCode::StaleSession, "Game window has expired"));
        }
        Ok((game, window))
    }
    fn write_files(
        &self,
        id: &CaptureId,
        full: &[u8],
        thumb: &[u8],
    ) -> PortResult<(PathBuf, PathBuf)> {
        valid_capture_id(id)?;
        let mut files = Vec::with_capacity(2);
        let result = (|| {
            let mut result = Vec::new();
            for (kind, bytes) in [("full", full), ("thumb", thumb)] {
                let staging = self
                    .root
                    .join("captures")
                    .join(format!("{}.{}.writing", id.0, kind));
                let file = self
                    .fs
                    .create_new_file(&staging)
                    .map_err(|e| err(e.code, format!("Create capture file: {}", e.message)))?;
                files.push(file);
                let file = files.last_mut().unwrap();
                file.write_all(bytes)
                    .map_err(|e| err(ErrorCode::Io, format!("Write capture: {e}")))?;
                file.sync_all()?;
                let identity = file.identity()?;
                let path = named_path(&self.root, id, kind, identity);
                self.fs
                    .rename_created(file, &path)
                    .map_err(|e| err(e.code, format!("Finalize capture file: {}", e.message)))?;
                result.push(path);
            }
            Ok((result.remove(0), result.remove(0)))
        })();
        match result {
            Ok(paths) => Ok(paths),
            Err(error) => match remove_owned(&mut files) {
                None => Err(error),
                Some(cleanup) => Err(err(
                    error.code,
                    format!("{}; cleanup failed: {cleanup}", error.message),
                )),
            },
        }
    }
}
struct DpiGuard(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT);
impl DpiGuard {
    fn new() -> PortResult<Self> {
        use windows::Win32::UI::HiDpi::*;
        let old =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if old.0.is_null() {
            return Err(win_error("Set capture DPI awareness"));
        }
        Ok(Self(old))
    }
}
impl Drop for DpiGuard {
    fn drop(&mut self) {
        unsafe {
            windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(self.0);
        }
    }
}
// This captures the compositor's visible screen pixels in the window rectangle;
// other windows covering the target will consequently appear in the result.
fn capture_window_region(hwnd: HWND) -> PortResult<Frame> {
    let check_visible = || {
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
            Err(err(
                ErrorCode::OwnershipUnknown,
                "Game window is not visible on the desktop",
            ))
        } else {
            Ok(())
        }
    };
    reject_protected(hwnd)?;
    check_visible()?;
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }
        .map_err(|_| win_error("Read game window rectangle"))?;
    reject_protected_on_display(rect)?;
    let frame = capture_frame(rect)?;
    reject_protected(hwnd)?;
    check_visible()?;
    reject_protected_on_display(rect)?;
    let mut after = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut after) }
        .map_err(|_| win_error("Recheck game window rectangle"))?;
    if after != rect {
        return Err(err(
            ErrorCode::StaleSession,
            "Game window changed during capture",
        ));
    }
    Ok(frame)
}
impl CaptureBackend for WinCaptureBackend {
    fn capture(&self, target: CaptureTarget, capture_id: CaptureId) -> PortResult<CapturedFiles> {
        valid_capture_id(&capture_id)?;
        let _dpi = DpiGuard::new()?;
        let (frame, game_id) = match target {
            CaptureTarget::Display(id) => {
                let rect = display_rect(&id)?;
                reject_protected_on_display(rect)?;
                let frame = capture_frame(rect)?;
                if display_rect(&id)? != rect {
                    return Err(err(
                        ErrorCode::StaleSession,
                        "Display changed during capture",
                    ));
                }
                reject_protected_on_display(rect)?;
                (frame, None)
            }
            CaptureTarget::Session(session) => {
                let (game, token) = self.session_window(&session)?;
                let hwnd = HWND(token.handle as *mut c_void);
                let frame = capture_window_region(hwnd)?;
                let (after_game, after_token) = self.session_window(&session)?;
                if after_game != game || after_token != token {
                    return Err(err(
                        ErrorCode::StaleSession,
                        "Game window changed during capture",
                    ));
                }
                (frame, Some(game))
            }
        };
        let full = png(&frame)?;
        let thumb = png(&thumbnail(&frame))?;
        let (png_path, thumbnail_path) = self.write_files(&capture_id, &full, &thumb)?;
        Ok(CapturedFiles {
            capture_id,
            png_path,
            thumbnail_path,
            width: frame.width,
            height: frame.height,
            captured_at: chrono::Utc::now().timestamp_millis(),
            game_id,
        })
    }
    fn import_image(
        &self,
        bytes: &[u8],
        capture_id: CaptureId,
        game_id: Option<GameId>,
    ) -> PortResult<CapturedFiles> {
        valid_capture_id(&capture_id)?;
        if bytes.is_empty() || bytes.len() > 24 * 1024 * 1024 {
            return Err(err(
                ErrorCode::InvalidArgument,
                "壁纸图片大小超出 24MB 限制",
            ));
        }
        if shell_core::plugins::validate_media_magic(bytes, shell_core::plugins::MediaMagic::Image)
            .is_none()
        {
            return Err(err(
                ErrorCode::InvalidArgument,
                "不支持的图片格式（仅支持 PNG、JPG、WEBP）",
            ));
        }
        let frame = decode_image_frame(bytes)?;
        let full = png(&frame)?;
        let thumb = png(&thumbnail(&frame))?;
        let (png_path, thumbnail_path) = self.write_files(&capture_id, &full, &thumb)?;
        Ok(CapturedFiles {
            capture_id,
            png_path,
            thumbnail_path,
            width: frame.width,
            height: frame.height,
            captured_at: chrono::Utc::now().timestamp_millis(),
            game_id,
        })
    }
    fn discard_unregistered(&self, files: &CapturedFiles) -> PortResult<()> {
        let full = parse_identity(&self.root, &files.capture_id, "full", &files.png_path)?;
        let thumb = parse_identity(
            &self.root,
            &files.capture_id,
            "thumb",
            &files.thumbnail_path,
        )?;
        let mut errors = Vec::new();
        for (path, identity) in [(&files.png_path, full), (&files.thumbnail_path, thumb)] {
            match self.fs.remove_if_identity(path, identity) {
                Ok(true) => {}
                Ok(false) => errors.push("file identity changed".to_owned()),
                Err(error) if error.code == ErrorCode::NotFound => {}
                Err(error) => errors.push(error.message),
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(err(
                ErrorCode::Io,
                format!("Could not discard capture: {}", errors.join("; ")),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct TestRoot(PathBuf);
    impl TestRoot {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "shell-capture-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&root).unwrap();
            Self(root)
        }
        fn backend(&self) -> WinCaptureBackend {
            let fs = Arc::new(WinStorageFs::new(self.0.clone()).unwrap());
            WinCaptureBackend::new(self.0.clone(), fs, Arc::new(WinSessionTracker::default()))
                .unwrap()
        }
    }
    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn pixels() -> Frame {
        Frame {
            width: 640,
            height: 320,
            rgb: vec![127; 640 * 320 * 3],
        }
    }
    fn decode(bytes: &[u8]) -> (u32, u32) {
        let mut decoder = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
        let mut buf = vec![0; decoder.output_buffer_size().unwrap()];
        let info = decoder.next_frame(&mut buf).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgb);
        (info.width, info.height)
    }
    #[test]
    fn declared_protected_window_is_rejected() {
        use windows::{core::w, Win32::UI::WindowsAndMessaging::*};
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!(""),
                WINDOW_STYLE(0),
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        for affinity in [WDA_MONITOR, WDA_EXCLUDEFROMCAPTURE] {
            unsafe {
                SetWindowDisplayAffinity(hwnd, affinity).unwrap();
            }
            assert_eq!(
                reject_protected(hwnd).unwrap_err().code,
                ErrorCode::AccessDenied
            );
        }
        unsafe {
            DestroyWindow(hwnd).unwrap();
        }
    }
    #[test]
    fn rejects_full_black_but_accepts_partly_black_pixels() {
        assert_eq!(
            frame_from_bgra(2, 1, &[0, 0, 0, 255, 0, 0, 0, 255])
                .err()
                .unwrap()
                .code,
            ErrorCode::AccessDenied
        );
        let frame = frame_from_bgra(2, 1, &[0, 0, 0, 255, 1, 2, 3, 255]).unwrap();
        assert_eq!(frame.rgb, [0, 0, 0, 3, 2, 1]);
    }
    #[test]
    fn png_and_thumbnail_decode_at_expected_sizes() {
        let frame = pixels();
        assert_eq!(decode(&png(&frame).unwrap()), (640, 320));
        assert_eq!(decode(&png(&thumbnail(&frame)).unwrap()), (320, 160));
        let avatar_png = encode_avatar_png(&png(&frame).unwrap()).unwrap();
        assert_eq!(decode(&avatar_png), (512, 256));
        assert_eq!(
            encode_avatar_png(b"not-an-image").unwrap_err().code,
            ErrorCode::InvalidArgument
        );
    }
    #[test]
    fn import_image_writes_png_and_thumbnail_and_rejects_bad_magic() {
        let root = TestRoot::new();
        let backend = root.backend();
        let bytes = png(&pixels()).unwrap();
        let files = backend
            .import_image(&bytes, CaptureId("imp-1".into()), None)
            .unwrap();
        assert_eq!((files.width, files.height), (640, 320));
        assert!(files.png_path.is_file());
        assert!(files.thumbnail_path.is_file());
        assert_eq!(
            backend
                .import_image(b"not-an-image", CaptureId("imp-2".into()), None)
                .unwrap_err()
                .code,
            ErrorCode::InvalidArgument
        );
    }
    #[test]
    fn second_file_conflict_cleans_only_created_file() {
        let root = TestRoot::new();
        let backend = root.backend();
        std::fs::create_dir(root.0.join("captures")).unwrap();
        let preexisting = root.0.join("captures/test.thumb.writing");
        std::fs::write(&preexisting, b"existing").unwrap();
        assert!(backend
            .write_files(&CaptureId("test".into()), b"full", b"thumb")
            .is_err());
        assert_eq!(std::fs::read(&preexisting).unwrap(), b"existing");
        let entries: Vec<_> = std::fs::read_dir(root.0.join("captures"))
            .unwrap()
            .collect();
        assert_eq!(entries.len(), 1);
    }
    #[test]
    fn discard_checks_file_identity_and_never_deletes_replacement() {
        let root = TestRoot::new();
        let backend = root.backend();
        let id = CaptureId("test".into());
        let (path, thumbnail_path) = backend.write_files(&id, b"full", b"thumb").unwrap();
        let files = CapturedFiles {
            capture_id: id,
            png_path: path.clone(),
            thumbnail_path: thumbnail_path.clone(),
            width: 1,
            height: 1,
            captured_at: 0,
            game_id: None,
        };
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, b"replacement").unwrap();
        assert!(backend.discard_unregistered(&files).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"replacement");
        assert!(!thumbnail_path.exists());
    }
    #[test]
    fn stale_session_does_not_create_files() {
        let root = TestRoot::new();
        let backend = root.backend();
        let result = backend.capture(
            CaptureTarget::Session(shell_core::ids::SessionId("expired".into())),
            CaptureId("test".into()),
        );
        assert_eq!(result.unwrap_err().code, ErrorCode::StaleSession);
        assert!(!root.0.join("captures").exists());
    }
    #[test]
    #[ignore = "requires an unprotected visible foreground window"]
    fn real_window_rectangle_captures_composited_screen() {
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        let _dpi = DpiGuard::new().unwrap();
        let hwnd = unsafe { GetForegroundWindow() };
        assert!(!hwnd.is_invalid(), "no foreground window");
        let frame = capture_window_region(hwnd).unwrap();
        assert_eq!(decode(&png(&frame).unwrap()), (frame.width, frame.height));
    }
    #[test]
    #[ignore = "requires a visible Windows display"]
    fn real_display_capture_decodes_and_can_be_discarded() {
        let root = TestRoot::new();
        let backend = root.backend();
        let display = crate::display_audio::WinDisplay.capabilities().unwrap();
        let id = display
            .displays
            .first()
            .expect("no active display")
            .id
            .clone();
        let _dpi = DpiGuard::new().unwrap();
        let protection = reject_protected_on_display(display_rect(&id).unwrap()).unwrap();
        eprintln!(
            "display affinity queries: {} checked, {} failed",
            protection.0, protection.1
        );
        let files = backend
            .capture(CaptureTarget::Display(id), CaptureId("real-display".into()))
            .unwrap();
        let bytes = std::fs::read(&files.png_path).unwrap();
        assert_eq!(decode(&bytes), (files.width, files.height));
        let thumbnail = std::fs::read(&files.thumbnail_path).unwrap();
        let (width, height) = decode(&thumbnail);
        assert!(width <= 320 && height <= 320);
        backend.discard_unregistered(&files).unwrap();
        assert!(!files.png_path.exists() && !files.thumbnail_path.exists());
    }
}
