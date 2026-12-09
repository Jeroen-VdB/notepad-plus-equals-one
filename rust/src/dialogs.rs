//! Dialogs: in-memory dialog templates, common file dialogs and the small
//! modal dialogs of the application (input box, preferences).

use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, SetBkColor, SetTextColor, HBRUSH, HDC};
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Controls::{CheckDlgButton, IsDlgButtonChecked, SetWindowTheme, BST_CHECKED, BST_UNCHECKED, EM_SETSEL};

/// Offset of the user pointer in a dialog's window words.
const DWLP_USER: usize = 2 * std::mem::size_of::<isize>();
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::app;
use crate::config::Settings;
use crate::theme;
use crate::util::{self, w};

// ---------------------------------------------------------------------------
// Dialog templates built in memory (no resource script needed)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub enum Ctl {
    Button = 0x80,
    Edit = 0x81,
    Static = 0x82,
    ComboBox = 0x85,
}

pub struct DlgBuilder {
    buf: Vec<u16>,
    count: u16,
}

impl DlgBuilder {
    /// `w`/`h` are in dialog units.
    pub fn new(title: &str, w: i16, h: i16) -> DlgBuilder {
        let style = DS_SETFONT as u32 | DS_MODALFRAME as u32 | DS_CENTER as u32 | WS_POPUP | WS_CAPTION | WS_SYSMENU;
        let mut buf: Vec<u16> = vec![style as u16, (style >> 16) as u16, 0, 0, 0, 0, 0, w as u16, h as u16, 0, 0];
        buf.extend(title.encode_utf16());
        buf.push(0);
        buf.push(9);
        buf.extend("Segoe UI".encode_utf16());
        buf.push(0);
        DlgBuilder { buf, count: 0 }
    }

    pub fn add(&mut self, class: Ctl, text: &str, id: u16, x: i16, y: i16, w: i16, h: i16, style: u32) -> &mut Self {
        if self.buf.len() % 2 != 0 {
            self.buf.push(0);
        }
        let style = style | WS_CHILD | WS_VISIBLE;
        self.buf.extend([style as u16, (style >> 16) as u16, 0, 0, x as u16, y as u16, w as u16, h as u16, id, 0xFFFF, class as u16]);
        self.buf.extend(text.encode_utf16());
        self.buf.push(0);
        self.buf.push(0);
        self.count += 1;
        self
    }

    pub fn label(&mut self, text: &str, x: i16, y: i16, w: i16) -> &mut Self {
        self.add(Ctl::Static, text, 0xFFFF, x, y, w, 9, 0)
    }

    pub fn edit(&mut self, id: u16, x: i16, y: i16, w: i16) -> &mut Self {
        self.add(Ctl::Edit, "", id, x, y, w, 13, WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32)
    }

    pub fn combo(&mut self, id: u16, x: i16, y: i16, w: i16) -> &mut Self {
        self.add(Ctl::ComboBox, "", id, x, y, w, 120, WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWN as u32 | CBS_AUTOHSCROLL as u32)
    }

    pub fn button(&mut self, text: &str, id: u16, x: i16, y: i16, w: i16) -> &mut Self {
        self.add(Ctl::Button, text, id, x, y, w, 14, WS_TABSTOP | BS_PUSHBUTTON as u32)
    }

    pub fn default_button(&mut self, text: &str, id: u16, x: i16, y: i16, w: i16) -> &mut Self {
        self.add(Ctl::Button, text, id, x, y, w, 14, WS_TABSTOP | BS_DEFPUSHBUTTON as u32)
    }

    pub fn checkbox(&mut self, text: &str, id: u16, x: i16, y: i16, w: i16) -> &mut Self {
        self.add(Ctl::Button, text, id, x, y, w, 10, WS_TABSTOP | BS_AUTOCHECKBOX as u32)
    }

    pub fn radio(&mut self, text: &str, id: u16, x: i16, y: i16, w: i16, first: bool) -> &mut Self {
        self.add(Ctl::Button, text, id, x, y, w, 10, BS_AUTORADIOBUTTON as u32 | if first { WS_GROUP | WS_TABSTOP } else { 0 })
    }

    pub fn group(&mut self, text: &str, x: i16, y: i16, w: i16, h: i16) -> &mut Self {
        self.add(Ctl::Button, text, 0xFFFF, x, y, w, h, BS_GROUPBOX as u32)
    }

    /// The finished template, DWORD aligned.
    fn template(&self) -> Vec<u32> {
        let mut b = self.buf.clone();
        b[4] = self.count;
        if b.len() % 2 != 0 {
            b.push(0);
        }
        b.chunks(2).map(|c| c[0] as u32 | (c[1] as u32) << 16).collect()
    }

    pub fn modal(&self, owner: HWND, proc: DLGPROC, param: isize) -> isize {
        let t = self.template();
        unsafe { DialogBoxIndirectParamW(app().hinst, t.as_ptr() as *const DLGTEMPLATE, owner, proc, param) }
    }

    pub fn modeless(&self, owner: HWND, proc: DLGPROC, param: isize) -> HWND {
        let t = self.template();
        unsafe { CreateDialogIndirectParamW(app().hinst, t.as_ptr() as *const DLGTEMPLATE, owner, proc, param) }
    }
}

// ---------------------------------------------------------------------------
// Dark mode for dialogs
// ---------------------------------------------------------------------------

fn cached_brush(slot: usize, colour: u32) -> HBRUSH {
    static mut BRUSHES: [(u32, HBRUSH); 2] = [(u32::MAX, std::ptr::null_mut()); 2];
    // Only touched from the UI thread.
    unsafe {
        let entry = &mut *std::ptr::addr_of_mut!(BRUSHES[slot]);
        if entry.0 != colour || entry.1.is_null() {
            if !entry.1.is_null() {
                windows_sys::Win32::Graphics::Gdi::DeleteObject(entry.1);
            }
            *entry = (colour, CreateSolidBrush(colour));
        }
        entry.1
    }
}

unsafe extern "system" fn theme_child(hwnd: HWND, lp: LPARAM) -> i32 {
    let dark = lp != 0;
    let mut class = [0u16; 16];
    let n = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) as usize;
    let class = util::from_wide_buf(&class[..n]).to_ascii_lowercase();
    if class == "button" {
        let kind = GetWindowLongW(hwnd, GWL_STYLE) as u32 & 0xF;
        let is_push = kind == BS_PUSHBUTTON as u32 || kind == BS_DEFPUSHBUTTON as u32;
        if !is_push && dark {
            // Themed check boxes ignore the text colour; the classic
            // renderer honours WM_CTLCOLORSTATIC.
            SetWindowTheme(hwnd, w!(""), w!(""));
            return 1;
        }
    }
    theme::set_window_dark(hwnd, dark);
    1
}

/// Call from WM_INITDIALOG.
pub fn init_dark(hdlg: HWND) {
    let p = app().palette.get();
    theme::apply_frame(hdlg, &p);
    unsafe { EnumChildWindows(hdlg, Some(theme_child), p.dark as LPARAM) };
}

/// Handles the WM_CTLCOLOR* family for dialogs in dark mode.
pub fn ctl_color(msg: u32, wp: WPARAM) -> Option<isize> {
    let p = app().palette.get();
    if !p.dark {
        return None;
    }
    match msg {
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => unsafe {
            SetTextColor(wp as HDC, p.text);
            SetBkColor(wp as HDC, p.chrome);
            Some(cached_brush(0, p.chrome) as isize)
        },
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => unsafe {
            SetTextColor(wp as HDC, p.text);
            SetBkColor(wp as HDC, p.chrome_hot);
            Some(cached_brush(1, p.chrome_hot) as isize)
        },
        _ => None,
    }
}

pub fn get_item_text(hdlg: HWND, id: i32) -> String {
    unsafe {
        let h = GetDlgItem(hdlg, id);
        let len = GetWindowTextLengthW(h) as usize;
        let mut buf = vec![0u16; len + 1];
        let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32) as usize;
        String::from_utf16_lossy(&buf[..n])
    }
}

pub fn set_item_text(hdlg: HWND, id: i32, text: &str) {
    let wt = util::wide(text);
    unsafe { SetDlgItemTextW(hdlg, id, wt.as_ptr()) };
}

pub fn is_checked(hdlg: HWND, id: i32) -> bool {
    unsafe { IsDlgButtonChecked(hdlg, id) == BST_CHECKED }
}

pub fn set_checked(hdlg: HWND, id: i32, on: bool) {
    unsafe { CheckDlgButton(hdlg, id, if on { BST_CHECKED } else { BST_UNCHECKED }) };
}

// ---------------------------------------------------------------------------
// Input box
// ---------------------------------------------------------------------------

struct InputState {
    text: String,
    ok: bool,
}

unsafe extern "system" fn input_proc(hdlg: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            SetWindowLongPtrW(hdlg, DWLP_USER as i32, lp);
            let st = &*(lp as *const InputState);
            set_item_text(hdlg, 100, &st.text);
            SendDlgItemMessageW(hdlg, 100, EM_SETSEL, 0, -1);
            init_dark(hdlg);
            1
        }
        WM_COMMAND => {
            let id = util::loword(wp) as i32;
            if id == IDOK || id == IDCANCEL {
                let st = &mut *(GetWindowLongPtrW(hdlg, DWLP_USER as i32) as *mut InputState);
                st.ok = id == IDOK;
                st.text = get_item_text(hdlg, 100);
                EndDialog(hdlg, 0);
                return 1;
            }
            0
        }
        _ => ctl_color(msg, wp).unwrap_or(0),
    }
}

/// Asks for one line of text. Returns None when cancelled.
pub fn input_box(owner: HWND, title: &str, prompt: &str, initial: &str) -> Option<String> {
    let mut d = DlgBuilder::new(title, 230, 62);
    d.label(prompt, 7, 7, 216).edit(100, 7, 20, 216).default_button("OK", IDOK as u16, 117, 41, 50).button("Cancel", IDCANCEL as u16, 173, 41, 50);
    let mut st = InputState { text: initial.to_string(), ok: false };
    d.modal(owner, Some(input_proc), &mut st as *mut InputState as isize);
    st.ok.then_some(st.text)
}

// ---------------------------------------------------------------------------
// Preferences
// ---------------------------------------------------------------------------

type Getter = fn(&Settings) -> bool;
type Setter = fn(&mut Settings, bool);

const PREFS: &[(&str, Getter, Setter)] = &[
    ("Remember the current session for next launch", |s| s.remember_session, |s, v| s.remember_session = v),
    ("Keep unsaved changes between sessions (snapshots)", |s| s.session_snapshot, |s, v| s.session_snapshot = v),
    ("Single instance (open files in the running window)", |s| s.single_instance, |s, v| s.single_instance = v),
    ("Detect file changes made by other programs", |s| s.detect_file_changes, |s, v| s.detect_file_changes = v),
    ("Replace tabs by spaces", |s| s.tabs_to_spaces, |s, v| s.tabs_to_spaces = v),
    ("Auto-indent", |s| s.auto_indent, |s, v| s.auto_indent = v),
    ("Auto-close brackets and quotes", |s| s.auto_close_brackets, |s, v| s.auto_close_brackets = v),
    ("Word completion while typing", |s| s.auto_complete, |s, v| s.auto_complete = v),
    ("Highlight other occurrences of the selected word", |s| s.smart_highlight, |s, v| s.smart_highlight = v),
    ("Highlight matching braces", |s| s.brace_match, |s, v| s.brace_match = v),
    ("Clickable links (double-click to open)", |s| s.clickable_links, |s, v| s.clickable_links = v),
    ("Show tab bar", |s| s.tab_bar, |s, v| s.tab_bar = v),
    ("Show status bar", |s| s.status_bar, |s, v| s.status_bar = v),
    ("Show menu bar", |s| s.menu_bar, |s, v| s.menu_bar = v),
    ("Use DirectWrite text rendering (needs restart)", |s| s.direct_write, |s, v| s.direct_write = v),
];

const ID_PREF_FIRST: i32 = 200;
const ID_PREF_TAB_SIZE: i32 = 300;
const ID_PREF_AC_FROM: i32 = 301;
const ID_PREF_PLUGIN_DIR: i32 = 302;

unsafe extern "system" fn prefs_proc(hdlg: HWND, msg: u32, wp: WPARAM, _lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            let s = app().settings.borrow();
            for (i, (_, get, _)) in PREFS.iter().enumerate() {
                set_checked(hdlg, ID_PREF_FIRST + i as i32, get(&s));
            }
            set_item_text(hdlg, ID_PREF_TAB_SIZE, &s.tab_size.to_string());
            set_item_text(hdlg, ID_PREF_AC_FROM, &s.auto_complete_from.to_string());
            set_item_text(hdlg, ID_PREF_PLUGIN_DIR, &s.extra_plugins_dir);
            drop(s);
            init_dark(hdlg);
            1
        }
        WM_COMMAND => {
            let id = util::loword(wp) as i32;
            if id == IDOK {
                let mut s = app().settings.borrow_mut();
                for (i, (_, _, set)) in PREFS.iter().enumerate() {
                    set(&mut s, is_checked(hdlg, ID_PREF_FIRST + i as i32));
                }
                if let Ok(n) = get_item_text(hdlg, ID_PREF_TAB_SIZE).trim().parse::<i32>() {
                    s.tab_size = n.clamp(1, 32);
                }
                if let Ok(n) = get_item_text(hdlg, ID_PREF_AC_FROM).trim().parse::<i32>() {
                    s.auto_complete_from = n.clamp(1, 9);
                }
                s.extra_plugins_dir = get_item_text(hdlg, ID_PREF_PLUGIN_DIR).trim().to_string();
            }
            if id == IDOK || id == IDCANCEL {
                EndDialog(hdlg, (id == IDOK) as isize);
                return 1;
            }
            0
        }
        _ => ctl_color(msg, wp).unwrap_or(0),
    }
}

/// Shows the preferences. Returns true when they were changed.
pub fn preferences(owner: HWND) -> bool {
    let rows = PREFS.len() as i16;
    let h = 14 + rows * 12 + 54 + 26;
    let mut d = DlgBuilder::new("Preferences", 260, h);
    let mut y = 8;
    for (i, (text, _, _)) in PREFS.iter().enumerate() {
        d.checkbox(text, (ID_PREF_FIRST + i as i32) as u16, 10, y, 240);
        y += 12;
    }
    y += 4;
    d.label("Tab size:", 10, y + 2, 120).edit(ID_PREF_TAB_SIZE as u16, 134, y, 30);
    y += 16;
    d.label("Word completion from character no.:", 10, y + 2, 122).edit(ID_PREF_AC_FROM as u16, 134, y, 30);
    y += 16;
    d.label("Additional plugins folder:", 10, y + 2, 122).edit(ID_PREF_PLUGIN_DIR as u16, 134, y, 116);
    y += 22;
    d.default_button("OK", IDOK as u16, 144, y, 50).button("Cancel", IDCANCEL as u16, 200, y, 50);
    d.modal(owner, Some(prefs_proc), 0) == 1
}

// ---------------------------------------------------------------------------
// File dialogs and shell helpers
// ---------------------------------------------------------------------------

const ALL_FILTER: &str = "All types (*.*)\0*.*\0Text files (*.txt)\0*.txt\0\0";

fn ofn(owner: HWND, file: &mut [u16], filter: &[u16], title: &[u16], dir: &[u16], flags: u32) -> OPENFILENAMEW {
    let mut o: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    o.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    o.hwndOwner = owner;
    o.lpstrFilter = filter.as_ptr();
    o.lpstrFile = file.as_mut_ptr();
    o.nMaxFile = file.len() as u32;
    o.lpstrTitle = title.as_ptr();
    if dir.len() > 1 {
        o.lpstrInitialDir = dir.as_ptr();
    }
    o.Flags = flags;
    o
}

fn current_dir_hint() -> Vec<u16> {
    let a = app();
    let dir = a.buf(a.current_id(), |b| b.path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf()))).flatten();
    match dir {
        Some(d) if d.is_dir() => util::wide_path(&d),
        _ => vec![0],
    }
}

/// File > Open: any number of files.
pub fn open_files_dialog(owner: HWND) -> Vec<PathBuf> {
    let mut file = vec![0u16; 64 * 1024];
    let filter: Vec<u16> = ALL_FILTER.encode_utf16().collect();
    let title = util::wide("Open");
    let dir = current_dir_hint();
    let mut o = ofn(owner, &mut file, &filter, &title, &dir, OFN_EXPLORER | OFN_ALLOWMULTISELECT | OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR);
    if unsafe { GetOpenFileNameW(&mut o) } == 0 {
        return Vec::new();
    }
    // Either one full path, or a directory followed by file names.
    let mut parts: Vec<String> = Vec::new();
    let mut start = 0;
    for i in 0..file.len() {
        if file[i] == 0 {
            if i == start {
                break;
            }
            parts.push(String::from_utf16_lossy(&file[start..i]));
            start = i + 1;
        }
    }
    match parts.len() {
        0 => Vec::new(),
        1 => vec![PathBuf::from(&parts[0])],
        _ => parts[1..].iter().map(|n| Path::new(&parts[0]).join(n)).collect(),
    }
}

/// Picks one existing file. `filter` uses the "name\0pattern\0\0" format.
pub fn open_file_dialog(owner: HWND, title: &str, filter: &str) -> Option<PathBuf> {
    let mut file = vec![0u16; 4096];
    let filter: Vec<u16> = filter.encode_utf16().collect();
    let title = util::wide(title);
    let mut o = ofn(owner, &mut file, &filter, &title, &[0], OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR);
    if unsafe { GetOpenFileNameW(&mut o) } == 0 {
        return None;
    }
    Some(unsafe { util::path_from_wide_ptr(file.as_ptr()) })
}

pub fn save_file_dialog(owner: HWND, initial: &Path, title: &str) -> Option<PathBuf> {
    save_file_dialog_filter(owner, initial, title, ALL_FILTER)
}

pub fn save_file_dialog_filter(owner: HWND, initial: &Path, title: &str, filter: &str) -> Option<PathBuf> {
    let mut file = vec![0u16; 4096];
    let name = util::wide(&util::file_name_of(initial));
    file[..name.len().min(4000)].copy_from_slice(&name[..name.len().min(4000)]);
    let filter: Vec<u16> = filter.encode_utf16().collect();
    let title = util::wide(title);
    let dir = match initial.parent() {
        Some(d) if d.is_dir() => util::wide_path(d),
        _ => current_dir_hint(),
    };
    let mut o = ofn(owner, &mut file, &filter, &title, &dir, OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_HIDEREADONLY | OFN_NOCHANGEDIR);
    if unsafe { GetSaveFileNameW(&mut o) } == 0 {
        return None;
    }
    Some(unsafe { util::path_from_wide_ptr(file.as_ptr()) })
}

pub fn pick_folder(owner: HWND, title: &str) -> Option<PathBuf> {
    let title = util::wide(title);
    let mut bi: BROWSEINFOW = unsafe { std::mem::zeroed() };
    bi.hwndOwner = owner;
    bi.lpszTitle = title.as_ptr();
    bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
    unsafe {
        let pidl = SHBrowseForFolderW(&bi);
        if pidl.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let ok = SHGetPathFromIDListW(pidl, buf.as_mut_ptr());
        windows_sys::Win32::System::Com::CoTaskMemFree(pidl as *const _);
        (ok != 0).then(|| util::path_from_wide_ptr(buf.as_ptr()))
    }
}

pub fn move_to_recycle_bin(owner: HWND, path: &Path) -> bool {
    // The source list is double-null terminated.
    let mut from = util::wide_path(path);
    from.push(0);
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.hwnd = owner;
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT) as u16;
    unsafe { SHFileOperationW(&mut op) == 0 && op.fAnyOperationsAborted == 0 }
}

/// Opens a document, URL or program through the shell.
pub fn shell_open(target: &str, params: Option<&str>) -> bool {
    shell_open_in(target, params, None)
}

pub fn shell_open_in(target: &str, params: Option<&str>, dir: Option<&Path>) -> bool {
    let t = util::wide(target);
    let p = params.map(util::wide);
    let d = dir.map(util::wide_path);
    unsafe {
        let r = ShellExecuteW(
            app().hwnd(),
            w!("open"),
            t.as_ptr(),
            p.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            d.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            SW_SHOWNORMAL,
        );
        r as isize > 32
    }
}
