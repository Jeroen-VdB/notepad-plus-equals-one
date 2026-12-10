//! The NPPM_* message interface used by plugins (Notepad_plus_msgs.h).
//!
//! Messages are handled with the semantics of the original program. Messages
//! about features that do not exist here (toolbar, document list, user
//! defined languages...) are accepted and answered with neutral values so
//! plugins keep working.

use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::app;
use crate::commands;
use crate::docking::TbData;
use crate::encoding::{Encoding, Eol};
use crate::ids::nppm::*;
use crate::langs::{self, LANGS};
use crate::plugins::ShortcutKey;
use crate::sci::*;
use crate::{editor, find, menu, session, statusbar, theme, util};

#[repr(C)]
struct SessionInfo {
    session_file: *const u16,
    nb_file: i32,
    files: *const *const u16,
}

/// Copies `s` to a caller supplied wide buffer. `cap` is the buffer size in
/// characters; 0 means "unknown" (legacy plugins), in which case the string
/// is copied as is.
unsafe fn copy_out(s: &str, cap: WPARAM, dst: LPARAM) -> LRESULT {
    if dst == 0 {
        return 0;
    }
    let wide = util::wide(s);
    if cap != 0 && wide.len() > cap {
        return 0;
    }
    std::ptr::copy_nonoverlapping(wide.as_ptr(), dst as *mut u16, wide.len());
    1
}

/// "Call with NULL to get the length, then with a buffer" convention.
unsafe fn copy_out_len(s: &str, cap: WPARAM, dst: LPARAM) -> LRESULT {
    let wide = util::wide(s);
    let len = wide.len() - 1;
    if dst == 0 {
        return len as LRESULT;
    }
    if cap != 0 && cap <= len {
        return 0;
    }
    std::ptr::copy_nonoverlapping(wide.as_ptr(), dst as *mut u16, wide.len());
    len as LRESULT
}

unsafe fn wstr(p: LPARAM) -> Option<String> {
    (p != 0).then(|| util::from_wide_ptr(p as *const u16))
}

fn view_arg(v: isize) -> usize {
    match v {
        0 => 0,
        1 => 1,
        _ => app().active_view.get(),
    }
}

/// Buffer id argument: plugins pass the id returned by
/// NPPM_GETCURRENTBUFFERID; 0 and -1 mean "current".
fn buffer_arg(id: WPARAM) -> usize {
    if id == 0 || id == usize::MAX {
        app().current_id()
    } else {
        id
    }
}

fn doc_names(view: Option<usize>) -> Vec<String> {
    let a = app();
    let mut out = Vec::new();
    for v in 0..2 {
        if view.is_some_and(|x| x != v) {
            continue;
        }
        let docs = a.views[v].docs.borrow().clone();
        out.extend(docs.iter().filter_map(|d| a.buf(*d, |b| b.full_path_string())));
    }
    out
}

unsafe fn fill_names(names: &[String], array: WPARAM, count: LPARAM) -> LRESULT {
    if array == 0 {
        return 0;
    }
    let dst = array as *const *mut u16;
    let n = names.len().min(count.max(0) as usize);
    for (i, name) in names.iter().take(n).enumerate() {
        let wide = util::wide(name);
        // Each entry is a MAX_PATH sized buffer by contract.
        let len = wide.len().min(260);
        let p = *dst.add(i);
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), p, len);
            *p.add(len - 1) = 0;
        }
    }
    n as LRESULT
}

pub fn handle(msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { handle_inner(msg, wp, lp) }
}

unsafe fn handle_inner(msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let a = app();
    let sci = a.sci();
    match msg {
        // ----- current document strings (RUNCOMMAND_USER family) -----------
        NPPM_GETFULLCURRENTPATH => copy_out(&commands::path_parts().full, wp, lp),
        NPPM_GETCURRENTDIRECTORY => copy_out(&commands::path_parts().dir, wp, lp),
        NPPM_GETFILENAME => copy_out(&commands::path_parts().name, wp, lp),
        NPPM_GETNAMEPART => copy_out(&commands::path_parts().name_part, wp, lp),
        NPPM_GETEXTPART => copy_out(&commands::path_parts().ext_part, wp, lp),
        NPPM_GETCURRENTWORD => copy_out(&commands::current_word(&sci), wp, lp),
        NPPM_GETFILENAMEATCURSOR => copy_out(&commands::file_name_at_cursor(&sci), wp, lp),
        NPPM_GETCURRENTLINESTR => {
            let line = sci.line_text(sci.line_from_pos(sci.current_pos()));
            copy_out(line.trim_end_matches(['\r', '\n']), wp, lp)
        }
        NPPM_GETNPPDIRECTORY => copy_out(&a.paths.exe_dir.to_string_lossy(), wp, lp),
        NPPM_GETNPPFULLFILEPATH => copy_out(&a.paths.exe_path.to_string_lossy(), wp, lp),
        NPPM_GETCURRENTLINE => sci.line_from_pos(sci.current_pos()),
        NPPM_GETCURRENTCOLUMN => sci.call(SCI_GETCOLUMN, sci.current_pos() as usize, 0),

        // ----- views and documents ----------------------------------------
        NPPM_GETCURRENTSCINTILLA => {
            if lp != 0 {
                *(lp as *mut i32) = a.active_view.get() as i32;
            }
            1
        }
        NPPM_GETCURRENTVIEW => a.active_view.get() as LRESULT,
        NPPM_GETCURRENTLANGTYPE => {
            if lp != 0 {
                *(lp as *mut i32) = a.buf(a.current_id(), |b| b.lang).unwrap_or(0) as i32;
            }
            1
        }
        NPPM_SETCURRENTLANGTYPE => {
            if (lp as usize) < LANGS.len() {
                a.set_language(a.current_id(), lp as u32);
                1
            } else {
                0
            }
        }
        NPPM_GETNBOPENFILES => {
            let n0 = a.views[0].docs.borrow().len();
            let n1 = a.views[1].docs.borrow().len();
            (match lp as u32 {
                PRIMARY_VIEW => n0,
                SECOND_VIEW => n1,
                _ => n0 + n1,
            }) as LRESULT
        }
        NPPM_GETOPENFILENAMES_DEPRECATED => fill_names(&doc_names(None), wp, lp),
        NPPM_GETOPENFILENAMESPRIMARY_DEPRECATED => fill_names(&doc_names(Some(0)), wp, lp),
        NPPM_GETOPENFILENAMESSECOND_DEPRECATED => fill_names(&doc_names(Some(1)), wp, lp),
        NPPM_GETCURRENTDOCINDEX => {
            let v = view_arg(lp);
            if !a.views[v].visible.get() {
                return -1;
            }
            let cur = a.views[v].current.get();
            a.views[v].docs.borrow().iter().position(|d| *d == cur).map(|i| i as LRESULT).unwrap_or(-1)
        }
        NPPM_ACTIVATEDOC => {
            let v = view_arg(wp as isize);
            let id = a.views[v].docs.borrow().get(lp as usize).copied();
            match id {
                Some(id) => {
                    a.show_view(v, true);
                    a.set_active_view(v);
                    a.activate(v, id);
                    1
                }
                None => 0,
            }
        }
        NPPM_GETCURRENTBUFFERID => a.current_id() as LRESULT,
        NPPM_GETBUFFERIDFROMPOS => {
            let v = match lp {
                0 => 0,
                1 => 1,
                _ => return 0,
            };
            a.views[v].docs.borrow().get(wp).copied().unwrap_or(0) as LRESULT
        }
        NPPM_GETPOSFROMBUFFERID => {
            let first = if lp == 1 { 1 } else { 0 };
            for v in [first, 1 - first] {
                if let Some(i) = a.views[v].docs.borrow().iter().position(|d| *d == wp) {
                    return ((v << 30) | i) as LRESULT;
                }
            }
            -1
        }
        NPPM_GETFULLPATHFROMBUFFERID => match a.buf(wp, |b| b.full_path_string()) {
            Some(path) => {
                let wide = util::wide(&path);
                if lp != 0 {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), lp as *mut u16, wide.len());
                }
                (wide.len() - 1) as LRESULT
            }
            None => -1,
        },
        NPPM_RELOADBUFFERID => a.reload(wp, lp != 0, None) as LRESULT,
        NPPM_GETBUFFERLANGTYPE => a.buf(wp, |b| b.lang as LRESULT).unwrap_or(-1),
        NPPM_SETBUFFERLANGTYPE => {
            if (lp as usize) < LANGS.len() && a.buf(wp, |_| ()).is_some() {
                a.set_language(wp, lp as u32);
                1
            } else {
                0
            }
        }
        NPPM_GETBUFFERENCODING => a.buf(wp, |b| b.encoding.uni_mode() as LRESULT).unwrap_or(-1),
        NPPM_SETBUFFERENCODING => match (Encoding::from_uni_mode(lp as i32), a.buf(wp, |b| b.dirty)) {
            // Like the original: only allowed for unmodified documents.
            (Some(enc), Some(false)) => {
                a.buf_mut(wp, |b| b.encoding = enc);
                a.refresh_buffer_ui(wp);
                1
            }
            _ => 0,
        },
        NPPM_GETBUFFERFORMAT => a.buf(wp, |b| b.eol.sci_mode() as LRESULT).unwrap_or(-1),
        NPPM_SETBUFFERFORMAT => {
            if !(0..=2).contains(&lp) || a.buf(wp, |_| ()).is_none() {
                return 0;
            }
            a.set_eol(wp, Eol::from_sci_mode(lp));
            1
        }
        NPPM_MAKECURRENTBUFFERDIRTY => {
            a.mark_dirty(a.current_id());
            1
        }
        NPPM_SETUNTITLEDNAME => {
            let id = buffer_arg(wp);
            let Some(name) = wstr(lp) else { return 0 };
            let ok = !name.is_empty() && a.buf(id, |b| b.is_untitled()).unwrap_or(false) && !a.buffers.borrow().iter().any(|b| b.id != id && b.is_untitled() && b.name == name);
            if ok {
                a.buf_mut(id, |b| b.name = name);
                a.refresh_buffer_ui(id);
            }
            ok as LRESULT
        }
        NPPM_GETTABCOLORID => -1,

        // ----- files -------------------------------------------------------
        NPPM_DOOPEN | NPPM_RELOADFILE | NPPM_SWITCHTOFILE | NPPM_SAVEFILE => {
            let Some(path) = wstr(lp) else { return 0 };
            let path = PathBuf::from(path);
            match msg {
                NPPM_DOOPEN => a.open_path(&path, a.active_view.get(), true).is_some() as LRESULT,
                NPPM_RELOADFILE => a.find_by_path(&path).map(|id| a.reload(id, wp != 0, None)).unwrap_or(false) as LRESULT,
                NPPM_SWITCHTOFILE => match a.find_by_path(&path) {
                    Some(id) => {
                        a.switch_to(id);
                        1
                    }
                    None => 0,
                },
                _ => a.find_by_path(&path).map(|id| a.save(id)).unwrap_or(false) as LRESULT,
            }
        }
        NPPM_SAVECURRENTFILE => a.save(a.current_id()) as LRESULT,
        NPPM_SAVEALLFILES => {
            a.save_all();
            1
        }
        NPPM_SAVECURRENTFILEAS => {
            let id = a.current_id();
            match wstr(lp) {
                Some(name) if !name.is_empty() => save_current_as(id, Path::new(&name), wp != 0) as LRESULT,
                _ => a.save_as(id, wp != 0) as LRESULT,
            }
        }

        // ----- sessions ----------------------------------------------------
        NPPM_GETNBSESSIONFILES => wstr(lp).map(|p| session::files_of(Path::new(&p)).len()).unwrap_or(0) as LRESULT,
        NPPM_GETSESSIONFILES => {
            let Some(p) = wstr(lp) else { return 0 };
            let files = session::files_of(Path::new(&p));
            fill_names(&files, wp, files.len() as LPARAM);
            1
        }
        NPPM_SAVESESSION => {
            if lp == 0 {
                return 0;
            }
            let info = &*(lp as *const SessionInfo);
            if info.session_file.is_null() {
                return 0;
            }
            let mut files = Vec::new();
            for i in 0..info.nb_file.max(0) as usize {
                let p = *info.files.add(i);
                if !p.is_null() {
                    files.push(util::from_wide_ptr(p));
                }
            }
            if session::save_list(&util::path_from_wide_ptr(info.session_file), &files) {
                info.session_file as LRESULT
            } else {
                0
            }
        }
        NPPM_SAVECURRENTSESSION => match wstr(lp) {
            Some(p) if session::save(Path::new(&p), false) => lp,
            _ => 0,
        },
        NPPM_LOADSESSION => match wstr(lp) {
            Some(p) => {
                session::restore(Path::new(&p));
                1
            }
            None => 0,
        },

        // ----- window, menus, bars ----------------------------------------
        NPPM_MODELESSDIALOG => {
            let h = lp as HWND;
            let mut list = a.modeless.borrow_mut();
            list.retain(|d| *d != h);
            if wp as u32 == MODELESSDIALOGADD && !h.is_null() {
                list.push(h);
            }
            lp
        }
        NPPM_GETMENUHANDLE => {
            if wp as u32 == NPPPLUGINMENU {
                menu::plugins_menu() as LRESULT
            } else if wp as u32 == NPPMAINMENU {
                a.menu.get() as LRESULT
            } else {
                0
            }
        }
        NPPM_SETMENUITEMCHECK => {
            CheckMenuItem(a.menu.get(), wp as u32, MF_BYCOMMAND | if lp != 0 { MF_CHECKED } else { MF_UNCHECKED });
            1
        }
        NPPM_MENUCOMMAND => {
            commands::execute(lp as u32);
            1
        }
        NPPM_TRIGGERTABBARCONTEXTMENU => {
            let v = view_arg(wp as isize);
            let id = a.views[v].docs.borrow().get(lp as usize).copied();
            let Some(id) = id else { return 0 };
            a.show_view(v, true);
            a.set_active_view(v);
            a.activate(v, id);
            let mut pt: POINT = std::mem::zeroed();
            GetCursorPos(&mut pt);
            menu::show_tab_context_menu(pt);
            1
        }
        NPPM_SETSTATUSBAR => {
            let Some(text) = wstr(lp) else { return 0 };
            let part = match wp as u32 {
                STATUSBAR_DOC_TYPE => statusbar::PART_DOC_TYPE,
                STATUSBAR_DOC_SIZE => statusbar::PART_DOC_SIZE,
                STATUSBAR_CUR_POS => statusbar::PART_CUR_POS,
                STATUSBAR_EOF_FORMAT => statusbar::PART_EOL,
                STATUSBAR_UNICODE_TYPE => statusbar::PART_ENCODING,
                STATUSBAR_TYPING_MODE => statusbar::PART_TYPING_MODE,
                _ => return 0,
            };
            statusbar::set_text(part, &text);
            1
        }
        NPPM_HIDETABBAR | NPPM_HIDESTATUSBAR | NPPM_HIDEMENU => {
            let hide = lp != 0;
            let old_hidden = {
                let mut s = a.settings.borrow_mut();
                let field = match msg {
                    NPPM_HIDETABBAR => &mut s.tab_bar,
                    NPPM_HIDESTATUSBAR => &mut s.status_bar,
                    _ => &mut s.menu_bar,
                };
                let old = !*field;
                *field = !hide;
                old
            };
            if old_hidden != hide {
                commands::apply_preferences();
            }
            old_hidden as LRESULT
        }
        NPPM_ISTABBARHIDDEN => !a.settings.borrow().tab_bar as LRESULT,
        NPPM_ISSTATUSBARHIDDEN => !a.settings.borrow().status_bar as LRESULT,
        NPPM_ISMENUHIDDEN => !a.settings.borrow().menu_bar as LRESULT,
        // There is no toolbar and no document list panel.
        NPPM_HIDETOOLBAR | NPPM_ISTOOLBARHIDDEN => 1,
        NPPM_ADDTOOLBARICON_DEPRECATED | NPPM_ADDTOOLBARICON_FORDARKMODE => 1,
        NPPM_GETTOOLBARICONSETCHOICE => 0,
        NPPM_SHOWDOCLIST | NPPM_DOCLISTDISABLEEXTCOLUMN | NPPM_DOCLISTDISABLEPATHCOLUMN => 1,
        NPPM_ISDOCLISTSHOWN => 0,

        // ----- docking -----------------------------------------------------
        NPPM_DMMREGASDCKDLG => {
            if lp != 0 {
                a.docking.register_panel(&*(lp as *const TbData));
            }
            0
        }
        NPPM_DMMSHOW => {
            a.docking.show(lp as HWND, true);
            0
        }
        NPPM_DMMHIDE => {
            a.docking.show(lp as HWND, false);
            0
        }
        NPPM_DMMUPDATEDISPINFO => {
            a.docking.update_disp_info(lp as HWND);
            0
        }
        NPPM_DMMVIEWOTHERTAB => {
            if let Some(name) = wstr(lp) {
                a.docking.view_other_tab(&name);
            }
            0
        }
        NPPM_DMMGETPLUGINHWNDBYNAME => match wstr(lp) {
            Some(module) => a.docking.hwnd_by_name(wstr(wp as LPARAM).as_deref(), &module) as LRESULT,
            None => 0,
        },

        // ----- Scintilla ---------------------------------------------------
        NPPM_CREATESCINTILLAHANDLE => {
            let parent = if lp != 0 { lp as HWND } else { a.hwnd() };
            let s = Sci::create(parent, a.hinst, 0, false);
            s.call(SCI_SETCODEPAGE, SC_CP_UTF8 as usize, 0);
            s.hwnd as LRESULT
        }
        NPPM_DESTROYSCINTILLAHANDLE_DEPRECATED => 1,
        NPPM_CREATELEXER => match wstr(lp) {
            Some(name) => create_lexer(&name),
            None => 0,
        },
        NPPM_ENCODESCI | NPPM_DECODESCI => {
            // Documents are always UTF-8 internally; these only change the
            // encoding used for saving.
            let v = view_arg(wp as isize);
            let id = a.views[v].current.get();
            let enc = if msg == NPPM_ENCODESCI { Encoding::Utf8 } else { Encoding::Ansi(0) };
            a.convert_encoding(id, enc);
            enc.uni_mode() as LRESULT
        }
        NPPM_GETBOOKMARKID => editor::MARK_BOOKMARK as LRESULT,
        NPPM_ADDSCNMODIFIEDFLAGS => {
            let mask = a.editor.extra_mod_mask.get() | lp as u32;
            a.editor.extra_mod_mask.set(mask);
            for v in &a.views {
                let s = v.sci.get();
                if !s.is_null() {
                    s.call(SCI_SETMODEVENTMASK, (editor::DEFAULT_MOD_MASK | mask) as usize, 0);
                }
            }
            1
        }
        NPPM_ALLOCATESUPPORTED_DEPRECATED => 1,
        NPPM_ALLOCATECMDID | NPPM_ALLOCATEMARKER | NPPM_ALLOCATEINDICATOR => {
            let r = match msg {
                NPPM_ALLOCATECMDID => a.plugins.allocate_cmd_ids(wp as u32),
                NPPM_ALLOCATEMARKER => a.plugins.allocate_markers(wp as u32),
                _ => a.plugins.allocate_indicators(wp as u32),
            };
            match r {
                Some(start) if lp != 0 => {
                    *(lp as *mut i32) = start as i32;
                    1
                }
                _ => 0,
            }
        }

        // ----- languages ---------------------------------------------------
        NPPM_GETLANGUAGENAME | NPPM_GETLANGUAGEDESC => {
            let Some(info) = LANGS.get(wp) else { return 0 };
            let text = if msg == NPPM_GETLANGUAGENAME { info.short_name } else { info.long_name };
            let wide = util::wide(text);
            if lp != 0 {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), lp as *mut u16, wide.len());
            }
            (wide.len() - 1) as LRESULT
        }
        NPPM_GETNBUSERLANG => {
            if lp != 0 {
                *(lp as *mut i32) = crate::ids::idm::IDM_LANG_USER as i32;
            }
            0
        }
        NPPM_GETEXTERNALLEXERAUTOINDENTMODE | NPPM_SETEXTERNALLEXERAUTOINDENTMODE => 0,
        NPPM_ISAUTOINDENTON => a.settings.borrow().auto_indent as LRESULT,

        // ----- environment -------------------------------------------------
        NPPM_GETNPPVERSION => {
            let v = crate::config::NPP_VERSION;
            // HIWORD: major. LOWORD: the remaining digits, e.g. 8.6.9 -> 69.
            let minor = if wp != 0 {
                // Zero padded form: always three digits.
                v[1] * 100 + v[2] * 10 + v[3]
            } else if v[3] != 0 {
                v[1] * 100 + v[2] * 10 + v[3]
            } else if v[2] != 0 {
                v[1] * 10 + v[2]
            } else {
                v[1]
            };
            ((v[0] << 16) | (minor & 0xFFFF)) as LRESULT
        }
        NPPM_GETWINDOWSVERSION => {
            let (major, minor, build) = theme::windows_version();
            // enum winVer: ..., WV_VISTA = 10, WV_WIN7, WV_WIN8, WV_WIN81,
            // WV_WIN10, WV_WIN11.
            match (major, minor) {
                (10, _) if build >= 22000 => 15,
                (10, _) => 14,
                (6, 3) => 13,
                (6, 2) => 12,
                (6, 1) => 11,
                (6, 0) => 10,
                _ => 0,
            }
        }
        NPPM_GETPLUGINSCONFIGDIR => copy_out_len(&a.paths.plugins_config_dir().to_string_lossy(), wp, lp),
        NPPM_GETPLUGINHOMEPATH => copy_out_len(&a.paths.plugins_dir().to_string_lossy(), wp, lp),
        NPPM_GETNPPSETTINGSDIRPATH => copy_out_len(&a.paths.conf_dir.to_string_lossy(), wp, lp),
        NPPM_GETSETTINGSONCLOUDPATH => 0,
        NPPM_GETCURRENTCMDLINE => copy_out_len(&a.cmd.raw, wp, lp),
        NPPM_GETNATIVELANGFILENAME => 0,
        NPPM_GETCURRENTNATIVELANGENCODING => 1252,
        NPPM_GETAPPDATAPLUGINSALLOWED => 0,
        NPPM_DISABLEAUTOUPDATE => 1,
        NPPM_GETENABLETHEMETEXTUREFUNC_DEPRECATED => {
            let lib = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(util::w!("uxtheme.dll"));
            match windows_sys::Win32::System::LibraryLoader::GetProcAddress(lib, b"EnableThemeDialogTexture\0".as_ptr()) {
                Some(f) => f as usize as LRESULT,
                None => 0,
            }
        }
        NPPM_GETCURRENTMACROSTATUS => {
            if a.editor.recording.get() {
                1
            } else if a.editor.playing.get() {
                3
            } else if !a.editor.macro_steps.borrow().is_empty() {
                2
            } else {
                0
            }
        }
        NPPM_GETSHORTCUTBYCMDID => {
            if lp == 0 {
                return 0;
            }
            let key = a.plugins.shortcut_of(wp as u32).or_else(|| menu::shortcut_of(wp as u32).map(|(c, al, s, k)| ShortcutKey { is_ctrl: c, is_alt: al, is_shift: s, key: k }));
            match key {
                Some(k) if k.key != 0 => {
                    *(lp as *mut ShortcutKey) = k;
                    1
                }
                _ => 0,
            }
        }
        NPPM_REMOVESHORTCUTBYCMDID => 0,
        NPPM_MSGTOPLUGIN => match wstr(wp as LPARAM) {
            Some(dest) => a.plugins.message_to_plugin(&dest, wp, lp) as LRESULT,
            None => 0,
        },
        NPPM_LAUNCHFINDINFILESDLG => {
            find::launch_find_in_files(wstr(wp as LPARAM), wstr(lp));
            1
        }

        // ----- appearance --------------------------------------------------
        NPPM_GETEDITORDEFAULTFOREGROUNDCOLOR => a.cfg().stylers.default_style().fg.unwrap_or(0) as LRESULT,
        NPPM_GETEDITORDEFAULTBACKGROUNDCOLOR => a.cfg().stylers.default_style().bg.unwrap_or(0xFFFFFF) as LRESULT,
        NPPM_ISDARKMODEENABLED => a.palette.get().dark as LRESULT,
        NPPM_GETDARKMODECOLORS => {
            let colors = theme::npp_dark_colors();
            if lp == 0 || wp != std::mem::size_of::<theme::NppDarkColors>() {
                return 0;
            }
            *(lp as *mut theme::NppDarkColors) = colors;
            1
        }
        NPPM_DARKMODESUBCLASSANDTHEME => {
            let h = lp as HWND;
            if h.is_null() {
                return 0;
            }
            crate::dialogs::init_dark(h);
            1
        }
        NPPM_SETSMOOTHFONT => {
            for v in &a.views {
                let s = v.sci.get();
                if !s.is_null() {
                    s.call(SCI_SETFONTQUALITY, if lp != 0 { SC_EFF_QUALITY_LCD_OPTIMIZED } else { SC_EFF_QUALITY_DEFAULT } as usize, 0);
                }
            }
            1
        }
        NPPM_SETEDITORBORDEREDGE => 1,
        NPPM_SETLINENUMBERWIDTHMODE => 1,
        NPPM_GETLINENUMBERWIDTHMODE => LINENUMWIDTH_DYNAMIC as LRESULT,

        _ => 0,
    }
}

/// NPPM_SAVECURRENTFILEAS with an explicit file name (no dialog).
fn save_current_as(id: usize, path: &Path, as_copy: bool) -> bool {
    let a = app();
    let path = util::absolute_path(path);
    if as_copy {
        return a.with_doc(id, |s| {
            let len = s.len();
            let p = s.call(SCI_GETCHARACTERPOINTER, 0, 0) as *const u8;
            let text: &[u8] = if p.is_null() || len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(p, len) } };
            let enc = a.buf(id, |b| b.encoding).unwrap_or(Encoding::Utf8);
            std::fs::write(&path, crate::encoding::encode(text, enc).0).is_ok()
        })
        .unwrap_or(false);
    }
    if a.find_by_path(&path).is_some_and(|other| other != id) {
        return false;
    }
    let old_lang = a.buf(id, |b| (b.lang, b.is_untitled()));
    a.buf_mut(id, |b| {
        b.name = util::file_name_of(&path);
        b.path = Some(path.clone());
    });
    if !a.save(id) {
        return false;
    }
    if let Some((lang, true)) = old_lang {
        let detected = a.cfg().langs.detect(Some(&path), &[]);
        if detected != lang {
            a.set_language(id, detected);
        }
    }
    let _ = langs::info(0);
    a.settings.borrow_mut().add_recent(&path);
    true
}
