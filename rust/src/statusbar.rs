//! Custom drawn status bar with the six sections of the plugin interface
//! (STATUSBAR_DOC_TYPE .. STATUSBAR_TYPING_MODE). The language, line ending
//! and encoding sections are clickable.

use std::cell::RefCell;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::app;
use crate::util::{self, w, x_lparam, y_lparam};

const CLASS_NAME: *const u16 = w!("NppStatusBar");

pub const PART_DOC_TYPE: usize = 0;
pub const PART_DOC_SIZE: usize = 1;
pub const PART_CUR_POS: usize = 2;
pub const PART_EOL: usize = 3;
pub const PART_ENCODING: usize = 4;
pub const PART_TYPING_MODE: usize = 5;
pub const PART_COUNT: usize = 6;

#[derive(Default)]
pub struct StatusState {
    texts: [String; PART_COUNT],
    rects: [RECT_; PART_COUNT],
    hot: Option<usize>,
    tracking: bool,
}

#[derive(Clone, Copy, Default)]
struct RECT_ {
    left: i32,
    right: i32,
}

thread_local! {
    static STATE: RefCell<StatusState> = RefCell::new(StatusState::default());
}

fn scale(v: i32) -> i32 {
    v * app().dpi.get() as i32 / 96
}

pub fn bar_height() -> i32 {
    scale(24)
}

pub fn register(hinst: windows_sys::Win32::Foundation::HINSTANCE) {
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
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

pub fn create(parent: HWND) -> HWND {
    unsafe { CreateWindowExW(0, CLASS_NAME, w!(""), WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS, 0, 0, 0, 0, parent, std::ptr::null_mut(), app().hinst, std::ptr::null()) }
}

/// Sets the text of one section; repaints only when it changed.
pub fn set_text(part: usize, text: &str) {
    if part >= PART_COUNT {
        return;
    }
    let changed = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.texts[part] != text {
            s.texts[part] = text.to_string();
            true
        } else {
            false
        }
    });
    if changed {
        let hwnd = app().status.get();
        if !hwnd.is_null() {
            unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
        }
    }
}

fn clickable(part: usize) -> bool {
    matches!(part, PART_DOC_TYPE | PART_EOL | PART_ENCODING | PART_TYPING_MODE | PART_CUR_POS)
}

unsafe fn paint(hwnd: HWND) {
    let a = app();
    let p = a.palette.get();
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let wnd_dc = BeginPaint(hwnd, &mut ps);
    let rc = util::client_rect(hwnd);
    let hdc = CreateCompatibleDC(wnd_dc);
    let bmp = CreateCompatibleBitmap(wnd_dc, rc.right.max(1), rc.bottom.max(1));
    let old_bmp = SelectObject(hdc, bmp);
    let old_font = SelectObject(hdc, a.ui_font.get());
    SetBkMode(hdc, TRANSPARENT as _);

    let fill = |r: &RECT, c: u32| {
        let b = CreateSolidBrush(c);
        FillRect(hdc, r, b);
        DeleteObject(b);
    };
    fill(&rc, p.chrome);
    fill(&RECT { left: 0, top: 0, right: rc.right, bottom: 1 }, p.border);

    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let pad = scale(12);
        // Sections 1..5 are right aligned, the document type takes the rest.
        let mut right = rc.right - scale(4);
        for part in (1..PART_COUNT).rev() {
            let wt: Vec<u16> = s.texts[part].encode_utf16().collect();
            let mut sz = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(hdc, wt.as_ptr(), wt.len() as i32, &mut sz);
            let width = if wt.is_empty() { 0 } else { sz.cx + 2 * pad };
            s.rects[part] = RECT_ { left: right - width, right };
            right -= width;
        }
        s.rects[PART_DOC_TYPE] = RECT_ { left: 0, right: right.max(0) };
        for part in 0..PART_COUNT {
            let r = s.rects[part];
            if r.right <= r.left {
                continue;
            }
            let mut tr = RECT { left: r.left, top: 1, right: r.right, bottom: rc.bottom };
            if s.hot == Some(part) && clickable(part) {
                fill(&tr, p.chrome_hot);
            }
            tr.left += pad;
            tr.right -= pad.min((tr.right - tr.left) / 2);
            SetTextColor(hdc, p.text_dim);
            let wt: Vec<u16> = s.texts[part].encode_utf16().collect();
            DrawTextW(hdc, wt.as_ptr(), wt.len() as i32, &mut tr, DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX);
        }
    });

    BitBlt(wnd_dc, 0, 0, rc.right, rc.bottom, hdc, 0, 0, SRCCOPY);
    SelectObject(hdc, old_font);
    SelectObject(hdc, old_bmp);
    DeleteObject(bmp);
    DeleteDC(hdc);
    EndPaint(hwnd, &ps);
}

fn part_at(x: i32) -> Option<usize> {
    STATE.with(|s| {
        let s = s.borrow();
        (0..PART_COUNT).find(|&i| x >= s.rects[i].left && x < s.rects[i].right && !s.texts[i].is_empty())
    })
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEMOVE => {
            let hot = part_at(x_lparam(lp));
            let changed = STATE.with(|s| {
                let mut s = s.borrow_mut();
                if !s.tracking {
                    let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                    TrackMouseEvent(&mut tme);
                    s.tracking = true;
                }
                let c = s.hot != hot;
                s.hot = hot;
                c
            });
            if changed {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_MOUSELEAVE => {
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.hot = None;
                s.tracking = false;
            });
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            if let Some(part) = part_at(x_lparam(lp)) {
                let left = STATE.with(|s| s.borrow().rects[part].left);
                let mut pt = POINT { x: left, y: 0 };
                ClientToScreen(hwnd, &mut pt);
                let _ = y_lparam(lp);
                app().on_status_click(part, pt);
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
