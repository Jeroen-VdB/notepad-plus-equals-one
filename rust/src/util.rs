//! Small helpers shared by all modules: UTF-16 conversion, paths, Win32 glue.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub use windows_sys::w;

/// NUL terminated UTF-16 copy of `s`.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn wide_path(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// Length of a NUL terminated UTF-16 string.
///
/// # Safety
/// `p` must be null or point to a NUL terminated string.
pub unsafe fn wlen(p: *const u16) -> usize {
    if p.is_null() {
        return 0;
    }
    let mut n = 0;
    while *p.add(n) != 0 {
        n += 1;
    }
    n
}

/// # Safety
/// `p` must be null or point to a NUL terminated string.
pub unsafe fn from_wide_ptr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, wlen(p)))
}

/// # Safety
/// `p` must be null or point to a NUL terminated string.
pub unsafe fn path_from_wide_ptr(p: *const u16) -> PathBuf {
    if p.is_null() {
        return PathBuf::new();
    }
    PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(p, wlen(p))))
}

/// Converts a buffer that may contain a NUL terminator.
pub fn from_wide_buf(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[inline]
pub fn loword(v: usize) -> u32 {
    (v & 0xFFFF) as u32
}
#[inline]
pub fn hiword(v: usize) -> u32 {
    ((v >> 16) & 0xFFFF) as u32
}
#[inline]
pub fn x_lparam(l: isize) -> i32 {
    (l & 0xFFFF) as i16 as i32
}
#[inline]
pub fn y_lparam(l: isize) -> i32 {
    ((l >> 16) & 0xFFFF) as i16 as i32
}
#[inline]
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

/// Parses "RRGGBB" as used by the Notepad++ XML files into a COLORREF.
pub fn parse_hex_color(s: &str) -> Option<u32> {
    let v = u32::from_str_radix(s.trim(), 16).ok()?;
    Some(((v & 0xFF) << 16) | (v & 0xFF00) | ((v >> 16) & 0xFF))
}

pub fn client_rect(hwnd: HWND) -> RECT {
    let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe { GetClientRect(hwnd, &mut rc) };
    rc
}

pub fn pt_in_rect(rc: &RECT, x: i32, y: i32) -> bool {
    x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom
}

pub fn message_box(owner: HWND, text: &str, caption: &str, flags: u32) -> i32 {
    let t = wide(text);
    let c = wide(caption);
    unsafe { MessageBoxW(owner, t.as_ptr(), c.as_ptr(), flags) }
}

pub fn file_name_of(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Resolves `p` to an absolute path without touching the file system more
/// than necessary (no symlink resolution, unlike `fs::canonicalize`).
pub fn absolute_path(p: &Path) -> PathBuf {
    use windows_sys::Win32::Storage::FileSystem::GetFullPathNameW;
    let w = wide_path(p);
    let mut buf = vec![0u16; 512];
    loop {
        let n = unsafe {
            GetFullPathNameW(w.as_ptr(), buf.len() as u32, buf.as_mut_ptr(), std::ptr::null_mut())
        } as usize;
        if n == 0 {
            return p.to_path_buf();
        }
        if n < buf.len() {
            return PathBuf::from(OsString::from_wide(&buf[..n]));
        }
        buf.resize(n + 1, 0);
    }
}

/// Case-insensitive path comparison (Windows file names).
pub fn same_path(a: &Path, b: &Path) -> bool {
    let a = a.as_os_str().encode_wide();
    let b = b.as_os_str().encode_wide();
    a.map(lower16).eq(b.map(lower16))
}

fn lower16(c: u16) -> u16 {
    if c < 128 {
        (c as u8).to_ascii_lowercase() as u16
    } else {
        char::from_u32(c as u32)
            .and_then(|ch| {
                let mut l = ch.to_lowercase();
                let first = l.next()?;
                if l.next().is_none() && (first as u32) < 0x10000 {
                    Some(first as u16)
                } else {
                    None
                }
            })
            .unwrap_or(c)
    }
}

/// Monotonic time in milliseconds since an arbitrary origin.
pub fn now_ms() -> f64 {
    use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    let mut c = 0i64;
    let mut f = 0i64;
    unsafe {
        QueryPerformanceCounter(&mut c);
        QueryPerformanceFrequency(&mut f);
    }
    c as f64 * 1000.0 / f as f64
}

pub fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#x000A;"),
            '\r' => out.push_str("&#x000D;"),
            _ => out.push(c),
        }
    }
    out
}

/// Sets the clipboard to the given text. Returns false on failure.
pub fn set_clipboard_text(owner: HWND, text: &str) -> bool {
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::System::Memory::*;
    let w = wide(text);
    unsafe {
        if OpenClipboard(owner) == 0 {
            return false;
        }
        EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2);
        let mut ok = false;
        if !h.is_null() {
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                GlobalUnlock(h);
                ok = !SetClipboardData(13 /* CF_UNICODETEXT */, h).is_null();
            }
            if !ok {
                windows_sys::Win32::Foundation::GlobalFree(h);
            }
        }
        CloseClipboard();
        ok
    }
}
