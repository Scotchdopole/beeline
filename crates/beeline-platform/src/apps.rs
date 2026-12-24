//! The apps the Start menu shows (`shell:AppsFolder`: Win32 shortcuts and
//! Store/MSIX apps), their icons, and whether Windows offers "Run as administrator".
//! Everything here is slow-ish COM work: call it from a worker thread that holds a
//! [`ComApartment`].

use std::marker::PhantomData;

use windows::Win32::Foundation::{PROPERTYKEY, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW,
    HBITMAP, ReleaseDC,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, BHID_SFUIObject, CMF_NORMAL, GCS_VERBW, IContextMenu, IEnumShellItems, IShellItem, IShellItem2,
    IShellItemImageFactory, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, SIIGBF_ICONONLY,
    SIIGBF_RESIZETOFIT,
};
use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetMenuItemID};
use windows_core::{GUID, PSTR, PWSTR};

use crate::PlatformError;

/// The Settings app, whose icon Settings pages use.
pub const SETTINGS_APP_ID: &str = "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";

/// `System.AppUserModel.PackageFamilyName`: set only for packaged (Store/MSIX) apps.
const PKEY_PACKAGE_FAMILY_NAME: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 17 };

/// `System.Link.TargetParsingPath`: the file or address a Start menu shortcut opens.
pub(crate) const PKEY_LINK_TARGET: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };

/// Help and document files installers add to the Start menu next to the app.
const DOCUMENT_EXTENSIONS: [&str; 9] = ["chm", "hlp", "txt", "rtf", "pdf", "htm", "html", "mht", "md"];

/// One entry of the Start menu's app list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledApp {
    /// Application User Model ID: what `shell:AppsFolder\<id>` opens.
    pub id: String,
    /// Name exactly as the Start menu shows it.
    pub name: String,
    /// A Store/MSIX app.
    pub packaged: bool,
    /// Windows offers "Run as administrator" for it (read from its context menu).
    pub can_elevate: bool,
}

/// Icon pixels, RGBA with premultiplied alpha, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconPixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// COM initialised (single-threaded apartment) on the current thread until dropped.
pub struct ComApartment {
    // Not Send: it must be dropped on the thread that created it.
    _thread_bound: PhantomData<*const ()>,
}

impl ComApartment {
    pub fn new() -> Result<Self, PlatformError> {
        // SAFETY: plain COM initialisation of this thread; balanced by `Drop`.
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        if result.is_ok() { Ok(Self { _thread_bound: PhantomData }) } else { Err(PlatformError::Com) }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        // SAFETY: balances the successful CoInitializeEx in `new` on the same thread
        // (the type is not Send).
        unsafe { CoUninitialize() };
    }
}

/// Every app in the Start menu's list, without its links to websites and documents.
/// Needs a [`ComApartment`] on this thread.
pub fn installed_apps(_com: &ComApartment) -> Result<Vec<InstalledApp>, PlatformError> {
    // SAFETY: documented shell calls with a constant path; COM is initialised (`_com`).
    let folder: IShellItem =
        unsafe { SHCreateItemFromParsingName(windows_core::w!("shell:AppsFolder"), None) }.map_err(|_| PlatformError::Com)?;
    // SAFETY: as above; BHID_EnumItems yields an IEnumShellItems for a folder.
    let items: IEnumShellItems =
        unsafe { folder.BindToHandler(None, &BHID_EnumItems) }.map_err(|_| PlatformError::Com)?;
    let mut apps = Vec::new();
    loop {
        let mut slot = [None];
        let mut fetched = 0u32;
        // SAFETY: one-element output slice and a valid counter.
        let next = unsafe { items.Next(&mut slot, Some(&mut fetched)) };
        if next.is_err() || fetched == 0 {
            break;
        }
        let Some(item) = slot[0].take() else { break };
        if let Some(app) = describe(&item) {
            apps.push(app);
        }
    }
    Ok(apps)
}

fn describe(item: &IShellItem) -> Option<InstalledApp> {
    // SAFETY: GetDisplayName on a live item; `take_string` frees the returned buffer.
    let name = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok().and_then(take_string)?;
    // SAFETY: as above.
    let id = unsafe { item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING) }.ok().and_then(take_string)?;
    if name.trim().is_empty() || id.is_empty() {
        return None;
    }
    let packaged = string_property(item, &PKEY_PACKAGE_FAMILY_NAME).is_some_and(|family| !family.is_empty());
    if !packaged && is_website_or_document(item, &id) {
        return None;
    }
    let can_elevate = has_verb(item, "runas");
    Some(InstalledApp { id, name, packaged, can_elevate })
}

/// Whether a Start menu entry only opens a website or a document ("Node.js website",
/// "Read Me"). Links to anything else stay: Steam games are `steam://` links.
fn is_website_or_document(item: &IShellItem, id: &str) -> bool {
    if is_web_address(id) {
        return true;
    }
    match file_extension(id).as_deref() {
        // A shortcut to a link file: what counts is where that link goes.
        Some("url") => string_property(item, &PKEY_LINK_TARGET)
            .and_then(|path| std::fs::read(path).ok())
            .is_some_and(|file| links_to_website(&String::from_utf8_lossy(&file))),
        Some(extension) => DOCUMENT_EXTENSIONS.contains(&extension),
        None => false,
    }
}

fn is_web_address(text: &str) -> bool {
    let text = text.trim_start().to_ascii_lowercase();
    text.starts_with("http://") || text.starts_with("https://")
}

/// The lower-case extension of an id that is a file path; other ids have none.
fn file_extension(id: &str) -> Option<String> {
    let (_, file) = id.rsplit_once('\\')?;
    let (_, extension) = file.rsplit_once('.')?;
    Some(extension.to_ascii_lowercase())
}

/// Whether the contents of a `.url` file point to a website.
fn links_to_website(file: &str) -> bool {
    file.lines()
        .filter_map(|line| line.split_once('='))
        .find(|(key, _)| key.trim().eq_ignore_ascii_case("url"))
        .is_some_and(|(_, address)| is_web_address(address))
}

/// A string property of the item, if it has one.
pub(crate) fn string_property(item: &IShellItem, key: &PROPERTYKEY) -> Option<String> {
    let item: IShellItem2 = windows_core::Interface::cast(item).ok()?;
    // SAFETY: `key` points to a valid PROPERTYKEY; the result is freed by `take_string`.
    unsafe { item.GetString(key) }.ok().and_then(take_string)
}

/// Whether the item's context menu (the one Explorer and Start show) has `verb`.
fn has_verb(item: &IShellItem, verb: &str) -> bool {
    // SAFETY: BHID_SFUIObject yields the item's IContextMenu; the menu is created
    // and destroyed here, and the verb buffer is a local array passed with its length.
    unsafe {
        let Ok(menu) = item.BindToHandler::<_, IContextMenu>(None, &BHID_SFUIObject) else { return false };
        let Ok(popup) = CreatePopupMenu() else { return false };
        const FIRST: u32 = 1;
        let mut found = false;
        if menu.QueryContextMenu(popup, 0, FIRST, 0x7FFF, CMF_NORMAL).is_ok() {
            let count = GetMenuItemCount(Some(popup));
            for position in 0..count.max(0) {
                let id = GetMenuItemID(popup, position);
                if id == u32::MAX || id < FIRST {
                    continue;
                }
                let mut buffer = [0u16; 64];
                let read = menu.GetCommandString(
                    (id - FIRST) as usize,
                    GCS_VERBW,
                    None,
                    PSTR(buffer.as_mut_ptr().cast()),
                    buffer.len() as u32,
                );
                if read.is_ok() {
                    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
                    if String::from_utf16_lossy(&buffer[..end]).eq_ignore_ascii_case(verb) {
                        found = true;
                        break;
                    }
                }
            }
        }
        let _ = DestroyMenu(popup);
        found
    }
}

/// The app's icon at `size`×`size` physical pixels, as the Start menu draws it.
pub fn app_icon(com: &ComApartment, id: &str, size: u32) -> Option<IconPixels> {
    let path = windows_core::HSTRING::from(format!("shell:AppsFolder\\{id}"));
    // SAFETY: a documented shell call; COM is initialised (`com`).
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&path, None) }.ok()?;
    item_icon(com, &item, size)
}

/// The icon of an app or a program.
pub(crate) fn item_icon(_com: &ComApartment, item: &IShellItem, size: u32) -> Option<IconPixels> {
    let factory: IShellItemImageFactory = windows_core::Interface::cast(item).ok()?;
    // SAFETY: documented shell calls; COM is initialised (`_com`). The bitmap
    // returned by GetImage is ours and is deleted below.
    unsafe {
        let side = size.clamp(16, 256) as i32;
        let bitmap = factory.GetImage(SIZE { cx: side, cy: side }, SIIGBF_ICONONLY | SIIGBF_RESIZETOFIT).ok()?;
        let pixels = bitmap_pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        pixels
    }
}

/// Copies a 32-bit bitmap into premultiplied RGBA, top row first. The shell's icon
/// bitmaps carry straight (not premultiplied) alpha; treating them as premultiplied
/// leaves a light fringe around every soft edge.
fn bitmap_pixels(bitmap: HBITMAP) -> Option<IconPixels> {
    let mut info = BITMAP::default();
    // SAFETY: `info` is a correctly sized BITMAP out-parameter.
    let written = unsafe {
        GetObjectW(bitmap.into(), std::mem::size_of::<BITMAP>() as i32, Some((&raw mut info).cast()))
    };
    if written == 0 || info.bmWidth <= 0 || info.bmHeight <= 0 {
        return None;
    }
    let (width, height) = (info.bmWidth, info.bmHeight);
    let mut header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // top-down rows
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0u8; (width * height * 4) as usize];
    // SAFETY: the buffer holds exactly `height` rows of `width` 32-bit pixels as
    // described by `header`; the screen DC is released right after.
    let lines = unsafe {
        let dc = GetDC(None);
        let lines =
            GetDIBits(dc, bitmap, 0, height as u32, Some(bgra.as_mut_ptr().cast()), &mut header, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        lines
    };
    if lines != height {
        return None;
    }
    // Some icons come without an alpha channel (all zero): treat them as opaque.
    let has_alpha = bgra.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        if has_alpha {
            premultiply(pixel);
        } else {
            pixel[3] = 255;
        }
    }
    Some(IconPixels { width: width as u32, height: height as u32, rgba: bgra })
}

/// Scales the colour of one straight-alpha RGBA pixel by its alpha, rounding.
fn premultiply(pixel: &mut [u8; 4]) {
    let alpha = u16::from(pixel[3]);
    for channel in &mut pixel[..3] {
        *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
    }
}

/// Converts and frees a string the shell allocated with CoTaskMemAlloc.
pub(crate) fn take_string(text: PWSTR) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: `text` is a NUL-terminated string from the shell, read once and
    // then freed exactly once.
    unsafe {
        let value = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        value
    }
}

#[cfg(test)]
mod tests {
    use super::{DOCUMENT_EXTENSIONS, file_extension, is_web_address, links_to_website, premultiply};

    #[test]
    fn only_websites_and_documents_are_left_out() {
        assert!(is_web_address("https://nodejs.org/"));
        assert!(is_web_address("HTTP://support.steampowered.com/"));
        assert!(!is_web_address("steam://rungameid/730"));
        assert!(links_to_website("[InternetShortcut]\r\nURL=http://go.microsoft.com/fwlink/?LinkId=529576\r\n"));
        assert!(!links_to_website("[InternetShortcut]\r\nURL=steam://rungameid/730\r\n"));
        assert!(!links_to_website(""));

        let is_document = |id: &str| file_extension(id).is_some_and(|e| DOCUMENT_EXTENSIONS.contains(&e.as_str()));
        assert!(is_document(r"{6D809377-6AF0-444B-8957-A3773F02200E}\7-Zip\7-zip.CHM"));
        assert!(is_document(r"C:\Tools\Read me.txt"));
        assert!(!is_document(r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\services.msc"));
        assert!(!is_document(r"C:\Tools\tool.exe"));
        assert!(!is_document(r"C:\Docs.html\tool"));
        assert!(!is_document("Vendor.Notes.md"));
        assert!(!is_document("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App"));
    }

    #[test]
    fn premultiplies_with_rounding() {
        let cases = [
            ([255, 255, 255, 255], [255, 255, 255, 255]),
            ([255, 255, 255, 0], [0, 0, 0, 0]),
            ([255, 128, 0, 128], [128, 64, 0, 128]),
            ([200, 100, 50, 51], [40, 20, 10, 51]),
        ];
        for (mut pixel, expected) in cases {
            premultiply(&mut pixel);
            assert_eq!(pixel, expected);
        }
    }
}
