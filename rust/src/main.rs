//! Notepad++ shell written in Rust.
//!
//! The editing component (Scintilla + Lexilla) is the unmodified C++ code of
//! this repository, linked statically. Everything around it - window, tabs,
//! documents, search, sessions, plugin host - lives in this crate.

#![windows_subsystem = "windows"]
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

mod app;
mod buffer;
mod commands;
mod config;
mod dialogs;
mod docking;
mod docs;
mod editor;
mod encoding;
mod find;
mod ids;
mod instance;
mod langs;
mod langs_table;
mod menu;
mod nppmsg;
mod plugins;
mod sci;
mod session;
mod statusbar;
mod stylers;
mod tabbar;
mod theme;
mod util;

use std::path::PathBuf;

use windows_sys::Win32::System::Environment::GetCommandLineW;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Ole::OleInitialize;

/// Parses the command line. The switches are those of the original program
/// (unknown ones are ignored), plus two used for measuring startup.
fn parse_cmdline() -> app::CmdLine {
    let mut cmd = app::CmdLine::default();
    let raw = unsafe { util::from_wide_ptr(GetCommandLineW()) };
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        let lower = text.to_ascii_lowercase();
        if !text.starts_with('-') || text.len() < 2 {
            cmd.files.push(PathBuf::from(&arg));
            continue;
        }
        match lower.as_str() {
            "-multiinst" => cmd.multi_instance = true,
            "-nosession" => cmd.no_session = true,
            "-noplugin" => cmd.no_plugin = true,
            "-ro" => cmd.read_only = true,
            "-startuptrace" => cmd.trace_startup = true,
            "-quitafterstart" => cmd.quit_after_start = true,
            "--" => {
                cmd.files.extend(args.by_ref().map(PathBuf::from));
            }
            _ => {
                let value = &text[2..];
                match lower.as_bytes()[1] {
                    b'n' if value.parse::<isize>().is_ok() => cmd.line = value.parse().ok(),
                    b'c' if value.parse::<isize>().is_ok() => cmd.column = value.parse().ok(),
                    b'l' if !value.is_empty() && langs::lang_from_name(value).is_some() => cmd.lang = Some(value.to_string()),
                    _ => {}
                }
            }
        }
    }
    // The part after the program name, for "Command Line Arguments...".
    let rest = if let Some(stripped) = raw.strip_prefix('"') {
        stripped.split_once('"').map(|(_, r)| r).unwrap_or("")
    } else {
        raw.split_once(' ').map(|(_, r)| r).unwrap_or("")
    };
    cmd.raw = rest.trim().to_string();
    cmd
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let text = format!("{info}\r\n");
        eprint!("{text}");
        if let Some(a) = app::try_app() {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(a.paths.conf_dir.join("crash.log")) {
                let _ = f.write_all(text.as_bytes());
            }
        }
    }));
    let cmd = parse_cmdline();
    let code = unsafe {
        // Scintilla registers its windows as OLE drop targets.
        OleInitialize(std::ptr::null());
        app::run(GetModuleHandleW(std::ptr::null()), cmd)
    };
    std::process::exit(code);
}
