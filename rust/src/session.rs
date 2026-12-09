//! Sessions: the list of open documents, in the session.xml format of the
//! original program, plus snapshots of unsaved documents.
//!
//! Restoring a session only registers the documents; a file is read when
//! its tab is first shown. That keeps startup time independent of the number
//! of tabs.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::app::app;
use crate::buffer::ViewPos;
use crate::editor::MARK_BOOKMARK;
use crate::encoding::{Encoding, Eol};
use crate::langs::{self, LANGS, L_TEXT};
use crate::sci::*;
use crate::util;

fn lang_from_session_name(name: &str) -> Option<u32> {
    if name.is_empty() {
        return None;
    }
    LANGS
        .iter()
        .position(|l| l.short_name.eq_ignore_ascii_case(name) || l.name.eq_ignore_ascii_case(name) || l.long_name.eq_ignore_ascii_case(name))
        .map(|i| i as u32)
        .or_else(|| name.starts_with("None").then_some(L_TEXT))
}

fn encoding_to_attr(e: Encoding) -> String {
    match e {
        Encoding::Ansi(cp) => format!("ansi:{cp}"),
        Encoding::Utf8 => "utf8".into(),
        Encoding::Utf8Bom => "utf8bom".into(),
        Encoding::Utf16BeBom => "utf16be-bom".into(),
        Encoding::Utf16LeBom => "utf16le-bom".into(),
        Encoding::Utf16Be => "utf16be".into(),
        Encoding::Utf16Le => "utf16le".into(),
    }
}

fn encoding_from_attr(s: &str) -> Option<Encoding> {
    Some(match s {
        "utf8" => Encoding::Utf8,
        "utf8bom" => Encoding::Utf8Bom,
        "utf16be-bom" => Encoding::Utf16BeBom,
        "utf16le-bom" => Encoding::Utf16LeBom,
        "utf16be" => Encoding::Utf16Be,
        "utf16le" => Encoding::Utf16Le,
        _ => Encoding::Ansi(s.strip_prefix("ansi:")?.parse().ok()?),
    })
}

struct Entry {
    path: Option<PathBuf>,
    name: String,
    backup: Option<PathBuf>,
    lang: Option<u32>,
    read_only: bool,
    pos: ViewPos,
    marks: Vec<isize>,
    encoding: Option<Encoding>,
    eol: Option<Eol>,
}

struct Parsed {
    active_view: usize,
    views: [(Vec<Entry>, usize); 2],
}

fn parse(text: &str) -> Option<Parsed> {
    let doc = roxmltree::Document::parse(text).ok()?;
    let session = doc.descendants().find(|n| n.has_tag_name("Session"))?;
    let mut parsed = Parsed { active_view: session.attribute("activeView").and_then(|v| v.parse().ok()).unwrap_or(0), views: [(Vec::new(), 0), (Vec::new(), 0)] };
    for (v, tag) in ["mainView", "subView"].into_iter().enumerate() {
        let Some(node) = session.children().find(|n| n.has_tag_name(tag)) else { continue };
        let mut active: usize = node.attribute("activeIndex").and_then(|v| v.parse().ok()).unwrap_or(0);
        let wanted_active = active;
        for (index, f) in node.children().filter(|n| n.has_tag_name("File")).enumerate() {
            let int = |name: &str| f.attribute(name).and_then(|v| v.parse::<isize>().ok()).unwrap_or(0);
            let filename = f.attribute("filename").unwrap_or("");
            let backup = f.attribute("backupFilePath").filter(|b| !b.is_empty()).map(PathBuf::from).filter(|b| b.is_file());
            let path = PathBuf::from(filename);
            let is_file_path = path.is_absolute();
            if filename.is_empty() || (is_file_path && backup.is_none() && !path.exists()) || (!is_file_path && backup.is_none()) {
                // Missing file: drop the tab and keep the active index sane.
                if index < wanted_active {
                    active = active.saturating_sub(1);
                }
                continue;
            }
            let entry = Entry {
                name: if is_file_path { util::file_name_of(&path) } else { filename.to_string() },
                path: is_file_path.then_some(path),
                backup,
                lang: f.attribute("lang").and_then(lang_from_session_name),
                read_only: f.attribute("userReadOnly") == Some("yes"),
                pos: ViewPos {
                    valid: true,
                    first_visible_line: int("firstVisibleLine"),
                    x_offset: int("xOffset"),
                    anchor: int("startPos"),
                    caret: int("endPos"),
                    folds: f.children().filter(|n| n.has_tag_name("Fold")).filter_map(|n| n.attribute("line")?.parse().ok()).collect(),
                },
                marks: f.children().filter(|n| n.has_tag_name("Mark")).filter_map(|n| n.attribute("line")?.parse().ok()).collect(),
                encoding: f.attribute("npeEncoding").and_then(encoding_from_attr),
                eol: f.attribute("npeEol").and_then(|v| v.parse().ok()).map(Eol::from_sci_mode),
            };
            parsed.views[v].0.push(entry);
        }
        parsed.views[v].1 = active;
    }
    Some(parsed)
}

/// Opens the documents of a session file. Returns true if at least one
/// document was added.
pub fn restore(path: &Path) -> bool {
    let a = app();
    let Ok(text) = std::fs::read_to_string(path) else { return false };
    let Some(parsed) = parse(&text) else { return false };
    let mut any = false;
    let mut to_activate: [Option<usize>; 2] = [None, None];
    for (v, (entries, active)) in parsed.views.into_iter().enumerate() {
        for (i, e) in entries.into_iter().enumerate() {
            // Already open (Load Session into a running instance)?
            let existing = e.path.as_deref().and_then(|p| a.find_by_path(p));
            let id = match existing {
                Some(id) => id,
                None => {
                    // A pristine "new 1" would only be in the way.
                    let id = a.add_session_entry(v, e.path, e.name, |b| {
                        b.dirty = e.backup.is_some();
                        b.backup = e.backup;
                        if let Some(l) = e.lang {
                            b.lang = l;
                            b.lang_forced = true;
                        }
                        b.user_read_only = e.read_only;
                        b.pos[v] = e.pos;
                        b.pending_marks = e.marks;
                        if let Some(enc) = e.encoding {
                            b.encoding = enc;
                        }
                        if let Some(eol) = e.eol {
                            b.eol = eol;
                        }
                    });
                    any = true;
                    id
                }
            };
            if i == active || to_activate[v].is_none() {
                if a.views[v].docs.borrow().contains(&id) {
                    to_activate[v] = Some(id);
                }
            }
        }
    }
    if !any {
        return false;
    }
    for v in [1, 0] {
        if let Some(id) = to_activate[v] {
            // Remove the placeholder document a running instance may show.
            let placeholder = {
                let docs = a.views[v].docs.borrow();
                docs.iter().copied().find(|d| a.buf(*d, |b| b.is_untitled() && !b.dirty && b.loaded && b.backup.is_none()).unwrap_or(false) && a.views[v].current.get() == *d && a.views[v].sci.get().len() == 0)
            };
            a.show_view(v, true);
            a.activate(v, id);
            if let Some(p) = placeholder {
                if p != id {
                    a.close_in_view(v, p, false);
                }
            }
        }
    }
    let active = parsed.active_view.min(1);
    if a.views[active].visible.get() {
        a.set_active_view(active);
    }
    true
}

/// File > Load Session.
pub fn load_file(path: &Path) {
    let a = app();
    if !restore(path) {
        util::message_box(a.hwnd(), "The session file is empty, invalid, or all its files are already open.", "Load Session", windows_sys::Win32::UI::WindowsAndMessaging::MB_OK);
    }
    a.sci().focus();
}

/// Paths listed in a session file (for the plugin interface).
pub fn files_of(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let Ok(doc) = roxmltree::Document::parse(&text) else { return Vec::new() };
    doc.descendants().filter(|n| n.has_tag_name("File")).filter_map(|n| n.attribute("filename").map(str::to_string)).collect()
}

/// Writes a session that just lists `files` (NPPM_SAVESESSION).
pub fn save_list(path: &Path, files: &[String]) -> bool {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\r\n<NotepadPlus>\r\n    <Session activeView=\"0\">\r\n        <mainView activeIndex=\"0\">\r\n");
    for f in files {
        let _ = write!(out, "            <File firstVisibleLine=\"0\" xOffset=\"0\" startPos=\"0\" endPos=\"0\" lang=\"\" encoding=\"-1\" userReadOnly=\"no\" filename=\"{}\" backupFilePath=\"\" />\r\n", util::escape_xml(f));
    }
    out.push_str("        </mainView>\r\n        <subView activeIndex=\"0\" />\r\n    </Session>\r\n</NotepadPlus>\r\n");
    std::fs::write(path, out).is_ok()
}

pub fn save(path: &Path, keep_unsaved: bool) -> bool {
    let a = app();
    let mut out = String::with_capacity(4096);
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\r\n<NotepadPlus>\r\n");
    let _ = write!(out, "    <Session activeView=\"{}\">\r\n", a.active_view.get());
    for (v, tag) in ["mainView", "subView"].into_iter().enumerate() {
        let docs = a.views[v].docs.borrow().clone();
        let cur = a.views[v].current.get();
        if cur != 0 && a.views[v].visible.get() {
            a.save_view_pos(v, cur);
        }
        let mut body = String::new();
        let mut written = 0usize;
        let mut active_index = 0usize;
        for id in docs {
            let Some((path, name, lang, ro, pos, backup, enc, eol, dirty, loaded, pending)) =
                a.buf(id, |b| (b.path.clone(), b.name.clone(), b.lang, b.user_read_only, b.pos[v].clone(), b.backup.clone(), b.encoding, b.eol, b.dirty, b.loaded, b.pending_marks.clone()))
            else {
                continue;
            };
            let backup = if keep_unsaved && dirty { backup } else { None };
            if path.is_none() && backup.is_none() {
                continue;
            }
            let marks: Vec<isize> = if loaded {
                a.with_doc(id, |s| {
                    let mut lines = Vec::new();
                    let mut line = 0;
                    loop {
                        line = s.call(SCI_MARKERNEXT, line as usize, 1 << MARK_BOOKMARK);
                        if line < 0 {
                            break;
                        }
                        lines.push(line);
                        line += 1;
                    }
                    lines
                })
                .unwrap_or_default()
            } else {
                pending
            };
            if id == cur {
                active_index = written;
            }
            written += 1;
            let filename = path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or(name);
            let _ = write!(
                body,
                "            <File firstVisibleLine=\"{}\" xOffset=\"{}\" scrollWidth=\"1\" startPos=\"{}\" endPos=\"{}\" selMode=\"0\" offset=\"0\" wrapCount=\"1\" lang=\"{}\" encoding=\"{}\" userReadOnly=\"{}\" filename=\"{}\" backupFilePath=\"{}\" originalFileLastModifTimestamp=\"0\" originalFileLastModifTimestampHigh=\"0\" tabColourId=\"-1\" npeEncoding=\"{}\" npeEol=\"{}\"",
                pos.first_visible_line,
                pos.x_offset,
                pos.anchor,
                pos.caret,
                util::escape_xml(langs::info(lang).short_name),
                match enc {
                    Encoding::Ansi(cp) if cp != 0 => cp as i64,
                    _ => -1,
                },
                if ro { "yes" } else { "no" },
                util::escape_xml(&filename),
                util::escape_xml(&backup.map(|b| b.to_string_lossy().into_owned()).unwrap_or_default()),
                encoding_to_attr(enc),
                eol.sci_mode(),
            );
            if marks.is_empty() && pos.folds.is_empty() {
                body.push_str(" />\r\n");
            } else {
                body.push_str(">\r\n");
                for m in marks {
                    let _ = write!(body, "                <Mark line=\"{m}\" />\r\n");
                }
                for f in &pos.folds {
                    let _ = write!(body, "                <Fold line=\"{f}\" />\r\n");
                }
                body.push_str("            </File>\r\n");
            }
        }
        if body.is_empty() {
            let _ = write!(out, "        <{tag} activeIndex=\"0\" />\r\n");
        } else {
            let _ = write!(out, "        <{tag} activeIndex=\"{active_index}\">\r\n{body}        </{tag}>\r\n");
        }
    }
    out.push_str("    </Session>\r\n</NotepadPlus>\r\n");

    // Write to a temporary file first so a crash cannot truncate the session.
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("xml.tmp");
    if std::fs::write(&tmp, out).is_err() {
        return false;
    }
    std::fs::rename(&tmp, path).is_ok() || std::fs::copy(&tmp, path).is_ok()
}

fn snapshot(id: usize) {
    let a = app();
    let Some((name, backup)) = a.buf(id, |b| (b.name.clone(), b.backup.clone())) else { return };
    let dir = a.paths.backup_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let file = backup.unwrap_or_else(|| {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let safe: String = name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' }).collect();
        dir.join(format!("{safe}@{stamp}_{id:x}"))
    });
    // Snapshots are always UTF-8 (the document's internal encoding).
    let ok = a
        .with_doc(id, |s| {
            let len = s.len();
            let p = s.call(SCI_GETCHARACTERPOINTER, 0, 0) as *const u8;
            let text: &[u8] = if p.is_null() || len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(p, len) } };
            std::fs::write(&file, text).is_ok()
        })
        .unwrap_or(false);
    if ok {
        a.buf_mut(id, |b| {
            b.backup = Some(file);
            b.backup_stale = false;
        });
    }
}

/// Deletes snapshot files that no open document refers to any more (after
/// "don't save" answers, or left behind by a crashed run). `keep_unsaved`
/// tells whether the snapshots of modified documents are still needed.
pub fn remove_orphan_backups(keep_unsaved: bool) {
    let a = app();
    let used: Vec<PathBuf> = if keep_unsaved { a.buffers.borrow().iter().filter(|b| b.dirty).filter_map(|b| b.backup.clone()).collect() } else { Vec::new() };
    let Ok(entries) = std::fs::read_dir(a.paths.backup_dir()) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_file() && !used.iter().any(|u| util::same_path(u, &p)) {
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// Saves the content of every modified document that has no up-to-date
/// snapshot yet.
pub fn snapshot_dirty_buffers() {
    let a = app();
    let ids: Vec<usize> = a.buffers.borrow().iter().filter(|b| b.loaded && b.dirty && (b.backup.is_none() || b.backup_stale)).map(|b| b.id).collect();
    for id in ids {
        snapshot(id);
    }
}

pub fn periodic_snapshot() {
    let a = app();
    let enabled = {
        let s = a.settings.borrow();
        s.remember_session && s.session_snapshot && !a.cmd.no_session
    };
    if enabled && !a.shutting_down.get() {
        snapshot_dirty_buffers();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_round_trip() {
        for e in [Encoding::Ansi(1252), Encoding::Utf8, Encoding::Utf8Bom, Encoding::Utf16BeBom, Encoding::Utf16LeBom, Encoding::Utf16Be, Encoding::Utf16Le] {
            assert!(encoding_from_attr(&encoding_to_attr(e)) == Some(e));
        }
    }

    #[test]
    fn session_language_names() {
        assert_eq!(lang_from_session_name("None (Normal Text)"), Some(L_TEXT));
        assert_eq!(lang_from_session_name(""), None);
        assert!(lang_from_session_name("C++").is_some());
    }
}
