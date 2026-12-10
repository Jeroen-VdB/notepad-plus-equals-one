//! Document management: creating, loading, activating, saving and closing
//! buffers and moving them between the two views.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::App;
use crate::buffer::{Buffer, ViewPos};
use crate::encoding::{self, Encoding, Eol};
use crate::ids::nppm;
use crate::langs::{self, L_TEXT};
use crate::sci::*;
use crate::{dialogs, editor, util};

/// Files above this size are opened without syntax highlighting.
const LARGE_FILE: u64 = 200 * 1024 * 1024;
const HUGE_FILE: u64 = 2 * 1024 * 1024 * 1024 - 1;

pub fn file_mtime(p: &Path) -> u64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

fn file_is_read_only(p: &Path) -> bool {
    std::fs::metadata(p).map(|m| m.permissions().readonly()).unwrap_or(false)
}

impl App {
    // --- creation -----------------------------------------------------------

    fn alloc_id(&self) -> usize {
        let id = self.next_buffer_id.get();
        self.next_buffer_id.set(id + 0x10);
        id
    }

    fn create_doc(&self, options: usize) -> isize {
        self.scratch.get().call(SCI_CREATEDOCUMENT, 0, options as isize)
    }

    fn next_untitled_name(&self) -> String {
        let bufs = self.buffers.borrow();
        let mut n = 1;
        loop {
            let name = format!("new {n}");
            if !bufs.iter().any(|b| b.path.is_none() && b.name == name) {
                return name;
            }
            n += 1;
        }
    }

    /// Adds a buffer to a view's tab list (no activation).
    fn attach(&self, view: usize, id: usize, at: Option<usize>) {
        self.ensure_view(view);
        {
            let mut docs = self.views[view].docs.borrow_mut();
            match at {
                Some(i) if i <= docs.len() => docs.insert(i, id),
                _ => docs.push(id),
            }
        }
        self.buf_mut(id, |b| b.refs += 1);
    }

    pub fn new_document(&self, view: usize) -> usize {
        let id = self.alloc_id();
        let mut b = Buffer::new(id, self.next_untitled_name());
        b.doc = self.create_doc(0);
        self.buffers.borrow_mut().push(b);
        self.attach(view, id, None);
        self.plugins.notify_simple(nppm::NPPN_FILEOPENED, id as isize);
        self.show_view(view, true);
        self.activate(view, id);
        id
    }

    pub fn find_by_path(&self, path: &Path) -> Option<usize> {
        self.buffers.borrow().iter().find(|b| b.path.as_deref().is_some_and(|p| util::same_path(p, path))).map(|b| b.id)
    }

    pub fn view_showing(&self, id: usize) -> Option<usize> {
        let active = self.active_view.get();
        [active, 1 - active].into_iter().find(|&v| self.views[v].docs.borrow().contains(&id))
    }

    /// Registers a document described by a session file. Nothing is read
    /// from disk until the tab is activated.
    pub fn add_session_entry(&self, view: usize, path: Option<PathBuf>, name: String, init: impl FnOnce(&mut Buffer)) -> usize {
        let id = self.alloc_id();
        let mut b = Buffer::new(id, name);
        b.path = path;
        b.loaded = false;
        init(&mut b);
        if b.path.is_none() && b.backup.is_none() {
            b.doc = self.create_doc(0);
            b.loaded = true;
        }
        self.buffers.borrow_mut().push(b);
        self.attach(view, id, None);
        self.plugins.notify_simple(nppm::NPPN_FILEOPENED, id as isize);
        id
    }

    /// Opens a file (or switches to it when it is already open).
    pub fn open_path(&self, path: &Path, view: usize, activate: bool) -> Option<usize> {
        let path = util::absolute_path(path);
        if let Some(id) = self.find_by_path(&path) {
            if activate {
                self.switch_to(id);
            }
            return Some(id);
        }
        if path.is_dir() {
            return None;
        }
        if !path.exists() {
            let msg = format!("\"{}\" doesn't exist. Create it?", path.display());
            if util::message_box(self.hwnd(), &msg, "Create new file", MB_YESNO | MB_ICONQUESTION) != IDYES {
                return None;
            }
            if let Err(e) = std::fs::write(&path, b"") {
                util::message_box(self.hwnd(), &format!("Cannot create the file \"{}\":\n{e}", path.display()), "Create new file", MB_OK | MB_ICONERROR);
                return None;
            }
        }

        // A single pristine "new 1" tab is replaced by the opened file.
        let replace = {
            let docs = self.views[view].docs.borrow();
            if docs.len() == 1 {
                let only = docs[0];
                let pristine = self.buf(only, |b| b.is_untitled() && !b.dirty && b.loaded && b.backup.is_none()).unwrap_or(false);
                (pristine && self.views[view].current.get() == only && self.views[view].sci.get().len() == 0).then_some(only)
            } else {
                None
            }
        };

        self.plugins.notify_simple(nppm::NPPN_FILEBEFORELOAD, 0);
        let id = self.alloc_id();
        let mut b = Buffer::new(id, util::file_name_of(&path));
        b.path = Some(path.clone());
        b.loaded = false;
        self.buffers.borrow_mut().push(b);
        self.plugins.notify_simple(nppm::NPPN_FILEBEFOREOPEN, id as isize);
        if let Err(e) = self.load_buffer(id, None) {
            self.buffers.borrow_mut().retain(|b| b.id != id);
            self.plugins.notify_simple(nppm::NPPN_FILELOADFAILED, id as isize);
            util::message_box(self.hwnd(), &format!("Cannot open the file \"{}\":\n{e}", path.display()), "Open", MB_OK | MB_ICONERROR);
            return None;
        }
        self.attach(view, id, None);
        self.settings.borrow_mut().add_recent(&path);
        self.plugins.notify_simple(nppm::NPPN_FILEOPENED, id as isize);
        if activate {
            self.show_view(view, true);
            self.activate(view, id);
        } else {
            self.sync_tabs(view);
        }
        if let Some(old) = replace {
            self.close_in_view(view, old, false);
        }
        Some(id)
    }

    /// Makes an already open buffer the current one, in whichever view has it.
    pub fn switch_to(&self, id: usize) {
        if let Some(v) = self.view_showing(id) {
            self.show_view(v, true);
            self.set_active_view(v);
            self.activate(v, id);
        }
    }

    // --- loading ------------------------------------------------------------

    /// Reads the file of a buffer into its Scintilla document. `force`
    /// overrides the detected encoding.
    pub fn load_buffer(&self, id: usize, force: Option<Encoding>) -> std::io::Result<()> {
        let Some((path, old_doc, backup, marks)) = self.buf_mut(id, |b| (b.path.clone(), b.doc, b.backup.clone(), std::mem::take(&mut b.pending_marks))) else { return Ok(()) };
        // Unsaved content from the previous session takes precedence.
        let source = backup.clone().or(path.clone());
        let Some(source) = source else { return Ok(()) };
        let size = std::fs::metadata(&source)?.len();
        let bytes = std::fs::read(&source)?;
        let enc = force.unwrap_or_else(|| {
            if backup.is_some() {
                encoding::Encoding::Utf8
            } else {
                encoding::detect(&bytes)
            }
        });
        let text = encoding::decode(&bytes, enc);
        let eol = encoding::detect_eol(&text[..text.len().min(1 << 20)]);
        let large = size >= LARGE_FILE;

        let doc = if old_doc != 0 {
            old_doc
        } else {
            let mut opts = 0u32;
            if large {
                opts |= SC_DOCUMENTOPTION_STYLES_NONE;
            }
            if size >= HUGE_FILE {
                opts |= SC_DOCUMENTOPTION_TEXT_LARGE;
            }
            self.create_doc(opts as usize)
        };
        let s = self.scratch.get();
        let was_switching = self.switching.replace(true);
        s.call(SCI_SETDOCPOINTER, 0, doc);
        s.call(SCI_SETCODEPAGE, SC_CP_UTF8 as usize, 0);
        s.call(SCI_SETREADONLY, 0, 0);
        s.call(SCI_SETUNDOCOLLECTION, 0, 0);
        s.call(SCI_CLEARALL, 0, 0);
        s.call(SCI_ALLOCATE, text.len() + 4096, 0);
        s.call(SCI_APPENDTEXT, text.len(), text.as_ptr() as isize);
        s.call(SCI_SETUNDOCOLLECTION, 1, 0);
        s.call(SCI_EMPTYUNDOBUFFER, 0, 0);
        if backup.is_none() {
            s.call(SCI_SETSAVEPOINT, 0, 0);
        }
        for line in marks {
            s.call(SCI_MARKERADD, line as usize, editor::MARK_BOOKMARK as isize);
        }
        s.call(SCI_SETDOCPOINTER, 0, 0);
        self.switching.set(was_switching);

        let cfg = self.cfg();
        let head = &text[..text.len().min(512)];
        let detected_lang = if large { L_TEXT } else { cfg.langs.detect(path.as_deref(), head) };
        let (mtime, ro) = match &path {
            Some(p) => (file_mtime(p), file_is_read_only(p)),
            None => (0, false),
        };
        self.buf_mut(id, |b| {
            b.doc = doc;
            let first_load = !b.loaded;
            b.loaded = true;
            b.dirty = backup.is_some();
            b.large = large;
            if backup.is_none() || first_load {
                b.encoding = if backup.is_some() { b.encoding } else { enc };
            }
            if let Some(e) = eol {
                b.eol = e;
            }
            if !b.lang_forced || large {
                b.lang = detected_lang;
            }
            b.lexer_ready = false;
            b.mtime = mtime;
            b.file_read_only = ro;
            b.change_notified = false;
        });
        Ok(())
    }

    // --- activation ---------------------------------------------------------

    pub fn save_view_pos(&self, view: usize, id: usize) {
        let sci = self.views[view].sci.get();
        if sci.is_null() || id == 0 {
            return;
        }
        let mut pos = ViewPos {
            valid: true,
            first_visible_line: sci.call(SCI_DOCLINEFROMVISIBLE, sci.call(SCI_GETFIRSTVISIBLELINE, 0, 0) as usize, 0),
            x_offset: sci.call(SCI_GETXOFFSET, 0, 0),
            anchor: sci.call(SCI_GETANCHOR, 0, 0),
            caret: sci.current_pos(),
            folds: Vec::new(),
        };
        let mut line = 0;
        loop {
            line = sci.call(SCI_CONTRACTEDFOLDNEXT, line as usize, 0);
            if line < 0 {
                break;
            }
            pos.folds.push(line);
            line += 1;
        }
        self.buf_mut(id, |b| b.pos[view] = pos);
    }

    fn restore_view_pos(&self, view: usize, id: usize) {
        let sci = self.views[view].sci.get();
        let Some(pos) = self.buf(id, |b| b.pos[view].clone()) else { return };
        if !pos.valid {
            sci.call(SCI_GOTOPOS, 0, 0);
            return;
        }
        for line in &pos.folds {
            if sci.call(SCI_GETFOLDLEVEL, *line as usize, 0) & SC_FOLDLEVELHEADERFLAG as isize != 0 {
                sci.call(SCI_FOLDLINE, *line as usize, SC_FOLDACTION_CONTRACT as isize);
            }
        }
        sci.call(SCI_SETANCHOR, pos.anchor as usize, 0);
        sci.call(SCI_SETCURRENTPOS, pos.caret as usize, 0);
        let visible = sci.call(SCI_VISIBLEFROMDOCLINE, pos.first_visible_line as usize, 0);
        sci.call(SCI_SETFIRSTVISIBLELINE, visible as usize, 0);
        sci.call(SCI_SETXOFFSET, pos.x_offset as usize, 0);
        sci.call(SCI_CHOOSECARETX, 0, 0);
    }

    /// Shows buffer `id` in `view`.
    pub fn activate(&self, view: usize, id: usize) {
        self.ensure_view(view);
        let v = &self.views[view];
        let sci = v.sci.get();
        let prev = v.current.get();
        let Some((loaded, has_backing)) = self.buf(id, |b| (b.loaded, b.path.is_some() || b.backup.is_some())) else { return };
        if !loaded && has_backing {
            if let Err(e) = self.load_buffer(id, None) {
                // Keep the tab but show an empty document; the user can
                // close it or retry with Reload.
                let name = self.buf(id, |b| b.full_path_string()).unwrap_or_default();
                let doc = self.create_doc(0);
                self.buf_mut(id, |b| {
                    b.doc = doc;
                    b.loaded = true;
                });
                util::message_box(self.hwnd(), &format!("Cannot open the file \"{name}\":\n{e}"), "Open", MB_OK | MB_ICONERROR);
            }
        }
        let Some((doc, eol, read_only)) = self.buf(id, |b| (b.doc, b.eol, b.read_only())) else { return };
        if prev != id {
            if prev != 0 {
                self.save_view_pos(view, prev);
            }
            self.switching.set(true);
            sci.call(SCI_SETDOCPOINTER, 0, doc);
            sci.call(SCI_SETCODEPAGE, SC_CP_UTF8 as usize, 0);
            v.current.set(id);
            self.apply_language(view, id);
            sci.call(SCI_SETEOLMODE, eol.sci_mode(), 0);
            sci.call(SCI_SETREADONLY, read_only as usize, 0);
            if self.settings.borrow().change_history && sci.call(SCI_CANUNDO, 0, 0) == 0 && sci.call(SCI_CANREDO, 0, 0) == 0 {
                sci.call(SCI_SETCHANGEHISTORY, (SC_CHANGE_HISTORY_ENABLED | SC_CHANGE_HISTORY_MARKERS) as usize, 0);
            }
            self.restore_view_pos(view, id);
            editor::update_margins(&sci);
            self.switching.set(false);
        }
        self.sync_tabs(view);
        if self.active_view.get() == view {
            self.update_title();
            self.update_status();
            if prev != id && self.started.get() {
                self.plugins.notify_simple(nppm::NPPN_BUFFERACTIVATED, id as isize);
            }
        }
    }

    /// Lexer (per document) and styles (per view) for the buffer's language.
    pub fn apply_language(&self, view: usize, id: usize) {
        let sci = self.views[view].sci.get();
        let Some((lang, ready, large)) = self.buf(id, |b| (b.lang, b.lexer_ready, b.large)) else { return };
        let cfg = self.cfg();
        if !ready && !large {
            langs::setup_lexer(&sci, &cfg.langs, &cfg.stylers, lang);
            self.buf_mut(id, |b| b.lexer_ready = true);
        }
        let key = (lang as i64, self.style_gen.get());
        if self.views[view].applied.get() != key {
            langs::apply_styles(&sci, &cfg.stylers, lang);
            self.views[view].applied.set(key);
            editor::update_margins(&sci);
        }
        editor::apply_language_view_settings(&sci, lang);
    }

    pub fn set_language(&self, id: usize, lang: u32) {
        if self.buf_mut(id, |b| {
            b.lang = lang;
            b.lang_forced = true;
            b.lexer_ready = false;
        })
        .is_none()
        {
            return;
        }
        // The lexer belongs to the document (set up by the first view that
        // shows it); the styles belong to each view.
        for v in 0..2 {
            if self.views[v].current.get() == id {
                self.apply_language(v, id);
                self.views[v].sci.get().call(SCI_COLOURISE, 0, -1);
            }
        }
        self.update_status();
        self.plugins.notify_simple(nppm::NPPN_LANGCHANGED, id as isize);
    }

    // --- saving -------------------------------------------------------------

    /// Runs `f` with a Scintilla control that has the buffer's document.
    pub fn with_doc<R>(&self, id: usize, f: impl FnOnce(&Sci) -> R) -> Option<R> {
        for v in 0..2 {
            if self.views[v].current.get() == id {
                return Some(f(&self.views[v].sci.get()));
            }
        }
        let doc = self.buf(id, |b| b.doc)?;
        if doc == 0 {
            return None;
        }
        let s = self.scratch.get();
        let was = self.switching.replace(true);
        s.call(SCI_SETDOCPOINTER, 0, doc);
        let r = f(&s);
        s.call(SCI_SETDOCPOINTER, 0, 0);
        self.switching.set(was);
        Some(r)
    }

    /// Document content converted to the bytes that go to disk.
    fn encoded_content(&self, id: usize, enc: Encoding) -> Option<(Vec<u8>, bool)> {
        self.with_doc(id, |s| {
            let len = s.len();
            let p = s.call(SCI_GETCHARACTERPOINTER, 0, 0) as *const u8;
            let text: &[u8] = if p.is_null() || len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(p, len) } };
            encoding::encode(text, enc)
        })
    }

    fn write_buffer(&self, id: usize, path: &Path) -> bool {
        let Some(enc) = self.buf(id, |b| b.encoding) else { return false };
        let Some((mut bytes, lossy)) = self.encoded_content(id, enc) else { return false };
        if lossy {
            let msg = format!(
                "Some characters cannot be saved in the {} encoding and would be lost.\n\nSave as UTF-8 instead?",
                enc.label()
            );
            match util::message_box(self.hwnd(), &msg, "Save", MB_YESNOCANCEL | MB_ICONWARNING) {
                IDYES => {
                    self.buf_mut(id, |b| b.encoding = Encoding::Utf8);
                    match self.encoded_content(id, Encoding::Utf8) {
                        Some((b, _)) => bytes = b,
                        None => return false,
                    }
                }
                IDNO => {}
                _ => return false,
            }
        }
        if let Err(e) = std::fs::write(path, &bytes) {
            util::message_box(self.hwnd(), &format!("Cannot save \"{}\":\n{e}", path.display()), "Save failed", MB_OK | MB_ICONERROR);
            return false;
        }
        true
    }

    pub fn save(&self, id: usize) -> bool {
        let Some((path, loaded)) = self.buf(id, |b| (b.path.clone(), b.loaded)) else { return false };
        if !loaded {
            return true;
        }
        let Some(path) = path else { return self.save_as(id, false) };
        self.plugins.notify_simple(nppm::NPPN_FILEBEFORESAVE, id as isize);
        if !self.write_buffer(id, &path) {
            return false;
        }
        self.after_save(id, &path);
        true
    }

    fn after_save(&self, id: usize, path: &Path) {
        let backup = self.buf_mut(id, |b| {
            b.mtime = file_mtime(path);
            b.file_read_only = false;
            b.dirty = false;
            b.change_notified = false;
            b.backup.take()
        });
        if let Some(Some(bk)) = backup {
            let _ = std::fs::remove_file(bk);
        }
        self.with_doc(id, |s| s.call(SCI_SETSAVEPOINT, 0, 0));
        self.refresh_buffer_ui(id);
        self.plugins.notify_simple(nppm::NPPN_FILESAVED, id as isize);
    }

    /// Updates tabs/title/status after a buffer's metadata changed.
    pub fn refresh_buffer_ui(&self, id: usize) {
        for v in 0..2 {
            if self.views[v].docs.borrow().contains(&id) {
                self.sync_tabs(v);
            }
        }
        if self.current_id() == id {
            self.update_title();
            self.update_status();
        }
    }

    pub fn save_as(&self, id: usize, copy: bool) -> bool {
        let Some((cur_path, name)) = self.buf(id, |b| (b.path.clone(), b.name.clone())) else { return false };
        let initial = cur_path.clone().unwrap_or_else(|| PathBuf::from(&name));
        let Some(path) = dialogs::save_file_dialog(self.hwnd(), &initial, if copy { "Save a Copy As" } else { "Save As" }) else { return false };
        if let Some(other) = self.find_by_path(&path) {
            if other != id {
                util::message_box(self.hwnd(), "The file is already opened in Notepad++.", "Save As", MB_OK | MB_ICONWARNING);
                return false;
            }
        }
        if copy {
            return self.write_buffer(id, &path);
        }
        self.plugins.notify_simple(nppm::NPPN_FILEBEFORESAVE, id as isize);
        if !self.write_buffer(id, &path) {
            return false;
        }
        let renamed = cur_path.as_deref().map(|p| !util::same_path(p, &path)).unwrap_or(true);
        self.buf_mut(id, |b| {
            b.path = Some(path.clone());
            b.name = util::file_name_of(&path);
        });
        if renamed {
            // The extension may select another language.
            let cfg = self.cfg();
            let lang = cfg.langs.detect(Some(&path), &[]);
            let old = self.buf(id, |b| b.lang).unwrap_or(L_TEXT);
            if lang != old && (lang != L_TEXT || cur_path.is_none()) {
                self.set_language(id, lang);
            }
        }
        self.settings.borrow_mut().add_recent(&path);
        self.after_save(id, &path);
        true
    }

    pub fn save_all(&self) {
        let ids: Vec<usize> = self.buffers.borrow().iter().filter(|b| b.dirty && b.loaded).map(|b| b.id).collect();
        for id in ids {
            if !self.save(id) {
                break;
            }
        }
    }

    // --- closing ------------------------------------------------------------

    /// Asks what to do with unsaved changes. Returns false on Cancel.
    fn confirm_close(&self, id: usize) -> bool {
        let Some((dirty, name)) = self.buf(id, |b| (b.dirty, b.full_path_string())) else { return true };
        if !dirty {
            return true;
        }
        self.switch_to(id);
        match util::message_box(self.hwnd(), &format!("Save file \"{name}\" ?"), "Save", MB_YESNOCANCEL | MB_ICONQUESTION) {
            IDYES => self.save(id),
            IDNO => true,
            _ => false,
        }
    }

    pub fn confirm_close_all(&self) -> bool {
        let ids: Vec<usize> = self.buffers.borrow().iter().filter(|b| b.dirty).map(|b| b.id).collect();
        ids.into_iter().all(|id| self.confirm_close(id))
    }

    /// Closes buffer `id` in `view`. Returns false if the user cancelled.
    pub fn close_in_view(&self, view: usize, id: usize, prompt: bool) -> bool {
        let Some((refs, dirty, untitled)) = self.buf(id, |b| (b.refs, b.dirty, b.is_untitled())) else { return true };
        let v = &self.views[view];
        let Some(index) = v.docs.borrow().iter().position(|d| *d == id) else { return true };
        let other_visible = self.views[1 - view].visible.get();
        if v.docs.borrow().len() == 1 && untitled && !dirty && !other_visible {
            return true; // nothing to close: keep the empty document
        }
        if prompt && refs <= 1 && !self.confirm_close(id) {
            return false;
        }
        if refs <= 1 {
            self.plugins.notify_simple(nppm::NPPN_FILEBEFORECLOSE, id as isize);
        }
        v.docs.borrow_mut().remove(index);
        if v.current.get() == id {
            let next = {
                let docs = v.docs.borrow();
                docs.get(index).or(docs.last()).copied()
            };
            match next {
                Some(n) => {
                    v.current.set(0);
                    self.activate(view, n);
                }
                None if other_visible => {
                    self.switching.set(true);
                    v.sci.get().call(SCI_SETDOCPOINTER, 0, 0);
                    self.switching.set(false);
                    v.current.set(0);
                    v.applied.set((-1, 0));
                    self.show_view(view, false);
                }
                None => {
                    v.current.set(0);
                    self.new_document(view);
                }
            }
        }
        let remaining = self.buf_mut(id, |b| {
            b.refs = b.refs.saturating_sub(1);
            b.pos[view] = ViewPos::default();
            b.refs
        });
        if remaining == Some(0) {
            let removed = {
                let mut bufs = self.buffers.borrow_mut();
                bufs.iter().position(|b| b.id == id).map(|i| bufs.remove(i))
            };
            if let Some(b) = removed {
                if b.doc != 0 {
                    self.scratch.get().call(SCI_RELEASEDOCUMENT, 0, b.doc);
                }
                if let Some(bk) = &b.backup {
                    let _ = std::fs::remove_file(bk);
                }
                if let Some(p) = b.path {
                    let mut rc = self.recently_closed.borrow_mut();
                    rc.push(p);
                    if rc.len() > 30 {
                        rc.remove(0);
                    }
                }
            }
            self.plugins.notify_simple(nppm::NPPN_FILECLOSED, id as isize);
        }
        self.sync_tabs(view);
        true
    }

    /// Closes every buffer for which `pred(view, index, id)` holds.
    pub fn close_where(&self, pred: impl Fn(usize, usize, usize) -> bool) -> bool {
        for view in 0..2 {
            let docs = self.views[view].docs.borrow().clone();
            for (i, id) in docs.iter().enumerate() {
                if pred(view, i, *id) && !self.close_in_view(view, *id, true) {
                    return false;
                }
            }
        }
        true
    }

    // --- reload / external changes ------------------------------------------

    pub fn reload(&self, id: usize, ask: bool, force: Option<Encoding>) -> bool {
        let Some((path, dirty, loaded)) = self.buf(id, |b| (b.path.clone(), b.dirty, b.loaded)) else { return false };
        let Some(path) = path else { return false };
        if !loaded {
            return true;
        }
        if ask && dirty {
            let msg = "Are you sure you want to reload the current file and lose the changes made in Notepad++?";
            if util::message_box(self.hwnd(), msg, "Reload", MB_YESNO | MB_ICONEXCLAMATION) != IDYES {
                return false;
            }
        }
        let view = (0..2).find(|&v| self.views[v].current.get() == id);
        let line = view.map(|v| {
            let s = self.views[v].sci.get();
            (s.call(SCI_DOCLINEFROMVISIBLE, s.call(SCI_GETFIRSTVISIBLELINE, 0, 0) as usize, 0), s.line_from_pos(s.current_pos()))
        });
        if let Some(Some(bk)) = self.buf_mut(id, |b| b.backup.take()) {
            let _ = std::fs::remove_file(bk);
        }
        if let Err(e) = self.load_buffer(id, force) {
            util::message_box(self.hwnd(), &format!("Cannot reload \"{}\":\n{e}", path.display()), "Reload", MB_OK | MB_ICONERROR);
            return false;
        }
        for v in 0..2 {
            if self.views[v].current.get() == id {
                let s = self.views[v].sci.get();
                self.apply_language(v, id);
                if let Some(eol) = self.buf(id, |b| b.eol) {
                    s.call(SCI_SETEOLMODE, eol.sci_mode(), 0);
                }
                if let Some((first, caret_line)) = line {
                    s.call(SCI_GOTOLINE, caret_line as usize, 0);
                    s.call(SCI_SETFIRSTVISIBLELINE, s.call(SCI_VISIBLEFROMDOCLINE, first as usize, 0) as usize, 0);
                }
                editor::update_margins(&s);
            }
        }
        self.refresh_buffer_ui(id);
        true
    }

    /// Looks for files changed or deleted by other programs.
    pub fn check_file_changes(&self) {
        if !self.settings.borrow().detect_file_changes {
            return;
        }
        let candidates: Vec<(usize, PathBuf, u64)> = self
            .buffers
            .borrow()
            .iter()
            .filter(|b| b.loaded && !b.change_notified)
            .filter_map(|b| b.path.clone().map(|p| (b.id, p, b.mtime)))
            .collect();
        for (id, path, mtime) in candidates {
            if !path.exists() {
                self.buf_mut(id, |b| b.change_notified = true);
                let msg = format!("The file \"{}\" doesn't exist anymore.\nKeep this file in editor?", path.display());
                if util::message_box(self.hwnd(), &msg, "Keep non existing file", MB_YESNO | MB_ICONQUESTION) == IDNO {
                    if let Some(v) = self.view_showing(id) {
                        self.buf_mut(id, |b| b.dirty = false);
                        self.close_in_view(v, id, false);
                    }
                } else {
                    self.buf_mut(id, |b| b.dirty = true);
                    self.refresh_buffer_ui(id);
                }
                continue;
            }
            let now = file_mtime(&path);
            if now != 0 && now != mtime {
                self.buf_mut(id, |b| b.change_notified = true);
                let dirty = self.buf(id, |b| b.dirty).unwrap_or(false);
                let msg = format!(
                    "{}\n\nThis file has been modified by another program.\nDo you want to reload it{}?",
                    path.display(),
                    if dirty { " and lose the changes made in Notepad++" } else { "" }
                );
                if util::message_box(self.hwnd(), &msg, "Reload", MB_YESNO | MB_ICONQUESTION) == IDYES {
                    self.reload(id, false, None);
                } else {
                    self.buf_mut(id, |b| b.mtime = now);
                }
            }
        }
    }

    // --- views ----------------------------------------------------------------

    /// Moves (or clones) the current document to the other view.
    pub fn send_to_other_view(&self, clone: bool) {
        let from = self.active_view.get();
        let to = 1 - from;
        let id = self.current_id();
        if id == 0 {
            return;
        }
        if !clone && self.views[from].docs.borrow().len() == 1 && !self.views[to].visible.get() {
            return; // moving the only document would just swap the views
        }
        self.ensure_view(to);
        let already = self.views[to].docs.borrow().contains(&id);
        if !already {
            self.save_view_pos(from, id);
            self.buf_mut(id, |b| b.pos[to] = b.pos[from].clone());
            self.attach(to, id, None);
        }
        self.show_view(to, true);
        if !clone {
            // Detach from the source view without touching the buffer.
            let v = &self.views[from];
            let index = v.docs.borrow().iter().position(|d| *d == id);
            if let Some(index) = index {
                v.docs.borrow_mut().remove(index);
                self.buf_mut(id, |b| b.refs = b.refs.saturating_sub(1));
                let next = {
                    let docs = v.docs.borrow();
                    docs.get(index).or(docs.last()).copied()
                };
                v.current.set(0);
                match next {
                    Some(n) => self.activate(from, n),
                    None => {
                        self.switching.set(true);
                        v.sci.get().call(SCI_SETDOCPOINTER, 0, 0);
                        self.switching.set(false);
                        v.applied.set((-1, 0));
                        self.show_view(from, false);
                    }
                }
                self.sync_tabs(from);
            }
        }
        self.set_active_view(to);
        self.activate(to, id);
        self.sci().focus();
    }

    // --- file operations ------------------------------------------------------

    pub fn rename_current(&self) {
        let id = self.current_id();
        let Some(path) = self.buf(id, |b| b.path.clone()).flatten() else {
            self.save_as(id, false);
            return;
        };
        let Some(new_path) = dialogs::save_file_dialog(self.hwnd(), &path, "Rename") else { return };
        if util::same_path(&new_path, &path) {
            return;
        }
        self.plugins.notify_simple(nppm::NPPN_FILEBEFORERENAME, id as isize);
        if let Err(e) = std::fs::rename(&path, &new_path) {
            self.plugins.notify_simple(nppm::NPPN_FILERENAMECANCEL, id as isize);
            util::message_box(self.hwnd(), &format!("Cannot rename the file:\n{e}"), "Rename", MB_OK | MB_ICONERROR);
            return;
        }
        self.buf_mut(id, |b| {
            b.path = Some(new_path.clone());
            b.name = util::file_name_of(&new_path);
            b.mtime = file_mtime(&new_path);
        });
        let lang = self.cfg().langs.detect(Some(&new_path), &[]);
        if lang != L_TEXT && Some(lang) != self.buf(id, |b| b.lang) {
            self.set_language(id, lang);
        }
        self.refresh_buffer_ui(id);
        self.plugins.notify_simple(nppm::NPPN_FILERENAMED, id as isize);
    }

    pub fn delete_current(&self) {
        let id = self.current_id();
        let Some(path) = self.buf(id, |b| b.path.clone()).flatten() else { return };
        let msg = format!("The file \"{}\"\nwill be moved to your Recycle Bin and this document will be closed.\nContinue?", path.display());
        if util::message_box(self.hwnd(), &msg, "Delete file", MB_YESNO | MB_ICONQUESTION) != IDYES {
            return;
        }
        self.plugins.notify_simple(nppm::NPPN_FILEBEFOREDELETE, id as isize);
        if !dialogs::move_to_recycle_bin(self.hwnd(), &path) {
            self.plugins.notify_simple(nppm::NPPN_FILEDELETEFAILED, id as isize);
            util::message_box(self.hwnd(), "Delete File failed", "Delete file", MB_OK | MB_ICONERROR);
            return;
        }
        self.plugins.notify_simple(nppm::NPPN_FILEDELETED, id as isize);
        self.buf_mut(id, |b| b.dirty = false);
        self.settings.borrow_mut().remove_recent(&path);
        for v in 0..2 {
            if self.views[v].docs.borrow().contains(&id) {
                self.close_in_view(v, id, false);
            }
        }
    }

    // --- encoding / line endings ----------------------------------------------

    /// Changes the encoding used for saving (marks the document modified).
    pub fn convert_encoding(&self, id: usize, enc: Encoding) {
        let changed = self.buf_mut(id, |b| {
            let c = b.encoding != enc;
            b.encoding = enc;
            c
        });
        if changed == Some(true) {
            self.mark_dirty(id);
        }
        self.refresh_buffer_ui(id);
    }

    /// Re-reads the file interpreting its bytes as `enc`.
    pub fn reinterpret_encoding(&self, id: usize, enc: Encoding) {
        let has_file = self.buf(id, |b| b.path.is_some()).unwrap_or(false);
        if has_file {
            if self.reload(id, true, Some(enc)) {
                self.buf_mut(id, |b| b.encoding = enc);
                self.refresh_buffer_ui(id);
            }
        } else {
            self.convert_encoding(id, enc);
        }
    }

    pub fn set_eol(&self, id: usize, eol: Eol) {
        self.buf_mut(id, |b| b.eol = eol);
        self.with_doc(id, |s| {
            s.call(SCI_SETEOLMODE, eol.sci_mode(), 0);
            s.call(SCI_CONVERTEOLS, eol.sci_mode(), 0);
        });
        self.refresh_buffer_ui(id);
    }

    /// Forces the "modified" state even if the text equals the saved text.
    pub fn mark_dirty(&self, id: usize) {
        self.buf_mut(id, |b| b.dirty = true);
        self.refresh_buffer_ui(id);
    }

    pub fn set_user_read_only(&self, id: usize, ro: bool) {
        let Some(read_only) = self.buf_mut(id, |b| {
            b.user_read_only = ro;
            if !ro {
                b.file_read_only = false;
            }
            b.read_only()
        }) else {
            return;
        };
        self.with_doc(id, |s| s.call(SCI_SETREADONLY, read_only as usize, 0));
        self.refresh_buffer_ui(id);
        self.plugins.notify_read_only(id, read_only);
    }
}
