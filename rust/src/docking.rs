//! Docked panels.
//!
//! A reduced version of the original docking manager: one container on each
//! side of the editor area. A container shows a caption with a close button,
//! and tabs when it hosts several panels. Panels are plugin dialogs
//! registered with NPPM_DMMREGASDCKDLG (same `tTbData` structure) or internal
//! panels such as the search results. Floating panels are not supported;
//! they are docked instead.

use std::cell::{Cell, RefCell};

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::NMHDR;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::app;
use crate::util::{self, w};

pub const CONT_LEFT: usize = 0;
pub const CONT_RIGHT: usize = 1;
pub const CONT_TOP: usize = 2;
pub const CONT_BOTTOM: usize = 3;

const DWS_ADDINFO: u32 = 0x0000_0004;
const DWS_DF_FLOATING: u32 = 0x8000_0000;
const DMN_CLOSE: u32 = 1051;
const DMN_DOCK: u32 = 1052;

const SPLITTER: i32 = 5;
const CLASS_NAME: *const u16 = w!("NppDockCont");

/// `tTbData` / `DockedWidgetData` of the plugin interface.
#[repr(C)]
pub struct TbData {
    pub client: HWND,
    pub name: *const u16,
    pub dlg_id: i32,
    pub mask: u32,
    pub icon_tab: HICON,
    pub add_info: *const u16,
    pub rc_float: RECT,
    pub prev_cont: i32,
    pub module_name: *const u16,
}

struct Panel {
    hwnd: HWND,
    title: String,
    add_info: String,
    /// Strings owned by the plugin; re-read on NPPM_DMMUPDATEDISPINFO.
    name_ptr: *const u16,
    add_info_ptr: *const u16,
    mask: u32,
    module: String,
    side: usize,
    visible: bool,
    internal: bool,
}

pub struct DockManager {
    panels: RefCell<Vec<Panel>>,
    containers: [Cell<HWND>; 4],
    /// The panel shown in each container.
    active: [Cell<HWND>; 4],
    /// Container sizes in 96-dpi pixels; 0 = not initialised from settings.
    sizes: [Cell<i32>; 4],
    splitters: Cell<[RECT; 4]>,
    drag: Cell<Option<usize>>,
}

const EMPTY: RECT = RECT { left: 0, top: 0, right: 0, bottom: 0 };

impl DockManager {
    pub fn new() -> DockManager {
        DockManager {
            panels: RefCell::new(Vec::new()),
            containers: Default::default(),
            active: Default::default(),
            sizes: Default::default(),
            splitters: Cell::new([EMPTY; 4]),
            drag: Cell::new(None),
        }
    }

    fn size(&self, side: usize) -> i32 {
        if self.sizes[side].get() <= 0 {
            let s = app().settings.borrow();
            self.sizes[side].set(match side {
                CONT_LEFT => s.dock_left,
                CONT_RIGHT => s.dock_right,
                CONT_TOP => s.dock_top,
                _ => s.dock_bottom,
            }
            .max(60));
        }
        self.sizes[side].get()
    }

    pub fn store_sizes(&self) {
        let mut s = app().settings.borrow_mut();
        for side in 0..4 {
            let v = self.sizes[side].get();
            if v > 0 {
                match side {
                    CONT_LEFT => s.dock_left = v,
                    CONT_RIGHT => s.dock_right = v,
                    CONT_TOP => s.dock_top = v,
                    _ => s.dock_bottom = v,
                }
            }
        }
    }

    fn has_visible(&self, side: usize) -> bool {
        self.panels.borrow().iter().any(|p| p.side == side && p.visible)
    }

    fn container(&self, side: usize) -> HWND {
        let existing = self.containers[side].get();
        if !existing.is_null() {
            return existing;
        }
        let a = app();
        let h = unsafe { CreateWindowExW(0, CLASS_NAME, std::ptr::null(), WS_CHILD | WS_CLIPCHILDREN, 0, 0, 0, 0, a.hwnd(), std::ptr::null_mut(), a.hinst, side as *const core::ffi::c_void) };
        self.containers[side].set(h);
        h
    }

    /// Places the visible containers and returns the area left for the
    /// editors.
    pub fn layout(&self, mut rc: RECT, place: &mut dyn FnMut(HWND, i32, i32, i32, i32)) -> RECT {
        let a = app();
        let mut splitters = [EMPTY; 4];
        for side in [CONT_TOP, CONT_BOTTOM, CONT_LEFT, CONT_RIGHT] {
            if !self.has_visible(side) {
                continue;
            }
            let horizontal = side == CONT_TOP || side == CONT_BOTTOM;
            let available = if horizontal { rc.bottom - rc.top } else { rc.right - rc.left };
            let size = a.scale(self.size(side)).min(available - a.scale(80)).max(a.scale(40));
            let h = self.containers[side].get();
            match side {
                CONT_TOP => {
                    place(h, rc.left, rc.top, rc.right - rc.left, size);
                    splitters[side] = RECT { left: rc.left, top: rc.top + size, right: rc.right, bottom: rc.top + size + SPLITTER };
                    rc.top += size + SPLITTER;
                }
                CONT_BOTTOM => {
                    place(h, rc.left, rc.bottom - size, rc.right - rc.left, size);
                    splitters[side] = RECT { left: rc.left, top: rc.bottom - size - SPLITTER, right: rc.right, bottom: rc.bottom - size };
                    rc.bottom -= size + SPLITTER;
                }
                CONT_LEFT => {
                    place(h, rc.left, rc.top, size, rc.bottom - rc.top);
                    splitters[side] = RECT { left: rc.left + size, top: rc.top, right: rc.left + size + SPLITTER, bottom: rc.bottom };
                    rc.left += size + SPLITTER;
                }
                _ => {
                    place(h, rc.right - size, rc.top, size, rc.bottom - rc.top);
                    splitters[side] = RECT { left: rc.right - size - SPLITTER, top: rc.top, right: rc.right - size, bottom: rc.bottom };
                    rc.right -= size + SPLITTER;
                }
            }
        }
        self.splitters.set(splitters);
        rc
    }

    /// Shows or hides the containers according to their panels, picks the
    /// active panel of each and re-does the main layout.
    fn update(&self) {
        for side in 0..4 {
            let cont = self.containers[side].get();
            if cont.is_null() {
                continue;
            }
            let (visible, active_ok, first) = {
                let panels = self.panels.borrow();
                let active = self.active[side].get();
                let mut vis = panels.iter().filter(|p| p.side == side && p.visible);
                let first = vis.next().map(|p| p.hwnd);
                (first.is_some(), panels.iter().any(|p| p.side == side && p.visible && p.hwnd == active), first)
            };
            if !active_ok {
                self.active[side].set(first.unwrap_or(std::ptr::null_mut()));
            }
            unsafe { ShowWindow(cont, if visible { SW_SHOWNA } else { SW_HIDE }) };
            self.arrange(side);
        }
        app().layout();
    }

    fn caption_height() -> i32 {
        app().scale(24)
    }

    fn tabs_height(&self, side: usize) -> i32 {
        if self.panels.borrow().iter().filter(|p| p.side == side && p.visible).count() > 1 {
            app().scale(24)
        } else {
            0
        }
    }

    /// Positions the clients of one container.
    fn arrange(&self, side: usize) {
        let cont = self.containers[side].get();
        if cont.is_null() {
            return;
        }
        let rc = util::client_rect(cont);
        let top = Self::caption_height();
        let bottom = rc.bottom - self.tabs_height(side);
        let active = self.active[side].get();
        let clients: Vec<(HWND, bool)> = self.panels.borrow().iter().filter(|p| p.side == side).map(|p| (p.hwnd, p.visible && p.hwnd == active)).collect();
        // No borrow is held here: moving a plugin dialog runs plugin code.
        for (hwnd, show) in clients {
            unsafe {
                if show {
                    SetWindowPos(hwnd, std::ptr::null_mut(), 0, top, rc.right, (bottom - top).max(0), SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                } else {
                    ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
        unsafe { InvalidateRect(cont, std::ptr::null(), 0) };
    }

    fn notify_client(&self, hwnd: HWND, code: u32) {
        let hdr = NMHDR { hwndFrom: app().hwnd(), idFrom: 0, code };
        unsafe { SendMessageW(hwnd, WM_NOTIFY, 0, &hdr as *const NMHDR as LPARAM) };
    }

    fn attach(&self, panel: Panel) {
        let hwnd = panel.hwnd;
        let side = panel.side;
        let cont = self.container(side);
        unsafe {
            // Same as the original: the client becomes a plain child.
            SetWindowLongPtrW(hwnd, GWL_STYLE, WS_CHILD as isize);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, 0);
            SetParent(hwnd, cont);
            ShowWindow(hwnd, SW_HIDE);
        }
        let mut panels = self.panels.borrow_mut();
        panels.retain(|p| p.hwnd != hwnd);
        panels.push(panel);
    }

    /// NPPM_DMMREGASDCKDLG. The panel stays hidden until NPPM_DMMSHOW.
    pub fn register_panel(&self, data: &TbData) {
        if data.client.is_null() {
            return;
        }
        let side = if data.mask & DWS_DF_FLOATING != 0 { (data.prev_cont.clamp(0, 3)) as usize } else { ((data.mask >> 28) & 3) as usize };
        let read = |p: *const u16| if p.is_null() { String::new() } else { unsafe { util::from_wide_ptr(p) } };
        self.attach(Panel {
            hwnd: data.client,
            title: read(data.name),
            add_info: if data.mask & DWS_ADDINFO != 0 { read(data.add_info) } else { String::new() },
            name_ptr: data.name,
            add_info_ptr: data.add_info,
            mask: data.mask,
            module: read(data.module_name),
            side,
            visible: false,
            internal: false,
        });
    }

    /// Adds a panel owned by the application itself.
    pub fn add_internal(&self, hwnd: HWND, title: &str, side: usize) {
        self.attach(Panel { hwnd, title: title.to_string(), add_info: String::new(), name_ptr: std::ptr::null(), add_info_ptr: std::ptr::null(), mask: 0, module: String::new(), side, visible: false, internal: true });
    }

    /// NPPM_DMMSHOW / NPPM_DMMHIDE.
    pub fn show(&self, hwnd: HWND, show: bool) {
        let found = {
            let mut panels = self.panels.borrow_mut();
            panels.iter_mut().find(|p| p.hwnd == hwnd).map(|p| {
                let changed = p.visible != show;
                p.visible = show;
                (p.side, changed, p.internal)
            })
        };
        let Some((side, changed, internal)) = found else { return };
        if show {
            self.active[side].set(hwnd);
        }
        self.update();
        if changed && show && !internal {
            self.notify_client(hwnd, DMN_DOCK | ((side as u32) << 16));
        }
        if !show && unsafe { IsChild(hwnd, windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus()) } != 0 {
            app().sci().focus();
        }
    }

    /// NPPM_DMMUPDATEDISPINFO: the plugin changed its title strings.
    pub fn update_disp_info(&self, hwnd: HWND) {
        let side = {
            let mut panels = self.panels.borrow_mut();
            panels.iter_mut().find(|p| p.hwnd == hwnd).map(|p| {
                unsafe {
                    if !p.name_ptr.is_null() {
                        p.title = util::from_wide_ptr(p.name_ptr);
                    }
                    if p.mask & DWS_ADDINFO != 0 && !p.add_info_ptr.is_null() {
                        p.add_info = util::from_wide_ptr(p.add_info_ptr);
                    }
                }
                p.side
            })
        };
        if let Some(side) = side {
            unsafe { InvalidateRect(self.containers[side].get(), std::ptr::null(), 0) };
        }
    }

    /// NPPM_DMMGETPLUGINHWNDBYNAME.
    pub fn hwnd_by_name(&self, window_name: Option<&str>, module_name: &str) -> HWND {
        self.panels
            .borrow()
            .iter()
            .find(|p| !p.internal && p.module.eq_ignore_ascii_case(module_name) && window_name.is_none_or(|w| p.title == w))
            .map(|p| p.hwnd)
            .unwrap_or(std::ptr::null_mut())
    }

    /// NPPM_DMMVIEWOTHERTAB: activates the panel with the given title.
    pub fn view_other_tab(&self, name: &str) {
        let hwnd = self.panels.borrow().iter().find(|p| p.title == name).map(|p| p.hwnd);
        if let Some(h) = hwnd {
            self.show(h, true);
        }
    }

    /// Repaints the containers (theme or DPI change).
    pub fn refresh(&self) {
        for side in 0..4 {
            let c = self.containers[side].get();
            if !c.is_null() {
                self.arrange(side);
            }
        }
        crate::find::style_results();
    }

    pub fn on_notify(&self, _lp: LPARAM) -> Option<LRESULT> {
        None
    }

    // --- splitters (handled by the main window) -------------------------------

    fn splitter_at(&self, pt: POINT) -> Option<usize> {
        let s = self.splitters.get();
        (0..4).find(|&i| s[i].right > s[i].left && util::pt_in_rect(&s[i], pt.x, pt.y))
    }

    pub fn set_cursor(&self, pt: POINT) -> bool {
        match self.splitter_at(pt) {
            Some(side) => unsafe {
                SetCursor(LoadCursorW(std::ptr::null_mut(), if side == CONT_TOP || side == CONT_BOTTOM { IDC_SIZENS } else { IDC_SIZEWE }));
                true
            },
            None => false,
        }
    }

    pub fn begin_drag(&self, pt: POINT) -> bool {
        self.drag.set(self.splitter_at(pt));
        self.drag.get().is_some()
    }

    pub fn drag(&self, pt: POINT) {
        let Some(side) = self.drag.get() else { return };
        let a = app();
        let cont = self.containers[side].get();
        let mut r: RECT = EMPTY;
        unsafe {
            GetWindowRect(cont, &mut r);
            MapWindowPoints(std::ptr::null_mut(), a.hwnd(), &mut r as *mut RECT as *mut POINT, 2);
        }
        let px = match side {
            CONT_LEFT => pt.x - r.left,
            CONT_RIGHT => r.right - pt.x,
            CONT_TOP => pt.y - r.top,
            _ => r.bottom - pt.y,
        };
        let logical = (px.max(a.scale(40)) as i64 * 96 / a.dpi.get() as i64) as i32;
        if logical != self.sizes[side].get() {
            self.sizes[side].set(logical);
            a.layout();
        }
    }

    pub fn end_drag(&self) -> bool {
        self.drag.take().is_some()
    }
}

pub fn register(hinst: HINSTANCE) {
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(cont_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: CLASS_NAME,
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);
    }
}

/// Tab rectangles of a container: (panel, rect).
fn tab_rects(side: usize, rc: &RECT) -> Vec<(HWND, RECT, String)> {
    let a = app();
    let d = &a.docking;
    let th = d.tabs_height(side);
    if th == 0 {
        return Vec::new();
    }
    let panels = d.panels.borrow();
    let visible: Vec<&Panel> = panels.iter().filter(|p| p.side == side && p.visible).collect();
    let width = ((rc.right - rc.left) / visible.len().max(1) as i32).min(a.scale(150));
    visible
        .iter()
        .enumerate()
        .map(|(i, p)| (p.hwnd, RECT { left: i as i32 * width, top: rc.bottom - th, right: (i as i32 + 1) * width, bottom: rc.bottom }, p.title.clone()))
        .collect()
}

fn close_rect(rc: &RECT) -> RECT {
    let h = DockManager::caption_height();
    RECT { left: rc.right - h, top: 0, right: rc.right, bottom: h }
}

unsafe extern "system" fn cont_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let a = app();
    let d = &a.docking;
    if msg == WM_NCCREATE {
        // The side index travels as the creation parameter so that messages
        // sent during creation already see it.
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*(lp as *const CREATESTRUCTW)).lpCreateParams as isize);
    }
    let side = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize & 3;
    match msg {
        WM_SIZE => {
            d.arrange(side);
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let p = a.palette.get();
            let rc = util::client_rect(hwnd);
            let chrome = CreateSolidBrush(p.chrome);
            FillRect(dc, &rc, chrome);
            DeleteObject(chrome);
            let old = SelectObject(dc, a.ui_font.get());
            SetBkMode(dc, TRANSPARENT as i32);

            // Caption: title of the active panel and a close button.
            let active = d.active[side].get();
            let title = d
                .panels
                .borrow()
                .iter()
                .find(|x| x.hwnd == active)
                .map(|x| if x.add_info.is_empty() { x.title.clone() } else { format!("{} - {}", x.title, x.add_info) })
                .unwrap_or_default();
            let ch = DockManager::caption_height();
            let mut tr = RECT { left: a.scale(8), top: 0, right: rc.right - ch, bottom: ch };
            SetTextColor(dc, p.text);
            let wt = util::wide(&title);
            DrawTextW(dc, wt.as_ptr(), -1, &mut tr, DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_END_ELLIPSIS | DT_NOPREFIX);
            let mut cr = close_rect(&rc);
            SetTextColor(dc, p.text_dim);
            let x = util::wide("\u{2715}");
            DrawTextW(dc, x.as_ptr(), -1, &mut cr, DT_SINGLELINE | DT_VCENTER | DT_CENTER);

            // Tabs when several panels share the container.
            for (h, r, name) in tab_rects(side, &rc) {
                let mut r = r;
                if h == active {
                    let b = CreateSolidBrush(p.tab_active);
                    FillRect(dc, &r, b);
                    DeleteObject(b);
                    let accent = CreateSolidBrush(p.accent);
                    FillRect(dc, &RECT { left: r.left, top: r.bottom - a.scale(2), right: r.right, bottom: r.bottom }, accent);
                    DeleteObject(accent);
                }
                SetTextColor(dc, if h == active { p.text } else { p.text_dim });
                let wn = util::wide(&name);
                r.left += a.scale(6);
                r.right -= a.scale(6);
                DrawTextW(dc, wn.as_ptr(), -1, &mut r, DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_END_ELLIPSIS | DT_NOPREFIX);
            }
            SelectObject(dc, old);
            EndPaint(hwnd, &ps);
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = (util::x_lparam(lp), util::y_lparam(lp));
            let rc = util::client_rect(hwnd);
            let active = d.active[side].get();
            if util::pt_in_rect(&close_rect(&rc), x, y) {
                if !active.is_null() {
                    let internal = d.panels.borrow().iter().any(|p| p.hwnd == active && p.internal);
                    if !internal {
                        d.notify_client(active, DMN_CLOSE);
                    }
                    d.show(active, false);
                }
                return 0;
            }
            let hit = tab_rects(side, &rc).into_iter().find(|(_, r, _)| util::pt_in_rect(r, x, y)).map(|(h, _, _)| h);
            if let Some(h) = hit {
                d.active[side].set(h);
                d.arrange(side);
                windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(h);
            }
            0
        }
        WM_NOTIFY => {
            // Notifications of internal panels (search results) are handled
            // by the main window.
            let hdr = &*(lp as *const NMHDR);
            let internal = d.panels.borrow().iter().any(|p| p.hwnd == hdr.hwndFrom && p.internal);
            if internal {
                return SendMessageW(a.hwnd(), msg, wp, lp);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_COMMAND => {
            // Let plugin dialogs that send commands to their parent reach
            // the main window (menu commands by id).
            if lp == 0 {
                return SendMessageW(a.hwnd(), msg, wp, lp);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
