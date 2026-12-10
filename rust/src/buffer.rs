//! A document ("buffer"): file metadata plus the Scintilla document that
//! holds its text once it has been loaded.

use std::path::PathBuf;

use crate::encoding::{Encoding, Eol};
use crate::langs::L_TEXT;

/// Scroll / selection state of a document in one view.
#[derive(Clone, Default)]
pub struct ViewPos {
    pub valid: bool,
    pub first_visible_line: isize,
    pub x_offset: isize,
    pub anchor: isize,
    pub caret: isize,
    /// Header lines of collapsed folds.
    pub folds: Vec<isize>,
}

pub struct Buffer {
    /// Stable identifier handed to plugins as `BufferID`. Never 0.
    pub id: usize,
    /// None for documents that were never saved ("new 1").
    pub path: Option<PathBuf>,
    /// Tab title: file name or "new N".
    pub name: String,
    /// Scintilla document pointer; 0 until the content is loaded.
    pub doc: isize,
    /// False for documents restored from a session that have not been
    /// shown yet. Their file is only read when the tab is first activated.
    pub loaded: bool,
    /// The document already has its lexer and keyword lists.
    pub lexer_ready: bool,
    pub dirty: bool,
    /// Read-only requested by the user (Edit > Set Read-Only).
    pub user_read_only: bool,
    /// The file on disk has the read-only attribute.
    pub file_read_only: bool,
    pub encoding: Encoding,
    pub eol: Eol,
    pub lang: u32,
    /// Last write time of the file when it was loaded/saved (FILETIME).
    pub mtime: u64,
    pub pos: [ViewPos; 2],
    /// Snapshot of unsaved content kept for the next session.
    pub backup: Option<PathBuf>,
    /// Number of views showing this document.
    pub refs: u32,
    /// Very large file: syntax highlighting and similar features are off.
    pub large: bool,
    /// The user was already asked about the current on-disk state.
    pub change_notified: bool,
    /// The language was chosen explicitly (menu, session, plugin) and must
    /// not be replaced by auto-detection.
    pub lang_forced: bool,
    /// Bookmarked lines to restore when the content is first loaded.
    pub pending_marks: Vec<isize>,
    /// The text changed since the last snapshot was written.
    pub backup_stale: bool,
}

impl Buffer {
    pub fn new(id: usize, name: String) -> Buffer {
        Buffer {
            id,
            path: None,
            name,
            doc: 0,
            loaded: true,
            lexer_ready: false,
            dirty: false,
            user_read_only: false,
            file_read_only: false,
            encoding: Encoding::Utf8,
            eol: Eol::Windows,
            lang: L_TEXT,
            mtime: 0,
            pos: [ViewPos::default(), ViewPos::default()],
            backup: None,
            refs: 0,
            large: false,
            change_notified: false,
            lang_forced: false,
            pending_marks: Vec::new(),
            backup_stale: false,
        }
    }

    pub fn is_untitled(&self) -> bool {
        self.path.is_none()
    }

    pub fn read_only(&self) -> bool {
        self.user_read_only || self.file_read_only
    }

    /// Full path, or the tab title for unsaved documents (what the plugin
    /// interface reports as "full current path").
    pub fn full_path_string(&self) -> String {
        match &self.path {
            Some(p) => p.to_string_lossy().into_owned(),
            None => self.name.clone(),
        }
    }
}
