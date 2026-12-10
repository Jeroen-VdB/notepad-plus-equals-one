//! Configuration of the Scintilla views (margins, markers, colours) and the
//! editing features driven by Scintilla notifications: brace matching, smart
//! highlighting, auto-indent, word completion, clickable links and macros.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::ffi::CString;

use crate::app::app;
use crate::langs::{self, *};
use crate::sci::*;
use crate::stylers::Stylers;

pub const MARGIN_LINENUMBER: usize = 0;
pub const MARGIN_SYMBOL: usize = 1;
pub const MARGIN_CHANGEHISTORY: usize = 2;
pub const MARGIN_FOLDER: usize = 3;

pub const MARK_BOOKMARK: u32 = 20;
pub const MARK_HIDELINESBEGIN: u32 = 19;
pub const MARK_HIDELINESEND: u32 = 18;
pub const URL_INDIC: u32 = 8;
pub const FINDDLG_HIGHLIGHT_INDIC: u32 = 30;

pub const DEFAULT_MOD_MASK: u32 = SC_MOD_DELETETEXT | SC_MOD_INSERTTEXT | SC_PERFORMED_UNDO | SC_PERFORMED_REDO | SC_MOD_CHANGEINDICATOR;

pub enum MacroStep {
    /// A recorded Scintilla message; `text` holds the lParam string if any.
    Sci { msg: u32, wparam: usize, lparam: isize, text: Option<CString> },
    /// A menu command.
    Command(u32),
}

pub struct EditorState {
    pub recording: Cell<bool>,
    pub playing: Cell<bool>,
    pub macro_steps: RefCell<Vec<MacroStep>>,
    /// Extra SCN_MODIFIED flags requested by plugins.
    pub extra_mod_mask: Cell<u32>,
    /// Set while a recorded menu command runs: the Scintilla messages it
    /// sends are part of that command, not separate macro steps.
    pub suppress_record: Cell<bool>,
    line_digits: [Cell<i32>; 2],
    smart_active: [Cell<bool>; 2],
    links_dirty: [Cell<bool>; 2],
}

impl EditorState {
    pub fn new() -> EditorState {
        EditorState {
            recording: Cell::new(false),
            playing: Cell::new(false),
            macro_steps: RefCell::new(Vec::new()),
            extra_mod_mask: Cell::new(0),
            suppress_record: Cell::new(false),
            line_digits: [Cell::new(0), Cell::new(0)],
            smart_active: [Cell::new(false), Cell::new(false)],
            links_dirty: [Cell::new(true), Cell::new(true)],
        }
    }
}

fn scale(v: i32) -> isize {
    (v * app().dpi.get() as i32 / 96) as isize
}

/// One-time setup of a freshly created Scintilla control.
pub fn init_view(sci: &Sci) {
    let a = app();
    let s = a.settings.borrow();
    sci.call(SCI_SETCODEPAGE, SC_CP_UTF8 as usize, 0);
    if s.direct_write {
        sci.call(SCI_SETTECHNOLOGY, SC_TECHNOLOGY_DIRECTWRITE as usize, 0);
    }
    sci.call(SCI_SETFONTQUALITY, SC_EFF_QUALITY_LCD_OPTIMIZED as usize, 0);
    sci.call(SCI_SETMODEVENTMASK, (DEFAULT_MOD_MASK | a.editor.extra_mod_mask.get()) as usize, 0);
    sci.call(SCI_SETIDLESTYLING, SC_IDLESTYLING_ALL as usize, 0);
    sci.call(SCI_SETLAYOUTCACHE, SC_CACHE_PAGE as usize, 0);
    sci.call(SCI_SETSCROLLWIDTHTRACKING, 1, 0);
    sci.call(SCI_SETSCROLLWIDTH, 1, 0);
    sci.call(SCI_SETMULTIPLESELECTION, 1, 0);
    sci.call(SCI_SETADDITIONALSELECTIONTYPING, 1, 0);
    sci.call(SCI_SETVIRTUALSPACEOPTIONS, SCVS_RECTANGULARSELECTION as usize, 0);
    sci.call(SCI_SETMULTIPASTE, SC_MULTIPASTE_EACH as usize, 0);
    sci.call(SCI_AUTOCSETMULTI, SC_MULTIAUTOC_EACH as usize, 0);
    sci.call(SCI_AUTOCSETIGNORECASE, 1, 0);
    sci.call(SCI_AUTOCSETORDER, SC_ORDER_PERFORMSORT as usize, 0);
    sci.call(SCI_AUTOCSETMAXHEIGHT, 12, 0);
    sci.call(SCI_SETCARETLINEVISIBLEALWAYS, 1, 0);
    sci.call(SCI_USEPOPUP, SC_POPUP_NEVER as usize, 0);
    sci.call(SCI_SETMOUSEDWELLTIME, 600, 0);
    sci.call(SCI_SETENDATLASTLINE, 1, 0);

    // Margins.
    sci.call(SCI_SETMARGINS, 4, 0);
    sci.call(SCI_SETMARGINTYPEN, MARGIN_LINENUMBER, SC_MARGIN_NUMBER as isize);
    sci.call(SCI_SETMARGINMASKN, MARGIN_FOLDER, SC_MASK_FOLDERS as isize);
    sci.call(SCI_SETMARGINMASKN, MARGIN_SYMBOL, ((1 << MARK_BOOKMARK) | (1 << MARK_HIDELINESBEGIN) | (1 << MARK_HIDELINESEND)) as isize);
    let history_mask = (1u32 << SC_MARKNUM_HISTORY_REVERTED_TO_ORIGIN)
        | (1 << SC_MARKNUM_HISTORY_SAVED)
        | (1 << SC_MARKNUM_HISTORY_MODIFIED)
        | (1 << SC_MARKNUM_HISTORY_REVERTED_TO_MODIFIED);
    sci.call(SCI_SETMARGINMASKN, MARGIN_CHANGEHISTORY, history_mask as isize);
    sci.call(SCI_SETMARGINSENSITIVEN, MARGIN_SYMBOL, 1);
    sci.call(SCI_SETMARGINSENSITIVEN, MARGIN_FOLDER, 1);
    sci.call(SCI_SETFOLDFLAGS, SC_FOLDFLAG_LINEAFTER_CONTRACTED as usize, 0);
    sci.call(SCI_SETAUTOMATICFOLD, (SC_AUTOMATICFOLD_SHOW | SC_AUTOMATICFOLD_CLICK | SC_AUTOMATICFOLD_CHANGE) as usize, 0);

    // Fold markers: box tree.
    let fold_markers = [
        (SC_MARKNUM_FOLDEROPEN, SC_MARK_BOXMINUS),
        (SC_MARKNUM_FOLDER, SC_MARK_BOXPLUS),
        (SC_MARKNUM_FOLDERSUB, SC_MARK_VLINE),
        (SC_MARKNUM_FOLDERTAIL, SC_MARK_LCORNER),
        (SC_MARKNUM_FOLDEREND, SC_MARK_BOXPLUSCONNECTED),
        (SC_MARKNUM_FOLDEROPENMID, SC_MARK_BOXMINUSCONNECTED),
        (SC_MARKNUM_FOLDERMIDTAIL, SC_MARK_TCORNER),
    ];
    for (num, shape) in fold_markers {
        sci.call(SCI_MARKERDEFINE, num as usize, shape as isize);
    }
    sci.call(SCI_MARKERENABLEHIGHLIGHT, 1, 0);
    sci.call(SCI_MARKERDEFINE, MARK_BOOKMARK as usize, SC_MARK_BOOKMARK as isize);
    sci.call(SCI_MARKERDEFINE, MARK_HIDELINESBEGIN as usize, SC_MARK_ARROW as isize);
    sci.call(SCI_MARKERDEFINE, MARK_HIDELINESEND as usize, SC_MARK_ARROWDOWN as isize);

    // Indicators used for search marks and smart highlighting.
    for id in [
        SCE_UNIVERSAL_FOUND_STYLE_SMART,
        SCE_UNIVERSAL_FOUND_STYLE,
        SCE_UNIVERSAL_FOUND_STYLE_INC,
        SCE_UNIVERSAL_TAGMATCH,
        SCE_UNIVERSAL_TAGATTR,
        SCE_UNIVERSAL_FOUND_STYLE_EXT1,
        SCE_UNIVERSAL_FOUND_STYLE_EXT2,
        SCE_UNIVERSAL_FOUND_STYLE_EXT3,
        SCE_UNIVERSAL_FOUND_STYLE_EXT4,
        SCE_UNIVERSAL_FOUND_STYLE_EXT5,
        FINDDLG_HIGHLIGHT_INDIC,
    ] {
        sci.call(SCI_INDICSETSTYLE, id as usize, INDIC_ROUNDBOX as isize);
        sci.call(SCI_INDICSETALPHA, id as usize, 100);
        sci.call(SCI_INDICSETUNDER, id as usize, 1);
    }
    sci.call(SCI_INDICSETSTYLE, URL_INDIC as usize, INDIC_PLAIN as isize);
    sci.call(SCI_INDICSETHOVERSTYLE, URL_INDIC as usize, INDIC_FULLBOX as isize);
}

fn element(sci: &Sci, element: u32, colour: u32) {
    sci.call(SCI_SETELEMENTCOLOUR, element as usize, (colour | 0xFF00_0000) as isize);
}

/// Colours that do not depend on the language (selection, caret, margins...).
pub fn apply_global(sci: &Sci) {
    let a = app();
    let cfg = a.cfg();
    let st: &Stylers = &cfg.stylers;
    let fg_of = |name: &str, def: u32| st.global_by_name(name).and_then(|s| s.fg).unwrap_or(def);
    let bg_of = |name: &str, def: u32| st.global_by_name(name).and_then(|s| s.bg).unwrap_or(def);
    let dark = st.is_dark();

    if a.settings.borrow().current_line_highlight {
        element(sci, SC_ELEMENT_CARET_LINE_BACK, bg_of("Current line background colour", if dark { 0x3A3A3A } else { 0xFFE8E8 }));
    } else {
        sci.call(SCI_RESETELEMENTCOLOUR, SC_ELEMENT_CARET_LINE_BACK as usize, 0);
    }
    let sel_back = bg_of("Selected text colour", 0xC0C0C0);
    element(sci, SC_ELEMENT_SELECTION_BACK, sel_back);
    element(sci, SC_ELEMENT_SELECTION_INACTIVE_BACK, sel_back);
    element(sci, SC_ELEMENT_SELECTION_ADDITIONAL_BACK, bg_of("Multi-selected text color", 0xD3D3D3));
    element(sci, SC_ELEMENT_CARET, fg_of("Caret colour", if dark { 0xFFFFFF } else { 0 }));
    element(sci, SC_ELEMENT_CARET_ADDITIONAL, fg_of("Multi-edit carets color", 0x808080));
    sci.call(SCI_SETEDGECOLOUR, fg_of("Edge colour", 0xD3D3D3) as usize, 0);

    sci.call(SCI_SETFOLDMARGINCOLOUR, 1, bg_of("Fold margin", 0xE9E9E9) as isize);
    sci.call(SCI_SETFOLDMARGINHICOLOUR, 1, fg_of("Fold margin", 0xFFFFFF) as isize);

    let line_number_bg = bg_of("Line number margin", 0xE4E4E4);
    for (margin, name) in [(MARGIN_SYMBOL, "Bookmark margin"), (MARGIN_CHANGEHISTORY, "Change History margin")] {
        sci.call(SCI_SETMARGINTYPEN, margin, SC_MARGIN_COLOUR as isize);
        sci.call(SCI_SETMARGINBACKN, margin, bg_of(name, line_number_bg) as isize);
    }

    let history: [(&str, u32, u32, [u32; 2]); 4] = [
        ("Change History modified", 0x0080FF, SC_MARKNUM_HISTORY_MODIFIED, [INDICATOR_HISTORY_MODIFIED_INSERTION, INDICATOR_HISTORY_MODIFIED_DELETION]),
        (
            "Change History revert modified",
            0x32CD9A,
            SC_MARKNUM_HISTORY_REVERTED_TO_MODIFIED,
            [INDICATOR_HISTORY_REVERTED_TO_MODIFIED_INSERTION, INDICATOR_HISTORY_REVERTED_TO_MODIFIED_DELETION],
        ),
        (
            "Change History revert origin",
            0x8B8B00,
            SC_MARKNUM_HISTORY_REVERTED_TO_ORIGIN,
            [INDICATOR_HISTORY_REVERTED_TO_ORIGIN_INSERTION, INDICATOR_HISTORY_REVERTED_TO_ORIGIN_DELETION],
        ),
        ("Change History saved", 0x00A000, SC_MARKNUM_HISTORY_SAVED, [INDICATOR_HISTORY_SAVED_INSERTION, INDICATOR_HISTORY_SAVED_DELETION]),
    ];
    for (name, def, marker, indics) in history {
        sci.call(SCI_MARKERSETFORE, marker as usize, fg_of(name, def) as isize);
        sci.call(SCI_MARKERSETBACK, marker as usize, bg_of(name, def) as isize);
        for i in indics {
            sci.call(SCI_INDICSETFORE, i as usize, fg_of(name, def) as isize);
        }
    }

    let fold_fg = fg_of("Fold", 0xFFFFFF);
    let fold_bg = bg_of("Fold", 0x808080);
    let fold_active = fg_of("Fold active", 0x0000FF);
    for num in SC_MARKNUM_FOLDEREND..=SC_MARKNUM_FOLDEROPEN {
        sci.call(SCI_MARKERSETFORE, num as usize, fold_fg as isize);
        sci.call(SCI_MARKERSETBACK, num as usize, fold_bg as isize);
        sci.call(SCI_MARKERSETBACKSELECTED, num as usize, fold_active as isize);
    }
    let accent = a.palette.get().accent;
    sci.call(SCI_MARKERSETFORE, MARK_BOOKMARK as usize, accent as isize);
    sci.call(SCI_MARKERSETBACK, MARK_BOOKMARK as usize, accent as isize);

    sci.call(SCI_SETWHITESPACEFORE, 1, fg_of("White space symbol", 0xFFB56A) as isize);
    sci.call(SCI_INDICSETFORE, URL_INDIC as usize, fg_of("URL hovered", 0xFF0000) as isize);
    sci.call(SCI_INDICSETHOVERFORE, URL_INDIC as usize, fg_of("URL hovered", 0xFF0000) as isize);
    sci.call(SCI_INDICSETFORE, FINDDLG_HIGHLIGHT_INDIC as usize, st.global_by_id(SCE_UNIVERSAL_FOUND_STYLE_INC as i32).and_then(|s| s.bg).unwrap_or(0xFF0000) as isize);
}

/// User preferences that apply to a whole view.
pub fn apply_settings(sci: &Sci) {
    let s = app().settings.borrow();
    sci.call(SCI_SETWRAPMODE, if s.word_wrap { SC_WRAP_WORD } else { SC_WRAP_NONE } as usize, 0);
    sci.call(SCI_SETWRAPVISUALFLAGS, SC_WRAPVISUALFLAG_NONE as usize, 0);
    sci.call(SCI_SETVIEWWS, if s.show_whitespace { SCWS_VISIBLEALWAYS } else { SCWS_INVISIBLE } as usize, 0);
    sci.call(SCI_SETVIEWEOL, s.show_eol as usize, 0);
    sci.call(SCI_SETTABWIDTH, s.tab_size as usize, 0);
    sci.call(SCI_SETINDENT, s.tab_size as usize, 0);
    sci.call(SCI_SETUSETABS, !s.tabs_to_spaces as usize, 0);
    sci.call(SCI_SETZOOM, s.zoom as usize, 0);
    sci.call(SCI_SETCARETLINEVISIBLE, s.current_line_highlight as usize, 0);
    sci.call(SCI_SETWHITESPACESIZE, scale(2) as usize, 0);
    drop(s);
    update_margins(sci);
}

/// View settings that depend on the language of the visible document.
pub fn apply_language_view_settings(sci: &Sci, lang: u32) {
    let s = app().settings.borrow();
    let fold = s.fold_margin && langs::has_folding(lang);
    sci.call(SCI_SETMARGINWIDTHN, MARGIN_FOLDER, if fold { scale(14) } else { 0 });
    let guides = if !s.indent_guides {
        SC_IV_NONE
    } else if langs::is_python_style_indent(lang) {
        SC_IV_LOOKFORWARD
    } else {
        SC_IV_LOOKBOTH
    };
    sci.call(SCI_SETINDENTATIONGUIDES, guides as usize, 0);
    // Makefiles need real tabs whatever the preference says.
    sci.call(SCI_SETUSETABS, (!s.tabs_to_spaces || lang == L_MAKEFILE) as usize, 0);
}

/// Margin widths (depends on DPI, zoom, font and line count).
pub fn update_margins(sci: &Sci) {
    let a = app();
    let s = a.settings.borrow();
    let view = a.view_of_sci(sci.hwnd).unwrap_or(0);
    if s.line_numbers {
        let lines = sci.line_count().max(1);
        let digits = (lines.ilog10() as i32 + 1).max(3);
        a.editor.line_digits[view].set(digits);
        let w8 = sci.call_str(SCI_TEXTWIDTH, STYLE_LINENUMBER as usize, "8");
        sci.call(SCI_SETMARGINWIDTHN, MARGIN_LINENUMBER, scale(8) + w8 * (digits as isize));
    } else {
        sci.call(SCI_SETMARGINWIDTHN, MARGIN_LINENUMBER, 0);
    }
    sci.call(SCI_SETMARGINWIDTHN, MARGIN_SYMBOL, if s.bookmark_margin { scale(16) } else { 0 });
    sci.call(SCI_SETMARGINWIDTHN, MARGIN_CHANGEHISTORY, if s.change_history { scale(6) } else { 0 });
    let id = a.views[view].current.get();
    let lang = a.buf(id, |b| b.lang).unwrap_or(L_TEXT);
    let fold = s.fold_margin && langs::has_folding(lang);
    sci.call(SCI_SETMARGINWIDTHN, MARGIN_FOLDER, if fold { scale(14) } else { 0 });
}

/// Applies changed settings to both views.
pub fn refresh_all_views() {
    let a = app();
    for v in 0..2 {
        let sci = a.views[v].sci.get();
        if sci.is_null() {
            continue;
        }
        apply_global(&sci);
        apply_settings(&sci);
        let id = a.views[v].current.get();
        if id != 0 {
            let lang = a.buf(id, |b| b.lang).unwrap_or(L_TEXT);
            apply_language_view_settings(&sci, lang);
        }
    }
}

// ---------------------------------------------------------------------------
// Notifications
// ---------------------------------------------------------------------------

pub fn on_notify(view: usize, n: &SCNotification) {
    let a = app();
    let sci = a.views[view].sci.get();
    match n.nmhdr.code {
        SCN_SAVEPOINTREACHED | SCN_SAVEPOINTLEFT => {
            if a.switching.get() {
                return;
            }
            let id = a.views[view].current.get();
            let dirty = n.nmhdr.code == SCN_SAVEPOINTLEFT;
            let changed = a.buf_mut(id, |b| {
                // A restored snapshot stays modified until it is saved.
                let new = dirty || b.backup.is_some();
                let c = b.dirty != new;
                b.dirty = new;
                c
            });
            if changed == Some(true) {
                a.refresh_buffer_ui(id);
            }
        }
        SCN_FOCUSIN => {
            a.set_active_view(view);
        }
        SCN_UPDATEUI => {
            if a.switching.get() {
                return;
            }
            if a.active_view.get() == view {
                a.update_status_pos();
            }
            let updated = n.updated as u32;
            if updated & (SC_UPDATE_SELECTION | SC_UPDATE_CONTENT) != 0 {
                brace_match(&sci);
                smart_highlight(view, &sci);
            }
            if updated & (SC_UPDATE_CONTENT | SC_UPDATE_V_SCROLL) != 0 || a.editor.links_dirty[view].get() {
                mark_links(view, &sci);
            }
        }
        SCN_MODIFIED => {
            if n.lines_added != 0 && !a.switching.get() {
                let lines = sci.line_count().max(1);
                let digits = (lines.ilog10() as i32 + 1).max(3);
                if digits != a.editor.line_digits[view].get() {
                    update_margins(&sci);
                }
            }
            if n.modification_type as u32 & (SC_MOD_INSERTTEXT | SC_MOD_DELETETEXT) != 0 {
                a.editor.links_dirty[view].set(true);
                if !a.switching.get() {
                    a.buf_mut(a.views[view].current.get(), |b| b.backup_stale = true);
                }
            }
        }
        SCN_MARGINCLICK => {
            if n.margin as usize == MARGIN_SYMBOL {
                let line = sci.line_from_pos(n.position);
                if !crate::commands::unhide_lines_at(&sci, line) {
                    toggle_bookmark(&sci, line);
                }
            }
        }
        SCN_CHARADDED => {
            if !a.editor.playing.get() {
                on_char_added(view, &sci, n.ch);
            }
        }
        SCN_ZOOM => {
            update_margins(&sci);
            let zoom = sci.call(SCI_GETZOOM, 0, 0) as i32;
            a.settings.borrow_mut().zoom = zoom;
        }
        SCN_MACRORECORD => {
            if a.editor.recording.get() && !a.editor.suppress_record.get() {
                record_sci_step(n.message as u32, n.wparam, n.lparam);
            }
        }
        SCN_DOUBLECLICK => {
            if a.settings.borrow().clickable_links {
                open_link_at(&sci, n.position);
            }
        }
        _ => {}
    }
}

pub fn toggle_bookmark(sci: &Sci, line: isize) {
    if sci.call(SCI_MARKERGET, line as usize, 0) & (1 << MARK_BOOKMARK) != 0 {
        sci.call(SCI_MARKERDELETE, line as usize, MARK_BOOKMARK as isize);
    } else {
        sci.call(SCI_MARKERADD, line as usize, MARK_BOOKMARK as isize);
    }
}

fn is_brace(c: u8) -> bool {
    matches!(c, b'(' | b')' | b'[' | b']' | b'{' | b'}')
}

fn brace_match(sci: &Sci) {
    if !app().settings.borrow().brace_match {
        return;
    }
    let pos = sci.current_pos();
    let at = |p: isize| if p >= 0 { sci.call(SCI_GETCHARAT, p as usize, 0) as u8 } else { 0 };
    let brace = if is_brace(at(pos - 1)) {
        pos - 1
    } else if is_brace(at(pos)) {
        pos
    } else {
        -1
    };
    if brace < 0 {
        sci.call(SCI_BRACEHIGHLIGHT, usize::MAX, -1);
        sci.call(SCI_SETHIGHLIGHTGUIDE, 0, 0);
        return;
    }
    let other = sci.call(SCI_BRACEMATCH, brace as usize, 0);
    if other < 0 {
        sci.call(SCI_BRACEBADLIGHT, brace as usize, 0);
        sci.call(SCI_SETHIGHLIGHTGUIDE, 0, 0);
    } else {
        sci.call(SCI_BRACEHIGHLIGHT, brace as usize, other);
        let col = sci.call(SCI_GETCOLUMN, brace as usize, 0).min(sci.call(SCI_GETCOLUMN, other as usize, 0));
        sci.call(SCI_SETHIGHLIGHTGUIDE, col as usize, 0);
    }
}

/// First and one-past-last document positions currently visible.
fn visible_range(sci: &Sci) -> (isize, isize) {
    let first = sci.call(SCI_GETFIRSTVISIBLELINE, 0, 0);
    let count = sci.call(SCI_LINESONSCREEN, 0, 0) + 1;
    let first_doc = sci.call(SCI_DOCLINEFROMVISIBLE, first as usize, 0);
    let last_doc = sci.call(SCI_DOCLINEFROMVISIBLE, (first + count) as usize, 0);
    (sci.line_start(first_doc), sci.line_end(last_doc.min(sci.line_count() - 1)))
}

/// Marks the other occurrences of the selected word in the visible area.
fn smart_highlight(view: usize, sci: &Sci) {
    let a = app();
    let indic = SCE_UNIVERSAL_FOUND_STYLE_SMART as usize;
    let clear = |sci: &Sci| {
        if a.editor.smart_active[view].replace(false) {
            sci.call(SCI_SETINDICATORCURRENT, indic, 0);
            sci.call(SCI_INDICATORCLEARRANGE, 0, sci.len() as isize);
        }
    };
    if !a.settings.borrow().smart_highlight {
        clear(sci);
        return;
    }
    let (s, e) = (sci.sel_start(), sci.sel_end());
    if s == e || e - s > 256 || sci.call(SCI_GETSELECTIONS, 0, 0) != 1 {
        clear(sci);
        return;
    }
    // Only whole words are highlighted.
    if sci.call(SCI_WORDSTARTPOSITION, s as usize, 1) != s || sci.call(SCI_WORDENDPOSITION, s as usize, 1) != e {
        clear(sci);
        return;
    }
    let word = sci.text_range(s, e);
    clear(sci);
    let (from, to) = visible_range(sci);
    sci.call(SCI_SETINDICATORCURRENT, indic, 0);
    sci.call(SCI_SETSEARCHFLAGS, (SCFIND_MATCHCASE | SCFIND_WHOLEWORD) as usize, 0);
    let mut pos = from;
    let mut any = false;
    while pos < to {
        sci.call(SCI_SETTARGETRANGE, pos as usize, to);
        let found = sci.call(SCI_SEARCHINTARGET, word.len(), word.as_ptr() as isize);
        if found < 0 {
            break;
        }
        let end = sci.call(SCI_GETTARGETEND, 0, 0);
        if found != s {
            sci.call(SCI_INDICATORFILLRANGE, found as usize, end - found);
            any = true;
        }
        pos = end.max(found + 1);
    }
    a.editor.smart_active[view].set(any);
}

const URL_SCHEMES: [&[u8]; 5] = [b"https://", b"http://", b"ftp://", b"file://", b"mailto:"];

fn url_end(text: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < text.len() {
        let c = text[end];
        if c <= b' ' || matches!(c, b'"' | b'<' | b'>' | b'`' | b'\'' | b'{' | b'}' | b'|' | b'\\' | b'^') {
            break;
        }
        end += 1;
    }
    // Trailing punctuation usually belongs to the sentence, not the link.
    while end > start && matches!(text[end - 1], b'.' | b',' | b';' | b':' | b'!' | b'?' | b')' | b']') {
        end -= 1;
    }
    end
}

/// Finds URLs in `text`; returns (start, end) byte offsets.
pub fn find_urls(text: &[u8]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if matches!(c, b'h' | b'f' | b'm') {
            if let Some(scheme) = URL_SCHEMES.iter().find(|s| text[i..].starts_with(s)) {
                let end = url_end(text, i);
                if end > i + scheme.len() {
                    out.push((i, end));
                    i = end;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn mark_links(view: usize, sci: &Sci) {
    let a = app();
    if !a.settings.borrow().clickable_links {
        return;
    }
    a.editor.links_dirty[view].set(false);
    let (from, to) = visible_range(sci);
    if to <= from || to - from > 1 << 20 {
        return;
    }
    let text = sci.text_range(from, to);
    sci.call(SCI_SETINDICATORCURRENT, URL_INDIC as usize, 0);
    sci.call(SCI_INDICATORCLEARRANGE, from as usize, to - from);
    for (s, e) in find_urls(&text) {
        sci.call(SCI_INDICATORFILLRANGE, from as usize + s, (e - s) as isize);
    }
}

fn open_link_at(sci: &Sci, pos: isize) {
    if pos < 0 || sci.call(SCI_INDICATORVALUEAT, URL_INDIC as usize, pos) == 0 {
        return;
    }
    let start = sci.call(SCI_INDICATORSTART, URL_INDIC as usize, pos);
    let end = sci.call(SCI_INDICATOREND, URL_INDIC as usize, pos);
    let url = sci.text_range_string(start, end);
    if url.is_empty() {
        return;
    }
    sci.call(SCI_SETSEL, pos as usize, pos);
    crate::dialogs::shell_open(&url, None);
}

fn is_c_like(lang: u32) -> bool {
    matches!(
        lang,
        L_C | L_CPP | L_CS | L_JAVA | L_JAVASCRIPT | L_JS_EMBEDDED | L_TYPESCRIPT | L_OBJC | L_PHP | L_RC | L_SWIFT | L_GOLANG | L_RUST | L_CSS | L_PERL | L_D | L_FLASH | L_JSON | L_JSON5 | L_POWERSHELL
    )
}

fn on_char_added(view: usize, sci: &Sci, ch: i32) {
    let a = app();
    let (auto_indent, auto_complete, min_chars, auto_close) = {
        let s = a.settings.borrow();
        (s.auto_indent, s.auto_complete, s.auto_complete_from, s.auto_close_brackets)
    };
    let lang = a.buf(a.views[view].current.get(), |b| b.lang).unwrap_or(L_TEXT);
    let ch_u8 = if (0..128).contains(&ch) { ch as u8 } else { 0 };

    if auto_indent && (ch_u8 == b'\n' || ch_u8 == b'\r' && sci.call(SCI_GETEOLMODE, 0, 0) == 1) {
        let line = sci.line_from_pos(sci.current_pos());
        if line > 0 {
            // Inherit the indentation of the nearest non-empty line above.
            let mut prev = line - 1;
            while prev > 0 && sci.line_end(prev) == sci.line_start(prev) {
                prev -= 1;
            }
            let mut indent = sci.call(SCI_GETLINEINDENTATION, prev as usize, 0);
            if is_c_like(lang) {
                let end = sci.line_end(line - 1);
                let last = sci.text_range(sci.line_start(line - 1), end);
                if last.iter().rev().find(|c| !c.is_ascii_whitespace()) == Some(&b'{') {
                    indent += sci.call(SCI_GETINDENT, 0, 0).max(1);
                }
            }
            if indent > 0 {
                sci.call(SCI_SETLINEINDENTATION, line as usize, indent);
                let p = sci.call(SCI_GETLINEINDENTPOSITION, line as usize, 0);
                sci.call(SCI_GOTOPOS, p as usize, 0);
            }
        }
        return;
    }
    if auto_indent && ch_u8 == b'}' && is_c_like(lang) {
        // A closing brace on its own line aligns with its opening brace.
        let pos = sci.current_pos();
        let line = sci.line_from_pos(pos);
        let before = sci.text_range(sci.line_start(line), pos - 1);
        if before.iter().all(|c| c.is_ascii_whitespace()) {
            let open = sci.call(SCI_BRACEMATCH, (pos - 1) as usize, 0);
            if open >= 0 {
                let open_line = sci.line_from_pos(open);
                if open_line != line {
                    let indent = sci.call(SCI_GETLINEINDENTATION, open_line as usize, 0);
                    sci.call(SCI_SETLINEINDENTATION, line as usize, indent);
                }
            }
        }
    }
    if auto_close {
        let close = match ch_u8 {
            b'(' => Some(")"),
            b'[' => Some("]"),
            b'{' => Some("}"),
            b'"' => Some("\""),
            _ => None,
        };
        if let Some(close) = close {
            let pos = sci.current_pos();
            let next = sci.call(SCI_GETCHARAT, pos as usize, 0) as u8;
            if next == 0 || next.is_ascii_whitespace() || matches!(next, b')' | b']' | b'}') {
                sci.call_str(SCI_INSERTTEXT, pos as usize, close);
            }
        }
    }
    if auto_complete && sci.call(SCI_AUTOCACTIVE, 0, 0) == 0 {
        show_word_completion(view, sci, min_chars as isize, false);
    }
}

/// Word completion from the document's own words and the language keywords.
pub fn show_word_completion(view: usize, sci: &Sci, min_chars: isize, explicit: bool) {
    const MAX_DOC: usize = 8 * 1024 * 1024;
    const MAX_HITS: usize = 3000;
    let a = app();
    let pos = sci.current_pos();
    let start = sci.call(SCI_WORDSTARTPOSITION, pos as usize, 1);
    let len = pos - start;
    if len < min_chars || len > 64 {
        return;
    }
    let prefix = sci.text_range(start, pos);
    if prefix.is_empty() || !prefix.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c >= 0x80) || prefix[0].is_ascii_digit() {
        return;
    }
    let mut words: BTreeSet<Vec<u8>> = BTreeSet::new();
    let doc_len = sci.len();
    if doc_len <= MAX_DOC || explicit {
        let cprefix = CString::new(prefix.clone()).unwrap_or_default();
        let mut ttf = SciTextToFind { cp_min: 0, cp_max: doc_len as isize, text: cprefix.as_ptr(), found_min: 0, found_max: 0 };
        let mut hits = 0;
        loop {
            let found = sci.call(SCI_FINDTEXTFULL, SCFIND_WORDSTART as usize, &mut ttf as *mut _ as isize);
            if found < 0 || hits >= MAX_HITS {
                break;
            }
            hits += 1;
            let end = sci.call(SCI_WORDENDPOSITION, found as usize, 1);
            if found != start && end - found > len && end - found < 128 {
                words.insert(sci.text_range(found, end));
            }
            ttf.cp_min = end.max(found + 1);
            if ttf.cp_min >= ttf.cp_max {
                break;
            }
        }
    }
    let lang = a.buf(a.views[view].current.get(), |b| b.lang).unwrap_or(L_TEXT);
    let cfg = a.cfg();
    if let Some(def) = cfg.langs.defs.get(lang as usize) {
        let lower: Vec<u8> = prefix.to_ascii_lowercase();
        for list in def.keywords.iter().take(9) {
            for w in list.split_ascii_whitespace() {
                let wb = w.as_bytes();
                if wb.len() > prefix.len() && wb[..prefix.len()].eq_ignore_ascii_case(&lower) {
                    words.insert(wb.to_vec());
                }
            }
        }
    }
    if words.is_empty() {
        return;
    }
    let mut list: Vec<u8> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            list.push(b' ');
        }
        list.extend_from_slice(w);
    }
    list.push(0);
    sci.call(SCI_AUTOCSETSEPARATOR, b' ' as usize, 0);
    sci.call(SCI_AUTOCSHOW, len as usize, list.as_ptr() as isize);
}

// ---------------------------------------------------------------------------
// Macros
// ---------------------------------------------------------------------------

fn message_has_text(msg: u32) -> bool {
    matches!(msg, SCI_REPLACESEL | SCI_ADDTEXT | SCI_INSERTTEXT | SCI_APPENDTEXT | SCI_SEARCHNEXT | SCI_SEARCHPREV)
}

fn record_sci_step(msg: u32, wparam: usize, lparam: isize) {
    let text = if message_has_text(msg) && lparam != 0 {
        Some(unsafe { std::ffi::CStr::from_ptr(lparam as *const std::ffi::c_char) }.to_owned())
    } else {
        None
    };
    app().editor.macro_steps.borrow_mut().push(MacroStep::Sci { msg, wparam, lparam, text });
}

pub fn start_recording() {
    let a = app();
    a.editor.macro_steps.borrow_mut().clear();
    a.editor.recording.set(true);
    for v in &a.views {
        v.sci.get().call(SCI_STARTRECORD, 0, 0);
    }
}

pub fn stop_recording() {
    let a = app();
    a.editor.recording.set(false);
    for v in &a.views {
        v.sci.get().call(SCI_STOPRECORD, 0, 0);
    }
}

/// Menu commands executed while recording become part of the macro.
pub fn record_command(id: u32) {
    let a = app();
    if a.editor.recording.get() && !a.editor.playing.get() {
        a.editor.macro_steps.borrow_mut().push(MacroStep::Command(id));
    }
}

pub fn play_macro(times: usize) {
    let a = app();
    if a.editor.recording.get() || a.editor.playing.get() || a.editor.macro_steps.borrow().is_empty() {
        return;
    }
    a.editor.playing.set(true);
    let sci = a.sci();
    sci.call(SCI_BEGINUNDOACTION, 0, 0);
    for _ in 0..times {
        let count = a.editor.macro_steps.borrow().len();
        for i in 0..count {
            // Copy the step out so no borrow is held while it executes.
            let step = {
                let steps = a.editor.macro_steps.borrow();
                match &steps[i] {
                    MacroStep::Sci { msg, wparam, lparam, text } => (Some((*msg, *wparam, *lparam, text.clone())), 0),
                    MacroStep::Command(id) => (None, *id),
                }
            };
            match step {
                (Some((msg, wparam, lparam, text)), _) => {
                    let l = text.as_ref().map(|t| t.as_ptr() as isize).unwrap_or(lparam);
                    a.sci().call(msg, wparam, l);
                }
                (None, id) => crate::commands::execute(id),
            }
        }
    }
    sci.call(SCI_ENDUNDOACTION, 0, 0);
    a.editor.playing.set(false);
}

#[cfg(test)]
mod tests {
    use super::find_urls;

    #[test]
    fn finds_urls() {
        let t = b"see https://example.org/a?b=1, and (http://x.y/z). mailto:a@b.c";
        let urls: Vec<&[u8]> = find_urls(t).into_iter().map(|(s, e)| &t[s..e]).collect();
        assert_eq!(urls, vec![&b"https://example.org/a?b=1"[..], b"http://x.y/z", b"mailto:a@b.c"]);
        assert!(find_urls(b"http:// nothing").is_empty());
    }
}
