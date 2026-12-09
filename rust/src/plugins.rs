//! Host for Notepad++ plugins.
//!
//! Plugins are ordinary Notepad++ plugin DLLs (`plugins\<Name>\<Name>.dll`).
//! The binary interface - exported functions, `NppData`, `FuncItem`,
//! notification codes and NPPM_* messages - is the one defined in
//! `PluginInterface.h` / `Notepad_plus_msgs.h`, so existing plugins load
//! unchanged. Loading happens after the first paint and does not delay
//! startup.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{BOOL, HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS};
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::app;
use crate::ids::nppm;
use crate::sci::SCNotification;
use crate::{menu, util};

pub const ID_PLUGINS_CMD: u32 = 22000;
pub const ID_PLUGINS_CMD_LIMIT: u32 = 22999;
pub const ID_PLUGINS_CMD_DYNAMIC: u32 = 23000;
pub const ID_PLUGINS_CMD_DYNAMIC_LIMIT: u32 = 24999;
const MARKER_PLUGINS: u32 = 1;
const MARKER_PLUGINS_LIMIT: u32 = 15;
const INDICATOR_PLUGINS: u32 = 9;
const INDICATOR_PLUGINS_LIMIT: u32 = 20;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NppData {
    pub npp: HWND,
    pub scintilla_main: HWND,
    pub scintilla_second: HWND,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ShortcutKey {
    pub is_ctrl: bool,
    pub is_alt: bool,
    pub is_shift: bool,
    pub key: u8,
}

#[repr(C)]
pub struct FuncItem {
    pub item_name: [u16; 64],
    pub func: Option<unsafe extern "C" fn()>,
    pub cmd_id: i32,
    pub init_to_check: bool,
    pub shortcut: *mut ShortcutKey,
}

type SetInfoFn = unsafe extern "C" fn(NppData);
type GetNameFn = unsafe extern "C" fn() -> *const u16;
type GetFuncsFn = unsafe extern "C" fn(*mut i32) -> *mut FuncItem;
type BeNotifiedFn = unsafe extern "C" fn(*mut SCNotification);
type MessageProcFn = unsafe extern "C" fn(u32, WPARAM, LPARAM) -> LRESULT;
type IsUnicodeFn = unsafe extern "C" fn() -> BOOL;

struct Plugin {
    /// File name of the module, e.g. "MyPlugin.dll".
    module_name: String,
    name: String,
    be_notified: BeNotifiedFn,
    message_proc: MessageProcFn,
    funcs: *mut FuncItem,
    count: usize,
}

impl Plugin {
    fn items(&self) -> &[FuncItem] {
        if self.funcs.is_null() || self.count == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(self.funcs, self.count) }
        }
    }
}

pub struct PluginHost {
    plugins: RefCell<Vec<Plugin>>,
    /// Flat copies of the callbacks, so notifications (which arrive for
    /// every keystroke) need neither a borrow nor an allocation.
    notify_fns: Cell<&'static [BeNotifiedFn]>,
    message_fns: Cell<&'static [MessageProcFn]>,
    failed: RefCell<Vec<String>>,
    next_cmd: Cell<u32>,
    next_dynamic_cmd: Cell<u32>,
    next_marker: Cell<u32>,
    next_indicator: Cell<u32>,
}

impl PluginHost {
    pub fn new() -> PluginHost {
        PluginHost {
            plugins: RefCell::new(Vec::new()),
            notify_fns: Cell::new(&[]),
            message_fns: Cell::new(&[]),
            failed: RefCell::new(Vec::new()),
            next_cmd: Cell::new(ID_PLUGINS_CMD),
            next_dynamic_cmd: Cell::new(ID_PLUGINS_CMD_DYNAMIC),
            next_marker: Cell::new(MARKER_PLUGINS),
            next_indicator: Cell::new(INDICATOR_PLUGINS),
        }
    }

    /// Forwards a Scintilla notification of one of the two editor views.
    #[inline]
    pub fn notify(&self, n: &SCNotification) {
        for f in self.notify_fns.get() {
            unsafe { f(n as *const SCNotification as *mut SCNotification) };
        }
    }

    /// Sends an NPPN_* notification. `id_from` is usually the buffer id.
    pub fn notify_simple(&self, code: u32, id_from: isize) {
        if self.notify_fns.get().is_empty() {
            return;
        }
        let a = app();
        let mut from = a.hwnd();
        if code == nppm::NPPN_DOCORDERCHANGED {
            // hwndFrom carries the new index of the document.
            let index = a.view().docs.borrow().iter().position(|d| *d as isize == id_from).unwrap_or(0);
            from = index as HWND;
        }
        let n = SCNotification::new(from, id_from as usize, code);
        self.notify(&n);
    }

    pub fn notify_read_only(&self, id: usize, read_only: bool) {
        if self.notify_fns.get().is_empty() {
            return;
        }
        let dirty = app().buf(id, |b| b.dirty).unwrap_or(false);
        let flags = if read_only { nppm::DOCSTATUS_READONLY } else { 0 } | if dirty { nppm::DOCSTATUS_BUFFERDIRTY } else { 0 };
        let n = SCNotification::new(id as HWND, flags as usize, nppm::NPPN_READONLYCHANGED);
        self.notify(&n);
    }

    /// Passes a window message on to every plugin's `messageProc`.
    #[inline]
    pub fn relay(&self, msg: u32, wp: WPARAM, lp: LPARAM) {
        for f in self.message_fns.get() {
            unsafe { f(msg, wp, lp) };
        }
    }

    /// Runs the plugin command with menu id `cmd`.
    pub fn run_command(&self, cmd: u32) {
        let func = {
            let plugins = self.plugins.borrow();
            plugins.iter().flat_map(|p| p.items()).find(|f| f.cmd_id as u32 == cmd).and_then(|f| f.func)
        };
        if let Some(f) = func {
            unsafe { f() };
        }
    }

    /// (command id, ctrl, alt, shift, virtual key) of every plugin command
    /// that asks for a shortcut.
    pub fn shortcuts(&self) -> Vec<(u32, bool, bool, bool, u8)> {
        let plugins = self.plugins.borrow();
        plugins
            .iter()
            .flat_map(|p| p.items())
            .filter(|f| !f.shortcut.is_null() && f.func.is_some())
            .map(|f| {
                let k = unsafe { *f.shortcut };
                (f.cmd_id as u32, k.is_ctrl, k.is_alt, k.is_shift, k.key)
            })
            .filter(|s| s.4 != 0)
            .collect()
    }

    pub fn shortcut_of(&self, cmd: u32) -> Option<ShortcutKey> {
        let plugins = self.plugins.borrow();
        plugins.iter().flat_map(|p| p.items()).find(|f| f.cmd_id as u32 == cmd && !f.shortcut.is_null()).map(|f| unsafe { *f.shortcut })
    }

    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.plugins.borrow().iter().map(|p| p.module_name.clone()).collect();
        v.extend(self.failed.borrow().iter().map(|f| format!("{f} (not loaded)")));
        v
    }

    /// NPPM_MSGTOPLUGIN.
    pub fn message_to_plugin(&self, dest_module: &str, wp: WPARAM, lp: LPARAM) -> bool {
        let target = self.plugins.borrow().iter().find(|p| p.module_name.eq_ignore_ascii_case(dest_module)).map(|p| p.message_proc);
        match target {
            Some(f) => {
                unsafe { f(nppm::NPPM_MSGTOPLUGIN, wp, lp) };
                true
            }
            None => false,
        }
    }

    fn allocate(counter: &Cell<u32>, limit: u32, count: u32) -> Option<u32> {
        let start = counter.get();
        if count == 0 || start + count - 1 > limit {
            return None;
        }
        counter.set(start + count);
        Some(start)
    }

    pub fn allocate_cmd_ids(&self, count: u32) -> Option<u32> {
        Self::allocate(&self.next_dynamic_cmd, ID_PLUGINS_CMD_DYNAMIC_LIMIT, count)
    }

    pub fn allocate_markers(&self, count: u32) -> Option<u32> {
        Self::allocate(&self.next_marker, MARKER_PLUGINS_LIMIT, count)
    }

    pub fn allocate_indicators(&self, count: u32) -> Option<u32> {
        Self::allocate(&self.next_indicator, INDICATOR_PLUGINS_LIMIT, count)
    }
}

/// True if the DLL is built for the architecture of this process.
fn machine_matches(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let expected: u16 = if cfg!(target_arch = "x86_64") {
        0x8664
    } else if cfg!(target_arch = "aarch64") {
        0xAA64
    } else {
        0x014C
    };
    let read = || -> std::io::Result<u16> {
        let mut f = std::fs::File::open(path)?;
        let mut dos = [0u8; 64];
        f.read_exact(&mut dos)?;
        if &dos[..2] != b"MZ" {
            return Ok(0);
        }
        let pe = u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]) as u64;
        f.seek(SeekFrom::Start(pe))?;
        let mut hdr = [0u8; 6];
        f.read_exact(&mut hdr)?;
        if &hdr[..4] != b"PE\0\0" {
            return Ok(0);
        }
        Ok(u16::from_le_bytes([hdr[4], hdr[5]]))
    };
    read().map(|m| m == expected).unwrap_or(false)
}

unsafe fn export<T: Copy>(module: HMODULE, name: &[u8]) -> Option<T> {
    debug_assert!(name.ends_with(&[0]));
    let p = GetProcAddress(module, name.as_ptr())?;
    Some(std::mem::transmute_copy::<unsafe extern "system" fn() -> isize, T>(&p))
}

fn load_one(dll: &Path, data: NppData) -> Result<Plugin, String> {
    let module_name = util::file_name_of(dll);
    if !machine_matches(dll) {
        return Err(format!("{module_name}: built for another processor architecture"));
    }
    let wpath = util::wide_path(dll);
    unsafe {
        let old_mode = SetErrorMode(SEM_FAILCRITICALERRORS);
        let module = LoadLibraryExW(wpath.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH);
        SetErrorMode(old_mode);
        if module.is_null() {
            return Err(format!("{module_name}: cannot be loaded (missing dependency?)"));
        }
        let exports = (|| {
            let is_unicode: IsUnicodeFn = export(module, b"isUnicode\0")?;
            let set_info: SetInfoFn = export(module, b"setInfo\0")?;
            let get_name: GetNameFn = export(module, b"getName\0")?;
            let be_notified: BeNotifiedFn = export(module, b"beNotified\0")?;
            let message_proc: MessageProcFn = export(module, b"messageProc\0")?;
            let get_funcs: GetFuncsFn = export(module, b"getFuncsArray\0")?;
            Some((is_unicode, set_info, get_name, be_notified, message_proc, get_funcs))
        })();
        let Some((is_unicode, set_info, get_name, be_notified, message_proc, get_funcs)) = exports else {
            FreeLibrary(module);
            return Err(format!("{module_name}: not a Notepad++ plugin (missing exports)"));
        };
        if is_unicode() == 0 {
            FreeLibrary(module);
            return Err(format!("{module_name}: ANSI plugins are not supported"));
        }
        set_info(data);
        let name_ptr = get_name();
        let name = if name_ptr.is_null() { module_name.clone() } else { util::from_wide_ptr(name_ptr) };
        let mut count = 0i32;
        let funcs = get_funcs(&mut count);
        if funcs.is_null() || count <= 0 {
            // The original program refuses plugins without commands too.
            return Err(format!("{module_name}: the plugin provides no command"));
        }
        Ok(Plugin { module_name, name, be_notified, message_proc, funcs, count: count as usize })
    }
}

fn plugin_dlls(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for e in rd.flatten() {
        let path = e.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        let dll = path.join(format!("{name}.dll"));
        if dll.is_file() {
            out.push(dll);
        }
    }
    out.sort();
    out
}

fn add_plugin_menu(plugin: &Plugin, position: u32) {
    unsafe {
        let sub = CreatePopupMenu();
        for item in plugin.items() {
            if item.func.is_none() {
                AppendMenuW(sub, MF_SEPARATOR, 0, std::ptr::null());
                continue;
            }
            let mut text = util::from_wide_buf(&item.item_name);
            if !item.shortcut.is_null() {
                let k = *item.shortcut;
                if k.key != 0 {
                    let mods = if k.is_ctrl { 1 } else { 0 } | if k.is_alt { 2 } else { 0 } | if k.is_shift { 4 } else { 0 };
                    text.push('\t');
                    text.push_str(&menu::shortcut_text(mods, k.key as u16));
                }
            }
            let wt = util::wide(&text);
            AppendMenuW(sub, MF_STRING | if item.init_to_check { MF_CHECKED } else { 0 }, item.cmd_id as usize, wt.as_ptr());
        }
        let title = util::wide(&plugin.name.replace('&', "&&"));
        InsertMenuW(menu::plugins_menu(), position, MF_BYPOSITION | MF_POPUP, sub as usize, title.as_ptr());
    }
}

/// Loads every plugin found in the plugin directories. Called once, after
/// the main window has been shown.
pub fn load_all() {
    let a = app();
    let host = &a.plugins;
    let mut dirs = vec![a.paths.plugins_dir()];
    let extra = a.settings.borrow().extra_plugins_dir.clone();
    if !extra.trim().is_empty() {
        dirs.push(PathBuf::from(extra.trim()));
    }
    let _ = std::fs::create_dir_all(a.paths.plugins_config_dir());
    let data = NppData { npp: a.hwnd(), scintilla_main: a.views[0].sci.get().hwnd, scintilla_second: a.views[1].sci.get().hwnd };

    let mut loaded = 0u32;
    for dll in dirs.iter().flat_map(|d| plugin_dlls(d)) {
        let name = util::file_name_of(&dll);
        if host.plugins.borrow().iter().any(|p| p.module_name.eq_ignore_ascii_case(&name)) {
            continue; // same plugin in two directories: first one wins
        }
        // No borrow is held while plugin code runs: plugins call back into
        // the window procedure from setInfo / getFuncsArray.
        match load_one(&dll, data) {
            Ok(plugin) => {
                // Command ids are assigned in load order.
                let first = host.next_cmd.get();
                if first + plugin.count as u32 - 1 > ID_PLUGINS_CMD_LIMIT {
                    host.failed.borrow_mut().push(format!("{name}: no command ids left"));
                    continue;
                }
                for (i, item) in unsafe { std::slice::from_raw_parts_mut(plugin.funcs, plugin.count) }.iter_mut().enumerate() {
                    item.cmd_id = (first + i as u32) as i32;
                }
                host.next_cmd.set(first + plugin.count as u32);
                add_plugin_menu(&plugin, loaded);
                loaded += 1;
                host.plugins.borrow_mut().push(plugin);
            }
            Err(e) => host.failed.borrow_mut().push(e),
        }
    }
    if loaded == 0 {
        return;
    }
    unsafe {
        InsertMenuW(menu::plugins_menu(), loaded, MF_BYPOSITION | MF_SEPARATOR, 0, std::ptr::null());
    }
    // Publish the callback tables (plugins are never unloaded).
    let notify: Vec<BeNotifiedFn> = host.plugins.borrow().iter().map(|p| p.be_notified).collect();
    host.notify_fns.set(Box::leak(notify.into_boxed_slice()));
    let message: Vec<MessageProcFn> = host.plugins.borrow().iter().map(|p| p.message_proc).collect();
    host.message_fns.set(Box::leak(message.into_boxed_slice()));

    // Plugin shortcuts take part in the accelerator table.
    unsafe {
        let old = a.accel.replace(menu::build_accelerators());
        if !old.is_null() {
            DestroyAcceleratorTable(old);
        }
        DrawMenuBar(a.hwnd());
    }
    // Plugins register their toolbar icons on this notification; there is
    // no toolbar, but some plugins also finish their initialisation here.
    host.notify_simple(nppm::NPPN_TBMODIFICATION, 0);
}
