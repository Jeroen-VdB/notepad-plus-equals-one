//! Custom drawn document tab bar.
//!
//! A flat, double buffered control: accent line on the selected tab, close
//! buttons that appear on hover, an "unsaved" dot, drag to reorder, mouse
//! wheel scrolling when tabs overflow and a drop-down list of all documents.

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::app;
use crate::util::{self, w, x_lparam, y_lparam};

pub const CLASS_NAME: *const u16 = w!("NppTabBar");

#[derive(Clone, Default)]
pub struct TabItem {
    pub title: String,
    pub dirty: bool,
    pub read_only: bool,
    /// Measured text width in pixels.
    text_w: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    None,
    Tab(usize),
    Close(usize),
    NewTab,
    List,
}

pub struct TabState {
    pub items: Vec<TabItem>,
    pub selected: usize,
    scroll: i32,
    hot: Hit,
    pressed: Hit,
    drag_from: Option<usize>,
    tracking: bool,
}

impl Default for TabState {
    fn default() -> Self {
        TabState { items: Vec::new(), selected: 0, scroll: 0, hot: Hit::None, pressed: Hit::None, drag_from: None, tracking: false }
    }
}

fn scale(v: i32) -> i32 {
    v * app().dpi.get() as i32 / 96
}

pub fn bar_height() -> i32 {
    scale(32)
}

struct Metrics {
    pad: i32,
    close: i32,
    gap: i32,
    max_text: i32,
    min_text: i32,
    button: i32,
}

fn metrics() -> Metrics {
    Metrics { pad: scale(12), close: scale(16), gap: scale(8), max_text: scale(260), min_text: scale(36), button: scale(30) }
}

fn tab_width(m: &Metrics, it: &TabItem) -> i32 {
    m.pad + it.text_w.clamp(m.min_text, m.max_text) + m.gap + m.close + m.pad / 2
}

pub fn register(hinst: windows_sys::Win32::Foundation::HINSTANCE) {
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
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

pub fn create(parent: HWND, view: usize) -> HWND {
    unsafe {
        CreateWindowExW(
            0,
            CLASS_NAME,
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            parent,
            std::ptr::null_mut(),
            app().hinst,
            view as *const core::ffi::c_void,
        )
    }
}

/// Replaces the tab list of a view and repaints.
pub fn set_items(view: usize, items: Vec<(String, bool, bool)>, selected: usize) {
    let a = app();
    let hwnd = a.views[view].tabbar.get();
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let hdc = GetDC(hwnd);
        let old = SelectObject(hdc, a.ui_font.get());
        let mut st = a.views[view].tabs.borrow_mut();
        st.items.clear();
        for (title, dirty, read_only) in items {
            let wt: Vec<u16> = title.encode_utf16().collect();
            let mut sz = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(hdc, wt.as_ptr(), wt.len() as i32, &mut sz);
            st.items.push(TabItem { title, dirty, read_only, text_w: sz.cx });
        }
        st.selected = selected.min(st.items.len().saturating_sub(1));
        SelectObject(hdc, old);
        ReleaseDC(hwnd, hdc);
        drop(st);
        ensure_visible(view, hwnd);
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

fn ensure_visible(view: usize, hwnd: HWND) {
    let m = metrics();
    let rc = util::client_rect(hwnd);
    let mut st = app().views[view].tabs.borrow_mut();
    let avail = (rc.right - 2 * m.button).max(0);
    let mut x = 0;
    let mut sel = (0, 0);
    for (i, it) in st.items.iter().enumerate() {
        let wd = tab_width(&m, it);
        if i == st.selected {
            sel = (x, x + wd);
        }
        x += wd;
    }
    let total = x;
    if sel.0 - st.scroll < 0 {
        st.scroll = sel.0;
    } else if sel.1 - st.scroll > avail {
        st.scroll = sel.1 - avail;
    }
    st.scroll = st.scroll.clamp(0, (total - avail).max(0));
}

/// Rectangles (client coordinates) of every tab plus the two buttons.
fn layout(st: &TabState, rc: &RECT) -> (Vec<RECT>, RECT, RECT) {
    let m = metrics();
    let mut tabs = Vec::with_capacity(st.items.len());
    let mut x = -st.scroll;
    for it in &st.items {
        let wd = tab_width(&m, it);
        tabs.push(RECT { left: x, top: 0, right: x + wd, bottom: rc.bottom });
        x += wd;
    }
    let list = RECT { left: rc.right - m.button, top: 0, right: rc.right, bottom: rc.bottom };
    let new_left = x.min(list.left - m.button);
    let new_tab = RECT { left: new_left, top: 0, right: new_left + m.button, bottom: rc.bottom };
    (tabs, new_tab, list)
}

fn close_rect(m: &Metrics, tab: &RECT) -> RECT {
    let cy = (tab.bottom + tab.top) / 2;
    let right = tab.right - m.pad / 2;
    RECT { left: right - m.close, top: cy - m.close / 2, right, bottom: cy + m.close / 2 }
}

fn hit_test(st: &TabState, rc: &RECT, x: i32, y: i32) -> Hit {
    let m = metrics();
    let (tabs, new_tab, list) = layout(st, rc);
    if util::pt_in_rect(&list, x, y) {
        return Hit::List;
    }
    if util::pt_in_rect(&new_tab, x, y) {
        return Hit::NewTab;
    }
    if x >= new_tab.left {
        return Hit::None;
    }
    for (i, t) in tabs.iter().enumerate() {
        if util::pt_in_rect(t, x, y) {
            if util::pt_in_rect(&close_rect(&m, t), x, y) {
                return Hit::Close(i);
            }
            return Hit::Tab(i);
        }
    }
    Hit::None
}

unsafe fn fill(hdc: HDC, rc: &RECT, color: u32) {
    let b = CreateSolidBrush(color);
    FillRect(hdc, rc, b);
    DeleteObject(b);
}

unsafe fn line(hdc: HDC, x1: i32, y1: i32, x2: i32, y2: i32) {
    MoveToEx(hdc, x1, y1, std::ptr::null_mut());
    LineTo(hdc, x2, y2);
}

unsafe fn paint(hwnd: HWND, view: usize) {
    let a = app();
    let p = a.palette.get();
    let m = metrics();
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let wnd_dc = BeginPaint(hwnd, &mut ps);
    let rc = util::client_rect(hwnd);
    let hdc = CreateCompatibleDC(wnd_dc);
    let bmp = CreateCompatibleBitmap(wnd_dc, rc.right.max(1), rc.bottom.max(1));
    let old_bmp = SelectObject(hdc, bmp);
    let old_font = SelectObject(hdc, a.ui_font.get());
    SetBkMode(hdc, TRANSPARENT as _);

    fill(hdc, &rc, p.chrome);
    let st = a.views[view].tabs.borrow();
    let (tabs, new_tab, list) = layout(&st, &rc);
    let is_active_view = a.active_view.get() == view;
    let clip_right = new_tab.left;

    let glyph_pen = |color: u32| CreatePen(PS_SOLID as _, scale(1).max(1), color);

    for (i, (it, t)) in st.items.iter().zip(tabs.iter()).enumerate() {
        if t.right <= 0 || t.left >= clip_right {
            continue;
        }
        let selected = i == st.selected;
        let hot = matches!(st.hot, Hit::Tab(h) | Hit::Close(h) if h == i);
        if selected {
            fill(hdc, t, p.tab_active);
            let bar = RECT { left: t.left, top: 0, right: t.right, bottom: scale(2).max(2) };
            fill(hdc, &bar, if is_active_view { p.accent } else { p.text_dim });
        } else if hot {
            fill(hdc, t, p.chrome_hot);
        }
        let cr = close_rect(&m, t);
        let mut tr = RECT { left: t.left + m.pad, top: t.top, right: cr.left - m.gap / 2, bottom: t.bottom };
        SetTextColor(hdc, if it.read_only { p.text_dim } else if selected { p.text } else { p.text_dim });
        let wt: Vec<u16> = it.title.encode_utf16().collect();
        DrawTextW(hdc, wt.as_ptr(), wt.len() as i32, &mut tr, DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX);

        let close_hot = st.hot == Hit::Close(i);
        let cx = (cr.left + cr.right) / 2;
        let cy = (cr.top + cr.bottom) / 2;
        if it.dirty && !close_hot {
            // Unsaved changes: a dot where the close button would be.
            let r = scale(4);
            let b = CreateSolidBrush(if selected { p.accent } else { p.text_dim });
            let old_b = SelectObject(hdc, b);
            let old_p = SelectObject(hdc, GetStockObject(NULL_PEN));
            Ellipse(hdc, cx - r, cy - r, cx + r + 1, cy + r + 1);
            SelectObject(hdc, old_p);
            SelectObject(hdc, old_b);
            DeleteObject(b);
        } else if selected || hot {
            if close_hot {
                fill(hdc, &cr, if st.pressed == Hit::Close(i) { p.close_hot } else { p.chrome_pressed });
            }
            let pen = glyph_pen(if close_hot && st.pressed == Hit::Close(i) { 0xFFFFFF } else { p.text });
            let old_p = SelectObject(hdc, pen);
            let r = scale(4);
            line(hdc, cx - r, cy - r, cx + r + 1, cy + r + 1);
            line(hdc, cx + r, cy - r, cx - r - 1, cy + r + 1);
            SelectObject(hdc, old_p);
            DeleteObject(pen);
        }
        if !selected && i + 1 != st.selected && !hot {
            // Subtle separator between inactive tabs.
            let sep = RECT { left: t.right - 1, top: t.top + scale(8), right: t.right, bottom: t.bottom - scale(8) };
            fill(hdc, &sep, p.border);
        }
    }

    // "+" (new document) and "v" (document list) buttons.
    for (rect, hit) in [(new_tab, Hit::NewTab), (list, Hit::List)] {
        fill(hdc, &rect, if st.hot == hit { p.chrome_hot } else { p.chrome });
        let pen = glyph_pen(p.text);
        let old_p = SelectObject(hdc, pen);
        let cx = (rect.left + rect.right) / 2;
        let cy = (rect.top + rect.bottom) / 2;
        let r = scale(5);
        if hit == Hit::NewTab {
            line(hdc, cx - r, cy, cx + r + 1, cy);
            line(hdc, cx, cy - r, cx, cy + r + 1);
        } else {
            let r = scale(4);
            line(hdc, cx - r, cy - r / 2, cx, cy + r / 2);
            line(hdc, cx, cy + r / 2, cx + r + 1, cy - r / 2 - 1);
        }
        SelectObject(hdc, old_p);
        DeleteObject(pen);
    }
    drop(st);

    // Bottom edge: only below the unselected area so the selected tab merges
    // with the editor.
    BitBlt(wnd_dc, 0, 0, rc.right, rc.bottom, hdc, 0, 0, SRCCOPY);
    SelectObject(hdc, old_font);
    SelectObject(hdc, old_bmp);
    DeleteObject(bmp);
    DeleteDC(hdc);
    EndPaint(hwnd, &ps);
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        // The view index travels as the creation parameter so that messages
        // sent during creation (WM_SIZE) already see it.
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*(lp as *const CREATESTRUCTW)).lpCreateParams as isize);
    }
    let view = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize & 1;
    let a = app();
    let tabs = &a.views[view].tabs;
    let hit_at = |lp: LPARAM| {
        let rc = util::client_rect(hwnd);
        hit_test(&tabs.borrow(), &rc, x_lparam(lp), y_lparam(lp))
    };
    match msg {
        WM_PAINT => {
            paint(hwnd, view);
            0
        }
        WM_ERASEBKGND => 1,
        WM_SIZE => {
            ensure_visible(view, hwnd);
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        WM_MOUSEMOVE => {
            let hit = hit_at(lp);
            let mut st = tabs.borrow_mut();
            if !st.tracking {
                let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                TrackMouseEvent(&mut tme);
                st.tracking = true;
            }
            let mut reorder = None;
            if let (Some(from), Hit::Tab(to) | Hit::Close(to)) = (st.drag_from, hit) {
                if from != to && wp & 0x0001 != 0 {
                    reorder = Some((from, to));
                    st.drag_from = Some(to);
                }
            }
            if st.hot != hit {
                st.hot = hit;
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            drop(st);
            if let Some((from, to)) = reorder {
                a.on_tab_move(view, from, to);
            }
            0
        }
        WM_MOUSELEAVE => {
            let mut st = tabs.borrow_mut();
            st.tracking = false;
            st.hot = Hit::None;
            drop(st);
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        WM_LBUTTONDOWN => {
            let hit = hit_at(lp);
            {
                let mut st = tabs.borrow_mut();
                st.pressed = hit;
                st.drag_from = if let Hit::Tab(i) = hit { Some(i) } else { None };
            }
            SetCapture(hwnd);
            InvalidateRect(hwnd, std::ptr::null(), 0);
            if let Hit::Tab(i) = hit {
                a.on_tab_select(view, i);
            }
            0
        }
        WM_LBUTTONUP => {
            let hit = hit_at(lp);
            let pressed = {
                let mut st = tabs.borrow_mut();
                st.drag_from = None;
                std::mem::replace(&mut st.pressed, Hit::None)
            };
            ReleaseCapture();
            InvalidateRect(hwnd, std::ptr::null(), 0);
            if hit == pressed {
                match hit {
                    Hit::Close(i) => a.on_tab_close(view, i),
                    Hit::NewTab => a.on_tab_new(view),
                    Hit::List => {
                        let rc = util::client_rect(hwnd);
                        let mut pt = POINT { x: rc.right, y: rc.bottom };
                        ClientToScreen(hwnd, &mut pt);
                        a.on_tab_list(view, pt);
                    }
                    _ => {}
                }
            }
            0
        }
        WM_LBUTTONDBLCLK => {
            if hit_at(lp) == Hit::None {
                a.on_tab_new(view);
            }
            0
        }
        WM_MBUTTONUP => {
            if let Hit::Tab(i) | Hit::Close(i) = hit_at(lp) {
                a.on_tab_close(view, i);
            }
            0
        }
        WM_RBUTTONUP => {
            let hit = hit_at(lp);
            let mut pt = POINT { x: x_lparam(lp), y: y_lparam(lp) };
            ClientToScreen(hwnd, &mut pt);
            if let Hit::Tab(i) | Hit::Close(i) = hit {
                a.on_tab_select(view, i);
                a.on_tab_context(view, i, pt);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = (wp >> 16) as i16 as i32;
            let m = metrics();
            let rc = util::client_rect(hwnd);
            let mut st = tabs.borrow_mut();
            let total: i32 = st.items.iter().map(|it| tab_width(&m, it)).sum();
            let avail = (rc.right - 2 * m.button).max(0);
            st.scroll = (st.scroll - delta / 2).clamp(0, (total - avail).max(0));
            drop(st);
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
