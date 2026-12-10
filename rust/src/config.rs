//! Locations of the configuration files and the persisted user settings.

use std::fs;
use std::path::{Path, PathBuf};

use crate::util;

pub const APP_NAME: &str = "Notepad++";

// NPP_VERSION: the Notepad++ version these sources correspond to.
include!(concat!(env!("OUT_DIR"), "/version.rs"));

/// "8.9.1" style version text.
pub fn version_string() -> String {
    let v = NPP_VERSION;
    let mut s = format!("{}.{}", v[0], v[1]);
    if v[2] != 0 || v[3] != 0 {
        s.push_str(&format!(".{}", v[2]));
    }
    if v[3] != 0 {
        s.push_str(&format!(".{}", v[3]));
    }
    s
}
/// Folder below %APPDATA% holding the settings of this port. It is kept apart
/// from the folder of the original C++ application so that both can be
/// installed side by side without overwriting each other's files.
const APPDATA_DIR: &str = "NotepadPlusEqualsOne";

pub const MAX_RECENT: usize = 15;

pub struct Paths {
    /// Directory containing the executable.
    pub exe_dir: PathBuf,
    pub exe_path: PathBuf,
    /// Directory holding settings.xml, session.xml, stylers.xml, ...
    pub conf_dir: PathBuf,
    /// True when running in "local conf" (portable) mode.
    pub local_conf: bool,
}

impl Paths {
    pub fn detect() -> Paths {
        let exe_path = std::env::current_exe().unwrap_or_default();
        let exe_dir = exe_path.parent().map(Path::to_path_buf).unwrap_or_default();
        // Same convention as Notepad++: a doLocalConf.xml next to the
        // executable switches to portable mode.
        let local_conf = exe_dir.join("doLocalConf.xml").exists();
        let conf_dir = if local_conf {
            exe_dir.clone()
        } else {
            match std::env::var_os("APPDATA") {
                Some(a) => PathBuf::from(a).join(APPDATA_DIR),
                None => exe_dir.clone(),
            }
        };
        Paths { exe_dir, exe_path, conf_dir, local_conf }
    }

    pub fn plugins_dir(&self) -> PathBuf {
        self.exe_dir.join("plugins")
    }

    pub fn plugins_config_dir(&self) -> PathBuf {
        self.conf_dir.join("plugins").join("Config")
    }

    pub fn settings_file(&self) -> PathBuf {
        self.conf_dir.join("settings.xml")
    }

    pub fn session_file(&self) -> PathBuf {
        self.conf_dir.join("session.xml")
    }

    pub fn backup_dir(&self) -> PathBuf {
        self.conf_dir.join("backup")
    }

    /// The user copy of a model file if it exists, else the model shipped
    /// next to the executable (`langs.xml` vs `langs.model.xml`).
    pub fn user_or_model(&self, name: &str) -> PathBuf {
        let user = self.conf_dir.join(format!("{name}.xml"));
        if user.exists() {
            return user;
        }
        let local = self.exe_dir.join(format!("{name}.xml"));
        if local.exists() {
            return local;
        }
        self.exe_dir.join(format!("{name}.model.xml"))
    }

    pub fn themes_dir(&self) -> PathBuf {
        self.exe_dir.join("themes")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DarkMode {
    /// Follow the Windows app theme.
    Auto,
    Light,
    Dark,
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub win_x: i32,
    pub win_y: i32,
    pub win_w: i32,
    pub win_h: i32,
    pub win_maximized: bool,
    pub dark_mode: DarkMode,
    /// Explicit stylers/theme file chosen by the user ("" = automatic).
    pub theme_file: String,
    pub word_wrap: bool,
    pub line_numbers: bool,
    pub bookmark_margin: bool,
    pub fold_margin: bool,
    pub change_history: bool,
    pub show_whitespace: bool,
    pub show_eol: bool,
    pub indent_guides: bool,
    pub current_line_highlight: bool,
    pub tab_size: i32,
    pub tabs_to_spaces: bool,
    pub auto_indent: bool,
    pub smart_highlight: bool,
    pub brace_match: bool,
    pub auto_complete: bool,
    pub auto_complete_from: i32,
    pub auto_close_brackets: bool,
    pub remember_session: bool,
    /// Keep unsaved documents across restarts (periodic snapshot).
    pub session_snapshot: bool,
    pub zoom: i32,
    pub status_bar: bool,
    pub tab_bar: bool,
    pub menu_bar: bool,
    pub always_on_top: bool,
    pub direct_write: bool,
    /// Load plugins right after the first paint instead of before it.
    pub defer_plugins: bool,
    /// Additional plugin directory (e.g. an existing Notepad++ installation).
    pub extra_plugins_dir: String,
    pub single_instance: bool,
    pub detect_file_changes: bool,
    pub clickable_links: bool,
    pub recent: Vec<PathBuf>,
    pub find_history: Vec<String>,
    pub replace_history: Vec<String>,
    pub dock_left: i32,
    pub dock_right: i32,
    pub dock_bottom: i32,
    pub dock_top: i32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            win_x: i32::MIN,
            win_y: i32::MIN,
            win_w: 1100,
            win_h: 720,
            win_maximized: false,
            dark_mode: DarkMode::Auto,
            theme_file: String::new(),
            word_wrap: false,
            line_numbers: true,
            bookmark_margin: true,
            fold_margin: true,
            change_history: true,
            show_whitespace: false,
            show_eol: false,
            indent_guides: true,
            current_line_highlight: true,
            tab_size: 4,
            tabs_to_spaces: false,
            auto_indent: true,
            smart_highlight: true,
            brace_match: true,
            auto_complete: true,
            auto_complete_from: 2,
            auto_close_brackets: false,
            remember_session: true,
            session_snapshot: true,
            zoom: 0,
            status_bar: true,
            tab_bar: true,
            menu_bar: true,
            always_on_top: false,
            direct_write: true,
            defer_plugins: true,
            extra_plugins_dir: String::new(),
            single_instance: true,
            detect_file_changes: true,
            clickable_links: true,
            recent: Vec::new(),
            find_history: Vec::new(),
            replace_history: Vec::new(),
            dock_left: 260,
            dock_right: 260,
            dock_bottom: 200,
            dock_top: 120,
        }
    }
}

fn yes(b: bool) -> &'static str {
    if b {
        "yes"
    } else {
        "no"
    }
}

impl Settings {
    pub fn load(path: &Path) -> Settings {
        let mut s = Settings::default();
        let Ok(text) = fs::read_to_string(path) else { return s };
        let Ok(doc) = roxmltree::Document::parse(&text) else { return s };
        for n in doc.descendants() {
            match n.tag_name().name() {
                "Setting" => {
                    let (Some(name), Some(v)) = (n.attribute("name"), n.attribute("value")) else { continue };
                    s.apply(name, v);
                }
                "Recent" => {
                    if let Some(f) = n.attribute("filename") {
                        s.recent.push(PathBuf::from(f));
                    }
                }
                "Find" => {
                    if let Some(f) = n.attribute("text") {
                        s.find_history.push(f.to_string());
                    }
                }
                "Replace" => {
                    if let Some(f) = n.attribute("text") {
                        s.replace_history.push(f.to_string());
                    }
                }
                _ => {}
            }
        }
        s
    }

    fn apply(&mut self, name: &str, v: &str) {
        let b = v == "yes";
        let i = v.parse::<i32>().ok();
        macro_rules! int {
            ($f:expr) => {
                if let Some(i) = i {
                    $f = i
                }
            };
        }
        match name {
            "winX" => int!(self.win_x),
            "winY" => int!(self.win_y),
            "winW" => int!(self.win_w),
            "winH" => int!(self.win_h),
            "winMaximized" => self.win_maximized = b,
            "darkMode" => {
                self.dark_mode = match v {
                    "light" => DarkMode::Light,
                    "dark" => DarkMode::Dark,
                    _ => DarkMode::Auto,
                }
            }
            "themeFile" => self.theme_file = v.to_string(),
            "wordWrap" => self.word_wrap = b,
            "lineNumbers" => self.line_numbers = b,
            "bookmarkMargin" => self.bookmark_margin = b,
            "foldMargin" => self.fold_margin = b,
            "changeHistory" => self.change_history = b,
            "showWhitespace" => self.show_whitespace = b,
            "showEol" => self.show_eol = b,
            "indentGuides" => self.indent_guides = b,
            "currentLineHighlight" => self.current_line_highlight = b,
            "tabSize" => {
                if let Some(i) = i {
                    self.tab_size = i.clamp(1, 32)
                }
            }
            "tabsToSpaces" => self.tabs_to_spaces = b,
            "autoIndent" => self.auto_indent = b,
            "smartHighlight" => self.smart_highlight = b,
            "braceMatch" => self.brace_match = b,
            "autoComplete" => self.auto_complete = b,
            "autoCompleteFrom" => {
                if let Some(i) = i {
                    self.auto_complete_from = i.clamp(1, 9)
                }
            }
            "autoCloseBrackets" => self.auto_close_brackets = b,
            "rememberSession" => self.remember_session = b,
            "sessionSnapshot" => self.session_snapshot = b,
            "zoom" => int!(self.zoom),
            "statusBar" => self.status_bar = b,
            "tabBar" => self.tab_bar = b,
            "menuBar" => self.menu_bar = b,
            "alwaysOnTop" => self.always_on_top = b,
            "directWrite" => self.direct_write = b,
            "deferPlugins" => self.defer_plugins = b,
            "extraPluginsDir" => self.extra_plugins_dir = v.to_string(),
            "singleInstance" => self.single_instance = b,
            "detectFileChanges" => self.detect_file_changes = b,
            "clickableLinks" => self.clickable_links = b,
            "dockLeft" => int!(self.dock_left),
            "dockRight" => int!(self.dock_right),
            "dockBottom" => int!(self.dock_bottom),
            "dockTop" => int!(self.dock_top),
            _ => {}
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let mut o = String::with_capacity(4096);
        o.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\r\n<NotepadPlus>\r\n    <Settings>\r\n");
        let mut put = |name: &str, value: &str| {
            o.push_str("        <Setting name=\"");
            o.push_str(name);
            o.push_str("\" value=\"");
            o.push_str(&util::escape_xml(value));
            o.push_str("\" />\r\n");
        };
        put("winX", &self.win_x.to_string());
        put("winY", &self.win_y.to_string());
        put("winW", &self.win_w.to_string());
        put("winH", &self.win_h.to_string());
        put("winMaximized", yes(self.win_maximized));
        put(
            "darkMode",
            match self.dark_mode {
                DarkMode::Auto => "auto",
                DarkMode::Light => "light",
                DarkMode::Dark => "dark",
            },
        );
        put("themeFile", &self.theme_file);
        put("wordWrap", yes(self.word_wrap));
        put("lineNumbers", yes(self.line_numbers));
        put("bookmarkMargin", yes(self.bookmark_margin));
        put("foldMargin", yes(self.fold_margin));
        put("changeHistory", yes(self.change_history));
        put("showWhitespace", yes(self.show_whitespace));
        put("showEol", yes(self.show_eol));
        put("indentGuides", yes(self.indent_guides));
        put("currentLineHighlight", yes(self.current_line_highlight));
        put("tabSize", &self.tab_size.to_string());
        put("tabsToSpaces", yes(self.tabs_to_spaces));
        put("autoIndent", yes(self.auto_indent));
        put("smartHighlight", yes(self.smart_highlight));
        put("braceMatch", yes(self.brace_match));
        put("autoComplete", yes(self.auto_complete));
        put("autoCompleteFrom", &self.auto_complete_from.to_string());
        put("autoCloseBrackets", yes(self.auto_close_brackets));
        put("rememberSession", yes(self.remember_session));
        put("sessionSnapshot", yes(self.session_snapshot));
        put("zoom", &self.zoom.to_string());
        put("statusBar", yes(self.status_bar));
        put("tabBar", yes(self.tab_bar));
        put("menuBar", yes(self.menu_bar));
        put("alwaysOnTop", yes(self.always_on_top));
        put("directWrite", yes(self.direct_write));
        put("deferPlugins", yes(self.defer_plugins));
        put("extraPluginsDir", &self.extra_plugins_dir);
        put("singleInstance", yes(self.single_instance));
        put("detectFileChanges", yes(self.detect_file_changes));
        put("clickableLinks", yes(self.clickable_links));
        put("dockLeft", &self.dock_left.to_string());
        put("dockRight", &self.dock_right.to_string());
        put("dockBottom", &self.dock_bottom.to_string());
        put("dockTop", &self.dock_top.to_string());
        o.push_str("    </Settings>\r\n    <History>\r\n");
        for r in &self.recent {
            o.push_str("        <Recent filename=\"");
            o.push_str(&util::escape_xml(&r.to_string_lossy()));
            o.push_str("\" />\r\n");
        }
        for f in &self.find_history {
            o.push_str("        <Find text=\"");
            o.push_str(&util::escape_xml(f));
            o.push_str("\" />\r\n");
        }
        for f in &self.replace_history {
            o.push_str("        <Replace text=\"");
            o.push_str(&util::escape_xml(f));
            o.push_str("\" />\r\n");
        }
        o.push_str("    </History>\r\n</NotepadPlus>\r\n");
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(path, o)
    }

    pub fn add_recent(&mut self, p: &Path) {
        self.recent.retain(|r| !util::same_path(r, p));
        self.recent.insert(0, p.to_path_buf());
        self.recent.truncate(MAX_RECENT);
    }

    pub fn remove_recent(&mut self, p: &Path) {
        self.recent.retain(|r| !util::same_path(r, p));
    }
}

/// Pushes `text` to the front of a most-recently-used string list.
pub fn push_history(list: &mut Vec<String>, text: &str) {
    if text.is_empty() {
        return;
    }
    list.retain(|t| t != text);
    list.insert(0, text.to_string());
    list.truncate(20);
}
