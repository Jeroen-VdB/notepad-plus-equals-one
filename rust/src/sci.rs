//! Thin wrapper around a Scintilla window.
//!
//! Messages are sent through Scintilla's direct function pointer, which
//! bypasses the window message queue and is the fastest way to drive it.

use std::ffi::{c_char, c_void, CString};

use windows_sys::Win32::Foundation::{HINSTANCE, HWND};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[allow(dead_code, non_upper_case_globals)]
mod consts {
    include!(concat!(env!("OUT_DIR"), "/sci_consts.rs"));
}
pub use consts::*;

extern "C" {
    fn Scintilla_RegisterClasses(hinstance: *mut c_void) -> i32;
}
extern "system" {
    /// Lexilla: creates a lexer instance (an `ILexer5*`) by lexer name.
    fn CreateLexer(name: *const c_char) -> *mut c_void;
}

type DirectFn = unsafe extern "C" fn(isize, u32, usize, isize) -> isize;

/// Registers the "Scintilla" window class. Must be called once.
pub fn register(hinst: HINSTANCE) -> bool {
    unsafe { Scintilla_RegisterClasses(hinst) != 0 }
}

pub fn create_lexer(name: &str) -> isize {
    let c = CString::new(name).unwrap_or_default();
    unsafe { CreateLexer(c.as_ptr()) as isize }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SciNotifyHeader {
    pub hwnd_from: HWND,
    pub id_from: usize,
    pub code: u32,
}

/// `SCNotification` from Scintilla.h. Also used for the NPPN_* notifications
/// sent to plugins.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SCNotification {
    pub nmhdr: SciNotifyHeader,
    pub position: isize,
    pub ch: i32,
    pub modifiers: i32,
    pub modification_type: i32,
    pub text: *const c_char,
    pub length: isize,
    pub lines_added: isize,
    pub message: i32,
    pub wparam: usize,
    pub lparam: isize,
    pub line: isize,
    pub fold_level_now: i32,
    pub fold_level_prev: i32,
    pub margin: i32,
    pub list_type: i32,
    pub x: i32,
    pub y: i32,
    pub token: i32,
    pub annotation_lines_added: isize,
    pub updated: i32,
    pub list_completion_method: i32,
    pub character_source: i32,
}

impl SCNotification {
    pub fn new(hwnd_from: HWND, id_from: usize, code: u32) -> Self {
        let mut n: SCNotification = unsafe { std::mem::zeroed() };
        n.nmhdr = SciNotifyHeader { hwnd_from, id_from, code };
        n
    }
}

#[repr(C)]
pub struct SciTextToFind {
    pub cp_min: isize,
    pub cp_max: isize,
    pub text: *const c_char,
    pub found_min: isize,
    pub found_max: isize,
}

#[derive(Clone, Copy)]
pub struct Sci {
    pub hwnd: HWND,
    func: Option<DirectFn>,
    ptr: isize,
}

impl Sci {
    pub const NULL: Sci = Sci { hwnd: std::ptr::null_mut(), func: None, ptr: 0 };

    pub fn create(parent: HWND, hinst: HINSTANCE, id: isize, visible: bool) -> Sci {
        let style = WS_CHILD | WS_CLIPCHILDREN | WS_VSCROLL | WS_HSCROLL | if visible { WS_VISIBLE } else { 0 };
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                crate::util::w!("Scintilla"),
                crate::util::w!(""),
                style,
                0,
                0,
                0,
                0,
                parent,
                id as _,
                hinst,
                std::ptr::null(),
            )
        };
        Sci::from_hwnd(hwnd)
    }

    pub fn from_hwnd(hwnd: HWND) -> Sci {
        if hwnd.is_null() {
            return Sci::NULL;
        }
        unsafe {
            let f = SendMessageW(hwnd, SCI_GETDIRECTFUNCTION, 0, 0);
            let ptr = SendMessageW(hwnd, SCI_GETDIRECTPOINTER, 0, 0);
            Sci { hwnd, func: std::mem::transmute::<isize, Option<DirectFn>>(f), ptr }
        }
    }

    pub fn is_null(&self) -> bool {
        self.hwnd.is_null()
    }

    #[inline]
    pub fn call(&self, msg: u32, w: usize, l: isize) -> isize {
        match self.func {
            Some(f) => unsafe { f(self.ptr, msg, w, l) },
            None => 0,
        }
    }

    /// Sends a message whose lParam is a NUL terminated byte string.
    pub fn call_str(&self, msg: u32, w: usize, s: &str) -> isize {
        let c = CString::new(s.replace('\0', "")).unwrap_or_default();
        self.call(msg, w, c.as_ptr() as isize)
    }

    pub fn set_property(&self, key: &str, value: &str) {
        let k = CString::new(key).unwrap_or_default();
        let v = CString::new(value).unwrap_or_default();
        self.call(SCI_SETPROPERTY, k.as_ptr() as usize, v.as_ptr() as isize);
    }

    pub fn len(&self) -> usize {
        self.call(SCI_GETLENGTH, 0, 0) as usize
    }

    pub fn current_pos(&self) -> isize {
        self.call(SCI_GETCURRENTPOS, 0, 0)
    }

    pub fn line_from_pos(&self, pos: isize) -> isize {
        self.call(SCI_LINEFROMPOSITION, pos as usize, 0)
    }

    pub fn line_count(&self) -> isize {
        self.call(SCI_GETLINECOUNT, 0, 0)
    }

    pub fn line_start(&self, line: isize) -> isize {
        self.call(SCI_POSITIONFROMLINE, line as usize, 0)
    }

    pub fn line_end(&self, line: isize) -> isize {
        self.call(SCI_GETLINEENDPOSITION, line as usize, 0)
    }

    pub fn sel_start(&self) -> isize {
        self.call(SCI_GETSELECTIONSTART, 0, 0)
    }

    pub fn sel_end(&self) -> isize {
        self.call(SCI_GETSELECTIONEND, 0, 0)
    }

    /// Document bytes in `[start, end)` (in the document's encoding, UTF-8
    /// for everything this application loads).
    pub fn text_range(&self, start: isize, end: isize) -> Vec<u8> {
        let len = self.len() as isize;
        let start = start.clamp(0, len);
        let end = end.clamp(start, len);
        if end == start {
            return Vec::new();
        }
        let p = self.call(SCI_GETRANGEPOINTER, start as usize, end - start) as *const u8;
        if p.is_null() {
            return Vec::new();
        }
        unsafe { std::slice::from_raw_parts(p, (end - start) as usize).to_vec() }
    }

    pub fn text_range_string(&self, start: isize, end: isize) -> String {
        String::from_utf8_lossy(&self.text_range(start, end)).into_owned()
    }

    pub fn line_text(&self, line: isize) -> String {
        self.text_range_string(self.line_start(line), self.line_end(line))
    }

    /// Replaces `[start, end)` with `text` using the target API (does not
    /// touch the selection). Returns the length of the inserted text.
    pub fn replace_range(&self, start: isize, end: isize, text: &[u8]) -> isize {
        self.call(SCI_SETTARGETRANGE, start as usize, end);
        self.call(SCI_REPLACETARGET, text.len(), text.as_ptr() as isize)
    }

    pub fn focus(&self) {
        unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(self.hwnd) };
    }
}
