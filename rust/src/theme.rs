//! UI theme: light/dark palette for the custom drawn chrome and the
//! (partly undocumented) Windows dark mode switches for native parts.

use std::cell::Cell;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmGetColorizationColor, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::Controls::SetWindowTheme;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::config::DarkMode;
use crate::util::{rgb, w};

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// Background of menu bar, tab bar, status bar and panels.
    pub chrome: u32,
    pub chrome_hot: u32,
    pub chrome_pressed: u32,
    /// Background of the selected tab (set to the editor background).
    pub tab_active: u32,
    pub text: u32,
    pub text_dim: u32,
    pub border: u32,
    pub accent: u32,
    pub close_hot: u32,
}

impl Palette {
    pub fn new(dark: bool) -> Palette {
        let accent = system_accent();
        if dark {
            Palette {
                dark,
                chrome: rgb(0x2B, 0x2B, 0x2B),
                chrome_hot: rgb(0x3A, 0x3A, 0x3A),
                chrome_pressed: rgb(0x45, 0x45, 0x45),
                tab_active: rgb(0x1E, 0x1E, 0x1E),
                text: rgb(0xE6, 0xE6, 0xE6),
                text_dim: rgb(0xA0, 0xA0, 0xA0),
                border: rgb(0x1A, 0x1A, 0x1A),
                accent,
                close_hot: rgb(0xC4, 0x2B, 0x1C),
            }
        } else {
            Palette {
                dark,
                chrome: rgb(0xF3, 0xF3, 0xF3),
                chrome_hot: rgb(0xE5, 0xE5, 0xE5),
                chrome_pressed: rgb(0xD8, 0xD8, 0xD8),
                tab_active: rgb(0xFF, 0xFF, 0xFF),
                text: rgb(0x1F, 0x1F, 0x1F),
                text_dim: rgb(0x6B, 0x6B, 0x6B),
                border: rgb(0xDA, 0xDA, 0xDA),
                accent,
                close_hot: rgb(0xC4, 0x2B, 0x1C),
            }
        }
    }
}

/// Colours handed to plugins by NPPM_GETDARKMODECOLORS (`NppDarkMode::Colors`).
#[repr(C)]
pub struct NppDarkColors {
    pub background: u32,
    pub softer_background: u32,
    pub hot_background: u32,
    pub pure_background: u32,
    pub error_background: u32,
    pub text: u32,
    pub darker_text: u32,
    pub disabled_text: u32,
    pub link_text: u32,
    pub edge: u32,
    pub hot_edge: u32,
    pub disabled_edge: u32,
}

pub fn npp_dark_colors() -> NppDarkColors {
    NppDarkColors {
        background: rgb(0x20, 0x20, 0x20),
        softer_background: rgb(0x2B, 0x2B, 0x2B),
        hot_background: rgb(0x40, 0x40, 0x40),
        pure_background: rgb(0x1E, 0x1E, 0x1E),
        error_background: rgb(0xB0, 0x00, 0x00),
        text: rgb(0xE0, 0xE0, 0xE0),
        darker_text: rgb(0xC0, 0xC0, 0xC0),
        disabled_text: rgb(0x80, 0x80, 0x80),
        link_text: rgb(0xFF, 0xFF, 0x00),
        edge: rgb(0x64, 0x64, 0x64),
        hot_edge: rgb(0x9B, 0x9B, 0x9B),
        disabled_edge: rgb(0x48, 0x48, 0x48),
    }
}

pub fn system_uses_dark() -> bool {
    let mut value: u32 = 1;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut value as *mut u32 as *mut _,
            &mut size,
        )
    };
    r == 0 && value == 0
}

pub fn resolve_dark(mode: DarkMode) -> bool {
    match mode {
        DarkMode::Dark => true,
        DarkMode::Light => false,
        DarkMode::Auto => system_uses_dark(),
    }
}

fn system_accent() -> u32 {
    let mut argb = 0u32;
    let mut opaque = 0i32;
    if unsafe { DwmGetColorizationColor(&mut argb, &mut opaque) } == 0 && argb != 0 {
        rgb((argb >> 16) as u8, (argb >> 8) as u8, argb as u8)
    } else {
        rgb(0x00, 0x78, 0xD4)
    }
}

// --- undocumented uxtheme dark mode entry points (Windows 10 1809+) --------

type FnSetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
type FnAllowDarkModeForWindow = unsafe extern "system" fn(HWND, i32) -> i32;
type FnVoid = unsafe extern "system" fn();

struct UxDark {
    set_app_mode: Option<FnSetPreferredAppMode>,
    allow_window: Option<FnAllowDarkModeForWindow>,
    flush_menu: Option<FnVoid>,
    refresh_policy: Option<FnVoid>,
}

thread_local! {
    static UX: Cell<Option<&'static UxDark>> = const { Cell::new(None) };
}

fn ux() -> &'static UxDark {
    UX.with(|c| {
        if let Some(u) = c.get() {
            return u;
        }
        let mut u = UxDark { set_app_mode: None, allow_window: None, flush_menu: None, refresh_policy: None };
        unsafe {
            let mut h = GetModuleHandleW(w!("uxtheme.dll"));
            if h.is_null() {
                h = LoadLibraryW(w!("uxtheme.dll"));
            }
            // The ordinals only have this meaning on Windows 10 1903 and
            // later; older systems (and Wine) simply do not get dark menus.
            if !h.is_null() && windows_build() >= 18362 {
                let ord = |n: usize| GetProcAddress(h, n as *const u8);
                u.set_app_mode = std::mem::transmute::<_, Option<FnSetPreferredAppMode>>(ord(135));
                u.allow_window = std::mem::transmute::<_, Option<FnAllowDarkModeForWindow>>(ord(133));
                u.flush_menu = std::mem::transmute::<_, Option<FnVoid>>(ord(136));
                u.refresh_policy = std::mem::transmute::<_, Option<FnVoid>>(ord(104));
            }
        }
        let leaked: &'static UxDark = Box::leak(Box::new(u));
        c.set(Some(leaked));
        leaked
    })
}

#[repr(C)]
struct OsVersionInfo {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
    csd: [u16; 128],
}

#[link(name = "ntdll")]
extern "system" {
    fn RtlGetVersion(info: *mut OsVersionInfo) -> i32;
}

/// (major, minor, build) of the running Windows version.
pub fn windows_version() -> (u32, u32, u32) {
    let mut v: OsVersionInfo = unsafe { std::mem::zeroed() };
    v.size = std::mem::size_of::<OsVersionInfo>() as u32;
    unsafe { RtlGetVersion(&mut v) };
    (v.major, v.minor, v.build)
}

pub fn windows_build() -> u32 {
    windows_version().2
}

/// Switches the process wide preference used by menus, scroll bars etc.
pub fn set_app_dark(dark: bool) {
    let u = ux();
    unsafe {
        if let Some(f) = u.set_app_mode {
            // 2 = ForceDark, 3 = ForceLight
            f(if dark { 2 } else { 3 });
        }
        if let Some(f) = u.refresh_policy {
            f();
        }
        if let Some(f) = u.flush_menu {
            f();
        }
    }
}

/// Dark scroll bars / common control visuals for one window.
pub fn set_window_dark(hwnd: HWND, dark: bool) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        if let Some(f) = ux().allow_window {
            f(hwnd, dark as i32);
        }
        SetWindowTheme(hwnd, if dark { w!("DarkMode_Explorer") } else { w!("Explorer") }, std::ptr::null());
    }
}

/// Title bar colours of a top level window.
pub fn apply_frame(hwnd: HWND, p: &Palette) {
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;
    unsafe {
        let dark = p.dark as i32;
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const i32 as *const _, 4);
        // Windows 11: let the caption blend into the menu / tab bar.
        DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &p.chrome as *const u32 as *const _, 4);
        DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, &p.text as *const u32 as *const _, 4);
        DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &p.border as *const u32 as *const _, 4);
    }
}

// --- dark menu bar ----------------------------------------------------------

const WM_UAHDRAWMENU: u32 = 0x0091;
const WM_UAHDRAWMENUITEM: u32 = 0x0092;

#[repr(C)]
struct UahMenu {
    hmenu: HMENU,
    hdc: HDC,
    flags: u32,
}

#[repr(C)]
struct UahMenuItem {
    position: i32,
    metrics: [u32; 8],
    popup_metrics: [u32; 5],
}

#[repr(C)]
struct UahDrawMenuItem {
    dis: windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT,
    um: UahMenu,
    umi: UahMenuItem,
}

fn fill(hdc: HDC, rc: &RECT, color: u32) {
    unsafe {
        let b = CreateSolidBrush(color);
        FillRect(hdc, rc, b);
        DeleteObject(b);
    }
}

/// Custom drawing of the menu bar so it follows the palette. Returns
/// `Some(result)` when the message was handled.
pub fn handle_menu_bar_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, p: &Palette) -> Option<LRESULT> {
    unsafe {
        match msg {
            WM_UAHDRAWMENU => {
                let um = &*(lp as *const UahMenu);
                let mut mbi: MENUBARINFO = std::mem::zeroed();
                mbi.cbSize = std::mem::size_of::<MENUBARINFO>() as u32;
                if GetMenuBarInfo(hwnd, OBJID_MENU, 0, &mut mbi) == 0 {
                    return None;
                }
                let mut wr: RECT = std::mem::zeroed();
                GetWindowRect(hwnd, &mut wr);
                let mut rc = mbi.rcBar;
                OffsetRect(&mut rc, -wr.left, -wr.top);
                rc.top -= 1;
                fill(um.hdc, &rc, p.chrome);
                Some(0)
            }
            WM_UAHDRAWMENUITEM => {
                let item = &*(lp as *const UahDrawMenuItem);
                let mut text = [0u16; 256];
                let mut mii: MENUITEMINFOW = std::mem::zeroed();
                mii.cbSize = std::mem::size_of::<MENUITEMINFOW>() as u32;
                mii.fMask = MIIM_STRING;
                mii.dwTypeData = text.as_mut_ptr();
                mii.cch = text.len() as u32 - 1;
                GetMenuItemInfoW(item.um.hmenu, item.umi.position as u32, 1, &mut mii);

                let state = item.dis.itemState;
                const ODS_SELECTED: u32 = 0x0001;
                const ODS_GRAYED: u32 = 0x0002;
                const ODS_DISABLED: u32 = 0x0004;
                const ODS_HOTLIGHT: u32 = 0x0040;
                const ODS_INACTIVE: u32 = 0x0080;
                const ODS_NOACCEL: u32 = 0x0100;
                let bg = if state & ODS_SELECTED != 0 {
                    p.chrome_pressed
                } else if state & ODS_HOTLIGHT != 0 {
                    p.chrome_hot
                } else {
                    p.chrome
                };
                let fg = if state & (ODS_GRAYED | ODS_DISABLED | ODS_INACTIVE) != 0 { p.text_dim } else { p.text };
                let hdc = item.um.hdc;
                let mut rc = item.dis.rcItem;
                fill(hdc, &rc, bg);
                SetBkMode(hdc, TRANSPARENT as _);
                SetTextColor(hdc, fg);
                let mut flags = DT_CENTER | DT_SINGLELINE | DT_VCENTER;
                if state & ODS_NOACCEL != 0 {
                    flags |= DT_HIDEPREFIX;
                }
                DrawTextW(hdc, text.as_ptr(), mii.cch as i32, &mut rc, flags);
                Some(0)
            }
            WM_NCPAINT | WM_NCACTIVATE => {
                // Let the system paint first, then cover the light line it
                // draws between the menu bar and the client area.
                let r = DefWindowProcW(hwnd, msg, wp, lp);
                let mut mbi: MENUBARINFO = std::mem::zeroed();
                mbi.cbSize = std::mem::size_of::<MENUBARINFO>() as u32;
                if GetMenuBarInfo(hwnd, OBJID_MENU, 0, &mut mbi) != 0 {
                    let mut cr: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut cr);
                    MapWindowPoints(hwnd, std::ptr::null_mut(), &mut cr as *mut RECT as *mut _, 2);
                    let mut wr: RECT = std::mem::zeroed();
                    GetWindowRect(hwnd, &mut wr);
                    OffsetRect(&mut cr, -wr.left, -wr.top);
                    let line = RECT { left: cr.left, top: cr.top - 1, right: cr.right, bottom: cr.top };
                    let hdc = GetWindowDC(hwnd);
                    fill(hdc, &line, p.chrome);
                    ReleaseDC(hwnd, hdc);
                }
                Some(r)
            }
            _ => None,
        }
    }
}

// --- fonts ------------------------------------------------------------------

/// Creates the UI font (the system message font) for the given DPI.
pub fn create_ui_font(dpi: u32, bold: bool) -> HFONT {
    use windows_sys::Win32::UI::HiDpi::SystemParametersInfoForDpi;
    unsafe {
        let mut ncm: NONCLIENTMETRICSW = std::mem::zeroed();
        ncm.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
        let ok = SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS, ncm.cbSize, &mut ncm as *mut _ as *mut _, 0, dpi);
        if ok == 0 {
            SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, ncm.cbSize, &mut ncm as *mut _ as *mut _, 0);
        }
        let mut lf = ncm.lfMessageFont;
        if lf.lfHeight == 0 {
            lf.lfHeight = -((9 * dpi as i32 + 36) / 72);
        }
        if bold {
            lf.lfWeight = 600;
        }
        lf.lfQuality = 5; // CLEARTYPE_QUALITY
        CreateFontIndirectW(&lf)
    }
}
