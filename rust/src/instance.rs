//! Single instance support: a second process hands its command line to the
//! running one and exits.
//!
//! The main window keeps the class name of the original program (plugins
//! look for it), so our own windows are recognised by a window property.

use std::path::PathBuf;

use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::{app, CmdLine, MAIN_CLASS};
use crate::util::{self, w};

const PROP: *const u16 = w!("NppEqualsOne.Main");
const COPYDATA_OPEN: usize = 0x4E50_3D31;

pub fn mark_window(hwnd: HWND) {
    unsafe { SetPropW(hwnd, PROP, 1 as _) };
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lp: LPARAM) -> BOOL {
    let mut class = [0u16; 32];
    let n = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) as usize;
    if util::from_wide_buf(&class[..n]) == "Notepad++" && !GetPropW(hwnd, PROP).is_null() {
        *(lp as *mut HWND) = hwnd;
        return 0;
    }
    1
}

fn find_running() -> HWND {
    let mut found: HWND = std::ptr::null_mut();
    unsafe {
        // Cheap test first: no window of the class, no enumeration.
        if FindWindowW(MAIN_CLASS, std::ptr::null()).is_null() {
            return found;
        }
        EnumWindows(Some(enum_proc), &mut found as *mut HWND as LPARAM);
    }
    found
}

/// Returns true when another instance took over.
pub fn forward_to_running_instance(cmd: &CmdLine) -> bool {
    let target = find_running();
    if target.is_null() {
        return false;
    }
    let mut text = String::new();
    for f in &cmd.files {
        text.push_str(&format!("F|{}\n", util::absolute_path(f).display()));
    }
    if let Some(n) = cmd.line {
        text.push_str(&format!("N|{n}\n"));
    }
    if let Some(c) = cmd.column {
        text.push_str(&format!("C|{c}\n"));
    }
    if cmd.read_only {
        text.push_str("R|1\n");
    }
    if let Some(l) = &cmd.lang {
        text.push_str(&format!("L|{l}\n"));
    }
    let data = util::wide(&text);
    let cds = COPYDATASTRUCT { dwData: COPYDATA_OPEN, cbData: (data.len() * 2) as u32, lpData: data.as_ptr() as *mut _ };
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(target, &mut pid);
        AllowSetForegroundWindow(pid);
        let mut result = 0usize;
        let ok = SendMessageTimeoutW(target, WM_COPYDATA, 0, &cds as *const _ as LPARAM, SMTO_ABORTIFHUNG, 10_000, &mut result);
        // A hung instance cannot take the files: start normally instead.
        ok != 0 && result == 1
    }
}

pub fn on_copy_data(lp: LPARAM) {
    let a = app();
    let cds = unsafe { &*(lp as *const COPYDATASTRUCT) };
    if cds.dwData != COPYDATA_OPEN || cds.lpData.is_null() {
        return;
    }
    let chars = unsafe { std::slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2) };
    let text = util::from_wide_buf(chars);
    let mut files: Vec<PathBuf> = Vec::new();
    let (mut line, mut column, mut ro, mut lang) = (None, None, false, None);
    for rec in text.lines() {
        match rec.split_once('|') {
            Some(("F", p)) => files.push(PathBuf::from(p)),
            Some(("N", v)) => line = v.parse().ok(),
            Some(("C", v)) => column = v.parse().ok(),
            Some(("R", _)) => ro = true,
            Some(("L", v)) => lang = Some(v.to_string()),
            _ => {}
        }
    }
    unsafe {
        let hwnd = a.hwnd();
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
    for f in files {
        if let Some(id) = a.open_path(&f, a.active_view.get(), true) {
            crate::commands::apply_open_options(id, line, column, ro, lang.as_deref());
        }
    }
}
