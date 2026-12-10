//! Application state, the main window and its layout.
//!
//! Everything runs on the single UI thread. State lives in one leaked `App`
//! value with interior mutability; borrows are kept short and are never held
//! across calls that can re-enter the window procedure (Scintilla calls,
//! `SendMessage`, plugin callbacks).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
use windows_sys::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::buffer::Buffer;
use crate::config::{Paths, Settings};
use crate::ids::nppm;
use crate::langs::Langs;
use crate::sci::{SCNotification, Sci};
use crate::stylers::Stylers;
use crate::tabbar::TabState;
use crate::theme::{self, Palette};
use crate::util::{self, w};
use crate::{commands, docking, editor, find, menu, nppmsg, plugins, session, statusbar, tabbar};

pub const MAIN_CLASS: *const u16 = w!("Notepad++");

/// Posted once after the first paint to run everything that was deferred.
pub const WM_APP_STARTUP_DONE: u32 = WM_APP + 1;
/// Posted to run a command after the current message finished.
pub const WM_APP_COMMAND: u32 = WM_APP + 2;

const TIMER_SNAPSHOT: usize = 1;
const SPLITTER: i32 = 5;

pub struct ConfigData {
    pub stylers: Stylers,
    pub langs: Langs,
}

pub struct View {
    pub sci: Cell<Sci>,
    pub tabbar: Cell<HWND>,
    pub tabs: RefCell<TabState>,
    /// Buffer ids in tab order.
    pub docs: RefCell<Vec<usize>>,
    /// Id of the buffer currently shown (0 = none).
    pub current: Cell<usize>,
    /// (language, style generation) whose styles are applied to the view.
    pub applied: Cell<(i64, u32)>,
    pub visible: Cell<bool>,
}

impl View {
    fn new() -> View {
        View {
            sci: Cell::new(Sci::NULL),
            tabbar: Cell::new(std::ptr::null_mut()),
            tabs: RefCell::new(TabState::default()),
            docs: RefCell::new(Vec::new()),
            current: Cell::new(0),
            applied: Cell::new((-1, 0)),
            visible: Cell::new(false),
        }
    }
}

#[derive(Default, Clone)]
pub struct CmdLine {
    pub files: Vec<PathBuf>,
    pub multi_instance: bool,
    pub no_session: bool,
    pub no_plugin: bool,
    pub read_only: bool,
    pub line: Option<isize>,
    pub column: Option<isize>,
    pub lang: Option<String>,
    pub trace_startup: bool,
    pub quit_after_start: bool,
    pub raw: String,
}

pub struct App {
    pub hinst: HINSTANCE,
    pub hwnd: Cell<HWND>,
    pub paths: Paths,
    pub cmd: CmdLine,
    pub settings: RefCell<Settings>,
    pub views: [View; 2],
    pub active_view: Cell<usize>,
    pub buffers: RefCell<Vec<Buffer>>,
    pub next_buffer_id: Cell<usize>,
    pub scratch: Cell<Sci>,
    pub palette: Cell<Palette>,
    pub dpi: Cell<u32>,
    pub ui_font: Cell<HFONT>,
    pub status: Cell<HWND>,
    pub menu: Cell<HMENU>,
    pub accel: Cell<HACCEL>,
    cfg: RefCell<Option<Rc<ConfigData>>>,
    cfg_loader: RefCell<Option<JoinHandle<ConfigData>>>,
    /// Incremented whenever styles change (theme switch, settings).
    pub style_gen: Cell<u32>,
    /// Set while documents are being attached to views; notifications that
    /// arrive in that window are not user edits.
    pub switching: Cell<bool>,
    pub plugins: plugins::PluginHost,
    pub docking: docking::DockManager,
    pub find: find::FindState,
    pub editor: editor::EditorState,
    /// Modeless dialogs that take part in dialog keyboard navigation.
    pub modeless: RefCell<Vec<HWND>>,
    /// Width share of the main view when both views are visible (0..1000).
    pub split: Cell<i32>,
    split_drag: Cell<bool>,
    pub fullscreen: Cell<Option<(isize, WINDOWPLACEMENT)>>,
    pub recently_closed: RefCell<Vec<PathBuf>>,
    pub started: Cell<bool>,
    pub shutting_down: Cell<bool>,
    pub t0: f64,
}

static mut APP_PTR: *const App = std::ptr::null();

/// The application singleton. Only valid on the UI thread after `run`
/// created it.
#[inline]
pub fn app() -> &'static App {
    unsafe { &*APP_PTR }
}

pub fn try_app() -> Option<&'static App> {
    unsafe { APP_PTR.as_ref() }
}

impl App {
    // --- small accessors ----------------------------------------------------

    pub fn hwnd(&self) -> HWND {
        self.hwnd.get()
    }

    pub fn view(&self) -> &View {
        &self.views[self.active_view.get()]
    }

    /// The Scintilla control of the active view.
    pub fn sci(&self) -> Sci {
        self.view().sci.get()
    }

    pub fn current_id(&self) -> usize {
        self.view().current.get()
    }

    pub fn buf<R>(&self, id: usize, f: impl FnOnce(&Buffer) -> R) -> Option<R> {
        self.buffers.borrow().iter().find(|b| b.id == id).map(f)
    }

    pub fn buf_mut<R>(&self, id: usize, f: impl FnOnce(&mut Buffer) -> R) -> Option<R> {
        self.buffers.borrow_mut().iter_mut().find(|b| b.id == id).map(f)
    }

    /// Styles and language definitions; waits for the background loader the
    /// first time it is needed.
    pub fn cfg(&self) -> Rc<ConfigData> {
        if let Some(c) = self.cfg.borrow().as_ref() {
            return c.clone();
        }
        let data = match self.cfg_loader.borrow_mut().take() {
            Some(h) => h.join().unwrap_or_else(|_| load_config_data(&self.paths, &self.settings.borrow(), self.palette.get().dark)),
            None => load_config_data(&self.paths, &self.settings.borrow(), self.palette.get().dark),
        };
        let rc = Rc::new(data);
        *self.cfg.borrow_mut() = Some(rc.clone());
        rc
    }

    /// Re-reads stylers/langs (theme change) and restyles all views.
    pub fn reload_styles(&self) {
        let data = load_config_data(&self.paths, &self.settings.borrow(), self.palette.get().dark);
        *self.cfg.borrow_mut() = Some(Rc::new(data));
        self.restyle_all();
    }

    pub fn restyle_all(&self) {
        self.style_gen.set(self.style_gen.get().wrapping_add(1));
        self.sync_palette_with_editor();
        for v in 0..2 {
            let sci = self.views[v].sci.get();
            if sci.is_null() {
                continue;
            }
            editor::apply_global(&sci);
            let id = self.views[v].current.get();
            if id != 0 {
                self.apply_language(v, id);
            }
            tabbar_invalidate(v);
        }
        unsafe {
            InvalidateRect(self.hwnd(), std::ptr::null(), 1);
            InvalidateRect(self.status.get(), std::ptr::null(), 0);
        }
        self.docking.refresh();
        self.plugins.notify_simple(nppm::NPPN_WORDSTYLESUPDATED, self.current_id() as isize);
    }

    /// The selected tab uses the editor background so both blend.
    fn sync_palette_with_editor(&self) {
        let cfg = self.cfg();
        let mut p = self.palette.get();
        p.tab_active = cfg.stylers.default_style().bg.unwrap_or(p.tab_active);
        self.palette.set(p);
    }

    pub fn fullscreen_active(&self) -> bool {
        self.fullscreen.get().is_some()
    }

    pub fn scale(&self, v: i32) -> i32 {
        v * self.dpi.get() as i32 / 96
    }

    pub fn trace(&self, what: &str) {
        if self.cmd.trace_startup {
            use std::io::Write;
            static FIRST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
            let line = format!("{:9.3} ms  {}\r\n", util::now_ms() - self.t0, what);
            // Each run starts a fresh log.
            let first = FIRST.swap(false, std::sync::atomic::Ordering::Relaxed);
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).write(true).append(!first).truncate(first).open(self.paths.conf_dir.join("startup-trace.log")) {
                let _ = f.write_all(line.as_bytes());
            }
        }
    }

    // --- views --------------------------------------------------------------

    /// Creates the Scintilla control and tab bar of a view on first use.
    pub fn ensure_view(&self, view: usize) {
        let v = &self.views[view];
        if !v.sci.get().is_null() {
            return;
        }
        let sci = Sci::create(self.hwnd(), self.hinst, view as isize + 1, false);
        v.sci.set(sci);
        v.tabbar.set(tabbar::create(self.hwnd(), view));
        unsafe { ShowWindow(v.tabbar.get(), SW_HIDE) };
        editor::init_view(&sci);
        editor::apply_global(&sci);
        editor::apply_settings(&sci);
        theme::set_window_dark(sci.hwnd, self.palette.get().dark);
    }

    pub fn show_view(&self, view: usize, show: bool) {
        self.ensure_view(view);
        let v = &self.views[view];
        if v.visible.get() == show {
            return;
        }
        v.visible.set(show);
        unsafe {
            ShowWindow(v.sci.get().hwnd, if show { SW_SHOW } else { SW_HIDE });
            let tabs = show && self.settings.borrow().tab_bar;
            ShowWindow(v.tabbar.get(), if tabs { SW_SHOW } else { SW_HIDE });
        }
        if !show && self.active_view.get() == view {
            self.set_active_view(1 - view);
        }
        self.layout();
    }

    pub fn set_active_view(&self, view: usize) {
        if !self.views[view].visible.get() {
            return;
        }
        if self.active_view.replace(view) != view {
            tabbar_invalidate(0);
            tabbar_invalidate(1);
            self.update_title();
            self.update_status();
            let id = self.current_id();
            if id != 0 && self.started.get() {
                self.plugins.notify_simple(nppm::NPPN_BUFFERACTIVATED, id as isize);
            }
        }
    }

    pub fn view_of_sci(&self, hwnd: HWND) -> Option<usize> {
        (0..2).find(|&i| self.views[i].sci.get().hwnd == hwnd && !hwnd.is_null())
    }

    // --- layout -------------------------------------------------------------

    /// The client area left for the editors after status bar, search bar
    /// and docked panels took their share.
    pub fn layout(&self) {
        let hwnd = self.hwnd();
        if hwnd.is_null() {
            return;
        }
        let mut rc = util::client_rect(hwnd);
        if rc.right <= 0 || rc.bottom <= 0 {
            return;
        }
        let (status_on, tabs_on) = {
            let s = self.settings.borrow();
            (s.status_bar, s.tab_bar)
        };
        unsafe {
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            let hdwp = BeginDeferWindowPos(8);
            let mut hdwp = hdwp;
            let mut place = |h: HWND, x: i32, y: i32, cx: i32, cy: i32| {
                if !h.is_null() {
                    hdwp = DeferWindowPos(hdwp, h, std::ptr::null_mut(), x, y, cx.max(0), cy.max(0), flags);
                }
            };
            if status_on {
                let h = statusbar::bar_height();
                place(self.status.get(), 0, rc.bottom - h, rc.right, h);
                rc.bottom -= h;
            }
            let fh = self.find.bar_height();
            if fh > 0 {
                place(self.find.bar_hwnd(), 0, rc.bottom - fh, rc.right, fh);
                rc.bottom -= fh;
            }
            let rc = self.docking.layout(rc, &mut place);

            let both = self.views[0].visible.get() && self.views[1].visible.get();
            let width = rc.right - rc.left;
            let w0 = if both { ((width - SPLITTER) as i64 * self.split.get() as i64 / 1000) as i32 } else { width };
            let th = if tabs_on { tabbar::bar_height() } else { 0 };
            let mut x = rc.left;
            for i in 0..2 {
                let v = &self.views[i];
                if !v.visible.get() {
                    continue;
                }
                let wd = if both {
                    if i == 0 {
                        w0
                    } else {
                        width - w0 - SPLITTER
                    }
                } else {
                    width
                };
                if tabs_on {
                    place(v.tabbar.get(), x, rc.top, wd, th);
                }
                place(v.sci.get().hwnd, x, rc.top + th, wd, rc.bottom - rc.top - th);
                x += wd + SPLITTER;
            }
            EndDeferWindowPos(hdwp);
        }
    }

    fn splitter_rect(&self) -> Option<RECT> {
        if !(self.views[0].visible.get() && self.views[1].visible.get()) {
            return None;
        }
        let mut a: RECT = unsafe { std::mem::zeroed() };
        let mut b: RECT = unsafe { std::mem::zeroed() };
        unsafe {
            GetWindowRect(self.views[0].sci.get().hwnd, &mut a);
            GetWindowRect(self.views[1].sci.get().hwnd, &mut b);
            MapWindowPoints(std::ptr::null_mut(), self.hwnd(), &mut a as *mut RECT as *mut POINT, 2);
            MapWindowPoints(std::ptr::null_mut(), self.hwnd(), &mut b as *mut RECT as *mut POINT, 2);
        }
        Some(RECT { left: a.right, top: a.top - tabbar::bar_height(), right: b.left, bottom: a.bottom })
    }

    // --- chrome updates -----------------------------------------------------

    pub fn update_title(&self) {
        let id = self.current_id();
        let title = self
            .buf(id, |b| format!("{}{} - {}", if b.dirty { "*" } else { "" }, b.full_path_string(), crate::config::APP_NAME))
            .unwrap_or_else(|| crate::config::APP_NAME.to_string());
        let wt = util::wide(&title);
        unsafe { SetWindowTextW(self.hwnd(), wt.as_ptr()) };
    }

    /// Rebuilds the tab strip of a view from its document list.
    pub fn sync_tabs(&self, view: usize) {
        let v = &self.views[view];
        if v.tabbar.get().is_null() {
            return;
        }
        let docs = v.docs.borrow().clone();
        let cur = v.current.get();
        let items: Vec<(String, bool, bool)> = {
            let bufs = self.buffers.borrow();
            docs.iter()
                .map(|id| match bufs.iter().find(|b| b.id == *id) {
                    Some(b) => (b.name.clone(), b.dirty, b.read_only()),
                    None => (String::new(), false, false),
                })
                .collect()
        };
        let selected = docs.iter().position(|d| *d == cur).unwrap_or(0);
        tabbar::set_items(view, items, selected);
    }

    pub fn update_status(&self) {
        if self.status.get().is_null() || !self.settings.borrow().status_bar {
            return;
        }
        let id = self.current_id();
        let Some((lang, eol, enc, large)) = self.buf(id, |b| (b.lang, b.eol, b.encoding, b.large)) else { return };
        let sci = self.sci();
        let info = crate::langs::info(lang);
        statusbar::set_text(statusbar::PART_DOC_TYPE, if large { "Normal text file (large file)" } else { info.long_name });
        statusbar::set_text(statusbar::PART_EOL, eol.label());
        statusbar::set_text(statusbar::PART_ENCODING, &enc.label());
        let ovr = sci.call(crate::sci::SCI_GETOVERTYPE, 0, 0) != 0;
        statusbar::set_text(statusbar::PART_TYPING_MODE, if ovr { "OVR" } else { "INS" });
        self.update_status_pos();
    }

    /// The cheap part of the status bar that changes with every caret move.
    pub fn update_status_pos(&self) {
        if self.status.get().is_null() || !self.settings.borrow().status_bar {
            return;
        }
        use crate::sci::*;
        let sci = self.sci();
        let pos = sci.current_pos();
        let line = sci.line_from_pos(pos);
        let col = sci.call(SCI_GETCOLUMN, pos as usize, 0);
        let (s, e) = (sci.sel_start(), sci.sel_end());
        let sel = if s == e {
            String::new()
        } else {
            let chars = sci.call(SCI_COUNTCHARACTERS, s as usize, e);
            let lines = sci.line_from_pos(e) - sci.line_from_pos(s) + 1;
            format!("    Sel : {chars} | {lines}")
        };
        statusbar::set_text(statusbar::PART_CUR_POS, &format!("Ln : {}    Col : {}    Pos : {}{}", line + 1, col + 1, pos + 1, sel));
        statusbar::set_text(statusbar::PART_DOC_SIZE, &format!("length : {}    lines : {}", group_digits(sci.len()), group_digits(sci.line_count() as usize)));
    }

    // --- callbacks from the tab bar and status bar ---------------------------

    pub fn on_tab_select(&self, view: usize, index: usize) {
        let id = self.views[view].docs.borrow().get(index).copied();
        if let Some(id) = id {
            self.set_active_view(view);
            self.activate(view, id);
            self.sci().focus();
        }
    }

    pub fn on_tab_close(&self, view: usize, index: usize) {
        let id = self.views[view].docs.borrow().get(index).copied();
        if let Some(id) = id {
            self.close_in_view(view, id, true);
        }
    }

    pub fn on_tab_new(&self, view: usize) {
        self.set_active_view(view);
        self.new_document(view);
    }

    pub fn on_tab_move(&self, view: usize, from: usize, to: usize) {
        {
            let mut docs = self.views[view].docs.borrow_mut();
            if from >= docs.len() || to >= docs.len() {
                return;
            }
            let id = docs.remove(from);
            docs.insert(to, id);
        }
        self.sync_tabs(view);
        self.plugins.notify_simple(nppm::NPPN_DOCORDERCHANGED, self.views[view].current.get() as isize);
    }

    pub fn on_tab_context(&self, _view: usize, _index: usize, pt: POINT) {
        menu::show_tab_context_menu(pt);
    }

    pub fn on_tab_list(&self, view: usize, pt: POINT) {
        let docs = self.views[view].docs.borrow().clone();
        let names: Vec<(usize, String)> = docs.iter().filter_map(|id| self.buf(*id, |b| (b.id, b.full_path_string()))).collect();
        let cur = self.views[view].current.get();
        unsafe {
            let m = CreatePopupMenu();
            for (i, (id, name)) in names.iter().enumerate() {
                let wn = util::wide(&name.replace('&', "&&"));
                AppendMenuW(m, MF_STRING | if *id == cur { MF_CHECKED } else { 0 }, i + 1, wn.as_ptr());
            }
            let r = TrackPopupMenu(m, TPM_RIGHTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_NONOTIFY, pt.x, pt.y, 0, self.hwnd(), std::ptr::null());
            DestroyMenu(m);
            if r > 0 {
                self.on_tab_select(view, r as usize - 1);
            }
        }
    }

    pub fn on_status_click(&self, part: usize, pt: POINT) {
        menu::show_status_menu(part, pt);
    }

    // --- theme --------------------------------------------------------------

    pub fn apply_theme(&self, reload_styles: bool) {
        let dark = theme::resolve_dark(self.settings.borrow().dark_mode);
        let changed = self.palette.get().dark != dark;
        self.palette.set(Palette::new(dark));
        theme::set_app_dark(dark);
        theme::apply_frame(self.hwnd(), &self.palette.get());
        for v in &self.views {
            theme::set_window_dark(v.sci.get().hwnd, dark);
        }
        if reload_styles || changed {
            self.reload_styles();
        } else {
            self.sync_palette_with_editor();
        }
        unsafe {
            DrawMenuBar(self.hwnd());
            RedrawWindow(self.hwnd(), std::ptr::null(), std::ptr::null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME);
        }
        if changed && self.started.get() {
            self.plugins.notify_simple(nppm::NPPN_DARKMODECHANGED, 0);
        }
    }

    fn recreate_fonts(&self) {
        let old = self.ui_font.replace(theme::create_ui_font(self.dpi.get(), false));
        if !old.is_null() {
            unsafe { DeleteObject(old) };
        }
    }

    // --- shutdown -----------------------------------------------------------

    pub fn save_settings(&self) {
        unsafe {
            let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
            wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
            if self.fullscreen.get().is_none() && GetWindowPlacement(self.hwnd(), &mut wp) != 0 {
                let mut s = self.settings.borrow_mut();
                let r = wp.rcNormalPosition;
                s.win_x = r.left;
                s.win_y = r.top;
                s.win_w = r.right - r.left;
                s.win_h = r.bottom - r.top;
                s.win_maximized = wp.showCmd == SW_SHOWMAXIMIZED as u32;
            }
        }
        self.docking.store_sizes();
        let _ = self.settings.borrow().save(&self.paths.settings_file());
    }

    /// Handles WM_CLOSE. Returns false when the user cancelled.
    pub fn quit(&self) -> bool {
        if self.shutting_down.get() {
            return true;
        }
        self.plugins.notify_simple(nppm::NPPN_BEFORESHUTDOWN, 0);
        let keep_unsaved = {
            let s = self.settings.borrow();
            s.remember_session && s.session_snapshot && !self.cmd.no_session
        };
        if keep_unsaved {
            session::snapshot_dirty_buffers();
        } else if !self.confirm_close_all() {
            self.plugins.notify_simple(nppm::NPPN_CANCELSHUTDOWN, 0);
            return false;
        }
        self.shutting_down.set(true);
        if self.settings.borrow().remember_session && !self.cmd.no_session {
            if session::save(&self.paths.session_file(), keep_unsaved) {
                session::remove_orphan_backups(keep_unsaved);
            }
        }
        self.save_settings();
        self.plugins.notify_simple(nppm::NPPN_SHUTDOWN, 0);
        unsafe {
            KillTimer(self.hwnd(), TIMER_SNAPSHOT);
            DestroyWindow(self.hwnd());
        }
        true
    }
}

pub fn group_digits(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn tabbar_invalidate(view: usize) {
    let h = app().views[view].tabbar.get();
    if !h.is_null() {
        unsafe { InvalidateRect(h, std::ptr::null(), 0) };
    }
}

fn load_config_data(paths: &Paths, settings: &Settings, dark: bool) -> ConfigData {
    let (stylers_path, langs_path) = config_files(paths, settings, dark);
    let stylers = Stylers::load(&stylers_path);
    let mut langs = Langs::load(&langs_path);
    langs.add_user_extensions(&stylers);
    ConfigData { stylers, langs }
}

fn config_files(paths: &Paths, settings: &Settings, dark: bool) -> (PathBuf, PathBuf) {
    let stylers = if !settings.theme_file.is_empty() && std::path::Path::new(&settings.theme_file).exists() {
        PathBuf::from(&settings.theme_file)
    } else {
        let dark_theme = paths.themes_dir().join("DarkModeDefault.xml");
        if dark && dark_theme.exists() {
            dark_theme
        } else {
            paths.user_or_model("stylers")
        }
    };
    (stylers, paths.user_or_model("langs"))
}

// ---------------------------------------------------------------------------
// Startup
// ---------------------------------------------------------------------------

pub fn run(hinst: HINSTANCE, cmd: CmdLine) -> i32 {
    let t0 = util::now_ms();
    let paths = Paths::detect();
    let settings = Settings::load(&paths.settings_file());

    if settings.single_instance && !cmd.multi_instance && crate::instance::forward_to_running_instance(&cmd) {
        return 0;
    }

    // Parse the (large) XML models on a worker thread while the main thread
    // creates the windows.
    let dark = theme::resolve_dark(settings.dark_mode);
    let loader = {
        let (stylers_path, langs_path) = config_files(&paths, &settings, dark);
        std::thread::spawn(move || {
            let stylers = Stylers::load(&stylers_path);
            let mut langs = Langs::load(&langs_path);
            langs.add_user_extensions(&stylers);
            ConfigData { stylers, langs }
        })
    };

    let app_box = Box::new(App {
        hinst,
        hwnd: Cell::new(std::ptr::null_mut()),
        paths,
        cmd,
        settings: RefCell::new(settings),
        views: [View::new(), View::new()],
        active_view: Cell::new(0),
        buffers: RefCell::new(Vec::new()),
        next_buffer_id: Cell::new(0x1000),
        scratch: Cell::new(Sci::NULL),
        palette: Cell::new(Palette::new(dark)),
        dpi: Cell::new(96),
        ui_font: Cell::new(std::ptr::null_mut()),
        status: Cell::new(std::ptr::null_mut()),
        menu: Cell::new(std::ptr::null_mut()),
        accel: Cell::new(std::ptr::null_mut()),
        cfg: RefCell::new(None),
        cfg_loader: RefCell::new(Some(loader)),
        style_gen: Cell::new(1),
        switching: Cell::new(false),
        plugins: plugins::PluginHost::new(),
        docking: docking::DockManager::new(),
        find: find::FindState::new(),
        editor: editor::EditorState::new(),
        modeless: RefCell::new(Vec::new()),
        split: Cell::new(500),
        split_drag: Cell::new(false),
        fullscreen: Cell::new(None),
        recently_closed: RefCell::new(Vec::new()),
        started: Cell::new(false),
        shutting_down: Cell::new(false),
        t0,
    });
    unsafe { APP_PTR = Box::leak(app_box) };
    let a = app();
    a.trace("settings loaded, config loader started");

    crate::sci::register(hinst);
    tabbar::register(hinst);
    statusbar::register(hinst);
    docking::register(hinst);
    find::register(hinst);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadIconW(hinst, 100 as *const u16),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: MAIN_CLASS,
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);

        theme::set_app_dark(dark);
        let (x, y, wd, ht, maximized, on_top, menu_bar) = {
            let s = a.settings.borrow();
            let valid = s.win_x != i32::MIN && s.win_w > 100 && s.win_h > 100;
            (
                if valid { s.win_x } else { CW_USEDEFAULT },
                if valid { s.win_y } else { CW_USEDEFAULT },
                s.win_w.max(300),
                s.win_h.max(200),
                s.win_maximized,
                s.always_on_top,
                s.menu_bar,
            )
        };
        let main_menu = menu::build();
        a.menu.set(main_menu);
        let hwnd = CreateWindowExW(
            WS_EX_ACCEPTFILES | if on_top { WS_EX_TOPMOST } else { 0 },
            MAIN_CLASS,
            w!("Notepad++"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            x,
            y,
            wd,
            ht,
            std::ptr::null_mut(),
            if menu_bar { main_menu } else { std::ptr::null_mut() },
            hinst,
            std::ptr::null(),
        );
        a.hwnd.set(hwnd);
        crate::instance::mark_window(hwnd);
        a.dpi.set(GetDpiForWindow(hwnd).max(96));
        a.recreate_fonts();
        theme::apply_frame(hwnd, &a.palette.get());
        a.accel.set(menu::build_accelerators());
        a.trace("main window created");

        a.scratch.set(Sci::create(hwnd, hinst, 0, false));
        a.status.set(statusbar::create(hwnd));
        if !a.settings.borrow().status_bar {
            ShowWindow(a.status.get(), SW_HIDE);
        }
        a.sync_palette_with_editor();
        a.show_view(0, true);
        a.trace("editor created and styled");

        // Documents: previous session, then files from the command line.
        let mut opened = false;
        if a.settings.borrow().remember_session && !a.cmd.no_session {
            opened = session::restore(&a.paths.session_file());
        }
        for f in a.cmd.files.clone() {
            if let Some(id) = a.open_path(&f, a.active_view.get(), true) {
                opened = true;
                commands::apply_cmdline_to_buffer(id);
            }
        }
        if !opened || a.views[0].docs.borrow().is_empty() {
            a.new_document(0);
        }
        a.trace("documents opened");

        ShowWindow(hwnd, if maximized { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
        a.layout();
        UpdateWindow(hwnd);
        a.sci().focus();
        a.trace("window shown (first paint)");
        PostMessageW(hwnd, WM_APP_STARTUP_DONE, 0, 0);

        message_loop()
    }
}

unsafe fn message_loop() -> i32 {
    let a = app();
    let mut msg: MSG = std::mem::zeroed();
    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
        let mut handled = false;
        {
            // Modeless dialogs (ours and those registered by plugins).
            let dialogs = a.modeless.borrow().clone();
            for d in dialogs {
                if IsWindow(d) != 0 && (d == msg.hwnd || IsChild(d, msg.hwnd) != 0) && IsDialogMessageW(d, &msg) != 0 {
                    handled = true;
                    break;
                }
            }
        }
        if handled {
            continue;
        }
        if find::pre_translate(&msg) {
            continue;
        }
        if TranslateAcceleratorW(a.hwnd(), a.accel.get(), &msg) != 0 {
            continue;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    msg.wParam as i32
}

/// Work that is not needed for the first paint.
fn startup_done() {
    let a = app();
    a.started.set(true);
    if !a.cmd.no_plugin {
        a.ensure_view(1);
        plugins::load_all();
        a.trace("plugins loaded");
    }
    a.plugins.notify_simple(nppm::NPPN_READY, 0);
    let id = a.current_id();
    if id != 0 {
        a.plugins.notify_simple(nppm::NPPN_BUFFERACTIVATED, id as isize);
    }
    unsafe { SetTimer(a.hwnd(), TIMER_SNAPSHOT, 7000, None) };
    a.trace("startup complete");
    if a.cmd.quit_after_start {
        unsafe { PostMessageW(a.hwnd(), WM_CLOSE, 0, 0) };
    }
}

// ---------------------------------------------------------------------------
// Window procedure
// ---------------------------------------------------------------------------

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(a) = try_app() else { return DefWindowProcW(hwnd, msg, wp, lp) };
    if a.hwnd().is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }

    // Plugin interface messages.
    if (nppm::NPPMSG..nppm::NPPMSG + 1000).contains(&msg) || (nppm::RUNCOMMAND_USER..nppm::RUNCOMMAND_USER + 100).contains(&msg) {
        return nppmsg::handle(msg, wp, lp);
    }

    if a.palette.get().dark {
        if let Some(r) = theme::handle_menu_bar_message(hwnd, msg, wp, lp, &a.palette.get()) {
            return r;
        }
    }

    match msg {
        WM_SIZE => {
            if wp as u32 != SIZE_MINIMIZED {
                a.layout();
            }
            a.plugins.relay(msg, wp, lp);
            0
        }
        WM_CONTEXTMENU => {
            if a.view_of_sci(wp as HWND).is_some() {
                let mut pt = POINT { x: util::x_lparam(lp), y: util::y_lparam(lp) };
                if lp == -1 {
                    // Keyboard: show at the caret.
                    let sci = a.sci();
                    let pos = sci.current_pos();
                    pt.x = sci.call(crate::sci::SCI_POINTXFROMPOSITION, 0, pos) as i32;
                    pt.y = sci.call(crate::sci::SCI_POINTYFROMPOSITION, 0, pos) as i32 + a.scale(16);
                    ClientToScreen(sci.hwnd, &mut pt);
                }
                menu::show_editor_context_menu(pt);
                return 0;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_ERASEBKGND => {
            let rc = util::client_rect(hwnd);
            let b = CreateSolidBrush(a.palette.get().chrome);
            FillRect(wp as HDC, &rc, b);
            DeleteObject(b);
            1
        }
        WM_NOTIFY => {
            let hdr = &*(lp as *const windows_sys::Win32::UI::Controls::NMHDR);
            if let Some(view) = a.view_of_sci(hdr.hwndFrom) {
                let n = &*(lp as *const SCNotification);
                editor::on_notify(view, n);
                a.plugins.notify(n);
                return 0;
            }
            if find::on_notify(hdr.hwndFrom, lp) {
                return 0;
            }
            if let Some(r) = a.docking.on_notify(lp) {
                return r;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_COMMAND => {
            let id = util::loword(wp);
            let code = util::hiword(wp);
            // Control notifications (Scintilla sends SCEN_* this way) carry
            // the control handle in lParam; menu and accelerator commands
            // do not.
            if lp != 0 && code > 1 {
                return 0;
            }
            commands::execute(id);
            0
        }
        WM_APP_COMMAND => {
            commands::execute(wp as u32);
            0
        }
        WM_INITMENUPOPUP => {
            menu::on_init_popup(wp as HMENU);
            0
        }
        WM_SETFOCUS => {
            let sci = a.sci();
            if !sci.is_null() {
                SetFocus(sci.hwnd);
            }
            0
        }
        WM_ACTIVATEAPP => {
            if wp != 0 && a.started.get() {
                PostMessageW(hwnd, WM_APP_COMMAND, commands::CMD_CHECK_FILE_CHANGES as usize, 0);
            }
            0
        }
        WM_DROPFILES => {
            let hdrop = wp as HDROP;
            let count = DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0);
            let mut pt: POINT = std::mem::zeroed();
            GetCursorPos(&mut pt);
            let target = WindowFromPoint(pt);
            let view = a.view_of_sci(target).unwrap_or(a.active_view.get());
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, std::ptr::null_mut(), 0) as usize;
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32);
                let p = util::path_from_wide_ptr(buf.as_ptr());
                if p.is_dir() {
                    continue;
                }
                a.open_path(&p, view, true);
            }
            DragFinish(hdrop);
            0
        }
        WM_COPYDATA => {
            crate::instance::on_copy_data(lp);
            1
        }
        WM_SETTINGCHANGE => {
            if lp != 0 && util::from_wide_ptr(lp as *const u16) == "ImmersiveColorSet" && a.settings.borrow().dark_mode == crate::config::DarkMode::Auto {
                a.apply_theme(false);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_DPICHANGED => {
            a.dpi.set(util::loword(wp).max(96));
            a.recreate_fonts();
            let r = &*(lp as *const RECT);
            SetWindowPos(hwnd, std::ptr::null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            for v in 0..2 {
                a.sync_tabs(v);
                let sci = a.views[v].sci.get();
                if !sci.is_null() {
                    editor::update_margins(&sci);
                }
            }
            a.docking.refresh();
            a.layout();
            0
        }
        WM_SETCURSOR => {
            if util::loword(lp as usize) == HTCLIENT {
                let mut pt: POINT = std::mem::zeroed();
                GetCursorPos(&mut pt);
                ScreenToClient(hwnd, &mut pt);
                if a.splitter_rect().is_some_and(|r| util::pt_in_rect(&r, pt.x, pt.y)) {
                    SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_SIZEWE));
                    return 1;
                }
                if a.docking.set_cursor(pt) {
                    return 1;
                }
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = (util::x_lparam(lp), util::y_lparam(lp));
            if a.splitter_rect().is_some_and(|r| util::pt_in_rect(&r, x, y)) {
                a.split_drag.set(true);
                SetCapture(hwnd);
            } else if a.docking.begin_drag(POINT { x, y }) {
                SetCapture(hwnd);
            }
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = (util::x_lparam(lp), util::y_lparam(lp));
            if a.split_drag.get() {
                let mut r0: RECT = std::mem::zeroed();
                GetWindowRect(a.views[0].sci.get().hwnd, &mut r0);
                let mut r1: RECT = std::mem::zeroed();
                GetWindowRect(a.views[1].sci.get().hwnd, &mut r1);
                let mut origin = POINT { x: r0.left, y: 0 };
                ScreenToClient(hwnd, &mut origin);
                let total = (r1.right - r0.left).max(1);
                a.split.set(((x - origin.x) as i64 * 1000 / total as i64).clamp(100, 900) as i32);
                a.layout();
            } else {
                a.docking.drag(POINT { x, y });
            }
            0
        }
        WM_LBUTTONUP => {
            if a.split_drag.replace(false) || a.docking.end_drag() {
                ReleaseCapture();
            }
            0
        }
        WM_TIMER => {
            if wp == TIMER_SNAPSHOT {
                session::periodic_snapshot();
            }
            0
        }
        WM_APP_STARTUP_DONE => {
            startup_done();
            0
        }
        WM_CLOSE => {
            a.quit();
            0
        }
        WM_QUERYENDSESSION => {
            // Windows is shutting down: keep everything in the session.
            session::snapshot_dirty_buffers();
            session::save(&a.paths.session_file(), true);
            a.save_settings();
            1
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => {
            a.plugins.relay(msg, wp, lp);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}
