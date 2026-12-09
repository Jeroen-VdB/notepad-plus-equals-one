//! Main menu, keyboard shortcuts and context menus.
//!
//! Command identifiers are the IDM_* values of the original application, so
//! plugins that send NPPM_MENUCOMMAND or inspect the menu keep working. The
//! order of the top level menus is preserved for the same reason.

use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::app;
use crate::encoding::{Encoding, Eol, CODE_PAGES};
use crate::ids::idm::*;
use crate::langs::{self, LANGS};
use crate::sci::*;
use crate::{commands, statusbar, util};

pub const MENU_FILE: i32 = 0;
pub const MENU_LANGUAGE: i32 = 5;
pub const MENU_SETTINGS: i32 = 6;
pub const MENU_PLUGINS: i32 = 10;
pub const MENU_WINDOW: i32 = 11;

/// First id of the dynamic "recent files" entries.
pub const ID_RECENT_FIRST: u32 = IDM_FILEMENU_LASTONE + 1;
pub const ID_RECENT_LAST: u32 = ID_RECENT_FIRST + crate::config::MAX_RECENT as u32;
/// Ids of the entries in Settings > Theme.
pub const ID_THEME_FIRST: u32 = 46300;
pub const ID_THEME_LAST: u32 = 46399;
pub const ID_DARKMODE_AUTO: u32 = 46400;
pub const ID_DARKMODE_LIGHT: u32 = 46401;
pub const ID_DARKMODE_DARK: u32 = 46402;
/// First id of the character set entries (index into `CODE_PAGES`).
pub const ID_CHARSET_FIRST: u32 = IDM_FORMAT_ENCODE;

const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;
/// Shown in the menu but handled by Scintilla itself, so it is not put in
/// the accelerator table (other controls keep their own Ctrl+C etc.).
const NATIVE: u8 = 8;

struct Shortcut {
    cmd: u32,
    mods: u8,
    key: u16,
}

const fn sc(cmd: u32, mods: u8, key: u16) -> Shortcut {
    Shortcut { cmd, mods, key }
}

const fn ch(c: char) -> u16 {
    c as u16
}

static SHORTCUTS: &[Shortcut] = &[
    sc(IDM_FILE_NEW, CTRL, ch('N')),
    sc(IDM_FILE_OPEN, CTRL, ch('O')),
    sc(IDM_FILE_RELOAD, CTRL, ch('R')),
    sc(IDM_FILE_SAVE, CTRL, ch('S')),
    sc(IDM_FILE_SAVEAS, CTRL | ALT, ch('S')),
    sc(IDM_FILE_SAVEALL, CTRL | SHIFT, ch('S')),
    sc(IDM_FILE_CLOSE, CTRL, ch('W')),
    sc(IDM_FILE_CLOSEALL, CTRL | SHIFT, ch('W')),
    sc(IDM_FILE_RESTORELASTCLOSEDFILE, CTRL | SHIFT, ch('T')),
    sc(IDM_FILE_EXIT, ALT | NATIVE, VK_F4),
    sc(IDM_EDIT_UNDO, CTRL | NATIVE, ch('Z')),
    sc(IDM_EDIT_REDO, CTRL | NATIVE, ch('Y')),
    sc(IDM_EDIT_CUT, CTRL | NATIVE, ch('X')),
    sc(IDM_EDIT_COPY, CTRL | NATIVE, ch('C')),
    sc(IDM_EDIT_PASTE, CTRL | NATIVE, ch('V')),
    sc(IDM_EDIT_DELETE, NATIVE, VK_DELETE),
    sc(IDM_EDIT_SELECTALL, CTRL | NATIVE, ch('A')),
    sc(IDM_EDIT_BEGINENDSELECT, CTRL | SHIFT, ch('B')),
    sc(IDM_EDIT_DUP_LINE, CTRL, ch('D')),
    sc(IDM_EDIT_SPLIT_LINES, CTRL, ch('I')),
    sc(IDM_EDIT_JOIN_LINES, CTRL, ch('J')),
    sc(IDM_EDIT_LINE_UP, CTRL | SHIFT, VK_UP),
    sc(IDM_EDIT_LINE_DOWN, CTRL | SHIFT, VK_DOWN),
    sc(IDM_EDIT_UPPERCASE, CTRL | SHIFT, ch('U')),
    sc(IDM_EDIT_LOWERCASE, CTRL, ch('U')),
    sc(IDM_EDIT_BLOCK_COMMENT, CTRL, ch('Q')),
    sc(IDM_EDIT_BLOCK_COMMENT_SET, CTRL, ch('K')),
    sc(IDM_EDIT_BLOCK_UNCOMMENT, CTRL | SHIFT, ch('K')),
    sc(IDM_EDIT_STREAM_COMMENT, CTRL | SHIFT, ch('Q')),
    sc(IDM_EDIT_AUTOCOMPLETE_CURRENTFILE, CTRL, VK_RETURN),
    sc(IDM_EDIT_AUTOCOMPLETE, CTRL, VK_SPACE),
    sc(IDM_EDIT_BLANKLINEABOVECURRENT, CTRL | ALT, VK_RETURN),
    sc(IDM_EDIT_BLANKLINEBELOWCURRENT, CTRL | ALT | SHIFT, VK_RETURN),
    sc(IDM_SEARCH_FIND, CTRL, ch('F')),
    sc(IDM_SEARCH_FINDINFILES, CTRL | SHIFT, ch('F')),
    sc(IDM_SEARCH_FINDNEXT, 0, VK_F3),
    sc(IDM_SEARCH_FINDPREV, SHIFT, VK_F3),
    sc(IDM_SEARCH_SETANDFINDNEXT, CTRL, VK_F3),
    sc(IDM_SEARCH_SETANDFINDPREV, CTRL | SHIFT, VK_F3),
    sc(IDM_SEARCH_VOLATILE_FINDNEXT, CTRL | ALT, VK_F3),
    sc(IDM_SEARCH_VOLATILE_FINDPREV, CTRL | ALT | SHIFT, VK_F3),
    sc(IDM_SEARCH_REPLACE, CTRL, ch('H')),
    sc(IDM_SEARCH_FINDINCREMENT, CTRL | ALT, ch('I')),
    sc(IDM_SEARCH_GOTOLINE, CTRL, ch('G')),
    sc(IDM_SEARCH_GOTOMATCHINGBRACE, CTRL, ch('B')),
    sc(IDM_SEARCH_SELECTMATCHINGBRACES, CTRL | ALT, ch('B')),
    sc(IDM_SEARCH_MARK, CTRL, ch('M')),
    sc(IDM_SEARCH_TOGGLE_BOOKMARK, CTRL, VK_F2),
    sc(IDM_SEARCH_NEXT_BOOKMARK, 0, VK_F2),
    sc(IDM_SEARCH_PREV_BOOKMARK, SHIFT, VK_F2),
    sc(IDM_VIEW_FULLSCREENTOGGLE, 0, VK_F11),
    sc(IDM_VIEW_POSTIT, 0, VK_F12),
    sc(IDM_VIEW_FOLDALL, ALT, ch('0')),
    sc(IDM_VIEW_UNFOLDALL, ALT | SHIFT, ch('0')),
    sc(IDM_VIEW_FOLD_CURRENT, CTRL | ALT, ch('F')),
    sc(IDM_VIEW_UNFOLD_CURRENT, CTRL | ALT | SHIFT, ch('F')),
    sc(IDM_VIEW_FOLD_1, ALT, ch('1')),
    sc(IDM_VIEW_FOLD_2, ALT, ch('2')),
    sc(IDM_VIEW_FOLD_3, ALT, ch('3')),
    sc(IDM_VIEW_FOLD_4, ALT, ch('4')),
    sc(IDM_VIEW_FOLD_5, ALT, ch('5')),
    sc(IDM_VIEW_FOLD_6, ALT, ch('6')),
    sc(IDM_VIEW_FOLD_7, ALT, ch('7')),
    sc(IDM_VIEW_FOLD_8, ALT, ch('8')),
    sc(IDM_VIEW_UNFOLD_1, ALT | SHIFT, ch('1')),
    sc(IDM_VIEW_UNFOLD_2, ALT | SHIFT, ch('2')),
    sc(IDM_VIEW_UNFOLD_3, ALT | SHIFT, ch('3')),
    sc(IDM_VIEW_UNFOLD_4, ALT | SHIFT, ch('4')),
    sc(IDM_VIEW_UNFOLD_5, ALT | SHIFT, ch('5')),
    sc(IDM_VIEW_UNFOLD_6, ALT | SHIFT, ch('6')),
    sc(IDM_VIEW_UNFOLD_7, ALT | SHIFT, ch('7')),
    sc(IDM_VIEW_UNFOLD_8, ALT | SHIFT, ch('8')),
    sc(IDM_VIEW_ZOOMIN, CTRL, VK_ADD),
    sc(IDM_VIEW_ZOOMOUT, CTRL, VK_SUBTRACT),
    sc(IDM_VIEW_ZOOMRESTORE, CTRL, VK_DIVIDE),
    sc(IDM_VIEW_TAB_NEXT, CTRL, VK_NEXT),
    sc(IDM_VIEW_TAB_PREV, CTRL, VK_PRIOR),
    sc(IDM_VIEW_TAB_MOVEFORWARD, CTRL | SHIFT, VK_NEXT),
    sc(IDM_VIEW_TAB_MOVEBACKWARD, CTRL | SHIFT, VK_PRIOR),
    sc(IDM_VIEW_TAB1, CTRL, VK_NUMPAD1),
    sc(IDM_VIEW_TAB2, CTRL, VK_NUMPAD2),
    sc(IDM_VIEW_TAB3, CTRL, VK_NUMPAD3),
    sc(IDM_VIEW_TAB4, CTRL, VK_NUMPAD4),
    sc(IDM_VIEW_TAB5, CTRL, VK_NUMPAD5),
    sc(IDM_VIEW_TAB6, CTRL, VK_NUMPAD6),
    sc(IDM_VIEW_TAB7, CTRL, VK_NUMPAD7),
    sc(IDM_VIEW_TAB8, CTRL, VK_NUMPAD8),
    sc(IDM_VIEW_TAB9, CTRL, VK_NUMPAD9),
    sc(IDM_VIEW_SWITCHTO_OTHER_VIEW, 0, VK_F8),
    sc(IDM_MACRO_STARTRECORDINGMACRO, CTRL | SHIFT, ch('R')),
    sc(IDM_MACRO_PLAYBACKRECORDEDMACRO, CTRL | SHIFT, ch('P')),
    sc(IDM_EXECUTE, 0, VK_F5),
    sc(IDM_ABOUT, 0, VK_F1),
];

/// Commands that have a shortcut but no menu entry of their own.
static HIDDEN_SHORTCUTS: &[Shortcut] = &[
    sc(commands::CMD_NEXT_DOC_MRU, CTRL, VK_TAB),
    sc(commands::CMD_PREV_DOC_MRU, CTRL | SHIFT, VK_TAB),
    sc(commands::CMD_TOGGLE_OVERTYPE, 0, VK_INSERT),
];

fn key_name(key: u16) -> String {
    match key {
        VK_F1..=VK_F24 => format!("F{}", key - VK_F1 + 1),
        VK_UP => "Up".into(),
        VK_DOWN => "Down".into(),
        VK_NEXT => "PgDn".into(),
        VK_PRIOR => "PgUp".into(),
        VK_RETURN => "Enter".into(),
        VK_SPACE => "Space".into(),
        VK_DELETE => "DEL".into(),
        VK_TAB => "Tab".into(),
        VK_ADD => "Num +".into(),
        VK_SUBTRACT => "Num -".into(),
        VK_DIVIDE => "Num /".into(),
        VK_NUMPAD0..=VK_NUMPAD9 => format!("Num {}", key - VK_NUMPAD0),
        VK_INSERT => "INS".into(),
        VK_ESCAPE => "Esc".into(),
        _ => char::from_u32(key as u32).map(|c| c.to_string()).unwrap_or_default(),
    }
}

pub fn shortcut_text(mods: u8, key: u16) -> String {
    let mut s = String::new();
    if mods & CTRL != 0 {
        s.push_str("Ctrl+");
    }
    if mods & ALT != 0 {
        s.push_str("Alt+");
    }
    if mods & SHIFT != 0 {
        s.push_str("Shift+");
    }
    s.push_str(&key_name(key));
    s
}

/// (isCtrl, isAlt, isShift, key) of a built-in command, if it has one.
pub fn shortcut_of(cmd: u32) -> Option<(bool, bool, bool, u8)> {
    SHORTCUTS.iter().find(|s| s.cmd == cmd).map(|s| (s.mods & CTRL != 0, s.mods & ALT != 0, s.mods & SHIFT != 0, s.key as u8))
}

fn label(text: &str, cmd: u32) -> Vec<u16> {
    match SHORTCUTS.iter().find(|s| s.cmd == cmd) {
        Some(s) => util::wide(&format!("{text}\t{}", shortcut_text(s.mods, s.key))),
        None => util::wide(text),
    }
}

/// Accelerator table: built-in shortcuts plus those requested by plugins.
pub fn build_accelerators() -> HACCEL {
    let mut accels: Vec<ACCEL> = Vec::with_capacity(SHORTCUTS.len() + 16);
    let mut push = |mods: u8, key: u16, cmd: u32| {
        if mods & NATIVE != 0 || key == 0 || cmd > 0xFFFF {
            return;
        }
        let mut f = FVIRTKEY;
        if mods & CTRL != 0 {
            f |= FCONTROL;
        }
        if mods & ALT != 0 {
            f |= FALT;
        }
        if mods & SHIFT != 0 {
            f |= FSHIFT;
        }
        accels.push(ACCEL { fVirt: f, key, cmd: cmd as u16 });
    };
    for s in SHORTCUTS.iter().chain(HIDDEN_SHORTCUTS) {
        push(s.mods, s.key, s.cmd);
    }
    for (cmd, ctrl, alt, shift, key) in app().plugins.shortcuts() {
        let mods = if ctrl { CTRL } else { 0 } | if alt { ALT } else { 0 } | if shift { SHIFT } else { 0 };
        // Built-in shortcuts win over plugin shortcuts.
        if !SHORTCUTS.iter().chain(HIDDEN_SHORTCUTS).any(|s| s.key == key as u16 && s.mods & 7 == mods) {
            push(mods, key as u16, cmd);
        }
    }
    unsafe { CreateAcceleratorTableW(accels.as_ptr(), accels.len() as i32) }
}

// ---------------------------------------------------------------------------
// Menu construction
// ---------------------------------------------------------------------------

struct Builder {
    menu: HMENU,
}

impl Builder {
    fn new() -> Builder {
        Builder { menu: unsafe { CreatePopupMenu() } }
    }

    fn item(&mut self, text: &str, cmd: u32) -> &mut Self {
        let w = label(text, cmd);
        unsafe { AppendMenuW(self.menu, MF_STRING, cmd as usize, w.as_ptr()) };
        self
    }

    fn sep(&mut self) -> &mut Self {
        unsafe { AppendMenuW(self.menu, MF_SEPARATOR, 0, std::ptr::null()) };
        self
    }

    fn sub(&mut self, text: &str, build: impl FnOnce(&mut Builder)) -> &mut Self {
        let mut b = Builder::new();
        build(&mut b);
        let w = util::wide(text);
        unsafe { AppendMenuW(self.menu, MF_POPUP, b.menu as usize, w.as_ptr()) };
        self
    }
}

fn top(bar: HMENU, text: &str, build: impl FnOnce(&mut Builder)) -> HMENU {
    let mut b = Builder::new();
    build(&mut b);
    let w = util::wide(text);
    unsafe { AppendMenuW(bar, MF_POPUP, b.menu as usize, w.as_ptr()) };
    b.menu
}

pub fn build() -> HMENU {
    let bar = unsafe { CreateMenu() };

    top(bar, "&File", |m| {
        m.item("&New", IDM_FILE_NEW)
            .item("&Open...", IDM_FILE_OPEN)
            .sub("Open Containing Folder", |m| {
                m.item("Explorer", IDM_FILE_OPEN_FOLDER).item("cmd", IDM_FILE_OPEN_CMD).item("PowerShell", IDM_FILE_OPEN_POWERSHELL);
            })
            .item("Open in Default Viewer", IDM_FILE_OPEN_DEFAULT_VIEWER)
            .item("Re&load from Disk", IDM_FILE_RELOAD)
            .item("&Save", IDM_FILE_SAVE)
            .item("Save &As...", IDM_FILE_SAVEAS)
            .item("Save a Copy As...", IDM_FILE_SAVECOPYAS)
            .item("Sav&e All", IDM_FILE_SAVEALL)
            .item("Rename...", IDM_FILE_RENAME)
            .item("&Close", IDM_FILE_CLOSE)
            .item("Clos&e All", IDM_FILE_CLOSEALL)
            .sub("Close Multiple Documents", |m| {
                m.item("Close All but Active Document", IDM_FILE_CLOSEALL_BUT_CURRENT)
                    .item("Close All to the Left", IDM_FILE_CLOSEALL_TOLEFT)
                    .item("Close All to the Right", IDM_FILE_CLOSEALL_TORIGHT)
                    .item("Close All Unchanged", IDM_FILE_CLOSEALL_UNCHANGED);
            })
            .item("Move to Recycle Bin", IDM_FILE_DELETE)
            .sep()
            .item("Load Session...", IDM_FILE_LOADSESSION)
            .item("Save Session...", IDM_FILE_SAVESESSION)
            .sep()
            .item("Print...", IDM_FILE_PRINT)
            .sep()
            .sub("Recent Files", |m| {
                m.item("Restore Recent Closed File", IDM_FILE_RESTORELASTCLOSEDFILE)
                    .item("Open All Recent Files", IDM_OPEN_ALL_RECENT_FILE)
                    .item("Empty Recent Files List", IDM_CLEAN_RECENT_FILE_LIST)
                    .sep();
            })
            .sep()
            .item("E&xit", IDM_FILE_EXIT);
    });

    top(bar, "&Edit", |m| {
        m.item("&Undo", IDM_EDIT_UNDO)
            .item("&Redo", IDM_EDIT_REDO)
            .sep()
            .item("Cu&t", IDM_EDIT_CUT)
            .item("&Copy", IDM_EDIT_COPY)
            .item("&Paste", IDM_EDIT_PASTE)
            .item("&Delete", IDM_EDIT_DELETE)
            .item("Select A&ll", IDM_EDIT_SELECTALL)
            .item("Begin/End Select", IDM_EDIT_BEGINENDSELECT)
            .sep()
            .sub("Insert", |m| {
                m.item("Date Time (short)", IDM_EDIT_INSERT_DATETIME_SHORT).item("Date Time (long)", IDM_EDIT_INSERT_DATETIME_LONG);
            })
            .sub("Copy to Clipboard", |m| {
                m.item("Copy Current Full File Path", IDM_EDIT_FULLPATHTOCLIP)
                    .item("Copy Current Filename", IDM_EDIT_FILENAMETOCLIP)
                    .item("Copy Current Dir. Path", IDM_EDIT_CURRENTDIRTOCLIP)
                    .sep()
                    .item("Copy All Filenames", IDM_EDIT_COPY_ALL_NAMES)
                    .item("Copy All File Paths", IDM_EDIT_COPY_ALL_PATHS);
            })
            .sub("Indent", |m| {
                m.item("Increase Line Indent", IDM_EDIT_INS_TAB).item("Decrease Line Indent", IDM_EDIT_RMV_TAB);
            })
            .sub("Convert Case to", |m| {
                m.item("&UPPERCASE", IDM_EDIT_UPPERCASE)
                    .item("&lowercase", IDM_EDIT_LOWERCASE)
                    .item("&Proper Case", IDM_EDIT_PROPERCASE_FORCE)
                    .item("Proper Case (blend)", IDM_EDIT_PROPERCASE_BLEND)
                    .item("&Sentence case", IDM_EDIT_SENTENCECASE_FORCE)
                    .item("Sentence case (blend)", IDM_EDIT_SENTENCECASE_BLEND)
                    .item("&iNVERT cASE", IDM_EDIT_INVERTCASE)
                    .item("&ranDOm CasE", IDM_EDIT_RANDOMCASE);
            })
            .sub("Line Operations", |m| {
                m.item("Duplicate Current Line", IDM_EDIT_DUP_LINE)
                    .item("Remove Duplicate Lines", IDM_EDIT_REMOVE_ANY_DUP_LINES)
                    .item("Remove Consecutive Duplicate Lines", IDM_EDIT_REMOVE_CONSECUTIVE_DUP_LINES)
                    .item("Split Lines", IDM_EDIT_SPLIT_LINES)
                    .item("Join Lines", IDM_EDIT_JOIN_LINES)
                    .item("Move Up Current Line", IDM_EDIT_LINE_UP)
                    .item("Move Down Current Line", IDM_EDIT_LINE_DOWN)
                    .item("Remove Empty Lines", IDM_EDIT_REMOVEEMPTYLINES)
                    .item("Remove Empty Lines (Containing Blank characters)", IDM_EDIT_REMOVEEMPTYLINESWITHBLANK)
                    .item("Insert Blank Line Above Current", IDM_EDIT_BLANKLINEABOVECURRENT)
                    .item("Insert Blank Line Below Current", IDM_EDIT_BLANKLINEBELOWCURRENT)
                    .item("Reverse Line Order", IDM_EDIT_SORTLINES_REVERSE_ORDER)
                    .item("Randomize Line Order", IDM_EDIT_SORTLINES_RANDOMLY)
                    .sep()
                    .item("Sort Lines Lexicographically Ascending", IDM_EDIT_SORTLINES_LEXICOGRAPHIC_ASCENDING)
                    .item("Sort Lines Lex. Ascending Ignoring Case", IDM_EDIT_SORTLINES_LEXICO_CASE_INSENS_ASCENDING)
                    .item("Sort Lines As Integers Ascending", IDM_EDIT_SORTLINES_INTEGER_ASCENDING)
                    .item("Sort Lines As Decimals (Comma) Ascending", IDM_EDIT_SORTLINES_DECIMALCOMMA_ASCENDING)
                    .item("Sort Lines As Decimals (Dot) Ascending", IDM_EDIT_SORTLINES_DECIMALDOT_ASCENDING)
                    .item("Sort Lines By Length Ascending", IDM_EDIT_SORTLINES_LENGTH_ASCENDING)
                    .sep()
                    .item("Sort Lines Lexicographically Descending", IDM_EDIT_SORTLINES_LEXICOGRAPHIC_DESCENDING)
                    .item("Sort Lines Lex. Descending Ignoring Case", IDM_EDIT_SORTLINES_LEXICO_CASE_INSENS_DESCENDING)
                    .item("Sort Lines As Integers Descending", IDM_EDIT_SORTLINES_INTEGER_DESCENDING)
                    .item("Sort Lines As Decimals (Comma) Descending", IDM_EDIT_SORTLINES_DECIMALCOMMA_DESCENDING)
                    .item("Sort Lines As Decimals (Dot) Descending", IDM_EDIT_SORTLINES_DECIMALDOT_DESCENDING)
                    .item("Sort Lines By Length Descending", IDM_EDIT_SORTLINES_LENGTH_DESCENDING);
            })
            .sub("Comment/Uncomment", |m| {
                m.item("Toggle Single Line Comment", IDM_EDIT_BLOCK_COMMENT)
                    .item("Single Line Comment", IDM_EDIT_BLOCK_COMMENT_SET)
                    .item("Single Line Uncomment", IDM_EDIT_BLOCK_UNCOMMENT)
                    .item("Block Comment", IDM_EDIT_STREAM_COMMENT)
                    .item("Block Uncomment", IDM_EDIT_STREAM_UNCOMMENT);
            })
            .sub("Auto-Completion", |m| {
                m.item("Word Completion", IDM_EDIT_AUTOCOMPLETE_CURRENTFILE).item("Function Completion", IDM_EDIT_AUTOCOMPLETE);
            })
            .sub("EOL Conversion", |m| {
                m.item("Windows (CR LF)", IDM_FORMAT_TODOS).item("Unix (LF)", IDM_FORMAT_TOUNIX).item("Macintosh (CR)", IDM_FORMAT_TOMAC);
            })
            .sub("Blank Operations", |m| {
                m.item("Trim Trailing Space", IDM_EDIT_TRIMTRAILING)
                    .item("Trim Leading Space", IDM_EDIT_TRIMLINEHEAD)
                    .item("Trim Leading and Trailing Space", IDM_EDIT_TRIM_BOTH)
                    .item("EOL to Space", IDM_EDIT_EOL2WS)
                    .item("Trim both and EOL to Space", IDM_EDIT_TRIMALL)
                    .sep()
                    .item("TAB to Space", IDM_EDIT_TAB2SW)
                    .item("Space to TAB (All)", IDM_EDIT_SW2TAB_ALL)
                    .item("Space to TAB (Leading)", IDM_EDIT_SW2TAB_LEADING);
            })
            .sub("On Selection", |m| {
                m.item("Open File", IDM_EDIT_OPENSELECTEDFILETOEDIT)
                    .item("Open Containing Folder in Explorer", IDM_EDIT_OPENSELECTEDFILEFOLDERINEXPLORER)
                    .item("Search on Internet", IDM_EDIT_SEARCHONINTERNET);
            })
            .sep()
            .sub("Read-Only in Notepad++", |m| {
                m.item("Read-Only for Current Document", IDM_EDIT_TOGGLEREADONLY)
                    .item("Read-Only for All Documents", IDM_EDIT_SETREADONLYFORALLDOCS)
                    .item("Clear Read-Only for All Documents", IDM_EDIT_CLEARREADONLYFORALLDOCS);
            });
    });

    top(bar, "&Search", |m| {
        m.item("&Find...", IDM_SEARCH_FIND)
            .item("Find in Fi&les...", IDM_SEARCH_FINDINFILES)
            .item("Find &Next", IDM_SEARCH_FINDNEXT)
            .item("Find &Previous", IDM_SEARCH_FINDPREV)
            .item("&Select and Find Next", IDM_SEARCH_SETANDFINDNEXT)
            .item("&Select and Find Previous", IDM_SEARCH_SETANDFINDPREV)
            .item("Find (&Volatile) Next", IDM_SEARCH_VOLATILE_FINDNEXT)
            .item("Find (&Volatile) Previous", IDM_SEARCH_VOLATILE_FINDPREV)
            .item("&Replace...", IDM_SEARCH_REPLACE)
            .item("&Incremental Search", IDM_SEARCH_FINDINCREMENT)
            .item("Search Results &Window", IDM_FOCUS_ON_FOUND_RESULTS)
            .item("Next Search Result", IDM_SEARCH_GOTONEXTFOUND)
            .item("Previous Search Result", IDM_SEARCH_GOTOPREVFOUND)
            .item("&Go to...", IDM_SEARCH_GOTOLINE)
            .item("Go to &Matching Brace", IDM_SEARCH_GOTOMATCHINGBRACE)
            .item("Select All In-&between {} [] or ()", IDM_SEARCH_SELECTMATCHINGBRACES)
            .item("Mar&k...", IDM_SEARCH_MARK)
            .sep()
            .sub("Change History", |m| {
                m.item("Go to Next Change", IDM_SEARCH_CHANGED_NEXT)
                    .item("Go to Previous Change", IDM_SEARCH_CHANGED_PREV)
                    .item("Clear Change History", IDM_SEARCH_CLEAR_CHANGE_HISTORY);
            })
            .sep()
            .item("Clear All Marks", IDM_SEARCH_CLEARALLMARKS)
            .sub("Bookmark", |m| {
                m.item("Toggle Bookmark", IDM_SEARCH_TOGGLE_BOOKMARK)
                    .item("Next Bookmark", IDM_SEARCH_NEXT_BOOKMARK)
                    .item("Previous Bookmark", IDM_SEARCH_PREV_BOOKMARK)
                    .item("Clear All Bookmarks", IDM_SEARCH_CLEAR_BOOKMARKS)
                    .item("Cut Bookmarked Lines", IDM_SEARCH_CUTMARKEDLINES)
                    .item("Copy Bookmarked Lines", IDM_SEARCH_COPYMARKEDLINES)
                    .item("Paste to (Replace) Bookmarked Lines", IDM_SEARCH_PASTEMARKEDLINES)
                    .item("Remove Bookmarked Lines", IDM_SEARCH_DELETEMARKEDLINES)
                    .item("Remove Non-Bookmarked Lines", IDM_SEARCH_DELETEUNMARKEDLINES)
                    .item("Inverse Bookmark", IDM_SEARCH_INVERSEMARKS);
            });
    });

    top(bar, "&View", |m| {
        m.item("Always on Top", IDM_VIEW_ALWAYSONTOP)
            .item("Toggle Full Screen Mode", IDM_VIEW_FULLSCREENTOGGLE)
            .item("Post-It", IDM_VIEW_POSTIT)
            .sep()
            .sub("Show Symbol", |m| {
                m.item("Show Space and Tab", IDM_VIEW_TAB_SPACE)
                    .item("Show End of Line", IDM_VIEW_EOL)
                    .item("Show All Characters", IDM_VIEW_ALL_CHARACTERS)
                    .sep()
                    .item("Show Indent Guide", IDM_VIEW_INDENT_GUIDE)
                    .item("Show Wrap Symbol", IDM_VIEW_WRAP_SYMBOL);
            })
            .sub("Margins", |m| {
                m.item("Line Numbers", IDM_VIEW_LINENUMBER)
                    .item("Bookmarks", IDM_VIEW_SYMBOLMARGIN)
                    .item("Folding", IDM_VIEW_FOLDERMARGIN)
                    .item("Change History", IDM_VIEW_DOCCHANGEMARGIN);
            })
            .sub("Zoom", |m| {
                m.item("Zoom &In (Ctrl+Mouse Wheel Up)", IDM_VIEW_ZOOMIN)
                    .item("Zoom &Out (Ctrl+Mouse Wheel Down)", IDM_VIEW_ZOOMOUT)
                    .item("Restore Default Zoom", IDM_VIEW_ZOOMRESTORE);
            })
            .sub("Move/Clone Current Document", |m| {
                m.item("Move to Other View", IDM_VIEW_GOTO_ANOTHER_VIEW)
                    .item("Clone to Other View", IDM_VIEW_CLONE_TO_ANOTHER_VIEW)
                    .item("Move to New Instance", IDM_VIEW_GOTO_NEW_INSTANCE)
                    .item("Open in New Instance", IDM_VIEW_LOAD_IN_NEW_INSTANCE);
            })
            .sub("Tab", |m| {
                m.item("1st Tab", IDM_VIEW_TAB1)
                    .item("2nd Tab", IDM_VIEW_TAB2)
                    .item("3rd Tab", IDM_VIEW_TAB3)
                    .item("4th Tab", IDM_VIEW_TAB4)
                    .item("5th Tab", IDM_VIEW_TAB5)
                    .item("6th Tab", IDM_VIEW_TAB6)
                    .item("7th Tab", IDM_VIEW_TAB7)
                    .item("8th Tab", IDM_VIEW_TAB8)
                    .item("9th Tab", IDM_VIEW_TAB9)
                    .sep()
                    .item("First Tab", IDM_VIEW_TAB_START)
                    .item("Last Tab", IDM_VIEW_TAB_END)
                    .item("Next Tab", IDM_VIEW_TAB_NEXT)
                    .item("Previous Tab", IDM_VIEW_TAB_PREV)
                    .sep()
                    .item("Move Tab Forward", IDM_VIEW_TAB_MOVEFORWARD)
                    .item("Move Tab Backward", IDM_VIEW_TAB_MOVEBACKWARD);
            })
            .item("Word wrap", IDM_VIEW_WRAP)
            .item("Focus on Another View", IDM_VIEW_SWITCHTO_OTHER_VIEW)
            .item("Highlight Current Line", IDM_VIEW_CURLINE_HILITING)
            .sep()
            .item("Fold All", IDM_VIEW_FOLDALL)
            .item("Unfold All", IDM_VIEW_UNFOLDALL)
            .item("Collapse Current Level", IDM_VIEW_FOLD_CURRENT)
            .item("Uncollapse Current Level", IDM_VIEW_UNFOLD_CURRENT)
            .sub("Collapse Level", |m| {
                for (i, id) in [IDM_VIEW_FOLD_1, IDM_VIEW_FOLD_2, IDM_VIEW_FOLD_3, IDM_VIEW_FOLD_4, IDM_VIEW_FOLD_5, IDM_VIEW_FOLD_6, IDM_VIEW_FOLD_7, IDM_VIEW_FOLD_8].into_iter().enumerate() {
                    m.item(&(i + 1).to_string(), id);
                }
            })
            .sub("Uncollapse Level", |m| {
                for (i, id) in [IDM_VIEW_UNFOLD_1, IDM_VIEW_UNFOLD_2, IDM_VIEW_UNFOLD_3, IDM_VIEW_UNFOLD_4, IDM_VIEW_UNFOLD_5, IDM_VIEW_UNFOLD_6, IDM_VIEW_UNFOLD_7, IDM_VIEW_UNFOLD_8].into_iter().enumerate() {
                    m.item(&(i + 1).to_string(), id);
                }
            })
            .sep()
            .item("Summary...", IDM_VIEW_SUMMARY)
            .sep()
            .item("Hide Lines", IDM_VIEW_HIDELINES);
    });

    top(bar, "E&ncoding", |m| {
        m.item("ANSI", IDM_FORMAT_ANSI)
            .item("UTF-8", IDM_FORMAT_AS_UTF_8)
            .item("UTF-8-BOM", IDM_FORMAT_UTF_8)
            .item("UTF-16 BE BOM", IDM_FORMAT_UTF_16BE)
            .item("UTF-16 LE BOM", IDM_FORMAT_UTF_16LE)
            .sub("Character sets", |m| {
                for (i, (_, name)) in CODE_PAGES.iter().enumerate() {
                    m.item(name, ID_CHARSET_FIRST + 1 + i as u32);
                }
            })
            .sep()
            .item("Convert to ANSI", IDM_FORMAT_CONV2_ANSI)
            .item("Convert to UTF-8", IDM_FORMAT_CONV2_AS_UTF_8)
            .item("Convert to UTF-8-BOM", IDM_FORMAT_CONV2_UTF_8)
            .item("Convert to UTF-16 BE BOM", IDM_FORMAT_CONV2_UTF_16BE)
            .item("Convert to UTF-16 LE BOM", IDM_FORMAT_CONV2_UTF_16LE);
    });

    top(bar, "&Language", |m| {
        m.item("None (Normal Text)", IDM_LANG_TEXT).sep();
        // Grouped by first letter, like the compact language menu.
        let mut entries: Vec<(&str, u32)> = LANGS.iter().filter(|l| l.menu_id != 0 && !matches!(l.menu_id, IDM_LANG_TEXT | IDM_LANG_USER | IDM_LANG_EXTERNAL)).map(|l| (l.short_name, l.menu_id)).collect();
        entries.sort_by_key(|(n, _)| n.to_ascii_uppercase());
        let mut i = 0;
        while i < entries.len() {
            let letter = entries[i].0.chars().next().unwrap_or('?').to_ascii_uppercase();
            let mut j = i;
            while j < entries.len() && entries[j].0.chars().next().unwrap_or('?').to_ascii_uppercase() == letter {
                j += 1;
            }
            if j - i == 1 {
                m.item(entries[i].0, entries[i].1);
            } else {
                let group = &entries[i..j];
                m.sub(&letter.to_string(), |sm| {
                    for (name, id) in group {
                        sm.item(name, *id);
                    }
                });
            }
            i = j;
        }
    });

    top(bar, "Se&ttings", |m| {
        m.item("Preferences...", IDM_SETTING_PREFERENCE)
            .sub("Dark Mode", |m| {
                m.item("Follow Windows", ID_DARKMODE_AUTO).item("Light", ID_DARKMODE_LIGHT).item("Dark", ID_DARKMODE_DARK);
            })
            .sub("Theme", |_| {})
            .sep()
            .sub("Import", |m| {
                m.item("Import Plugin(s)...", IDM_SETTING_IMPORTPLUGIN).item("Import Style Theme(s)...", IDM_SETTING_IMPORTSTYLETHEMES);
            });
    });

    top(bar, "T&ools", |m| {
        m.sub("MD5", |m| {
            m.item("Generate from Selection into Clipboard", IDM_TOOL_MD5_GENERATEINTOCLIPBOARD);
        })
        .sub("SHA-1", |m| {
            m.item("Generate from Selection into Clipboard", IDM_TOOL_SHA1_GENERATEINTOCLIPBOARD);
        })
        .sub("SHA-256", |m| {
            m.item("Generate from Selection into Clipboard", IDM_TOOL_SHA256_GENERATEINTOCLIPBOARD);
        })
        .sub("SHA-512", |m| {
            m.item("Generate from Selection into Clipboard", IDM_TOOL_SHA512_GENERATEINTOCLIPBOARD);
        });
    });

    top(bar, "&Macro", |m| {
        m.item("Start Recording", IDM_MACRO_STARTRECORDINGMACRO)
            .item("Stop Recording", IDM_MACRO_STOPRECORDINGMACRO)
            .item("Playback", IDM_MACRO_PLAYBACKRECORDEDMACRO)
            .item("Run a Macro Multiple Times...", IDM_MACRO_RUNMULTIMACRODLG);
    });

    top(bar, "&Run", |m| {
        m.item("&Run...", IDM_EXECUTE);
    });

    top(bar, "&Plugins", |m| {
        m.item("Open Plugins Folder...", IDM_SETTING_OPENPLUGINSDIR);
    });

    top(bar, "&Window", |m| {
        m.sub("Sort By", |m| {
            m.item("Name A to Z", IDM_WINDOW_SORT_FN_ASC)
                .item("Name Z to A", IDM_WINDOW_SORT_FN_DSC)
                .item("Path A to Z", IDM_WINDOW_SORT_FP_ASC)
                .item("Path Z to A", IDM_WINDOW_SORT_FP_DSC);
        })
        .sep();
    });

    top(bar, "&?", |m| {
        m.item("Command Line Arguments...", IDM_CMDLINEARGUMENTS).sep().item("Debug Info...", IDM_DEBUGINFO).item("About Notepad++", IDM_ABOUT);
    });

    bar
}

pub fn plugins_menu() -> HMENU {
    unsafe { GetSubMenu(app().menu.get(), MENU_PLUGINS) }
}

// ---------------------------------------------------------------------------
// State updates when a popup opens
// ---------------------------------------------------------------------------

unsafe fn check(menu: HMENU, id: u32, on: bool) {
    CheckMenuItem(menu, id, MF_BYCOMMAND | if on { MF_CHECKED } else { MF_UNCHECKED });
}

unsafe fn enable(menu: HMENU, id: u32, on: bool) {
    EnableMenuItem(menu, id, MF_BYCOMMAND | if on { MF_ENABLED } else { MF_GRAYED });
}

unsafe fn radio(menu: HMENU, ids: &[u32], selected: Option<u32>) {
    for id in ids {
        let mut mii: MENUITEMINFOW = std::mem::zeroed();
        mii.cbSize = std::mem::size_of::<MENUITEMINFOW>() as u32;
        mii.fMask = MIIM_FTYPE | MIIM_STATE;
        mii.fType = MFT_RADIOCHECK;
        mii.fState = if Some(*id) == selected { MFS_CHECKED } else { MFS_UNCHECKED };
        SetMenuItemInfoW(menu, *id, 0, &mii);
    }
}

unsafe fn remove_from(menu: HMENU, first_pos: i32) {
    while GetMenuItemCount(menu) > first_pos {
        DeleteMenu(menu, first_pos as u32, MF_BYPOSITION);
    }
}

/// Lazily refreshes check marks, enabled states and dynamic lists. Doing this
/// only when a popup is opened keeps typing and startup free of menu work.
pub fn on_init_popup(popup: HMENU) {
    let a = app();
    let main = a.menu.get();
    let sci = a.sci();
    let id = a.current_id();
    let s = a.settings.borrow().clone();
    let (dirty, has_path, enc, eol, lang, ro) = a.buf(id, |b| (b.dirty, b.path.is_some(), b.encoding, b.eol, b.lang, b.user_read_only)).unwrap_or((false, false, Encoding::Utf8, Eol::Windows, 0, false));
    unsafe {
        let has_sel = sci.sel_start() != sci.sel_end();
        // The same ids can only live in one popup, so updating by command on
        // the main menu covers nested popups as well.
        enable(main, IDM_FILE_SAVE, dirty || !has_path);
        enable(main, IDM_FILE_RELOAD, has_path);
        enable(main, IDM_FILE_DELETE, has_path);
        enable(main, IDM_FILE_OPEN_FOLDER, has_path);
        enable(main, IDM_FILE_OPEN_CMD, has_path);
        enable(main, IDM_FILE_OPEN_POWERSHELL, has_path);
        enable(main, IDM_FILE_OPEN_DEFAULT_VIEWER, has_path);
        enable(main, IDM_FILE_RESTORELASTCLOSEDFILE, !a.recently_closed.borrow().is_empty());
        enable(main, IDM_EDIT_UNDO, sci.call(SCI_CANUNDO, 0, 0) != 0);
        enable(main, IDM_EDIT_REDO, sci.call(SCI_CANREDO, 0, 0) != 0);
        enable(main, IDM_EDIT_CUT, has_sel);
        enable(main, IDM_EDIT_COPY, has_sel);
        enable(main, IDM_EDIT_DELETE, has_sel);
        enable(main, IDM_EDIT_PASTE, sci.call(SCI_CANPASTE, 0, 0) != 0);
        check(main, IDM_EDIT_TOGGLEREADONLY, ro);

        check(main, IDM_VIEW_ALWAYSONTOP, s.always_on_top);
        check(main, IDM_VIEW_FULLSCREENTOGGLE, a.fullscreen_active());
        check(main, IDM_VIEW_WRAP, s.word_wrap);
        check(main, IDM_VIEW_TAB_SPACE, s.show_whitespace && !s.show_eol);
        check(main, IDM_VIEW_EOL, s.show_eol && !s.show_whitespace);
        check(main, IDM_VIEW_ALL_CHARACTERS, s.show_eol && s.show_whitespace);
        check(main, IDM_VIEW_INDENT_GUIDE, s.indent_guides);
        check(main, IDM_VIEW_WRAP_SYMBOL, sci.call(SCI_GETWRAPVISUALFLAGS, 0, 0) != 0);
        check(main, IDM_VIEW_LINENUMBER, s.line_numbers);
        check(main, IDM_VIEW_SYMBOLMARGIN, s.bookmark_margin);
        check(main, IDM_VIEW_FOLDERMARGIN, s.fold_margin);
        check(main, IDM_VIEW_DOCCHANGEMARGIN, s.change_history);
        check(main, IDM_VIEW_CURLINE_HILITING, s.current_line_highlight);
        enable(main, IDM_VIEW_SWITCHTO_OTHER_VIEW, a.views[0].visible.get() && a.views[1].visible.get());

        let enc_id = match enc {
            Encoding::Ansi(0) => Some(IDM_FORMAT_ANSI),
            Encoding::Ansi(cp) => CODE_PAGES.iter().position(|(c, _)| *c == cp).map(|i| ID_CHARSET_FIRST + 1 + i as u32),
            Encoding::Utf8 => Some(IDM_FORMAT_AS_UTF_8),
            Encoding::Utf8Bom => Some(IDM_FORMAT_UTF_8),
            Encoding::Utf16BeBom | Encoding::Utf16Be => Some(IDM_FORMAT_UTF_16BE),
            Encoding::Utf16LeBom | Encoding::Utf16Le => Some(IDM_FORMAT_UTF_16LE),
        };
        let mut enc_ids = vec![IDM_FORMAT_ANSI, IDM_FORMAT_AS_UTF_8, IDM_FORMAT_UTF_8, IDM_FORMAT_UTF_16BE, IDM_FORMAT_UTF_16LE];
        enc_ids.extend((0..CODE_PAGES.len() as u32).map(|i| ID_CHARSET_FIRST + 1 + i));
        radio(main, &enc_ids, enc_id);
        let eol_id = match eol {
            Eol::Windows => IDM_FORMAT_TODOS,
            Eol::Unix => IDM_FORMAT_TOUNIX,
            Eol::Mac => IDM_FORMAT_TOMAC,
        };
        radio(main, &[IDM_FORMAT_TODOS, IDM_FORMAT_TOUNIX, IDM_FORMAT_TOMAC], None);
        for i in [IDM_FORMAT_TODOS, IDM_FORMAT_TOUNIX, IDM_FORMAT_TOMAC] {
            enable(main, i, i != eol_id);
        }

        let recording = a.editor.recording.get();
        let has_macro = !a.editor.macro_steps.borrow().is_empty();
        enable(main, IDM_MACRO_STOPRECORDINGMACRO, recording);
        enable(main, IDM_MACRO_PLAYBACKRECORDEDMACRO, !recording && has_macro);
        enable(main, IDM_MACRO_RUNMULTIMACRODLG, !recording && has_macro);

        radio(main, &[ID_DARKMODE_AUTO, ID_DARKMODE_LIGHT, ID_DARKMODE_DARK], Some(match s.dark_mode {
            crate::config::DarkMode::Auto => ID_DARKMODE_AUTO,
            crate::config::DarkMode::Light => ID_DARKMODE_LIGHT,
            crate::config::DarkMode::Dark => ID_DARKMODE_DARK,
        }));

        // Dynamic popups.
        let file_menu = GetSubMenu(main, MENU_FILE);
        let lang_menu = GetSubMenu(main, MENU_LANGUAGE);
        let settings_menu = GetSubMenu(main, MENU_SETTINGS);
        let window_menu = GetSubMenu(main, MENU_WINDOW);
        if popup == lang_menu || GetMenuItemID(popup, 0) != u32::MAX && langs::lang_from_menu_id(GetMenuItemID(popup, 0)).is_some() {
            let ids: Vec<u32> = LANGS.iter().map(|l| l.menu_id).filter(|i| *i != 0).collect();
            let cur = langs::info(lang).menu_id;
            radio(main, &ids, Some(if cur == 0 { IDM_LANG_JS } else { cur }));
        }
        if is_recent_popup(file_menu, popup) {
            remove_from(popup, 4);
            for (i, p) in s.recent.iter().enumerate() {
                let text = util::wide(&format!("{}: {}", i + 1, p.display().to_string().replace('&', "&&")));
                AppendMenuW(popup, MF_STRING, (ID_RECENT_FIRST + i as u32) as usize, text.as_ptr());
            }
            enable(main, IDM_OPEN_ALL_RECENT_FILE, !s.recent.is_empty());
            enable(main, IDM_CLEAN_RECENT_FILE_LIST, !s.recent.is_empty());
        }
        if GetSubMenu(settings_menu, 2) == popup {
            remove_from(popup, 0);
            let w = util::wide("Default (stylers.xml)");
            AppendMenuW(popup, MF_STRING, ID_THEME_FIRST as usize, w.as_ptr());
            let themes = commands::list_themes();
            for (i, p) in themes.iter().enumerate().take((ID_THEME_LAST - ID_THEME_FIRST - 1) as usize) {
                let name = p.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let w = util::wide(&name.replace('&', "&&"));
                AppendMenuW(popup, MF_STRING, (ID_THEME_FIRST + 1 + i as u32) as usize, w.as_ptr());
            }
            let selected = if s.theme_file.is_empty() { Some(ID_THEME_FIRST) } else { themes.iter().position(|p| util::same_path(p, std::path::Path::new(&s.theme_file))).map(|i| ID_THEME_FIRST + 1 + i as u32) };
            let ids: Vec<u32> = (ID_THEME_FIRST..=ID_THEME_FIRST + themes.len() as u32).collect();
            radio(popup, &ids, selected);
        }
        if popup == window_menu {
            remove_from(popup, 2);
            let view = a.active_view.get();
            let docs = a.views[view].docs.borrow().clone();
            for (i, d) in docs.iter().enumerate().take((IDM_WINDOW_MRU_LIMIT - IDM_WINDOW_MRU_FIRST) as usize) {
                let name = a.buf(*d, |b| b.full_path_string()).unwrap_or_default();
                let text = util::wide(&format!("{}: {}", i + 1, name.replace('&', "&&")));
                AppendMenuW(popup, MF_STRING | if *d == id { MF_CHECKED } else { 0 }, (IDM_WINDOW_MRU_FIRST + i as u32) as usize, text.as_ptr());
            }
        }
    }
}

unsafe fn is_recent_popup(file_menu: HMENU, popup: HMENU) -> bool {
    GetMenuItemID(popup, 0) == IDM_FILE_RESTORELASTCLOSEDFILE && popup != file_menu
}

// ---------------------------------------------------------------------------
// Context menus
// ---------------------------------------------------------------------------

unsafe fn track(menu: HMENU, pt: POINT, flags: u32) {
    let a = app();
    let cmd = TrackPopupMenu(menu, flags | TPM_RETURNCMD, pt.x, pt.y, 0, a.hwnd(), std::ptr::null());
    DestroyMenu(menu);
    if cmd > 0 {
        commands::execute(cmd as u32);
    }
}

pub fn show_tab_context_menu(pt: POINT) {
    let mut m = Builder::new();
    m.item("Close", IDM_FILE_CLOSE)
        .sub("Close Multiple Tabs", |m| {
            m.item("Close All BUT This", IDM_FILE_CLOSEALL_BUT_CURRENT)
                .item("Close All to the Left", IDM_FILE_CLOSEALL_TOLEFT)
                .item("Close All to the Right", IDM_FILE_CLOSEALL_TORIGHT)
                .item("Close All Unchanged", IDM_FILE_CLOSEALL_UNCHANGED);
        })
        .item("Save", IDM_FILE_SAVE)
        .item("Save As...", IDM_FILE_SAVEAS)
        .item("Rename...", IDM_FILE_RENAME)
        .item("Reload", IDM_FILE_RELOAD)
        .item("Move to Recycle Bin", IDM_FILE_DELETE)
        .sep()
        .sub("Open into", |m| {
            m.item("Open Containing Folder in Explorer", IDM_FILE_OPEN_FOLDER)
                .item("Open Containing Folder in cmd", IDM_FILE_OPEN_CMD)
                .item("Open in Default Viewer", IDM_FILE_OPEN_DEFAULT_VIEWER);
        })
        .sub("Copy to Clipboard", |m| {
            m.item("Copy Full File Path", IDM_EDIT_FULLPATHTOCLIP).item("Copy Filename", IDM_EDIT_FILENAMETOCLIP).item("Copy Current Dir. Path", IDM_EDIT_CURRENTDIRTOCLIP);
        })
        .sep()
        .item("Read-Only", IDM_EDIT_TOGGLEREADONLY)
        .sep()
        .item("Move to Other View", IDM_VIEW_GOTO_ANOTHER_VIEW)
        .item("Clone to Other View", IDM_VIEW_CLONE_TO_ANOTHER_VIEW);
    let a = app();
    let (has_path, ro) = a.buf(a.current_id(), |b| (b.path.is_some(), b.user_read_only)).unwrap_or((false, false));
    unsafe {
        for id in [IDM_FILE_RELOAD, IDM_FILE_DELETE, IDM_FILE_OPEN_FOLDER, IDM_FILE_OPEN_CMD, IDM_FILE_OPEN_DEFAULT_VIEWER] {
            enable(m.menu, id, has_path);
        }
        check(m.menu, IDM_EDIT_TOGGLEREADONLY, ro);
        track(m.menu, pt, TPM_LEFTALIGN | TPM_TOPALIGN);
    }
}

/// Editor context menu (right click in a Scintilla view).
pub fn show_editor_context_menu(pt: POINT) {
    let mut m = Builder::new();
    m.item("Cut", IDM_EDIT_CUT)
        .item("Copy", IDM_EDIT_COPY)
        .item("Paste", IDM_EDIT_PASTE)
        .item("Delete", IDM_EDIT_DELETE)
        .item("Select All", IDM_EDIT_SELECTALL)
        .item("Begin/End Select", IDM_EDIT_BEGINENDSELECT)
        .sep()
        .item("UPPERCASE", IDM_EDIT_UPPERCASE)
        .item("lowercase", IDM_EDIT_LOWERCASE)
        .sep()
        .item("Open File", IDM_EDIT_OPENSELECTEDFILETOEDIT)
        .item("Search on Internet", IDM_EDIT_SEARCHONINTERNET)
        .sep()
        .item("Toggle Single Line Comment", IDM_EDIT_BLOCK_COMMENT)
        .item("Block Comment", IDM_EDIT_STREAM_COMMENT)
        .item("Block Uncomment", IDM_EDIT_STREAM_UNCOMMENT)
        .sep()
        .item("Toggle Bookmark", IDM_SEARCH_TOGGLE_BOOKMARK)
        .item("Hide Lines", IDM_VIEW_HIDELINES);
    let sci = app().sci();
    let has_sel = sci.sel_start() != sci.sel_end();
    unsafe {
        for id in [IDM_EDIT_CUT, IDM_EDIT_COPY, IDM_EDIT_DELETE] {
            enable(m.menu, id, has_sel);
        }
        enable(m.menu, IDM_EDIT_PASTE, sci.call(SCI_CANPASTE, 0, 0) != 0);
        track(m.menu, pt, TPM_LEFTALIGN | TPM_TOPALIGN);
    }
}

/// Popup shown when a status bar section is clicked.
pub fn show_status_menu(part: usize, pt: POINT) {
    let a = app();
    let id = a.current_id();
    let mut m = Builder::new();
    match part {
        statusbar::PART_EOL => {
            m.item("Windows (CR LF)", IDM_FORMAT_TODOS).item("Unix (LF)", IDM_FORMAT_TOUNIX).item("Macintosh (CR)", IDM_FORMAT_TOMAC);
            let eol = a.buf(id, |b| b.eol).unwrap_or(Eol::Windows);
            unsafe {
                radio(m.menu, &[IDM_FORMAT_TODOS, IDM_FORMAT_TOUNIX, IDM_FORMAT_TOMAC], Some(match eol {
                    Eol::Windows => IDM_FORMAT_TODOS,
                    Eol::Unix => IDM_FORMAT_TOUNIX,
                    Eol::Mac => IDM_FORMAT_TOMAC,
                }));
            }
        }
        statusbar::PART_ENCODING => {
            m.item("ANSI", IDM_FORMAT_ANSI)
                .item("UTF-8", IDM_FORMAT_AS_UTF_8)
                .item("UTF-8-BOM", IDM_FORMAT_UTF_8)
                .item("UTF-16 BE BOM", IDM_FORMAT_UTF_16BE)
                .item("UTF-16 LE BOM", IDM_FORMAT_UTF_16LE)
                .sep()
                .item("Convert to ANSI", IDM_FORMAT_CONV2_ANSI)
                .item("Convert to UTF-8", IDM_FORMAT_CONV2_AS_UTF_8)
                .item("Convert to UTF-8-BOM", IDM_FORMAT_CONV2_UTF_8)
                .item("Convert to UTF-16 BE BOM", IDM_FORMAT_CONV2_UTF_16BE)
                .item("Convert to UTF-16 LE BOM", IDM_FORMAT_CONV2_UTF_16LE);
        }
        statusbar::PART_DOC_TYPE => {
            // Reuse the Language menu of the menu bar.
            unsafe {
                let lang_menu = GetSubMenu(a.menu.get(), MENU_LANGUAGE);
                on_init_popup(lang_menu);
                let cmd = TrackPopupMenu(lang_menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD, pt.x, pt.y, 0, a.hwnd(), std::ptr::null());
                if cmd > 0 {
                    commands::execute(cmd as u32);
                }
            }
            return;
        }
        statusbar::PART_TYPING_MODE => {
            commands::execute(commands::CMD_TOGGLE_OVERTYPE);
            return;
        }
        statusbar::PART_CUR_POS => {
            commands::execute(IDM_SEARCH_GOTOLINE);
            return;
        }
        _ => return,
    }
    unsafe { track(m.menu, pt, TPM_LEFTALIGN | TPM_BOTTOMALIGN) };
}
