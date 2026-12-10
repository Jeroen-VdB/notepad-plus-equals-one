//! Execution of menu commands (IDM_*), shortcuts and internal commands.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::{RECT, SYSTEMTIME};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::{app, App};
use crate::config::DarkMode;
use crate::encoding::{Encoding, Eol, CODE_PAGES};
use crate::ids::idm::*;
use crate::langs::{self, L_TEXT};
use crate::sci::*;
use crate::{dialogs, editor, find, menu, plugins, session, util};

// Internal commands (outside the IDM_* and plugin ranges).
pub const CMD_CHECK_FILE_CHANGES: u32 = 59001;
pub const CMD_NEXT_DOC_MRU: u32 = 59002;
pub const CMD_PREV_DOC_MRU: u32 = 59003;
pub const CMD_TOGGLE_OVERTYPE: u32 = 59004;

static WRAP_SYMBOL: AtomicBool = AtomicBool::new(false);
static POST_IT: AtomicBool = AtomicBool::new(false);

/// Commands that become part of a macro when run while recording.
fn is_macro_command(id: u32) -> bool {
    if matches!(id, IDM_MACRO_STARTRECORDINGMACRO | IDM_MACRO_STOPRECORDINGMACRO | IDM_MACRO_PLAYBACKRECORDEDMACRO | IDM_MACRO_RUNMULTIMACRODLG | IDM_MACRO_SAVECURRENTMACRO) {
        return false;
    }
    (IDM_EDIT..IDM_EDIT + 1000).contains(&id)
        || matches!(
            id,
            IDM_SEARCH_FINDNEXT
                | IDM_SEARCH_FINDPREV
                | IDM_SEARCH_SETANDFINDNEXT
                | IDM_SEARCH_SETANDFINDPREV
                | IDM_SEARCH_VOLATILE_FINDNEXT
                | IDM_SEARCH_VOLATILE_FINDPREV
                | IDM_SEARCH_GOTOMATCHINGBRACE
                | IDM_SEARCH_SELECTMATCHINGBRACES
                | IDM_SEARCH_TOGGLE_BOOKMARK
                | IDM_SEARCH_NEXT_BOOKMARK
                | IDM_SEARCH_PREV_BOOKMARK
                | IDM_FORMAT_TODOS
                | IDM_FORMAT_TOUNIX
                | IDM_FORMAT_TOMAC
        )
}

pub fn execute(id: u32) {
    let a = app();
    if a.hwnd().is_null() || a.shutting_down.get() {
        return;
    }
    if (plugins::ID_PLUGINS_CMD..=plugins::ID_PLUGINS_CMD_LIMIT).contains(&id) {
        a.plugins.run_command(id);
        return;
    }
    if (plugins::ID_PLUGINS_CMD_DYNAMIC..=plugins::ID_PLUGINS_CMD_DYNAMIC_LIMIT).contains(&id) {
        a.plugins.relay(WM_COMMAND, id as usize, 0);
        return;
    }
    let record = is_macro_command(id);
    if record {
        editor::record_command(id);
    }
    // While a recorded command runs, the Scintilla messages it sends must
    // not be recorded a second time.
    let was = a.editor.suppress_record.replace(record || a.editor.suppress_record.get());
    dispatch(a, id);
    a.editor.suppress_record.set(was);
}

fn dispatch(a: &App, id: u32) {
    let sci = a.sci();
    let view = a.active_view.get();
    let cur = a.current_id();
    match id {
        // ----- File -------------------------------------------------------
        IDM_FILE_NEW => {
            a.new_document(view);
        }
        IDM_FILE_OPEN => {
            for p in dialogs::open_files_dialog(a.hwnd()) {
                a.open_path(&p, a.active_view.get(), true);
            }
        }
        IDM_FILE_OPEN_FOLDER => {
            if let Some(p) = current_path() {
                dialogs::shell_open("explorer.exe", Some(&format!("/select,\"{}\"", p.display())));
            }
        }
        IDM_FILE_OPEN_CMD | IDM_FILE_OPEN_POWERSHELL => {
            if let Some(dir) = current_path().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
                let exe = if id == IDM_FILE_OPEN_CMD { "cmd.exe" } else { "powershell.exe" };
                dialogs::shell_open_in(exe, None, Some(&dir));
            }
        }
        IDM_FILE_OPEN_DEFAULT_VIEWER => {
            if let Some(p) = current_path() {
                dialogs::shell_open(&p.to_string_lossy(), None);
            }
        }
        IDM_FILE_RELOAD => {
            a.reload(cur, true, None);
        }
        IDM_FILE_SAVE => {
            a.save(cur);
        }
        IDM_FILE_SAVEAS => {
            a.save_as(cur, false);
        }
        IDM_FILE_SAVECOPYAS => {
            a.save_as(cur, true);
        }
        IDM_FILE_SAVEALL => a.save_all(),
        IDM_FILE_RENAME => a.rename_current(),
        IDM_FILE_CLOSE => {
            a.close_in_view(view, cur, true);
        }
        IDM_FILE_CLOSEALL => {
            a.close_where(|_, _, _| true);
        }
        IDM_FILE_CLOSEALL_BUT_CURRENT => {
            a.close_where(|v, _, d| !(v == view && d == cur));
        }
        IDM_FILE_CLOSEALL_TOLEFT | IDM_FILE_CLOSEALL_TORIGHT => {
            let index = a.views[view].docs.borrow().iter().position(|d| *d == cur).unwrap_or(0);
            let left = id == IDM_FILE_CLOSEALL_TOLEFT;
            a.close_where(|v, i, _| v == view && if left { i < index } else { i > index });
        }
        IDM_FILE_CLOSEALL_UNCHANGED => {
            let clean: HashSet<usize> = a.buffers.borrow().iter().filter(|b| !b.dirty).map(|b| b.id).collect();
            a.close_where(|_, _, d| clean.contains(&d));
        }
        IDM_FILE_DELETE => a.delete_current(),
        IDM_FILE_LOADSESSION => {
            if let Some(p) = dialogs::open_file_dialog(a.hwnd(), "Load Session", "Session files (*.xml)\0*.xml\0All types (*.*)\0*.*\0\0") {
                session::load_file(&p);
            }
        }
        IDM_FILE_SAVESESSION => {
            if let Some(p) = dialogs::save_file_dialog_filter(a.hwnd(), Path::new("session.xml"), "Save Session", "Session files (*.xml)\0*.xml\0\0") {
                session::save(&p, false);
            }
        }
        IDM_FILE_PRINT | IDM_FILE_PRINTNOW => {
            info("Printing is not available in this build.", "Print");
        }
        IDM_FILE_EXIT => unsafe {
            PostMessageW(a.hwnd(), WM_CLOSE, 0, 0);
        },
        IDM_FILE_RESTORELASTCLOSEDFILE => {
            let p = a.recently_closed.borrow_mut().pop();
            if let Some(p) = p {
                a.open_path(&p, view, true);
            }
        }
        IDM_OPEN_ALL_RECENT_FILE => {
            let files = a.settings.borrow().recent.clone();
            for p in files {
                if p.exists() {
                    a.open_path(&p, a.active_view.get(), true);
                }
            }
        }
        IDM_CLEAN_RECENT_FILE_LIST => a.settings.borrow_mut().recent.clear(),
        _ if (menu::ID_RECENT_FIRST..menu::ID_RECENT_LAST).contains(&id) => {
            let p = a.settings.borrow().recent.get((id - menu::ID_RECENT_FIRST) as usize).cloned();
            if let Some(p) = p {
                if p.exists() {
                    a.open_path(&p, view, true);
                } else {
                    a.settings.borrow_mut().remove_recent(&p);
                    info(&format!("\"{}\" doesn't exist anymore.", p.display()), "Recent Files");
                }
            }
        }

        // ----- Edit -------------------------------------------------------
        IDM_EDIT_UNDO => {
            sci.call(SCI_UNDO, 0, 0);
        }
        IDM_EDIT_REDO => {
            sci.call(SCI_REDO, 0, 0);
        }
        IDM_EDIT_CUT => {
            sci.call(SCI_CUT, 0, 0);
        }
        IDM_EDIT_COPY => {
            sci.call(SCI_COPY, 0, 0);
        }
        IDM_EDIT_PASTE => {
            sci.call(SCI_PASTE, 0, 0);
        }
        IDM_EDIT_DELETE => {
            sci.call(SCI_CLEAR, 0, 0);
        }
        IDM_EDIT_SELECTALL => {
            sci.call(SCI_SELECTALL, 0, 0);
        }
        IDM_EDIT_BEGINENDSELECT => begin_end_select(a, &sci),
        IDM_EDIT_INSERT_DATETIME_SHORT | IDM_EDIT_INSERT_DATETIME_LONG => {
            let text = date_time_text(id == IDM_EDIT_INSERT_DATETIME_LONG);
            sci.call_str(SCI_REPLACESEL, 0, &text);
        }
        IDM_EDIT_FULLPATHTOCLIP | IDM_EDIT_FILENAMETOCLIP | IDM_EDIT_CURRENTDIRTOCLIP => {
            let parts = path_parts();
            let text = match id {
                IDM_EDIT_FULLPATHTOCLIP => parts.full,
                IDM_EDIT_FILENAMETOCLIP => parts.name,
                _ => parts.dir,
            };
            util::set_clipboard_text(a.hwnd(), &text);
        }
        IDM_EDIT_COPY_ALL_NAMES | IDM_EDIT_COPY_ALL_PATHS => {
            let names = id == IDM_EDIT_COPY_ALL_NAMES;
            let docs = a.views[view].docs.borrow().clone();
            let lines: Vec<String> = docs.iter().filter_map(|d| a.buf(*d, |b| if names { b.name.clone() } else { b.full_path_string() })).collect();
            util::set_clipboard_text(a.hwnd(), &lines.join("\r\n"));
        }
        IDM_EDIT_INS_TAB => {
            sci.call(SCI_TAB, 0, 0);
        }
        IDM_EDIT_RMV_TAB => {
            sci.call(SCI_BACKTAB, 0, 0);
        }
        IDM_EDIT_UPPERCASE => {
            sci.call(SCI_UPPERCASE, 0, 0);
        }
        IDM_EDIT_LOWERCASE => {
            sci.call(SCI_LOWERCASE, 0, 0);
        }
        IDM_EDIT_PROPERCASE_FORCE | IDM_EDIT_PROPERCASE_BLEND | IDM_EDIT_SENTENCECASE_FORCE | IDM_EDIT_SENTENCECASE_BLEND | IDM_EDIT_INVERTCASE | IDM_EDIT_RANDOMCASE => convert_case(&sci, id),
        IDM_EDIT_DUP_LINE => {
            sci.call(if sci.sel_start() == sci.sel_end() { SCI_LINEDUPLICATE } else { SCI_SELECTIONDUPLICATE }, 0, 0);
        }
        IDM_EDIT_SPLIT_LINES => {
            sci.call(SCI_TARGETFROMSELECTION, 0, 0);
            sci.call(SCI_LINESSPLIT, 0, 0);
        }
        IDM_EDIT_JOIN_LINES => {
            sci.call(SCI_TARGETFROMSELECTION, 0, 0);
            sci.call(SCI_LINESJOIN, 0, 0);
        }
        IDM_EDIT_LINE_UP => {
            sci.call(SCI_MOVESELECTEDLINESUP, 0, 0);
        }
        IDM_EDIT_LINE_DOWN => {
            sci.call(SCI_MOVESELECTEDLINESDOWN, 0, 0);
        }
        IDM_EDIT_BLANKLINEABOVECURRENT | IDM_EDIT_BLANKLINEBELOWCURRENT => {
            let line = sci.line_from_pos(sci.current_pos());
            let eol = Eol::from_sci_mode(sci.call(SCI_GETEOLMODE, 0, 0)).bytes();
            let text = String::from_utf8_lossy(eol).into_owned();
            sci.call(SCI_BEGINUNDOACTION, 0, 0);
            if id == IDM_EDIT_BLANKLINEABOVECURRENT {
                let p = sci.line_start(line);
                sci.call_str(SCI_INSERTTEXT, p as usize, &text);
                sci.call(SCI_GOTOPOS, p as usize, 0);
            } else {
                let p = sci.line_end(line);
                sci.call_str(SCI_INSERTTEXT, p as usize, &text);
                sci.call(SCI_GOTOPOS, p as usize + text.len(), 0);
            }
            sci.call(SCI_ENDUNDOACTION, 0, 0);
        }
        IDM_EDIT_REMOVE_ANY_DUP_LINES => transform_lines(&sci, |lines| {
            let mut seen = HashSet::new();
            lines.into_iter().filter(|l| seen.insert(l.clone())).collect()
        }),
        IDM_EDIT_REMOVE_CONSECUTIVE_DUP_LINES => transform_lines(&sci, |mut lines| {
            lines.dedup();
            lines
        }),
        IDM_EDIT_REMOVEEMPTYLINES => transform_lines(&sci, |lines| lines.into_iter().filter(|l| !l.is_empty()).collect()),
        IDM_EDIT_REMOVEEMPTYLINESWITHBLANK => transform_lines(&sci, |lines| lines.into_iter().filter(|l| !l.iter().all(|c| *c == b' ' || *c == b'\t')).collect()),
        IDM_EDIT_SORTLINES_REVERSE_ORDER => transform_lines(&sci, |mut lines| {
            lines.reverse();
            lines
        }),
        IDM_EDIT_SORTLINES_RANDOMLY => transform_lines(&sci, |mut lines| {
            let mut rng = Rng::new();
            for i in (1..lines.len()).rev() {
                lines.swap(i, rng.below(i + 1));
            }
            lines
        }),
        IDM_EDIT_SORTLINES_LEXICOGRAPHIC_ASCENDING
        | IDM_EDIT_SORTLINES_LEXICOGRAPHIC_DESCENDING
        | IDM_EDIT_SORTLINES_LEXICO_CASE_INSENS_ASCENDING
        | IDM_EDIT_SORTLINES_LEXICO_CASE_INSENS_DESCENDING
        | IDM_EDIT_SORTLINES_INTEGER_ASCENDING
        | IDM_EDIT_SORTLINES_INTEGER_DESCENDING
        | IDM_EDIT_SORTLINES_DECIMALCOMMA_ASCENDING
        | IDM_EDIT_SORTLINES_DECIMALCOMMA_DESCENDING
        | IDM_EDIT_SORTLINES_DECIMALDOT_ASCENDING
        | IDM_EDIT_SORTLINES_DECIMALDOT_DESCENDING
        | IDM_EDIT_SORTLINES_LENGTH_ASCENDING
        | IDM_EDIT_SORTLINES_LENGTH_DESCENDING => transform_lines(&sci, |lines| sort_lines(lines, id)),
        IDM_EDIT_BLOCK_COMMENT => line_comment(a, &sci, CommentMode::Toggle),
        IDM_EDIT_BLOCK_COMMENT_SET => line_comment(a, &sci, CommentMode::Set),
        IDM_EDIT_BLOCK_UNCOMMENT => line_comment(a, &sci, CommentMode::Unset),
        IDM_EDIT_STREAM_COMMENT => stream_comment(a, &sci, true),
        IDM_EDIT_STREAM_UNCOMMENT => stream_comment(a, &sci, false),
        IDM_EDIT_AUTOCOMPLETE | IDM_EDIT_AUTOCOMPLETE_CURRENTFILE => editor::show_word_completion(view, &sci, 1, true),
        IDM_FORMAT_TODOS => a.set_eol(cur, Eol::Windows),
        IDM_FORMAT_TOUNIX => a.set_eol(cur, Eol::Unix),
        IDM_FORMAT_TOMAC => a.set_eol(cur, Eol::Mac),
        IDM_EDIT_TRIMTRAILING => transform_lines(&sci, |lines| lines.into_iter().map(|l| trim_line(&l, false, true)).collect()),
        IDM_EDIT_TRIMLINEHEAD => transform_lines(&sci, |lines| lines.into_iter().map(|l| trim_line(&l, true, false)).collect()),
        IDM_EDIT_TRIM_BOTH => transform_lines(&sci, |lines| lines.into_iter().map(|l| trim_line(&l, true, true)).collect()),
        IDM_EDIT_EOL2WS => transform_lines(&sci, |lines| vec![lines.join(&b' ')]),
        IDM_EDIT_TRIMALL => transform_lines(&sci, |lines| vec![lines.into_iter().map(|l| trim_line(&l, true, true)).collect::<Vec<_>>().join(&b' ')]),
        IDM_EDIT_TAB2SW | IDM_EDIT_SW2TAB_ALL | IDM_EDIT_SW2TAB_LEADING => {
            let width = sci.call(SCI_GETTABWIDTH, 0, 0).max(1) as usize;
            transform_lines(&sci, |lines| {
                lines
                    .into_iter()
                    .map(|l| match id {
                        IDM_EDIT_TAB2SW => tabs_to_spaces(&l, width),
                        IDM_EDIT_SW2TAB_ALL => spaces_to_tabs(&l, width, false),
                        _ => spaces_to_tabs(&l, width, true),
                    })
                    .collect()
            });
        }
        IDM_EDIT_OPENSELECTEDFILETOEDIT | IDM_EDIT_OPENSELECTEDFILEFOLDERINEXPLORER => {
            let Some(p) = selected_file(a, &sci) else {
                info("The selected text is not the name of an existing file.", "Open File");
                return;
            };
            if id == IDM_EDIT_OPENSELECTEDFILETOEDIT {
                a.open_path(&p, view, true);
            } else {
                dialogs::shell_open("explorer.exe", Some(&format!("/select,\"{}\"", p.display())));
            }
        }
        IDM_EDIT_SEARCHONINTERNET => {
            let word = current_word(&sci);
            if !word.trim().is_empty() {
                dialogs::shell_open(&format!("https://www.google.com/search?q={}", url_encode(word.trim())), None);
            }
        }
        IDM_EDIT_TOGGLEREADONLY => {
            let ro = a.buf(cur, |b| b.user_read_only).unwrap_or(false);
            a.set_user_read_only(cur, !ro);
        }
        IDM_EDIT_SETREADONLYFORALLDOCS | IDM_EDIT_CLEARREADONLYFORALLDOCS => {
            let ids: Vec<usize> = a.buffers.borrow().iter().map(|b| b.id).collect();
            for d in ids {
                a.set_user_read_only(d, id == IDM_EDIT_SETREADONLYFORALLDOCS);
            }
        }

        // ----- Search -----------------------------------------------------
        IDM_SEARCH_FIND => find::show_dialog(find::Page::Find),
        IDM_SEARCH_REPLACE => find::show_dialog(find::Page::Replace),
        IDM_SEARCH_FINDINFILES => find::show_dialog(find::Page::FindInFiles),
        IDM_SEARCH_MARK => find::show_dialog(find::Page::Mark),
        IDM_SEARCH_FINDNEXT => find::find_again(true),
        IDM_SEARCH_FINDPREV => find::find_again(false),
        IDM_SEARCH_SETANDFINDNEXT => find::set_and_find(true, true),
        IDM_SEARCH_SETANDFINDPREV => find::set_and_find(false, true),
        IDM_SEARCH_VOLATILE_FINDNEXT => find::set_and_find(true, false),
        IDM_SEARCH_VOLATILE_FINDPREV => find::set_and_find(false, false),
        IDM_SEARCH_FINDINCREMENT => find::show_incremental(),
        IDM_FOCUS_ON_FOUND_RESULTS => find::focus_results(),
        IDM_SEARCH_GOTONEXTFOUND => find::goto_found(true),
        IDM_SEARCH_GOTOPREVFOUND => find::goto_found(false),
        IDM_SEARCH_CLEARALLMARKS => find::clear_marks(),
        IDM_SEARCH_GOTOLINE => {
            let count = sci.line_count();
            let cur_line = sci.line_from_pos(sci.current_pos()) + 1;
            if let Some(text) = dialogs::input_box(a.hwnd(), "Go To...", &format!("Line number (1 - {count}):"), &cur_line.to_string()) {
                if let Ok(n) = text.trim().parse::<isize>() {
                    goto_line(&sci, n.clamp(1, count) - 1);
                }
            }
        }
        IDM_SEARCH_GOTOMATCHINGBRACE | IDM_SEARCH_SELECTMATCHINGBRACES => {
            let pos = sci.current_pos();
            let is_brace = |p: isize| p >= 0 && matches!(sci.call(SCI_GETCHARAT, p as usize, 0) as u8, b'(' | b')' | b'[' | b']' | b'{' | b'}');
            let brace = if is_brace(pos - 1) {
                pos - 1
            } else if is_brace(pos) {
                pos
            } else {
                return;
            };
            let other = sci.call(SCI_BRACEMATCH, brace as usize, 0);
            if other < 0 {
                return;
            }
            if id == IDM_SEARCH_GOTOMATCHINGBRACE {
                sci.call(SCI_GOTOPOS, other as usize, 0);
            } else {
                sci.call(SCI_SETSEL, brace.min(other) as usize, brace.max(other) + 1);
            }
        }
        IDM_SEARCH_CHANGED_NEXT | IDM_SEARCH_CHANGED_PREV => goto_changed(&sci, id == IDM_SEARCH_CHANGED_NEXT),
        IDM_SEARCH_CLEAR_CHANGE_HISTORY => {
            sci.call(SCI_EMPTYUNDOBUFFER, 0, 0);
            sci.call(SCI_SETCHANGEHISTORY, SC_CHANGE_HISTORY_DISABLED as usize, 0);
            if a.settings.borrow().change_history {
                sci.call(SCI_SETCHANGEHISTORY, (SC_CHANGE_HISTORY_ENABLED | SC_CHANGE_HISTORY_MARKERS) as usize, 0);
            }
        }
        IDM_SEARCH_TOGGLE_BOOKMARK => editor::toggle_bookmark(&sci, sci.line_from_pos(sci.current_pos())),
        IDM_SEARCH_NEXT_BOOKMARK | IDM_SEARCH_PREV_BOOKMARK => {
            let mask = 1isize << editor::MARK_BOOKMARK;
            let line = sci.line_from_pos(sci.current_pos());
            let found = if id == IDM_SEARCH_NEXT_BOOKMARK {
                let l = sci.call(SCI_MARKERNEXT, (line + 1) as usize, mask);
                if l < 0 {
                    sci.call(SCI_MARKERNEXT, 0, mask)
                } else {
                    l
                }
            } else {
                let l = if line > 0 { sci.call(SCI_MARKERPREVIOUS, (line - 1) as usize, mask) } else { -1 };
                if l < 0 {
                    sci.call(SCI_MARKERPREVIOUS, (sci.line_count() - 1) as usize, mask)
                } else {
                    l
                }
            };
            if found >= 0 {
                goto_line(&sci, found);
            }
        }
        IDM_SEARCH_CLEAR_BOOKMARKS => {
            sci.call(SCI_MARKERDELETEALL, editor::MARK_BOOKMARK as usize, 0);
        }
        IDM_SEARCH_CUTMARKEDLINES | IDM_SEARCH_COPYMARKEDLINES | IDM_SEARCH_DELETEMARKEDLINES | IDM_SEARCH_DELETEUNMARKEDLINES | IDM_SEARCH_PASTEMARKEDLINES | IDM_SEARCH_INVERSEMARKS => {
            marked_lines(a, &sci, id)
        }

        // ----- View -------------------------------------------------------
        IDM_VIEW_ALWAYSONTOP => {
            let on = {
                let mut s = a.settings.borrow_mut();
                s.always_on_top = !s.always_on_top;
                s.always_on_top
            };
            unsafe { SetWindowPos(a.hwnd(), if on { HWND_TOPMOST } else { HWND_NOTOPMOST }, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE) };
        }
        IDM_VIEW_FULLSCREENTOGGLE => toggle_fullscreen(a, false),
        IDM_VIEW_POSTIT => toggle_fullscreen(a, true),
        IDM_VIEW_TAB_SPACE => toggle_setting(|s| {
            s.show_whitespace = !(s.show_whitespace && !s.show_eol);
            s.show_eol = false;
        }),
        IDM_VIEW_EOL => toggle_setting(|s| {
            s.show_eol = !(s.show_eol && !s.show_whitespace);
            s.show_whitespace = false;
        }),
        IDM_VIEW_ALL_CHARACTERS => toggle_setting(|s| {
            let on = !(s.show_eol && s.show_whitespace);
            s.show_eol = on;
            s.show_whitespace = on;
        }),
        IDM_VIEW_INDENT_GUIDE => toggle_setting(|s| s.indent_guides = !s.indent_guides),
        IDM_VIEW_WRAP_SYMBOL => {
            WRAP_SYMBOL.fetch_xor(true, Ordering::Relaxed);
            refresh_views();
        }
        IDM_VIEW_LINENUMBER => toggle_setting(|s| s.line_numbers = !s.line_numbers),
        IDM_VIEW_SYMBOLMARGIN => toggle_setting(|s| s.bookmark_margin = !s.bookmark_margin),
        IDM_VIEW_FOLDERMARGIN => toggle_setting(|s| s.fold_margin = !s.fold_margin),
        IDM_VIEW_DOCCHANGEMARGIN => toggle_setting(|s| s.change_history = !s.change_history),
        IDM_VIEW_CURLINE_HILITING => toggle_setting(|s| s.current_line_highlight = !s.current_line_highlight),
        IDM_VIEW_WRAP => toggle_setting(|s| s.word_wrap = !s.word_wrap),
        IDM_VIEW_ZOOMIN | IDM_VIEW_ZOOMOUT | IDM_VIEW_ZOOMRESTORE => {
            match id {
                IDM_VIEW_ZOOMIN => sci.call(SCI_ZOOMIN, 0, 0),
                IDM_VIEW_ZOOMOUT => sci.call(SCI_ZOOMOUT, 0, 0),
                _ => sci.call(SCI_SETZOOM, 0, 0),
            };
            let zoom = sci.call(SCI_GETZOOM, 0, 0);
            let other = a.views[1 - view].sci.get();
            if !other.is_null() {
                other.call(SCI_SETZOOM, zoom as usize, 0);
            }
        }
        IDM_VIEW_GOTO_ANOTHER_VIEW => a.send_to_other_view(false),
        IDM_VIEW_CLONE_TO_ANOTHER_VIEW => a.send_to_other_view(true),
        IDM_VIEW_GOTO_NEW_INSTANCE | IDM_VIEW_LOAD_IN_NEW_INSTANCE => {
            let Some(p) = current_path() else {
                info("Save the document first.", "New Instance");
                return;
            };
            if a.buf(cur, |b| b.dirty).unwrap_or(false) && !a.save(cur) {
                return;
            }
            let ok = std::process::Command::new(&a.paths.exe_path).arg("-multiInst").arg("-nosession").arg(&p).spawn().is_ok();
            if ok && id == IDM_VIEW_GOTO_NEW_INSTANCE {
                a.close_in_view(view, cur, false);
            }
        }
        IDM_VIEW_TAB1 | IDM_VIEW_TAB2 | IDM_VIEW_TAB3 | IDM_VIEW_TAB4 | IDM_VIEW_TAB5 | IDM_VIEW_TAB6 | IDM_VIEW_TAB7 | IDM_VIEW_TAB8 | IDM_VIEW_TAB9 => {
            let ids = [IDM_VIEW_TAB1, IDM_VIEW_TAB2, IDM_VIEW_TAB3, IDM_VIEW_TAB4, IDM_VIEW_TAB5, IDM_VIEW_TAB6, IDM_VIEW_TAB7, IDM_VIEW_TAB8, IDM_VIEW_TAB9];
            if let Some(i) = ids.iter().position(|x| *x == id) {
                a.on_tab_select(view, i);
            }
        }
        IDM_VIEW_TAB_START => a.on_tab_select(view, 0),
        IDM_VIEW_TAB_END => {
            let n = a.views[view].docs.borrow().len();
            a.on_tab_select(view, n.saturating_sub(1));
        }
        IDM_VIEW_TAB_NEXT | IDM_VIEW_TAB_PREV | CMD_NEXT_DOC_MRU | CMD_PREV_DOC_MRU | IDM_VIEW_TAB_MOVEFORWARD | IDM_VIEW_TAB_MOVEBACKWARD => {
            let (n, index) = {
                let docs = a.views[view].docs.borrow();
                (docs.len(), docs.iter().position(|d| *d == cur).unwrap_or(0))
            };
            if n < 2 {
                return;
            }
            match id {
                IDM_VIEW_TAB_NEXT | CMD_NEXT_DOC_MRU => a.on_tab_select(view, (index + 1) % n),
                IDM_VIEW_TAB_PREV | CMD_PREV_DOC_MRU => a.on_tab_select(view, (index + n - 1) % n),
                IDM_VIEW_TAB_MOVEFORWARD if index + 1 < n => a.on_tab_move(view, index, index + 1),
                IDM_VIEW_TAB_MOVEBACKWARD if index > 0 => a.on_tab_move(view, index, index - 1),
                _ => {}
            }
        }
        IDM_VIEW_SWITCHTO_OTHER_VIEW => {
            if a.views[1 - view].visible.get() {
                a.set_active_view(1 - view);
                a.sci().focus();
            }
        }
        IDM_VIEW_FOLDALL | IDM_VIEW_UNFOLDALL => {
            sci.call(SCI_COLOURISE, 0, -1);
            sci.call(SCI_FOLDALL, if id == IDM_VIEW_FOLDALL { SC_FOLDACTION_CONTRACT } else { SC_FOLDACTION_EXPAND } as usize, 0);
        }
        IDM_VIEW_FOLD_CURRENT | IDM_VIEW_UNFOLD_CURRENT => {
            let mut line = sci.line_from_pos(sci.current_pos());
            if sci.call(SCI_GETFOLDLEVEL, line as usize, 0) & SC_FOLDLEVELHEADERFLAG as isize == 0 {
                line = sci.call(SCI_GETFOLDPARENT, line as usize, 0);
            }
            if line >= 0 {
                sci.call(SCI_FOLDLINE, line as usize, if id == IDM_VIEW_FOLD_CURRENT { SC_FOLDACTION_CONTRACT } else { SC_FOLDACTION_EXPAND } as isize);
            }
        }
        IDM_VIEW_FOLD_1 | IDM_VIEW_FOLD_2 | IDM_VIEW_FOLD_3 | IDM_VIEW_FOLD_4 | IDM_VIEW_FOLD_5 | IDM_VIEW_FOLD_6 | IDM_VIEW_FOLD_7 | IDM_VIEW_FOLD_8 => {
            let ids = [IDM_VIEW_FOLD_1, IDM_VIEW_FOLD_2, IDM_VIEW_FOLD_3, IDM_VIEW_FOLD_4, IDM_VIEW_FOLD_5, IDM_VIEW_FOLD_6, IDM_VIEW_FOLD_7, IDM_VIEW_FOLD_8];
            fold_level(&sci, ids.iter().position(|x| *x == id).unwrap_or(0) as isize, true);
        }
        IDM_VIEW_UNFOLD_1 | IDM_VIEW_UNFOLD_2 | IDM_VIEW_UNFOLD_3 | IDM_VIEW_UNFOLD_4 | IDM_VIEW_UNFOLD_5 | IDM_VIEW_UNFOLD_6 | IDM_VIEW_UNFOLD_7 | IDM_VIEW_UNFOLD_8 => {
            let ids = [IDM_VIEW_UNFOLD_1, IDM_VIEW_UNFOLD_2, IDM_VIEW_UNFOLD_3, IDM_VIEW_UNFOLD_4, IDM_VIEW_UNFOLD_5, IDM_VIEW_UNFOLD_6, IDM_VIEW_UNFOLD_7, IDM_VIEW_UNFOLD_8];
            fold_level(&sci, ids.iter().position(|x| *x == id).unwrap_or(0) as isize, false);
        }
        IDM_VIEW_SUMMARY => summary(a, &sci),
        IDM_VIEW_HIDELINES => hide_lines(&sci),

        // ----- Encoding ---------------------------------------------------
        IDM_FORMAT_ANSI => a.reinterpret_encoding(cur, Encoding::Ansi(0)),
        IDM_FORMAT_AS_UTF_8 => a.reinterpret_encoding(cur, Encoding::Utf8),
        IDM_FORMAT_UTF_8 => a.reinterpret_encoding(cur, Encoding::Utf8Bom),
        IDM_FORMAT_UTF_16BE => a.reinterpret_encoding(cur, Encoding::Utf16BeBom),
        IDM_FORMAT_UTF_16LE => a.reinterpret_encoding(cur, Encoding::Utf16LeBom),
        IDM_FORMAT_CONV2_ANSI => a.convert_encoding(cur, Encoding::Ansi(0)),
        IDM_FORMAT_CONV2_AS_UTF_8 => a.convert_encoding(cur, Encoding::Utf8),
        IDM_FORMAT_CONV2_UTF_8 => a.convert_encoding(cur, Encoding::Utf8Bom),
        IDM_FORMAT_CONV2_UTF_16BE => a.convert_encoding(cur, Encoding::Utf16BeBom),
        IDM_FORMAT_CONV2_UTF_16LE => a.convert_encoding(cur, Encoding::Utf16LeBom),
        _ if id > menu::ID_CHARSET_FIRST && id <= menu::ID_CHARSET_FIRST + CODE_PAGES.len() as u32 => {
            let cp = CODE_PAGES[(id - menu::ID_CHARSET_FIRST - 1) as usize].0;
            a.reinterpret_encoding(cur, Encoding::Ansi(cp));
        }

        // ----- Settings ---------------------------------------------------
        IDM_SETTING_PREFERENCE => {
            if dialogs::preferences(a.hwnd()) {
                apply_preferences();
            }
        }
        menu::ID_DARKMODE_AUTO | menu::ID_DARKMODE_LIGHT | menu::ID_DARKMODE_DARK => {
            a.settings.borrow_mut().dark_mode = match id {
                menu::ID_DARKMODE_AUTO => DarkMode::Auto,
                menu::ID_DARKMODE_LIGHT => DarkMode::Light,
                _ => DarkMode::Dark,
            };
            a.apply_theme(true);
            a.save_settings();
        }
        _ if (menu::ID_THEME_FIRST..=menu::ID_THEME_LAST).contains(&id) => {
            let file = if id == menu::ID_THEME_FIRST { String::new() } else { list_themes().get((id - menu::ID_THEME_FIRST - 1) as usize).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default() };
            a.settings.borrow_mut().theme_file = file;
            a.apply_theme(true);
            a.save_settings();
        }
        IDM_SETTING_IMPORTPLUGIN => {
            if let Some(p) = dialogs::open_file_dialog(a.hwnd(), "Import Plugin", "Plugin (*.dll)\0*.dll\0\0") {
                let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let dir = a.paths.plugins_dir().join(&stem);
                let result = std::fs::create_dir_all(&dir).and_then(|_| std::fs::copy(&p, dir.join(format!("{stem}.dll"))));
                match result {
                    Ok(_) => info("The plugin was imported. Restart Notepad++ to load it.", "Import Plugin"),
                    Err(e) => info(&format!("Cannot import the plugin:\n{e}"), "Import Plugin"),
                }
            }
        }
        IDM_SETTING_IMPORTSTYLETHEMES => {
            if let Some(p) = dialogs::open_file_dialog(a.hwnd(), "Import Style Theme", "Style theme (*.xml)\0*.xml\0\0") {
                let dir = a.paths.themes_dir();
                let result = std::fs::create_dir_all(&dir).and_then(|_| std::fs::copy(&p, dir.join(util::file_name_of(&p))));
                if let Err(e) = result {
                    info(&format!("Cannot import the theme:\n{e}"), "Import Style Theme");
                }
            }
        }
        IDM_SETTING_OPENPLUGINSDIR => {
            let dir = a.paths.plugins_dir();
            let _ = std::fs::create_dir_all(&dir);
            dialogs::shell_open(&dir.to_string_lossy(), None);
        }

        // ----- Tools ------------------------------------------------------
        IDM_TOOL_MD5_GENERATEINTOCLIPBOARD => hash_selection(a, &sci, "MD5"),
        IDM_TOOL_SHA1_GENERATEINTOCLIPBOARD => hash_selection(a, &sci, "SHA1"),
        IDM_TOOL_SHA256_GENERATEINTOCLIPBOARD => hash_selection(a, &sci, "SHA256"),
        IDM_TOOL_SHA512_GENERATEINTOCLIPBOARD => hash_selection(a, &sci, "SHA512"),

        // ----- Macro / Run ------------------------------------------------
        // Like the original, the "start" shortcut also stops a recording.
        IDM_MACRO_STARTRECORDINGMACRO if a.editor.recording.get() => editor::stop_recording(),
        IDM_MACRO_STARTRECORDINGMACRO => editor::start_recording(),
        IDM_MACRO_STOPRECORDINGMACRO => editor::stop_recording(),
        IDM_MACRO_PLAYBACKRECORDEDMACRO => editor::play_macro(1),
        IDM_MACRO_RUNMULTIMACRODLG => {
            if let Some(text) = dialogs::input_box(a.hwnd(), "Run a Macro Multiple Times", "Number of times to run the recorded macro:", "1") {
                if let Ok(n) = text.trim().parse::<usize>() {
                    editor::play_macro(n.min(1_000_000));
                }
            }
        }
        IDM_EXECUTE => run_dialog(a),

        // ----- Language ---------------------------------------------------
        _ if (IDM_LANG..IDM_LANG_USER).contains(&id) => {
            if let Some(lang) = langs::lang_from_menu_id(id) {
                a.set_language(cur, lang);
            }
        }

        // ----- Window -----------------------------------------------------
        IDM_WINDOW_SORT_FN_ASC | IDM_WINDOW_SORT_FN_DSC | IDM_WINDOW_SORT_FP_ASC | IDM_WINDOW_SORT_FP_DSC => {
            let by_name = matches!(id, IDM_WINDOW_SORT_FN_ASC | IDM_WINDOW_SORT_FN_DSC);
            let desc = matches!(id, IDM_WINDOW_SORT_FN_DSC | IDM_WINDOW_SORT_FP_DSC);
            let mut keyed: Vec<(String, usize)> = {
                let docs = a.views[view].docs.borrow();
                docs.iter().map(|d| (a.buf(*d, |b| if by_name { b.name.clone() } else { b.full_path_string() }).unwrap_or_default().to_lowercase(), *d)).collect()
            };
            keyed.sort();
            if desc {
                keyed.reverse();
            }
            *a.views[view].docs.borrow_mut() = keyed.into_iter().map(|(_, d)| d).collect();
            a.sync_tabs(view);
            a.plugins.notify_simple(crate::ids::nppm::NPPN_DOCORDERCHANGED, cur as isize);
        }
        _ if (IDM_WINDOW_MRU_FIRST..=IDM_WINDOW_MRU_LIMIT).contains(&id) => a.on_tab_select(view, (id - IDM_WINDOW_MRU_FIRST) as usize),

        // ----- ? ----------------------------------------------------------
        IDM_CMDLINEARGUMENTS => info(
            "Usage:\n\nnotepad++ [-multiInst] [-nosession] [-noPlugin] [-ro] [-nLINE] [-cCOLUMN] [-lLanguage] [files...]\n\n\
             -multiInst\tstart a new instance\n-nosession\tdo not load or save the session\n-noPlugin\tdo not load plugins\n\
             -ro\t\topen the files read-only\n-nLINE\t\tgo to LINE\n-cCOLUMN\tgo to COLUMN\n-lLanguage\tuse the syntax highlighting of Language",
            "Command Line Arguments",
        ),
        IDM_DEBUGINFO => {
            let text = debug_info(a);
            util::set_clipboard_text(a.hwnd(), &text);
            info(&format!("{text}\n\n(copied to the clipboard)"), "Debug Info");
        }
        IDM_ABOUT => info(
            &format!(
                "Notepad++ (Rust shell)\nCompatible with the Notepad++ v{} plugin interface\n\nEditing component: Scintilla / Lexilla\nLicense: GNU General Public License",
                crate::config::version_string()
            ),
            "About Notepad++",
        ),

        // ----- Internal ---------------------------------------------------
        CMD_CHECK_FILE_CHANGES => a.check_file_changes(),
        CMD_TOGGLE_OVERTYPE => {
            sci.call(SCI_EDITTOGGLEOVERTYPE, 0, 0);
            a.update_status();
        }
        _ => {}
    }
}

fn info(text: &str, title: &str) {
    util::message_box(app().hwnd(), text, title, MB_OK | MB_ICONINFORMATION);
}

// ---------------------------------------------------------------------------
// Paths and variables
// ---------------------------------------------------------------------------

pub struct PathParts {
    pub full: String,
    pub dir: String,
    pub name: String,
    pub name_part: String,
    pub ext_part: String,
}

fn current_path() -> Option<PathBuf> {
    let a = app();
    a.buf(a.current_id(), |b| b.path.clone()).flatten()
}

/// Path components of the current document as the plugin interface and the
/// Run dialog define them.
pub fn path_parts() -> PathParts {
    let a = app();
    let (path, name) = a.buf(a.current_id(), |b| (b.path.clone(), b.name.clone())).unwrap_or((None, String::new()));
    let full = path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| name.clone());
    let dir = path.as_ref().and_then(|p| p.parent()).map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let (name_part, ext_part) = match name.rfind('.') {
        Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
        _ => (name.clone(), String::new()),
    };
    PathParts { full, dir, name, name_part, ext_part }
}

/// The selection (if it is within one line) or the word under the caret.
pub fn current_word(sci: &Sci) -> String {
    let (s, e) = (sci.sel_start(), sci.sel_end());
    if s != e {
        if sci.line_from_pos(s) != sci.line_from_pos(e) || e - s > 2048 {
            return String::new();
        }
        return sci.text_range_string(s, e);
    }
    let pos = sci.current_pos();
    let ws = sci.call(SCI_WORDSTARTPOSITION, pos as usize, 1);
    let we = sci.call(SCI_WORDENDPOSITION, pos as usize, 1);
    sci.text_range_string(ws, we)
}

/// File name under the caret: the selection, or the run of characters that
/// are valid in a path.
pub fn file_name_at_cursor(sci: &Sci) -> String {
    let (s, e) = (sci.sel_start(), sci.sel_end());
    if s != e {
        return current_word(sci);
    }
    let line = sci.line_from_pos(s);
    let (ls, le) = (sci.line_start(line), sci.line_end(line));
    let text = sci.text_range(ls, le);
    let at = (s - ls) as usize;
    let ok = |c: u8| !(c <= b' ' || matches!(c, b'"' | b'<' | b'>' | b'|' | b'*' | b'?' | b'\''));
    let mut a0 = at.min(text.len());
    while a0 > 0 && ok(text[a0 - 1]) {
        a0 -= 1;
    }
    let mut a1 = at.min(text.len());
    while a1 < text.len() && ok(text[a1]) {
        a1 += 1;
    }
    String::from_utf8_lossy(&text[a0..a1]).into_owned()
}

fn selected_file(a: &App, sci: &Sci) -> Option<PathBuf> {
    let name = file_name_at_cursor(sci);
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let p = PathBuf::from(name);
    if p.is_absolute() && p.is_file() {
        return Some(p);
    }
    let dir = a.buf(a.current_id(), |b| b.path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf()))).flatten()?;
    let joined = dir.join(name);
    joined.is_file().then_some(joined)
}

/// Expands the $(VARIABLE) placeholders of the Run dialog.
pub fn expand_variables(input: &str) -> String {
    let a = app();
    let sci = a.sci();
    let parts = path_parts();
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(i) = rest.find("$(") {
        out.push_str(&rest[..i]);
        let Some(end) = rest[i..].find(')') else {
            out.push_str(&rest[i..]);
            return out;
        };
        let name = &rest[i + 2..i + end];
        let pos = sci.current_pos();
        let value = match name {
            "FULL_CURRENT_PATH" => parts.full.clone(),
            "CURRENT_DIRECTORY" => parts.dir.clone(),
            "FILE_NAME" => parts.name.clone(),
            "NAME_PART" => parts.name_part.clone(),
            "EXT_PART" => parts.ext_part.clone(),
            "CURRENT_WORD" => current_word(&sci),
            "CURRENT_LINE" => (sci.line_from_pos(pos) + 1).to_string(),
            "CURRENT_COLUMN" => (sci.call(SCI_GETCOLUMN, pos as usize, 0) + 1).to_string(),
            "CURRENT_LINESTR" => sci.line_text(sci.line_from_pos(pos)).trim_end_matches(['\r', '\n']).to_string(),
            "NPP_DIRECTORY" => a.paths.exe_dir.to_string_lossy().into_owned(),
            "NPP_FULL_FILE_PATH" => a.paths.exe_path.to_string_lossy().into_owned(),
            "FILE_NAME_AT_CURSOR" => file_name_at_cursor(&sci),
            _ => match name.strip_prefix("SYS.") {
                Some(var) => std::env::var(var).unwrap_or_default(),
                None => format!("$({name})"),
            },
        };
        out.push_str(&value);
        rest = &rest[i + end + 1..];
    }
    out.push_str(rest);
    out
}

fn run_dialog(a: &App) {
    static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    let initial = LAST.lock().map(|s| s.clone()).unwrap_or_default();
    let Some(cmd) = dialogs::input_box(a.hwnd(), "Run...", "The Program to Run (variables such as $(FULL_CURRENT_PATH) are expanded):", &initial) else { return };
    if cmd.trim().is_empty() {
        return;
    }
    if let Ok(mut l) = LAST.lock() {
        *l = cmd.clone();
    }
    let expanded = expand_variables(cmd.trim());
    // Split into program and arguments (the program may be quoted).
    let (program, args) = if let Some(rest) = expanded.strip_prefix('"') {
        match rest.split_once('"') {
            Some((p, a)) => (p.to_string(), a.trim().to_string()),
            None => (rest.to_string(), String::new()),
        }
    } else {
        match expanded.split_once(' ') {
            Some((p, a)) => (p.to_string(), a.trim().to_string()),
            None => (expanded.clone(), String::new()),
        }
    };
    let dir = current_path().and_then(|p| p.parent().map(|d| d.to_path_buf()));
    if !dialogs::shell_open_in(&program, (!args.is_empty()).then_some(args.as_str()), dir.as_deref()) {
        info(&format!("Cannot run \"{program}\"."), "Run");
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Opening options
// ---------------------------------------------------------------------------

pub fn goto_line(sci: &Sci, line: isize) {
    sci.call(SCI_ENSUREVISIBLEENFORCEPOLICY, line as usize, 0);
    sci.call(SCI_GOTOLINE, line as usize, 0);
}

/// Applies -n / -c / -ro / -l to a freshly opened document.
pub fn apply_open_options(id: usize, line: Option<isize>, column: Option<isize>, read_only: bool, lang: Option<&str>) {
    let a = app();
    if let Some(l) = lang.and_then(langs::lang_from_name) {
        a.set_language(id, l);
    }
    if read_only {
        a.set_user_read_only(id, true);
    }
    if a.current_id() != id {
        return;
    }
    let sci = a.sci();
    if let Some(n) = line {
        let line = (n - 1).clamp(0, sci.line_count() - 1);
        goto_line(&sci, line);
        if let Some(c) = column {
            let pos = sci.call(SCI_FINDCOLUMN, line as usize, (c - 1).max(0));
            sci.call(SCI_GOTOPOS, pos as usize, 0);
        }
    }
}

pub fn apply_cmdline_to_buffer(id: usize) {
    let c = &app().cmd;
    apply_open_options(id, c.line, c.column, c.read_only, c.lang.as_deref());
}

pub fn list_themes() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(app().paths.themes_dir())
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("xml"))).collect())
        .unwrap_or_default();
    v.sort();
    v
}

// ---------------------------------------------------------------------------
// View state
// ---------------------------------------------------------------------------

fn toggle_setting(f: impl FnOnce(&mut crate::config::Settings)) {
    f(&mut app().settings.borrow_mut());
    refresh_views();
}

/// Re-applies settings to both views.
pub fn refresh_views() {
    let a = app();
    editor::refresh_all_views();
    let flags = if WRAP_SYMBOL.load(Ordering::Relaxed) { SC_WRAPVISUALFLAG_END } else { SC_WRAPVISUALFLAG_NONE };
    let history = a.settings.borrow().change_history;
    for v in &a.views {
        let sci = v.sci.get();
        if sci.is_null() {
            continue;
        }
        sci.call(SCI_SETWRAPVISUALFLAGS, flags as usize, 0);
        // Change history can only be switched on while there is no undo
        // history; otherwise it starts with the next document.
        if history && sci.call(SCI_GETCHANGEHISTORY, 0, 0) == 0 && sci.call(SCI_CANUNDO, 0, 0) == 0 && sci.call(SCI_CANREDO, 0, 0) == 0 {
            sci.call(SCI_SETCHANGEHISTORY, (SC_CHANGE_HISTORY_ENABLED | SC_CHANGE_HISTORY_MARKERS) as usize, 0);
        }
    }
}

/// Applies everything the preferences dialog can change.
pub fn apply_preferences() {
    let a = app();
    refresh_views();
    let (status, tabs, menu_bar) = {
        let s = a.settings.borrow();
        (s.status_bar, s.tab_bar, s.menu_bar)
    };
    unsafe {
        ShowWindow(a.status.get(), if status { SW_SHOW } else { SW_HIDE });
        for v in &a.views {
            if !v.tabbar.get().is_null() {
                ShowWindow(v.tabbar.get(), if tabs && v.visible.get() { SW_SHOW } else { SW_HIDE });
            }
        }
        if !a.fullscreen_active() {
            SetMenu(a.hwnd(), if menu_bar { a.menu.get() } else { std::ptr::null_mut() });
        }
    }
    a.layout();
    a.update_status();
    a.save_settings();
}

fn toggle_fullscreen(a: &App, post_it: bool) {
    let hwnd = a.hwnd();
    unsafe {
        if let Some((style, placement)) = a.fullscreen.take() {
            POST_IT.store(false, Ordering::Relaxed);
            SetWindowLongPtrW(hwnd, GWL_STYLE, style);
            SetWindowPlacement(hwnd, &placement);
            let (menu_bar, on_top) = {
                let s = a.settings.borrow();
                (s.menu_bar, s.always_on_top)
            };
            if menu_bar {
                SetMenu(hwnd, a.menu.get());
            }
            SetWindowPos(hwnd, if on_top { HWND_TOPMOST } else { HWND_NOTOPMOST }, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED);
            return;
        }
        let mut placement: WINDOWPLACEMENT = std::mem::zeroed();
        placement.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
        GetWindowPlacement(hwnd, &mut placement);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        a.fullscreen.set(Some((style, placement)));
        POST_IT.store(post_it, Ordering::Relaxed);
        SetMenu(hwnd, std::ptr::null_mut());
        if post_it {
            SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_CAPTION as isize));
            SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED);
        } else {
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
            let r: RECT = mi.rcMonitor;
            SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW as isize));
            SetWindowPos(hwnd, HWND_TOP, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED);
        }
    }
}

fn fold_level(sci: &Sci, level: isize, contract: bool) {
    sci.call(SCI_COLOURISE, 0, -1);
    let action = if contract { SC_FOLDACTION_CONTRACT } else { SC_FOLDACTION_EXPAND } as isize;
    for line in 0..sci.line_count() {
        let l = sci.call(SCI_GETFOLDLEVEL, line as usize, 0);
        if l & SC_FOLDLEVELHEADERFLAG as isize != 0 && (l & SC_FOLDLEVELNUMBERMASK as isize) - SC_FOLDLEVELBASE as isize == level {
            sci.call(SCI_FOLDLINE, line as usize, action);
        }
    }
}

fn hide_lines(sci: &Sci) {
    let (s, e) = (sci.sel_start(), sci.sel_end());
    let first = sci.line_from_pos(s);
    let mut last = sci.line_from_pos(e);
    if last > first && e == sci.line_start(last) {
        last -= 1;
    }
    // The first and last line of the document carry the markers and stay
    // visible.
    let first = first.max(1);
    let last = last.min(sci.line_count() - 2);
    if first > last {
        return;
    }
    sci.call(SCI_MARKERADD, (first - 1) as usize, editor::MARK_HIDELINESBEGIN as isize);
    sci.call(SCI_MARKERADD, (last + 1) as usize, editor::MARK_HIDELINESEND as isize);
    sci.call(SCI_HIDELINES, first as usize, last);
    sci.call(SCI_GOTOLINE, (last + 1) as usize, 0);
}

/// Shows the lines hidden next to a hide marker. Returns false when `line`
/// has no such marker.
pub fn unhide_lines_at(sci: &Sci, line: isize) -> bool {
    let begin_mask = 1isize << editor::MARK_HIDELINESBEGIN;
    let end_mask = 1isize << editor::MARK_HIDELINESEND;
    let markers = sci.call(SCI_MARKERGET, line as usize, 0);
    let (begin, end) = if markers & begin_mask != 0 {
        (line, sci.call(SCI_MARKERNEXT, (line + 1) as usize, end_mask))
    } else if markers & end_mask != 0 && line > 0 {
        (sci.call(SCI_MARKERPREVIOUS, (line - 1) as usize, begin_mask), line)
    } else {
        return false;
    };
    if begin < 0 || end < 0 {
        return false;
    }
    sci.call(SCI_SHOWLINES, (begin + 1) as usize, end - 1);
    sci.call(SCI_MARKERDELETE, begin as usize, editor::MARK_HIDELINESBEGIN as isize);
    sci.call(SCI_MARKERDELETE, end as usize, editor::MARK_HIDELINESEND as isize);
    true
}

fn summary(a: &App, sci: &Sci) {
    let parts = path_parts();
    let len = sci.len();
    let text = sci.text_range(0, len as isize);
    let chars = sci.call(SCI_COUNTCHARACTERS, 0, len as isize);
    let words = text.split(|c: &u8| c.is_ascii_whitespace()).filter(|w| !w.is_empty()).count();
    let (s, e) = (sci.sel_start(), sci.sel_end());
    let (enc, saved) = a.buf(a.current_id(), |b| (b.encoding.label(), b.path.is_some())).unwrap_or_default();
    let mut msg = String::new();
    if saved {
        msg.push_str(&format!("Full file path: {}\n", parts.full));
        if let Ok(m) = std::fs::metadata(&parts.full) {
            msg.push_str(&format!("File length on disk (in bytes): {}\n", crate::app::group_digits(m.len() as usize)));
        }
        msg.push('\n');
    }
    msg.push_str(&format!(
        "Encoding: {enc}\nCharacters (without line endings): {}\nWords: {}\nLines: {}\nDocument length: {}\n{} selected characters ({} bytes) in {} ranges",
        crate::app::group_digits((chars - (sci.line_count() - 1) * if sci.call(SCI_GETEOLMODE, 0, 0) == 0 { 2 } else { 1 }).max(0) as usize),
        crate::app::group_digits(words),
        crate::app::group_digits(sci.line_count() as usize),
        crate::app::group_digits(len),
        sci.call(SCI_COUNTCHARACTERS, s as usize, e),
        e - s,
        if s == e { 0 } else { sci.call(SCI_GETSELECTIONS, 0, 0) },
    ));
    info(&msg, "Summary");
}

fn debug_info(a: &App) -> String {
    let (major, minor, build) = crate::theme::windows_version();
    let plugins = a.plugins.names();
    format!(
        "Notepad++ (Rust shell), plugin interface v{} (64-bit)\nPath: {}\nLocal Conf mode: {}\nConfiguration: {}\nOS: Windows {major}.{minor} (build {build})\nDPI: {}\nDark mode: {}\nPlugins: {}",
        crate::config::version_string(),
        a.paths.exe_path.display(),
        if a.paths.local_conf { "ON" } else { "OFF" },
        a.paths.conf_dir.display(),
        a.dpi.get(),
        if a.palette.get().dark { "ON" } else { "OFF" },
        if plugins.is_empty() { "none".to_string() } else { plugins.join(", ") },
    )
}

// ---------------------------------------------------------------------------
// Text transformations
// ---------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn new() -> Rng {
        Rng((util::now_ms().to_bits() ^ 0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

pub fn split_lines(text: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < text.len() {
        match text[i] {
            b'\r' => {
                out.push(text[start..i].to_vec());
                if text.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                start = i + 1;
            }
            b'\n' => {
                out.push(text[start..i].to_vec());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(text[start..].to_vec());
    out
}

/// First and last line touched by the selection; the whole document when
/// nothing is selected.
fn selected_line_range(sci: &Sci) -> (isize, isize, bool) {
    let (s, e) = (sci.sel_start(), sci.sel_end());
    if s == e {
        return (0, sci.line_count() - 1, false);
    }
    let first = sci.line_from_pos(s);
    let mut last = sci.line_from_pos(e);
    if last > first && e == sci.line_start(last) {
        last -= 1;
    }
    (first, last, true)
}

/// Replaces the selected lines (or all lines) by `f(lines)`.
fn transform_lines(sci: &Sci, f: impl FnOnce(Vec<Vec<u8>>) -> Vec<Vec<u8>>) {
    if sci.call(SCI_GETREADONLY, 0, 0) != 0 {
        return;
    }
    let (first, last, had_selection) = selected_line_range(sci);
    let start = sci.line_start(first);
    let end = sci.line_end(last);
    let text = sci.text_range(start, end);
    let out = f(split_lines(&text));
    let eol = Eol::from_sci_mode(sci.call(SCI_GETEOLMODE, 0, 0)).bytes();
    let joined = out.join(eol);
    if joined == text {
        return;
    }
    sci.call(SCI_BEGINUNDOACTION, 0, 0);
    sci.replace_range(start, end, &joined);
    if had_selection {
        sci.call(SCI_SETSEL, start as usize, start + joined.len() as isize);
    }
    sci.call(SCI_ENDUNDOACTION, 0, 0);
}

fn leading_number(line: &[u8], decimal: Option<u8>) -> Option<f64> {
    let s = String::from_utf8_lossy(line);
    let s = s.trim();
    let mut end = 0;
    let mut seen_sep = false;
    for (i, c) in s.char_indices() {
        let ok = c.is_ascii_digit() || (i == 0 && (c == '-' || c == '+')) || (!seen_sep && decimal.is_some_and(|d| c == d as char));
        if !ok {
            break;
        }
        if decimal.is_some_and(|d| c == d as char) {
            seen_sep = true;
        }
        end = i + c.len_utf8();
    }
    s[..end].replace(',', ".").parse::<f64>().ok()
}

fn sort_lines(mut lines: Vec<Vec<u8>>, id: u32) -> Vec<Vec<u8>> {
    let descending = matches!(
        id,
        IDM_EDIT_SORTLINES_LEXICOGRAPHIC_DESCENDING
            | IDM_EDIT_SORTLINES_LEXICO_CASE_INSENS_DESCENDING
            | IDM_EDIT_SORTLINES_INTEGER_DESCENDING
            | IDM_EDIT_SORTLINES_DECIMALCOMMA_DESCENDING
            | IDM_EDIT_SORTLINES_DECIMALDOT_DESCENDING
            | IDM_EDIT_SORTLINES_LENGTH_DESCENDING
    );
    match id {
        IDM_EDIT_SORTLINES_LEXICOGRAPHIC_ASCENDING | IDM_EDIT_SORTLINES_LEXICOGRAPHIC_DESCENDING => lines.sort(),
        IDM_EDIT_SORTLINES_LEXICO_CASE_INSENS_ASCENDING | IDM_EDIT_SORTLINES_LEXICO_CASE_INSENS_DESCENDING => {
            lines.sort_by_cached_key(|l| String::from_utf8_lossy(l).to_lowercase());
        }
        IDM_EDIT_SORTLINES_LENGTH_ASCENDING | IDM_EDIT_SORTLINES_LENGTH_DESCENDING => {
            lines.sort_by_key(|l| String::from_utf8_lossy(l).chars().count());
        }
        _ => {
            let decimal = match id {
                IDM_EDIT_SORTLINES_DECIMALCOMMA_ASCENDING | IDM_EDIT_SORTLINES_DECIMALCOMMA_DESCENDING => Some(b','),
                IDM_EDIT_SORTLINES_DECIMALDOT_ASCENDING | IDM_EDIT_SORTLINES_DECIMALDOT_DESCENDING => Some(b'.'),
                _ => None,
            };
            // Lines without a number sort before the numbers.
            let mut keyed: Vec<(Option<f64>, Vec<u8>)> = lines.into_iter().map(|l| (leading_number(&l, decimal), l)).collect();
            keyed.sort_by(|a, b| match (a.0, b.0) {
                (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
                (None, Some(_)) => std::cmp::Ordering::Less,
                (Some(_), None) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            });
            lines = keyed.into_iter().map(|(_, l)| l).collect();
        }
    }
    if descending {
        lines.reverse();
    }
    lines
}

fn trim_line(line: &[u8], head: bool, tail: bool) -> Vec<u8> {
    let blank = |c: &u8| *c == b' ' || *c == b'\t';
    let mut s = 0;
    let mut e = line.len();
    if head {
        while s < e && blank(&line[s]) {
            s += 1;
        }
    }
    if tail {
        while e > s && blank(&line[e - 1]) {
            e -= 1;
        }
    }
    line[s..e].to_vec()
}

fn tabs_to_spaces(line: &[u8], width: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(line.len() + 8);
    let mut col = 0;
    for &c in line {
        if c == b'\t' {
            let n = width - col % width;
            out.extend(std::iter::repeat(b' ').take(n));
            col += n;
        } else {
            out.push(c);
            // Continuation bytes of UTF-8 do not advance the column.
            if c & 0xC0 != 0x80 {
                col += 1;
            }
        }
    }
    out
}

fn spaces_to_tabs(line: &[u8], width: usize, leading_only: bool) -> Vec<u8> {
    let expanded = tabs_to_spaces(line, width);
    let mut out = Vec::with_capacity(expanded.len());
    let mut col = 0;
    let mut pending = 0; // spaces not yet written
    let mut in_leading = true;
    for &c in &expanded {
        if c == b' ' && (in_leading || !leading_only) {
            pending += 1;
            col += 1;
            if col % width == 0 {
                // A single space before a tab stop stays a space inside
                // text; in the indentation it becomes a tab as well.
                if pending > 1 || in_leading {
                    out.push(b'\t');
                } else {
                    out.push(b' ');
                }
                pending = 0;
            }
            continue;
        }
        out.extend(std::iter::repeat(b' ').take(pending));
        pending = 0;
        in_leading = false;
        out.push(c);
        if c & 0xC0 != 0x80 {
            col += 1;
        }
    }
    out.extend(std::iter::repeat(b' ').take(pending));
    out
}

fn convert_case(sci: &Sci, id: u32) {
    let (s, e) = (sci.sel_start(), sci.sel_end());
    if s == e {
        return;
    }
    let text = sci.text_range_string(s, e);
    let mut out = String::with_capacity(text.len());
    let mut rng = Rng::new();
    let mut start_of_unit = true;
    for c in text.chars() {
        let (upper, lower): (String, String) = (c.to_uppercase().collect(), c.to_lowercase().collect());
        match id {
            IDM_EDIT_PROPERCASE_FORCE | IDM_EDIT_PROPERCASE_BLEND => {
                if c.is_alphabetic() {
                    if start_of_unit {
                        out.push_str(&upper);
                    } else if id == IDM_EDIT_PROPERCASE_FORCE {
                        out.push_str(&lower);
                    } else {
                        out.push(c);
                    }
                    start_of_unit = false;
                } else {
                    out.push(c);
                    start_of_unit = c != '\'';
                }
            }
            IDM_EDIT_SENTENCECASE_FORCE | IDM_EDIT_SENTENCECASE_BLEND => {
                if c.is_alphabetic() {
                    if start_of_unit {
                        out.push_str(&upper);
                    } else if id == IDM_EDIT_SENTENCECASE_FORCE {
                        out.push_str(&lower);
                    } else {
                        out.push(c);
                    }
                    start_of_unit = false;
                } else {
                    out.push(c);
                    if matches!(c, '.' | '!' | '?' | '\n' | '\r') {
                        start_of_unit = true;
                    }
                }
            }
            IDM_EDIT_INVERTCASE => out.push_str(if c.is_uppercase() { &lower } else { &upper }),
            _ => out.push_str(if rng.next() & 0x100 != 0 { &upper } else { &lower }),
        }
    }
    sci.call(SCI_BEGINUNDOACTION, 0, 0);
    sci.call(SCI_SETTARGETRANGE, s as usize, e);
    sci.call(SCI_REPLACETARGET, out.len(), out.as_ptr() as isize);
    sci.call(SCI_SETSEL, s as usize, s + out.len() as isize);
    sci.call(SCI_ENDUNDOACTION, 0, 0);
}

#[derive(Clone, Copy, PartialEq)]
enum CommentMode {
    Toggle,
    Set,
    Unset,
}

fn comment_symbols(a: &App) -> (String, String, String) {
    let lang = a.buf(a.current_id(), |b| b.lang).unwrap_or(L_TEXT);
    let cfg = a.cfg();
    match cfg.langs.defs.get(lang as usize) {
        Some(d) => (d.comment_line.clone(), d.comment_start.clone(), d.comment_end.clone()),
        None => Default::default(),
    }
}

fn line_comment(a: &App, sci: &Sci, mode: CommentMode) {
    let (symbol, start, _) = comment_symbols(a);
    if symbol.is_empty() {
        if !start.is_empty() && mode != CommentMode::Unset {
            stream_comment(a, sci, true);
        } else if !start.is_empty() {
            stream_comment(a, sci, false);
        }
        return;
    }
    let (s, e) = (sci.sel_start(), sci.sel_end());
    let first = sci.line_from_pos(s);
    let mut last = sci.line_from_pos(e);
    if last > first && e == sci.line_start(last) {
        last -= 1;
    }
    let with_space = format!("{symbol} ");
    sci.call(SCI_BEGINUNDOACTION, 0, 0);
    for line in (first..=last).rev() {
        let indent = sci.call(SCI_GETLINEINDENTPOSITION, line as usize, 0);
        let end = sci.line_end(line);
        if indent == end {
            continue; // empty line
        }
        let head = sci.text_range(indent, (indent + with_space.len() as isize).min(end));
        let commented = head.starts_with(symbol.as_bytes());
        match mode {
            CommentMode::Set => {
                sci.call_str(SCI_INSERTTEXT, indent as usize, &with_space);
            }
            CommentMode::Toggle if !commented => {
                sci.call_str(SCI_INSERTTEXT, indent as usize, &with_space);
            }
            CommentMode::Toggle | CommentMode::Unset if commented => {
                let n = if head.starts_with(with_space.as_bytes()) { with_space.len() } else { symbol.len() };
                sci.call(SCI_DELETERANGE, indent as usize, n as isize);
            }
            _ => {}
        }
    }
    sci.call(SCI_ENDUNDOACTION, 0, 0);
    if s != e {
        // Keep the whole lines selected so the command can be repeated.
        sci.call(SCI_SETSEL, sci.line_start(first) as usize, sci.line_end(last));
    }
}

fn stream_comment(a: &App, sci: &Sci, add: bool) {
    let (line_symbol, start, end) = comment_symbols(a);
    if start.is_empty() || end.is_empty() {
        if !line_symbol.is_empty() {
            line_comment(a, sci, if add { CommentMode::Set } else { CommentMode::Unset });
        }
        return;
    }
    let (s, e) = (sci.sel_start(), sci.sel_end());
    if add {
        if s == e {
            return;
        }
        let open = format!("{start} ");
        let close = format!(" {end}");
        sci.call(SCI_BEGINUNDOACTION, 0, 0);
        sci.call_str(SCI_INSERTTEXT, e as usize, &close);
        sci.call_str(SCI_INSERTTEXT, s as usize, &open);
        sci.call(SCI_SETSEL, s as usize, e + (open.len() + close.len()) as isize);
        sci.call(SCI_ENDUNDOACTION, 0, 0);
        return;
    }
    // Remove the nearest comment that encloses the caret / selection.
    let doc_len = sci.len() as isize;
    sci.call(SCI_SETSEARCHFLAGS, SCFIND_MATCHCASE as usize, 0);
    sci.call(SCI_SETTARGETRANGE, (s + start.len() as isize).min(doc_len) as usize, 0);
    let open = sci.call(SCI_SEARCHINTARGET, start.len(), start.as_ptr() as isize);
    if open < 0 {
        return;
    }
    sci.call(SCI_SETTARGETRANGE, (open + start.len() as isize).max(e - end.len() as isize).max(0) as usize, doc_len);
    let close = sci.call(SCI_SEARCHINTARGET, end.len(), end.as_ptr() as isize);
    if close < 0 {
        return;
    }
    sci.call(SCI_BEGINUNDOACTION, 0, 0);
    let mut close_start = close;
    let mut close_len = end.len() as isize;
    if close > 0 && sci.call(SCI_GETCHARAT, (close - 1) as usize, 0) as u8 == b' ' {
        close_start -= 1;
        close_len += 1;
    }
    sci.call(SCI_DELETERANGE, close_start as usize, close_len);
    let mut open_len = start.len() as isize;
    if sci.call(SCI_GETCHARAT, (open + open_len) as usize, 0) as u8 == b' ' {
        open_len += 1;
    }
    sci.call(SCI_DELETERANGE, open as usize, open_len);
    sci.call(SCI_ENDUNDOACTION, 0, 0);
}

fn begin_end_select(a: &App, sci: &Sci) {
    thread_local! {
        static BEGIN: std::cell::Cell<Option<(usize, isize)>> = const { std::cell::Cell::new(None) };
    }
    let id = a.current_id();
    let pos = sci.current_pos();
    BEGIN.with(|b| match b.take() {
        Some((doc, start)) if doc == id => {
            sci.call(SCI_SETSEL, start.min(sci.len() as isize) as usize, pos);
        }
        _ => b.set(Some((id, pos))),
    });
}

fn goto_changed(sci: &Sci, next: bool) {
    let mask = ((1u32 << SC_MARKNUM_HISTORY_REVERTED_TO_ORIGIN) | (1 << SC_MARKNUM_HISTORY_SAVED) | (1 << SC_MARKNUM_HISTORY_MODIFIED) | (1 << SC_MARKNUM_HISTORY_REVERTED_TO_MODIFIED)) as isize;
    let count = sci.line_count();
    let mut line = sci.line_from_pos(sci.current_pos());
    let changed = |l: isize| sci.call(SCI_MARKERGET, l as usize, 0) & mask != 0;
    // Leave the current block of changes, then find the next one.
    let step: isize = if next { 1 } else { -1 };
    while line >= 0 && line < count && changed(line) {
        line += step;
    }
    while line >= 0 && line < count && !changed(line) {
        line += step;
    }
    if line >= 0 && line < count {
        goto_line(sci, line);
    }
}

fn marked_lines(a: &App, sci: &Sci, id: u32) {
    let mask = 1isize << editor::MARK_BOOKMARK;
    let count = sci.line_count();
    let marked: Vec<isize> = (0..count).filter(|l| sci.call(SCI_MARKERGET, *l as usize, 0) & mask != 0).collect();
    let line_range = |l: isize| (sci.line_start(l), if l + 1 < count { sci.line_start(l + 1) } else { sci.line_end(l) });
    match id {
        IDM_SEARCH_INVERSEMARKS => {
            for l in 0..count {
                editor::toggle_bookmark(sci, l);
            }
            return;
        }
        IDM_SEARCH_CUTMARKEDLINES | IDM_SEARCH_COPYMARKEDLINES => {
            let mut text = Vec::new();
            for l in &marked {
                let (s, e) = line_range(*l);
                text.extend(sci.text_range(s, e));
            }
            if text.is_empty() {
                return;
            }
            util::set_clipboard_text(a.hwnd(), &String::from_utf8_lossy(&text));
            if id == IDM_SEARCH_COPYMARKEDLINES {
                return;
            }
        }
        _ => {}
    }
    sci.call(SCI_BEGINUNDOACTION, 0, 0);
    match id {
        IDM_SEARCH_CUTMARKEDLINES | IDM_SEARCH_DELETEMARKEDLINES => {
            for l in marked.iter().rev() {
                let (s, e) = line_range(*l);
                sci.call(SCI_MARKERDELETE, *l as usize, editor::MARK_BOOKMARK as isize);
                sci.call(SCI_DELETERANGE, s as usize, e - s);
            }
        }
        IDM_SEARCH_DELETEUNMARKEDLINES => {
            let set: HashSet<isize> = marked.iter().copied().collect();
            for l in (0..count).rev() {
                if !set.contains(&l) {
                    let (s, e) = line_range(l);
                    sci.call(SCI_DELETERANGE, s as usize, e - s);
                }
            }
        }
        IDM_SEARCH_PASTEMARKEDLINES => {
            for l in marked.iter().rev() {
                let (s, e) = line_range(*l);
                sci.call(SCI_SETSEL, s as usize, e);
                sci.call(SCI_PASTE, 0, 0);
            }
        }
        _ => {}
    }
    sci.call(SCI_ENDUNDOACTION, 0, 0);
}

fn date_time_text(long: bool) -> String {
    use windows_sys::Win32::Globalization::{GetDateFormatW, GetTimeFormatW};
    const LOCALE_USER_DEFAULT: u32 = 0x0400;
    const TIME_NOSECONDS: u32 = 2;
    const DATE_SHORTDATE: u32 = 1;
    const DATE_LONGDATE: u32 = 2;
    unsafe {
        let mut st: SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st);
        let mut date = [0u16; 128];
        let mut time = [0u16; 128];
        GetDateFormatW(LOCALE_USER_DEFAULT, if long { DATE_LONGDATE } else { DATE_SHORTDATE }, &st, std::ptr::null(), date.as_mut_ptr(), date.len() as i32);
        GetTimeFormatW(LOCALE_USER_DEFAULT, TIME_NOSECONDS, &st, std::ptr::null(), time.as_mut_ptr(), time.len() as i32);
        format!("{} {}", util::from_wide_ptr(time.as_ptr()), util::from_wide_ptr(date.as_ptr()))
    }
}

fn hash_selection(a: &App, sci: &Sci, algorithm: &str) {
    use windows_sys::Win32::Security::Cryptography::{BCryptCloseAlgorithmProvider, BCryptHash, BCryptOpenAlgorithmProvider};
    let (s, e) = (sci.sel_start(), sci.sel_end());
    if s == e {
        info("Select the text to hash first.", algorithm);
        return;
    }
    let data = sci.text_range(s, e);
    let size = match algorithm {
        "MD5" => 16,
        "SHA1" => 20,
        "SHA256" => 32,
        _ => 64,
    };
    let mut out = vec![0u8; size];
    let name = util::wide(algorithm);
    let ok = unsafe {
        let mut alg = std::ptr::null_mut();
        if BCryptOpenAlgorithmProvider(&mut alg, name.as_ptr(), std::ptr::null(), 0) != 0 {
            false
        } else {
            let r = BCryptHash(alg, std::ptr::null(), 0, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), out.len() as u32);
            BCryptCloseAlgorithmProvider(alg, 0);
            r == 0
        }
    };
    if !ok {
        info("The hash could not be computed.", algorithm);
        return;
    }
    let hex: String = out.iter().map(|b| format!("{b:02x}")).collect();
    util::set_clipboard_text(a.hwnd(), &hex);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_lines() {
        let l = split_lines(b"a\r\nb\nc\rd");
        assert_eq!(l, vec![b"a".to_vec(), b"b".to_vec(), b"c".to_vec(), b"d".to_vec()]);
        assert_eq!(split_lines(b"x\n"), vec![b"x".to_vec(), b"".to_vec()]);
    }

    #[test]
    fn tabs_and_spaces() {
        assert_eq!(tabs_to_spaces(b"\ta\tb", 4), b"    a   b".to_vec());
        assert_eq!(spaces_to_tabs(b"        x  y", 4, true), b"\t\tx  y".to_vec());
        assert_eq!(spaces_to_tabs(b"a   b", 4, false), b"a\tb".to_vec());
    }

    #[test]
    fn sorts_numbers() {
        let lines = vec![b"10".to_vec(), b"9".to_vec(), b"x".to_vec(), b"-1".to_vec()];
        let sorted = sort_lines(lines, IDM_EDIT_SORTLINES_INTEGER_ASCENDING);
        assert_eq!(sorted, vec![b"x".to_vec(), b"-1".to_vec(), b"9".to_vec(), b"10".to_vec()]);
        assert_eq!(leading_number(b"1,5 kg", Some(b',')), Some(1.5));
    }

    #[test]
    fn trims() {
        assert_eq!(trim_line(b"  a b \t", true, true), b"a b".to_vec());
        assert_eq!(trim_line(b"  a ", false, true), b"  a".to_vec());
    }
}
