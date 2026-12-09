//! Searching: the Find / Replace dialog, the incremental search bar, Find in
//! Files and the search results panel.
//!
//! All matching is done by Scintilla's search (which uses the Boost based
//! regular expression engine of the original program), so search syntax and
//! results are identical.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::UI::Controls::{CheckRadioButton, EM_SETSEL};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SetActiveWindow, GetFocus, GetKeyState, SetFocus, VK_ESCAPE, VK_F3, VK_RETURN, VK_SHIFT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::app;
use crate::config::push_history;
use crate::dialogs::{self, DlgBuilder};
use crate::docking;
use crate::editor::MARK_BOOKMARK;
use crate::encoding;
use crate::sci::*;
use crate::util::{self, w};

/// Search flag of the Boost regex integration: "." matches line ends.
const SCFIND_REGEXP_DOTMATCHESNL: u32 = 0x1000_0000;
const MAX_HITS: usize = 200_000;

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Find,
    Replace,
    FindInFiles,
    Mark,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Normal,
    Extended,
    Regex,
}

#[derive(Clone)]
pub struct Options {
    pub text: String,
    pub replace: String,
    pub match_case: bool,
    pub whole_word: bool,
    pub wrap: bool,
    pub backward: bool,
    pub mode: Mode,
    pub dot_newline: bool,
    pub bookmark: bool,
    pub directory: String,
    pub filters: String,
    pub recurse: bool,
}

struct Hit {
    path: Option<PathBuf>,
    buffer: usize,
    line: isize,
    start: isize,
    end: isize,
}

pub struct FindState {
    dlg: Cell<HWND>,
    bar: Cell<HWND>,
    bar_edit: Cell<HWND>,
    bar_visible: Cell<bool>,
    bar_failed: Cell<bool>,
    pub opts: RefCell<Options>,
    results: Cell<Sci>,
    /// One entry per line of the results panel.
    hits: RefCell<Vec<Option<Hit>>>,
}

impl FindState {
    pub fn new() -> FindState {
        FindState {
            dlg: Cell::new(std::ptr::null_mut()),
            bar: Cell::new(std::ptr::null_mut()),
            bar_edit: Cell::new(std::ptr::null_mut()),
            bar_visible: Cell::new(false),
            bar_failed: Cell::new(false),
            opts: RefCell::new(Options {
                text: String::new(),
                replace: String::new(),
                match_case: false,
                whole_word: false,
                wrap: true,
                backward: false,
                mode: Mode::Normal,
                dot_newline: false,
                bookmark: false,
                directory: String::new(),
                filters: "*.*".into(),
                recurse: true,
            }),
            results: Cell::new(Sci::NULL),
            hits: RefCell::new(Vec::new()),
        }
    }

    pub fn bar_height(&self) -> i32 {
        if self.bar_visible.get() {
            app().scale(30)
        } else {
            0
        }
    }

    pub fn bar_hwnd(&self) -> HWND {
        self.bar.get()
    }
}

// ---------------------------------------------------------------------------
// Search primitives
// ---------------------------------------------------------------------------

struct Query {
    bytes: Vec<u8>,
    flags: u32,
    regex: bool,
}

/// Converts the escape sequences of the "Extended" search mode.
pub fn extended_to_bytes(text: &str) -> Vec<u8> {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    let num = |digits: &[u8], radix: u32| std::str::from_utf8(digits).ok().and_then(|s| u32::from_str_radix(s, radix).ok());
    while i < b.len() {
        if b[i] != b'\\' || i + 1 >= b.len() {
            out.push(b[i]);
            i += 1;
            continue;
        }
        let c = b[i + 1];
        let (size, radix) = match c {
            b'x' => (2, 16),
            b'u' => (4, 16),
            b'd' => (3, 10),
            b'o' => (3, 8),
            b'b' => (8, 2),
            _ => (0, 0),
        };
        match c {
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'0' => out.push(0),
            b'\\' => out.push(b'\\'),
            _ if size > 0 && i + 2 + size <= b.len() => match num(&b[i + 2..i + 2 + size], radix) {
                Some(v) => {
                    if c == b'u' {
                        let mut tmp = [0u8; 4];
                        out.extend_from_slice(char::from_u32(v).unwrap_or('?').encode_utf8(&mut tmp).as_bytes());
                    } else {
                        out.push(v as u8);
                    }
                    i += size;
                }
                None => out.extend_from_slice(&b[i..i + 2]),
            },
            _ => out.extend_from_slice(&b[i..i + 2]),
        }
        i += 2;
    }
    out
}

fn build_query(o: &Options) -> Option<Query> {
    if o.text.is_empty() {
        return None;
    }
    let mut flags = 0;
    if o.match_case {
        flags |= SCFIND_MATCHCASE;
    }
    if o.whole_word {
        flags |= SCFIND_WHOLEWORD;
    }
    let bytes = match o.mode {
        Mode::Normal => o.text.as_bytes().to_vec(),
        Mode::Extended => extended_to_bytes(&o.text),
        Mode::Regex => {
            flags |= SCFIND_REGEXP | SCFIND_POSIX;
            if o.dot_newline {
                flags |= SCFIND_REGEXP_DOTMATCHESNL;
            }
            o.text.as_bytes().to_vec()
        }
    };
    Some(Query { bytes, flags, regex: o.mode == Mode::Regex })
}

fn replacement_bytes(o: &Options) -> Vec<u8> {
    match o.mode {
        Mode::Extended => extended_to_bytes(&o.replace),
        _ => o.replace.as_bytes().to_vec(),
    }
}

/// Result of one search: a range, nothing, or an invalid expression.
enum Found {
    At(isize, isize),
    None,
    Invalid,
}

fn search(sci: &Sci, q: &Query, from: isize, to: isize) -> Found {
    sci.call(SCI_SETSEARCHFLAGS, q.flags as usize, 0);
    sci.call(SCI_SETTARGETRANGE, from as usize, to);
    let r = sci.call(SCI_SEARCHINTARGET, q.bytes.len(), q.bytes.as_ptr() as isize);
    match r {
        -2 => Found::Invalid,
        r if r < 0 => Found::None,
        r => Found::At(r, sci.call(SCI_GETTARGETEND, 0, 0)),
    }
}

fn select_match(sci: &Sci, start: isize, end: isize) {
    sci.call(SCI_ENSUREVISIBLE, sci.line_from_pos(start) as usize, 0);
    sci.call(SCI_ENSUREVISIBLE, sci.line_from_pos(end) as usize, 0);
    sci.call(SCI_SETSEL, start as usize, end);
    sci.call(SCI_SCROLLRANGE, start as usize, end);
}

/// Finds the next occurrence relative to the selection and selects it.
fn find_next_in(sci: &Sci, q: &Query, forward: bool, wrap: bool) -> Result<bool, ()> {
    let len = sci.len() as isize;
    let (s, e) = (sci.sel_start(), sci.sel_end());
    let (mut from, to) = if forward { (e, len) } else { (s, 0) };
    let mut wrapped = false;
    loop {
        match search(sci, q, from, to) {
            Found::Invalid => return Err(()),
            Found::At(a, b) => {
                // An empty match right at the caret would never advance.
                if a == b && a == from && s == e && !wrapped_guard(from, forward, len) {
                    from = if forward { sci.call(SCI_POSITIONAFTER, from as usize, 0) } else { sci.call(SCI_POSITIONBEFORE, from as usize, 0) };
                    if (forward && from >= len) || (!forward && from <= 0) {
                        if wrap && !wrapped {
                            wrapped = true;
                            from = if forward { 0 } else { len };
                        } else {
                            return Ok(false);
                        }
                    }
                    continue;
                }
                select_match(sci, a, b);
                return Ok(true);
            }
            Found::None => {
                if wrap && !wrapped {
                    // After wrapping, search the whole document once.
                    match search(sci, q, if forward { 0 } else { len }, to_after_wrap(forward, len)) {
                        Found::At(a, b) => {
                            select_match(sci, a, b);
                            return Ok(true);
                        }
                        Found::Invalid => return Err(()),
                        Found::None => return Ok(false),
                    }
                }
                return Ok(false);
            }
        }
    }
}

fn wrapped_guard(from: isize, forward: bool, len: isize) -> bool {
    (forward && from >= len) || (!forward && from <= 0)
}

fn to_after_wrap(forward: bool, len: isize) -> isize {
    if forward {
        len
    } else {
        0
    }
}

/// Calls `f(start, end)` for every match in the document; `f` returns the
/// change in document length it caused after the match start (0 for pure
/// searches) or None to stop.
fn for_each_match(sci: &Sci, q: &Query, mut f: impl FnMut(isize, isize) -> Option<isize>) -> Result<usize, ()> {
    let mut pos = 0isize;
    let mut end = sci.len() as isize;
    let mut count = 0;
    while pos <= end {
        let (a, b) = match search(sci, q, pos, end) {
            Found::At(a, b) => (a, b),
            Found::None => break,
            Found::Invalid => return Err(()),
        };
        let Some(delta) = f(a, b) else { break };
        count += 1;
        end += delta;
        pos = b + delta;
        if b == a {
            // Empty match: step over one character.
            if pos >= end {
                break;
            }
            pos = sci.call(SCI_POSITIONAFTER, pos as usize, 0);
        }
        if count >= MAX_HITS * 10 {
            break;
        }
    }
    Ok(count)
}

fn replace_all_in(sci: &Sci, q: &Query, replacement: &[u8]) -> Result<usize, ()> {
    if sci.call(SCI_GETREADONLY, 0, 0) != 0 {
        return Ok(0);
    }
    sci.call(SCI_BEGINUNDOACTION, 0, 0);
    let msg = if q.regex { SCI_REPLACETARGETRE } else { SCI_REPLACETARGET };
    let r = for_each_match(sci, q, |a, b| {
        sci.call(SCI_SETTARGETRANGE, a as usize, b);
        let new_len = sci.call(msg, replacement.len(), replacement.as_ptr() as isize);
        Some(new_len - (b - a))
    });
    sci.call(SCI_ENDUNDOACTION, 0, 0);
    r
}

fn mark_all_in(sci: &Sci, q: &Query, bookmark: bool) -> Result<usize, ()> {
    sci.call(SCI_SETINDICATORCURRENT, SCE_UNIVERSAL_FOUND_STYLE as usize, 0);
    for_each_match(sci, q, |a, b| {
        if b > a {
            sci.call(SCI_INDICATORFILLRANGE, a as usize, b - a);
        }
        if bookmark {
            let line = sci.line_from_pos(a);
            if sci.call(SCI_MARKERGET, line as usize, 0) & (1 << MARK_BOOKMARK) == 0 {
                sci.call(SCI_MARKERADD, line as usize, MARK_BOOKMARK as isize);
            }
        }
        Some(0)
    })
}

pub fn clear_marks() {
    let a = app();
    for v in &a.views {
        let sci = v.sci.get();
        if !sci.is_null() {
            sci.call(SCI_SETINDICATORCURRENT, SCE_UNIVERSAL_FOUND_STYLE as usize, 0);
            sci.call(SCI_INDICATORCLEARRANGE, 0, sci.len() as isize);
        }
    }
}

// ---------------------------------------------------------------------------
// Commands (F3 and friends)
// ---------------------------------------------------------------------------

fn status(text: &str) {
    let dlg = app().find.dlg.get();
    if !dlg.is_null() {
        dialogs::set_item_text(dlg, ID_STATUS, text);
    }
}

fn do_find(o: &Options, forward: bool) -> bool {
    let a = app();
    let Some(q) = build_query(o) else { return false };
    match find_next_in(&a.sci(), &q, forward, o.wrap) {
        Ok(true) => {
            status("");
            true
        }
        Ok(false) => {
            status(&format!("Find: Can't find the text \"{}\"", o.text));
            unsafe { MessageBeep(MB_ICONASTERISK) };
            false
        }
        Err(()) => {
            status("Find: Invalid regular expression");
            false
        }
    }
}

/// F3 / Shift+F3.
pub fn find_again(forward: bool) {
    let o = app().find.opts.borrow().clone();
    if o.text.is_empty() {
        show_dialog(Page::Find);
        return;
    }
    do_find(&o, forward);
}

/// Ctrl+F3 style commands: search for the word under the caret.
pub fn set_and_find(forward: bool, remember: bool) {
    let a = app();
    let word = crate::commands::current_word(&a.sci());
    if word.is_empty() {
        return;
    }
    let mut o = a.find.opts.borrow().clone();
    o.text = word;
    o.mode = Mode::Normal;
    o.wrap = true;
    if remember {
        *a.find.opts.borrow_mut() = o.clone();
        push_history(&mut a.settings.borrow_mut().find_history, &o.text);
    } else {
        o.match_case = false;
        o.whole_word = false;
    }
    do_find(&o, forward);
}

// ---------------------------------------------------------------------------
// Find / Replace dialog
// ---------------------------------------------------------------------------

const ID_FIND_TEXT: i32 = 1001;
const ID_REPLACE_TEXT: i32 = 1002;
const ID_DIRECTORY: i32 = 1003;
const ID_FILTERS: i32 = 1004;
const ID_BROWSE: i32 = 1005;
const ID_WHOLE_WORD: i32 = 1010;
const ID_MATCH_CASE: i32 = 1011;
const ID_WRAP: i32 = 1012;
const ID_BACKWARD: i32 = 1013;
const ID_RECURSE: i32 = 1014;
const ID_BOOKMARK: i32 = 1015;
const ID_MODE_NORMAL: i32 = 1020;
const ID_MODE_EXTENDED: i32 = 1021;
const ID_MODE_REGEX: i32 = 1022;
const ID_DOT_NEWLINE: i32 = 1023;
const ID_COUNT: i32 = 1030;
const ID_FIND_ALL: i32 = 1031;
const ID_FIND_ALL_OPEN: i32 = 1032;
const ID_REPLACE: i32 = 1033;
const ID_REPLACE_ALL: i32 = 1034;
const ID_REPLACE_ALL_OPEN: i32 = 1035;
const ID_MARK_ALL: i32 = 1036;
const ID_CLEAR_MARKS: i32 = 1037;
const ID_FIND_IN_FILES: i32 = 1038;
const ID_STATUS: i32 = 1040;

fn create_dialog() -> HWND {
    let mut d = DlgBuilder::new("Find", 372, 186);
    let bx = 262; // button column
    let bw = 103;
    d.label("&Find what:", 7, 9, 52).combo(ID_FIND_TEXT as u16, 62, 7, 192);
    d.label("Re&place with:", 7, 25, 52).combo(ID_REPLACE_TEXT as u16, 62, 23, 192);
    d.label("&Directory:", 7, 41, 52).edit(ID_DIRECTORY as u16, 62, 39, 172).button("...", ID_BROWSE as u16, 238, 39, 16);
    d.label("Fil&ters:", 7, 57, 52).edit(ID_FILTERS as u16, 62, 55, 90).checkbox("In all su&b-folders", ID_RECURSE as u16, 160, 57, 94);
    d.checkbox("Backward direction", ID_BACKWARD as u16, 7, 76, 120);
    d.checkbox("Match &whole word only", ID_WHOLE_WORD as u16, 7, 88, 120);
    d.checkbox("Match &case", ID_MATCH_CASE as u16, 7, 100, 120);
    d.checkbox("Wra&p around", ID_WRAP as u16, 7, 112, 120);
    d.checkbox("Book&mark line (Mark All)", ID_BOOKMARK as u16, 7, 124, 120);
    d.group("Search Mode", 134, 73, 120, 62);
    d.radio("&Normal", ID_MODE_NORMAL as u16, 140, 84, 108, true);
    d.radio("E&xtended (\\n, \\r, \\t, \\0, \\x...)", ID_MODE_EXTENDED as u16, 140, 96, 110, false);
    d.radio("Re&gular expression", ID_MODE_REGEX as u16, 140, 108, 108, false);
    d.checkbox(". matches newline", ID_DOT_NEWLINE as u16, 150, 120, 98);
    d.default_button("Find Next", IDOK as u16, bx, 7, bw);
    d.button("Coun&t", ID_COUNT as u16, bx, 23, bw);
    d.button("Find All in Current &Document", ID_FIND_ALL as u16, bx, 39, bw);
    d.button("Find All in All &Opened Docs", ID_FIND_ALL_OPEN as u16, bx, 55, bw);
    d.button("&Replace", ID_REPLACE as u16, bx, 74, bw);
    d.button("Replace &All", ID_REPLACE_ALL as u16, bx, 90, bw);
    d.button("Replace All in Opened Docs", ID_REPLACE_ALL_OPEN as u16, bx, 106, bw);
    d.button("Mark All", ID_MARK_ALL as u16, bx, 125, 50).button("Clear", ID_CLEAR_MARKS as u16, bx + 53, 125, 50);
    d.button("Find in F&iles", ID_FIND_IN_FILES as u16, bx, 144, bw);
    d.button("Close", IDCANCEL as u16, bx, 163, bw);
    d.add(dialogs::Ctl::Static, "", ID_STATUS as u16, 7, 166, 250, 10, 0);
    d.modeless(app().hwnd(), Some(dlg_proc), 0)
}

fn fill_combo(dlg: HWND, id: i32, items: &[String], text: &str) {
    unsafe {
        let h = GetDlgItem(dlg, id);
        SendMessageW(h, CB_RESETCONTENT, 0, 0);
        for it in items {
            let wt = util::wide(it);
            SendMessageW(h, CB_ADDSTRING, 0, wt.as_ptr() as LPARAM);
        }
    }
    dialogs::set_item_text(dlg, id, text);
}

fn sync_dialog(dlg: HWND) {
    let a = app();
    let o = a.find.opts.borrow().clone();
    let (fh, rh) = {
        let s = a.settings.borrow();
        (s.find_history.clone(), s.replace_history.clone())
    };
    fill_combo(dlg, ID_FIND_TEXT, &fh, &o.text);
    fill_combo(dlg, ID_REPLACE_TEXT, &rh, &o.replace);
    dialogs::set_item_text(dlg, ID_DIRECTORY, &o.directory);
    dialogs::set_item_text(dlg, ID_FILTERS, &o.filters);
    dialogs::set_checked(dlg, ID_WHOLE_WORD, o.whole_word);
    dialogs::set_checked(dlg, ID_MATCH_CASE, o.match_case);
    dialogs::set_checked(dlg, ID_WRAP, o.wrap);
    dialogs::set_checked(dlg, ID_BACKWARD, o.backward);
    dialogs::set_checked(dlg, ID_RECURSE, o.recurse);
    dialogs::set_checked(dlg, ID_BOOKMARK, o.bookmark);
    dialogs::set_checked(dlg, ID_DOT_NEWLINE, o.dot_newline);
    let mode = match o.mode {
        Mode::Normal => ID_MODE_NORMAL,
        Mode::Extended => ID_MODE_EXTENDED,
        Mode::Regex => ID_MODE_REGEX,
    };
    unsafe { CheckRadioButton(dlg, ID_MODE_NORMAL, ID_MODE_REGEX, mode) };
}

/// Reads the controls into the stored options and updates the histories.
fn read_dialog(dlg: HWND) -> Options {
    let a = app();
    let mut o = a.find.opts.borrow().clone();
    o.text = dialogs::get_item_text(dlg, ID_FIND_TEXT);
    o.replace = dialogs::get_item_text(dlg, ID_REPLACE_TEXT);
    o.directory = dialogs::get_item_text(dlg, ID_DIRECTORY);
    o.filters = dialogs::get_item_text(dlg, ID_FILTERS);
    o.whole_word = dialogs::is_checked(dlg, ID_WHOLE_WORD);
    o.match_case = dialogs::is_checked(dlg, ID_MATCH_CASE);
    o.wrap = dialogs::is_checked(dlg, ID_WRAP);
    o.backward = dialogs::is_checked(dlg, ID_BACKWARD);
    o.recurse = dialogs::is_checked(dlg, ID_RECURSE);
    o.bookmark = dialogs::is_checked(dlg, ID_BOOKMARK);
    o.dot_newline = dialogs::is_checked(dlg, ID_DOT_NEWLINE);
    o.mode = if dialogs::is_checked(dlg, ID_MODE_REGEX) {
        Mode::Regex
    } else if dialogs::is_checked(dlg, ID_MODE_EXTENDED) {
        Mode::Extended
    } else {
        Mode::Normal
    };
    *a.find.opts.borrow_mut() = o.clone();
    o
}

fn remember_history(dlg: HWND, o: &Options, with_replace: bool) {
    let a = app();
    {
        let mut s = a.settings.borrow_mut();
        push_history(&mut s.find_history, &o.text);
        if with_replace {
            push_history(&mut s.replace_history, &o.replace);
        }
    }
    // Refresh the drop-down lists without touching the edit fields.
    let (fh, rh) = {
        let s = a.settings.borrow();
        (s.find_history.clone(), s.replace_history.clone())
    };
    fill_combo(dlg, ID_FIND_TEXT, &fh, &o.text);
    fill_combo(dlg, ID_REPLACE_TEXT, &rh, &o.replace);
}

unsafe extern "system" fn dlg_proc(dlg: HWND, msg: u32, wp: WPARAM, _lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            dialogs::init_dark(dlg);
            1
        }
        WM_COMMAND => {
            let id = util::loword(wp) as i32;
            let code = util::hiword(wp);
            if code != 0 && id != IDOK && id != IDCANCEL {
                return 0; // control notifications other than clicks
            }
            on_dialog_command(dlg, id);
            1
        }
        WM_CLOSE => {
            ShowWindow(dlg, SW_HIDE);
            app().sci().focus();
            1
        }
        _ => dialogs::ctl_color(msg, wp).unwrap_or(0),
    }
}

fn on_dialog_command(dlg: HWND, id: i32) {
    let a = app();
    match id {
        IDCANCEL => unsafe {
            ShowWindow(dlg, SW_HIDE);
            a.sci().focus();
        },
        ID_BROWSE => {
            if let Some(p) = dialogs::pick_folder(dlg, "Select a folder to search from") {
                dialogs::set_item_text(dlg, ID_DIRECTORY, &p.to_string_lossy());
            }
        }
        ID_CLEAR_MARKS => clear_marks(),
        IDOK | ID_COUNT | ID_FIND_ALL | ID_FIND_ALL_OPEN | ID_REPLACE | ID_REPLACE_ALL | ID_REPLACE_ALL_OPEN | ID_MARK_ALL | ID_FIND_IN_FILES => {
            let o = read_dialog(dlg);
            let Some(q) = build_query(&o) else {
                status("Find: nothing to search for");
                return;
            };
            remember_history(dlg, &o, matches!(id, ID_REPLACE | ID_REPLACE_ALL | ID_REPLACE_ALL_OPEN));
            let sci = a.sci();
            let invalid = || status("Find: Invalid regular expression");
            match id {
                IDOK => {
                    do_find(&o, !o.backward);
                }
                ID_COUNT => match for_each_match(&sci, &q, |_, _| Some(0)) {
                    Ok(n) => status(&format!("Count: {n} match{}", if n == 1 { "" } else { "es" })),
                    Err(()) => invalid(),
                },
                ID_MARK_ALL => match mark_all_in(&sci, &q, o.bookmark) {
                    Ok(n) => status(&format!("Mark: {n} match{}", if n == 1 { "" } else { "es" })),
                    Err(()) => invalid(),
                },
                ID_REPLACE => replace_current(&o, &q),
                ID_REPLACE_ALL => match replace_all_in(&sci, &q, &replacement_bytes(&o)) {
                    Ok(n) => status(&format!("Replace All: {n} occurrence{} replaced", if n == 1 { " was" } else { "s were" })),
                    Err(()) => invalid(),
                },
                ID_REPLACE_ALL_OPEN => {
                    let ids: Vec<usize> = a.buffers.borrow().iter().filter(|b| b.loaded && !b.read_only()).map(|b| b.id).collect();
                    let rep = replacement_bytes(&o);
                    let mut total = 0;
                    for d in ids {
                        match a.with_doc(d, |s| replace_all_in(s, &q, &rep)) {
                            Some(Ok(n)) => total += n,
                            Some(Err(())) => {
                                invalid();
                                return;
                            }
                            None => {}
                        }
                    }
                    status(&format!("Replace All: {total} occurrences were replaced in all opened documents"));
                }
                ID_FIND_ALL => find_all(&o, &q, false),
                ID_FIND_ALL_OPEN => find_all(&o, &q, true),
                ID_FIND_IN_FILES => find_in_files(&o, &q),
                _ => {}
            }
        }
        _ => {}
    }
}

fn replace_current(o: &Options, q: &Query) {
    let sci = app().sci();
    if sci.call(SCI_GETREADONLY, 0, 0) != 0 {
        status("Replace: the document is read-only");
        return;
    }
    let (s, e) = (sci.sel_start(), sci.sel_end());
    // Replace only when the selection is exactly a match.
    if let Found::At(a, b) = search(&sci, q, s, e) {
        if a == s && b == e {
            let rep = replacement_bytes(o);
            sci.call(SCI_SETTARGETRANGE, s as usize, e);
            let n = sci.call(if q.regex { SCI_REPLACETARGETRE } else { SCI_REPLACETARGET }, rep.len(), rep.as_ptr() as isize);
            sci.call(SCI_SETSEL, (s + n) as usize, s + n);
        }
    }
    do_find(o, !o.backward);
}

pub fn show_dialog(page: Page) {
    let a = app();
    let mut dlg = a.find.dlg.get();
    if dlg.is_null() {
        dlg = create_dialog();
        if dlg.is_null() {
            return;
        }
        a.find.dlg.set(dlg);
        a.modeless.borrow_mut().push(dlg);
    }
    // Seed the search text with the selection / current word.
    let sci = a.sci();
    let word = if sci.sel_start() != sci.sel_end() { crate::commands::current_word(&sci) } else { String::new() };
    {
        let mut o = a.find.opts.borrow_mut();
        if !word.is_empty() {
            o.text = word;
        }
        if o.directory.is_empty() || page == Page::FindInFiles {
            let dir = crate::commands::path_parts().dir;
            if !dir.is_empty() && (o.directory.is_empty()) {
                o.directory = dir;
            }
        }
    }
    sync_dialog(dlg);
    status("");
    let title = util::wide(match page {
        Page::Find => "Find",
        Page::Replace => "Replace",
        Page::FindInFiles => "Find in Files",
        Page::Mark => "Mark",
    });
    unsafe {
        SetWindowTextW(dlg, title.as_ptr());
        ShowWindow(dlg, SW_SHOW);
        SetActiveWindow(dlg);
        let focus = match page {
            Page::Replace if !a.find.opts.borrow().text.is_empty() => ID_REPLACE_TEXT,
            _ => ID_FIND_TEXT,
        };
        let h = GetDlgItem(dlg, focus);
        SetFocus(h);
        SendMessageW(h, CB_SETEDITSEL, 0, 0xFFFF_0000u32 as LPARAM);
    }
}

/// NPPM_LAUNCHFINDINFILESDLG.
pub fn launch_find_in_files(dir: Option<String>, filters: Option<String>) {
    {
        let mut o = app().find.opts.borrow_mut();
        if let Some(d) = dir {
            o.directory = d;
        }
        if let Some(f) = filters {
            o.filters = f;
        }
    }
    show_dialog(Page::FindInFiles);
}

// ---------------------------------------------------------------------------
// Find All / Find in Files and the results panel
// ---------------------------------------------------------------------------

const STYLE_HEADER: usize = 1;
const STYLE_FILE: usize = 2;
const STYLE_LINE: usize = 3;

struct FileHits {
    title: String,
    path: Option<PathBuf>,
    buffer: usize,
    /// (line, start, end, line text)
    hits: Vec<(isize, isize, isize, String)>,
}

fn collect_hits(sci: &Sci, q: &Query, budget: &mut usize) -> Result<Vec<(isize, isize, isize, String)>, ()> {
    let mut hits = Vec::new();
    for_each_match(sci, q, |a, b| {
        if *budget == 0 {
            return None;
        }
        *budget -= 1;
        let line = sci.line_from_pos(a);
        let mut text = sci.line_text(line);
        let trimmed = text.trim_end_matches(['\r', '\n']).len();
        text.truncate(trimmed);
        if text.len() > 400 {
            let mut cut = 400;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
            text.push_str("...");
        }
        hits.push((line, a, b, text));
        Some(0)
    })?;
    Ok(hits)
}

fn find_all(o: &Options, q: &Query, all_docs: bool) {
    let a = app();
    let ids: Vec<usize> = if all_docs { a.buffers.borrow().iter().filter(|b| b.loaded).map(|b| b.id).collect() } else { vec![a.current_id()] };
    let mut files = Vec::new();
    let mut budget = MAX_HITS;
    for id in ids {
        let Some((title, path)) = a.buf(id, |b| (b.full_path_string(), b.path.clone())) else { continue };
        match a.with_doc(id, |s| collect_hits(s, q, &mut budget)) {
            Some(Ok(hits)) if !hits.is_empty() => files.push(FileHits { title, path, buffer: id, hits }),
            Some(Err(())) => {
                status("Find: Invalid regular expression");
                return;
            }
            _ => {}
        }
    }
    show_results(&o.text, files, None);
}

fn wildcard_match(pattern: &[u8], name: &[u8]) -> bool {
    match (pattern.first(), name.first()) {
        (None, None) => true,
        (Some(b'*'), _) => wildcard_match(&pattern[1..], name) || (!name.is_empty() && wildcard_match(pattern, &name[1..])),
        (Some(b'?'), Some(_)) => wildcard_match(&pattern[1..], &name[1..]),
        (Some(p), Some(n)) if p.eq_ignore_ascii_case(n) => wildcard_match(&pattern[1..], &name[1..]),
        _ => false,
    }
}

/// `filters` is a list of wildcard patterns separated by spaces or ';'.
/// Patterns starting with '!' exclude files.
pub fn filter_matches(filters: &str, name: &str) -> bool {
    let mut included = false;
    let mut any_include = false;
    for pat in filters.split([' ', ';']).filter(|p| !p.is_empty()) {
        if let Some(ex) = pat.strip_prefix('!') {
            if wildcard_match(ex.as_bytes(), name.as_bytes()) {
                return false;
            }
            continue;
        }
        any_include = true;
        // "*.*" traditionally means every file, with or without extension.
        if pat == "*.*" || wildcard_match(pat.as_bytes(), name.as_bytes()) {
            included = true;
        }
    }
    included || !any_include
}

fn contains_bytes(hay: &[u8], needle: &[u8], match_case: bool) -> bool {
    if needle.is_empty() || needle.len() > hay.len() {
        return needle.is_empty();
    }
    if match_case {
        let first = needle[0];
        let last = hay.len() - needle.len();
        let mut i = 0;
        while i <= last {
            if hay[i] == first && &hay[i..i + needle.len()] == needle {
                return true;
            }
            i += 1;
        }
        false
    } else {
        let first = needle[0].to_ascii_lowercase();
        let last = hay.len() - needle.len();
        (0..=last).any(|i| hay[i].to_ascii_lowercase() == first && hay[i..i + needle.len()].eq_ignore_ascii_case(needle))
    }
}

fn walk(dir: &Path, recurse: bool, filters: &str, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut subdirs = Vec::new();
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        let path = e.path();
        if ft.is_dir() {
            if recurse && !ft.is_symlink() {
                subdirs.push(path);
            }
        } else if filter_matches(filters, &e.file_name().to_string_lossy()) {
            out.push(path);
        }
        if out.len() > 500_000 {
            return;
        }
    }
    subdirs.sort();
    for d in subdirs {
        walk(&d, recurse, filters, out);
    }
}

fn find_in_files(o: &Options, q: &Query) {
    let a = app();
    let dir = PathBuf::from(o.directory.trim());
    if o.directory.trim().is_empty() || !dir.is_dir() {
        status("Find in Files: the directory does not exist");
        return;
    }
    unsafe { SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_WAIT)) };
    let mut paths = Vec::new();
    walk(&dir, o.recurse, if o.filters.trim().is_empty() { "*.*" } else { o.filters.trim() }, &mut paths);
    paths.sort();

    let s = a.scratch.get();
    let was = a.switching.replace(true);
    s.call(SCI_SETDOCPOINTER, 0, 0);
    s.call(SCI_SETCODEPAGE, SC_CP_UTF8 as usize, 0);
    s.call(SCI_SETUNDOCOLLECTION, 0, 0);
    s.call(SCI_SETMODEVENTMASK, 0, 0);
    let plain = !q.regex && q.bytes.is_ascii();
    let mut files = Vec::new();
    let mut budget = MAX_HITS;
    let mut searched = 0usize;
    let mut invalid = false;
    for path in paths {
        if budget == 0 {
            break;
        }
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if meta.len() == 0 || meta.len() > 512 * 1024 * 1024 {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let enc = encoding::detect(&bytes);
        // Binary files (NUL bytes without being UTF-16) are skipped.
        let is_utf16 = matches!(enc, encoding::Encoding::Utf16BeBom | encoding::Encoding::Utf16LeBom | encoding::Encoding::Utf16Be | encoding::Encoding::Utf16Le);
        if !is_utf16 && bytes[..bytes.len().min(4096)].contains(&0) {
            continue;
        }
        let text = encoding::decode(&bytes, enc);
        searched += 1;
        if plain && !contains_bytes(&text, &q.bytes, q.flags & SCFIND_MATCHCASE != 0) {
            continue;
        }
        s.call(SCI_CLEARALL, 0, 0);
        s.call(SCI_APPENDTEXT, text.len(), text.as_ptr() as isize);
        match collect_hits(&s, q, &mut budget) {
            Ok(hits) if !hits.is_empty() => files.push(FileHits { title: path.to_string_lossy().into_owned(), path: Some(path), buffer: 0, hits }),
            Err(()) => {
                invalid = true;
                break;
            }
            _ => {}
        }
    }
    s.call(SCI_CLEARALL, 0, 0);
    s.call(SCI_SETUNDOCOLLECTION, 1, 0);
    a.switching.set(was);
    unsafe { SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_ARROW)) };
    if invalid {
        status("Find: Invalid regular expression");
        return;
    }
    show_results(&o.text, files, Some(searched));
}

fn ensure_results() -> Sci {
    let a = app();
    let existing = a.find.results.get();
    if !existing.is_null() {
        return existing;
    }
    let sci = Sci::create(a.hwnd(), a.hinst, 100, true);
    sci.call(SCI_SETCODEPAGE, SC_CP_UTF8 as usize, 0);
    sci.call(SCI_SETMARGINS, 0, 0);
    sci.call(SCI_SETUNDOCOLLECTION, 0, 0);
    sci.call(SCI_SETMODEVENTMASK, 0, 0);
    sci.call(SCI_SETSCROLLWIDTHTRACKING, 1, 0);
    sci.call(SCI_SETSCROLLWIDTH, 1, 0);
    sci.call(SCI_USEPOPUP, SC_POPUP_NEVER as usize, 0);
    sci.call(SCI_SETCARETLINEVISIBLEALWAYS, 1, 0);
    sci.call(SCI_SETILEXER, 0, 0);
    a.find.results.set(sci);
    style_results();
    a.docking.add_internal(sci.hwnd, "Search results", docking::CONT_BOTTOM);
    sci
}

/// Colours of the results panel follow the editor theme.
pub fn style_results() {
    let a = app();
    let sci = a.find.results.get();
    if sci.is_null() {
        return;
    }
    let cfg = a.cfg();
    let def = cfg.stylers.default_style();
    let dark = cfg.stylers.is_dark();
    let p = a.palette.get();
    let fg = def.fg.unwrap_or(0);
    let bg = def.bg.unwrap_or(0xFFFFFF);
    let font = if def.font_name.is_empty() || def.font_name.eq_ignore_ascii_case("Courier New") { "Consolas".to_string() } else { def.font_name.clone() };
    sci.call_str(SCI_STYLESETFONT, STYLE_DEFAULT as usize, &font);
    sci.call(SCI_STYLESETSIZE, STYLE_DEFAULT as usize, if def.font_size > 0 { def.font_size as isize } else { 10 });
    sci.call(SCI_STYLESETFORE, STYLE_DEFAULT as usize, fg as isize);
    sci.call(SCI_STYLESETBACK, STYLE_DEFAULT as usize, bg as isize);
    sci.call(SCI_STYLECLEARALL, 0, 0);
    sci.call(SCI_STYLESETBOLD, STYLE_HEADER, 1);
    sci.call(SCI_STYLESETFORE, STYLE_HEADER, p.accent as isize);
    sci.call(SCI_STYLESETFORE, STYLE_FILE, if dark { 0x80D0A0 } else { 0x008000 });
    sci.call(SCI_STYLESETBOLD, STYLE_FILE, 1);
    sci.call(SCI_STYLESETFORE, STYLE_LINE, fg as isize);
    sci.call(SCI_SETELEMENTCOLOUR, SC_ELEMENT_CARET_LINE_BACK as usize, (if dark { 0x3A3A3Au32 } else { 0xFFE8E8 } | 0xFF00_0000) as isize);
    sci.call(SCI_SETELEMENTCOLOUR, SC_ELEMENT_CARET as usize, (fg | 0xFF00_0000) as isize);
    sci.call(SCI_INDICSETSTYLE, SCE_UNIVERSAL_FOUND_STYLE as usize, INDIC_ROUNDBOX as isize);
    sci.call(SCI_INDICSETFORE, SCE_UNIVERSAL_FOUND_STYLE as usize, if dark { 0x00C0FF } else { 0x0000FF });
    sci.call(SCI_INDICSETALPHA, SCE_UNIVERSAL_FOUND_STYLE as usize, 90);
    crate::theme::set_window_dark(sci.hwnd, p.dark);
}

fn show_results(what: &str, files: Vec<FileHits>, searched: Option<usize>) {
    let a = app();
    let total: usize = files.iter().map(|f| f.hits.len()).sum();
    let summary = match searched {
        Some(n) => format!("{total} hit{} in {} file{} of {n} searched", if total == 1 { "" } else { "s" }, files.len(), if files.len() == 1 { "" } else { "s" }),
        None => format!("{total} hit{} in {} file{}", if total == 1 { "" } else { "s" }, files.len(), if files.len() == 1 { "" } else { "s" }),
    };
    status(&format!("Find All: {summary}"));
    let sci = ensure_results();

    // Build the whole text first, then style it in one pass.
    let mut text: Vec<u8> = Vec::new();
    let mut runs: Vec<(usize, usize)> = Vec::new(); // (length, style)
    let mut marks: Vec<(usize, usize, usize)> = Vec::new(); // (line start, length, nth match on the line)
    let mut hits: Vec<Option<Hit>> = Vec::new();
    let mut push_line = |text: &mut Vec<u8>, line: String, style: usize, hit: Option<Hit>| {
        text.extend_from_slice(line.as_bytes());
        text.push(b'\n');
        runs.push((line.len() + 1, style));
        hits.push(hit);
    };
    push_line(&mut text, format!("Search \"{what}\" ({summary})"), STYLE_HEADER, None);
    for f in files {
        push_line(&mut text, format!("  {} ({} hit{})", f.title, f.hits.len(), if f.hits.len() == 1 { "" } else { "s" }), STYLE_FILE, None);
        let mut previous = (-1isize, 0usize);
        for (line, start, end, line_text) in f.hits {
            let prefix = format!("\tLine {}: ", line + 1);
            // Range of the copied line, searched again below to highlight
            // the match (the nth one when a line has several hits).
            let nth = if previous.0 == line { previous.1 + 1 } else { 0 };
            previous = (line, nth);
            marks.push((text.len() + prefix.len(), line_text.len(), nth));
            push_line(&mut text, format!("{prefix}{line_text}"), STYLE_LINE, Some(Hit { path: f.path.clone(), buffer: f.buffer, line, start, end }));
        }
    }
    sci.call(SCI_SETREADONLY, 0, 0);
    sci.call(SCI_CLEARALL, 0, 0);
    sci.call(SCI_APPENDTEXT, text.len(), text.as_ptr() as isize);
    let mut pos = 0usize;
    for (len, style) in runs {
        sci.call(SCI_STARTSTYLING, pos, 0);
        sci.call(SCI_SETSTYLING, len, style as isize);
        pos += len;
    }
    // Highlight the searched text inside the result lines.
    if let Some(q) = build_query(&a.find.opts.borrow()) {
        sci.call(SCI_SETINDICATORCURRENT, SCE_UNIVERSAL_FOUND_STYLE as usize, 0);
        let limit = marks.len().min(5000);
        for (base, len, nth) in marks.into_iter().take(limit) {
            let end = (base + len) as isize;
            let mut from = base as isize;
            let mut found = None;
            for _ in 0..=nth {
                match search(&sci, &q, from, end) {
                    Found::At(s, e) => {
                        found = Some((s, e));
                        from = if e > s { e } else { e + 1 };
                    }
                    _ => {
                        found = None;
                        break;
                    }
                }
            }
            if let Some((s, e)) = found {
                if e > s {
                    sci.call(SCI_INDICATORFILLRANGE, s as usize, e - s);
                }
            }
        }
    }
    sci.call(SCI_SETREADONLY, 1, 0);
    sci.call(SCI_GOTOPOS, 0, 0);
    *a.find.hits.borrow_mut() = hits;
    a.docking.show(sci.hwnd, true);
}

fn jump_to_result(line: isize) {
    let a = app();
    let target = {
        let hits = a.find.hits.borrow();
        match hits.get(line as usize) {
            Some(Some(h)) => Some((h.path.clone(), h.buffer, h.line, h.start, h.end)),
            _ => None,
        }
    };
    let Some((path, buffer, doc_line, start, end)) = target else { return };
    let results = a.find.results.get();
    results.call(SCI_GOTOLINE, line as usize, 0);
    match path {
        Some(p) => {
            if a.open_path(&p, a.active_view.get(), true).is_none() {
                return;
            }
        }
        None => {
            if a.buf(buffer, |_| ()).is_none() {
                return;
            }
            a.switch_to(buffer);
        }
    }
    let sci = a.sci();
    let len = sci.len() as isize;
    if end <= len && sci.line_from_pos(start) == doc_line {
        select_match(&sci, start, end);
    } else {
        // The document changed since the search: fall back to the line.
        crate::commands::goto_line(&sci, doc_line.min(sci.line_count() - 1));
    }
    sci.focus();
}

/// Notifications of the results panel. Returns false for other controls.
pub fn on_notify(from: HWND, lp: LPARAM) -> bool {
    let a = app();
    let results = a.find.results.get();
    if results.is_null() || from != results.hwnd {
        return false;
    }
    let n = unsafe { &*(lp as *const SCNotification) };
    if n.nmhdr.code == SCN_DOUBLECLICK {
        jump_to_result(n.line);
    }
    true
}

pub fn focus_results() {
    let a = app();
    let r = a.find.results.get();
    if !r.is_null() {
        a.docking.show(r.hwnd, true);
        r.focus();
    }
}

/// F4 / Shift+F4: next or previous entry of the results panel.
pub fn goto_found(next: bool) {
    let a = app();
    let r = a.find.results.get();
    if r.is_null() {
        return;
    }
    let cur = r.line_from_pos(r.current_pos());
    let target = {
        let hits = a.find.hits.borrow();
        let n = hits.len() as isize;
        let mut found = None;
        for step in 1..=n {
            let l = if next { (cur + step) % n.max(1) } else { (cur - step).rem_euclid(n.max(1)) };
            if matches!(hits.get(l as usize), Some(Some(_))) {
                found = Some(l);
                break;
            }
        }
        found
    };
    if let Some(l) = target {
        jump_to_result(l);
    }
}

// ---------------------------------------------------------------------------
// Incremental search bar
// ---------------------------------------------------------------------------

const BAR_CLASS: *const u16 = w!("NppFindBar");

pub fn register(hinst: HINSTANCE) {
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(bar_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: BAR_CLASS,
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);
    }
}

fn bar_label_width() -> i32 {
    app().scale(46)
}

unsafe extern "system" fn bar_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let a = app();
    match msg {
        WM_SIZE => {
            let rc = util::client_rect(hwnd);
            let m = a.scale(4);
            let x = bar_label_width();
            MoveWindow(a.find.bar_edit.get(), x, m, (rc.right - x - a.scale(220)).clamp(a.scale(80), a.scale(420)), rc.bottom - 2 * m, 1);
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let p = a.palette.get();
            let rc = util::client_rect(hwnd);
            let b = CreateSolidBrush(p.chrome);
            FillRect(dc, &rc, b);
            DeleteObject(b);
            let old = SelectObject(dc, a.ui_font.get());
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, p.text);
            let mut r = RECT { left: a.scale(8), top: 0, right: bar_label_width(), bottom: rc.bottom };
            let label = util::wide("Find:");
            DrawTextW(dc, label.as_ptr(), -1, &mut r, DT_SINGLELINE | DT_VCENTER | DT_LEFT);
            // Hint on the right side.
            let mut er: RECT = std::mem::zeroed();
            GetWindowRect(a.find.bar_edit.get(), &mut er);
            MapWindowPoints(std::ptr::null_mut(), hwnd, &mut er as *mut RECT as *mut _, 2);
            let mut hr = RECT { left: er.right + a.scale(10), top: 0, right: rc.right - a.scale(8), bottom: rc.bottom };
            SetTextColor(dc, if a.find.bar_failed.get() { p.close_hot } else { p.text_dim });
            let hint = util::wide(if a.find.bar_failed.get() { "Phrase not found" } else { "Enter: next    Shift+Enter: previous    Esc: close" });
            DrawTextW(dc, hint.as_ptr(), -1, &mut hr, DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_END_ELLIPSIS);
            SelectObject(dc, old);
            EndPaint(hwnd, &ps);
            0
        }
        WM_COMMAND => {
            if util::hiword(wp) == EN_CHANGE && lp as HWND == a.find.bar_edit.get() {
                incremental_search(true, true);
            }
            0
        }
        WM_CTLCOLOREDIT => match dialogs::ctl_color(msg, wp) {
            Some(b) => b,
            None => DefWindowProcW(hwnd, msg, wp, lp),
        },
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn bar_text() -> String {
    let edit = app().find.bar_edit.get();
    unsafe {
        let len = GetWindowTextLengthW(edit) as usize;
        let mut buf = vec![0u16; len + 1];
        let n = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32) as usize;
        String::from_utf16_lossy(&buf[..n])
    }
}

/// `from_start`: search again from the start of the current match (the text
/// was edited) instead of moving on to the next one.
fn incremental_search(forward: bool, from_start: bool) {
    let a = app();
    let text = bar_text();
    let sci = a.sci();
    let mut failed = false;
    if text.is_empty() {
        let p = sci.sel_start();
        sci.call(SCI_SETSEL, p as usize, p);
    } else {
        let q = Query { bytes: text.as_bytes().to_vec(), flags: if text.chars().any(|c| c.is_uppercase()) { SCFIND_MATCHCASE } else { 0 }, regex: false };
        if from_start {
            let p = sci.sel_start();
            sci.call(SCI_SETSEL, p as usize, p);
        }
        failed = !matches!(find_next_in(&sci, &q, forward, true), Ok(true));
        {
            let mut o = a.find.opts.borrow_mut();
            o.text = text;
            o.mode = Mode::Normal;
        }
    }
    if a.find.bar_failed.replace(failed) != failed {
        unsafe { InvalidateRect(a.find.bar.get(), std::ptr::null(), 0) };
    }
}

pub fn show_incremental() {
    let a = app();
    if a.find.bar.get().is_null() {
        unsafe {
            let bar = CreateWindowExW(0, BAR_CLASS, std::ptr::null(), WS_CHILD | WS_CLIPCHILDREN, 0, 0, 0, 0, a.hwnd(), std::ptr::null_mut(), a.hinst, std::ptr::null());
            let edit = CreateWindowExW(0, w!("EDIT"), std::ptr::null(), WS_CHILD | WS_VISIBLE | WS_BORDER | ES_AUTOHSCROLL as u32, 0, 0, 0, 0, bar, std::ptr::null_mut(), a.hinst, std::ptr::null());
            SendMessageW(edit, WM_SETFONT, a.ui_font.get() as usize, 1);
            crate::theme::set_window_dark(edit, a.palette.get().dark);
            a.find.bar.set(bar);
            a.find.bar_edit.set(edit);
        }
    }
    a.find.bar_visible.set(true);
    a.find.bar_failed.set(false);
    a.layout();
    unsafe {
        ShowWindow(a.find.bar.get(), SW_SHOW);
        let edit = a.find.bar_edit.get();
        SetFocus(edit);
        SendMessageW(edit, EM_SETSEL, 0, -1);
    }
}

pub fn hide_incremental() {
    let a = app();
    if !a.find.bar_visible.replace(false) {
        return;
    }
    unsafe { ShowWindow(a.find.bar.get(), SW_HIDE) };
    a.layout();
    a.sci().focus();
}

/// Keyboard handling of the incremental search bar; called for every
/// message before accelerators are translated.
pub fn pre_translate(msg: &MSG) -> bool {
    let a = app();
    if msg.message != WM_KEYDOWN || !a.find.bar_visible.get() || msg.hwnd != a.find.bar_edit.get() || unsafe { GetFocus() } != msg.hwnd {
        return false;
    }
    let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
    match msg.wParam as u16 {
        VK_ESCAPE => hide_incremental(),
        VK_RETURN => incremental_search(!shift, false),
        VK_F3 => incremental_search(!shift, false),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_escapes() {
        assert_eq!(extended_to_bytes("a\\tb\\n"), b"a\tb\n".to_vec());
        assert_eq!(extended_to_bytes("\\x41\\d066\\o103"), b"ABC".to_vec());
        assert_eq!(extended_to_bytes("\\u00e9"), "é".as_bytes().to_vec());
        assert_eq!(extended_to_bytes("\\q\\"), b"\\q\\".to_vec());
    }

    #[test]
    fn filters() {
        assert!(filter_matches("*.c *.h", "main.C"));
        assert!(!filter_matches("*.c *.h", "main.cpp"));
        assert!(filter_matches("*.*", "Makefile"));
        assert!(!filter_matches("*.* !*.log", "a.log"));
        assert!(filter_matches("", "anything"));
        assert!(filter_matches("test?.txt", "test1.txt"));
    }

    #[test]
    fn byte_search() {
        assert!(contains_bytes(b"Hello World", b"world", false));
        assert!(!contains_bytes(b"Hello World", b"world", true));
        assert!(contains_bytes(b"abc", b"c", true));
        assert!(!contains_bytes(b"ab", b"abc", true));
    }
}
