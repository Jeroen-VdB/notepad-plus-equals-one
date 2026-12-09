# Rust port

This folder contains a rewrite of the application shell (`PowerEditor`) in
Rust. The goals are fast startup, low overhead while editing, binary
compatibility with existing Notepad++ plugins, and a flatter, more modern look.

The editing component is not rewritten: Scintilla, Lexilla and Boost.Regex are
compiled unmodified from `../scintilla`, `../lexilla` and `../boostregex` and
linked statically. Existing plugins talk to real Scintilla windows, so this is
what keeps them working, and it keeps all lexers and the regex engine identical
to the original.

The C++ sources in `../PowerEditor` are left in place. The port reads the same
`langs.model.xml`, `stylers.model.xml` and theme files.

## Building

Requirements: Rust (stable) and a C++17 compiler for the target.

Cross-compiling from Linux with MinGW-w64 (the configuration this port was
developed and tested with):

```sh
rustup target add x86_64-pc-windows-gnu
sudo apt-get install mingw-w64
cd rust
./package.sh          # release build + runnable folder in rust/dist
```

`cargo build --target x86_64-pc-windows-gnu` gives a debug build. The first
build compiles Scintilla and Lexilla (about a minute); set
`NPP_NATIVE_LIB_DIR` to a folder containing a prebuilt `libnppnative.a` to
skip that step.

`build.rs` also has an MSVC code path (`x86_64-pc-windows-msvc`), but it has
not been built or tested.

The executable expects `langs.model.xml` and `stylers.model.xml` next to it
(`package.sh` copies them). Settings are stored in
`%APPDATA%\NotepadPlusEqualsOne`, or next to the executable when a
`doLocalConf.xml` file exists there, so an installed Notepad++ is not touched.

## Tests

```sh
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine cargo test --target x86_64-pc-windows-gnu
```

`tests/plugin/NppAbiTest.cpp` is a plugin compiled against the unmodified
Notepad++ plugin headers. It exercises the exports, `NppData`, `FuncItem`,
shortcuts, notifications, about thirty `NPPM_*` messages, direct Scintilla
access and a docked panel, and writes its findings to
`plugins\Config\NppAbiTest.log`. Build instructions are at the top of the file.

## Startup

What the port does to start quickly:

- the XML configuration (languages, styles) is parsed on a worker thread while
  the window is created;
- session tabs are restored lazily, a file is read when its tab is first shown;
- plugins and the second view are loaded after the first paint;
- menu state is computed when a menu opens, not on every caret move;
- there is no toolbar, image list or localisation file to load;
- release builds use LTO and `panic = "abort"`.

`-startupTrace` writes the timings of each phase to `startup-trace.log` in the
settings folder and `-quitAfterStart` exits once startup is complete.

Measured with the release build under Wine 9 (not on Windows): about 100 ms
from process start to "startup complete" with a small file and one plugin, and
about 155 ms with a 14 MB / 200,000 line C++ file. No comparison against the
C++ build was measured in the same environment.

## Plugins

Plugins are loaded from `plugins\<Name>\<Name>.dll` like in the original
(64-bit plugins for the 64-bit build). The host implements:

- the exports `isUnicode`, `setInfo`, `getName`, `getFuncsArray`,
  `beNotified`, `messageProc`;
- command ids, menu ids (`IDM_*`), `LangType` values, the marker and
  indicator ranges and the `NPPM_*`/`NPPN_*` numbers, all generated from the
  C++ headers at build time;
- the Scintilla notifications and the `NPPN_*` notifications for the document
  life cycle (open, close, save, activate, language/read-only changes, ready,
  shutdown, ...);
- docking (`NPPM_DMMREGASDCKDLG`, show/hide, `DMN_CLOSE`/`DMN_DOCK`
  notifications) with panels docked left, right, top or bottom.

Limits: docked panels cannot be floated or dragged to another side and their
layout is not persisted; toolbar icons are accepted and ignored (there is no
toolbar); messages about features that do not exist here (document list,
user defined languages, native language files) return neutral values. Plugins
that subclass internal windows of the original program or depend on its
exact dialog resources will not work.

## What is ported

Multi-tab editing in two views (move/clone), syntax highlighting and folding
for the built-in languages, themes, light and dark mode (follows Windows by
default), encodings (ANSI code pages, UTF-8, UTF-16) and EOL conversion,
sessions including unsaved documents (periodic snapshots), recent files,
single-instance file forwarding, file change detection, find / replace /
find in files / mark / incremental search with a results panel, bookmarks,
line operations, case conversion, comment toggling, hide lines, change
history, smart highlighting, brace matching, word completion, clickable
links, macros (record, play, run multiple times), the Run dialog, hashes
(MD5, SHA-1, SHA-256, SHA-512), full screen and post-it mode, column mode and
multi-editing, drag and drop, command line options (`-n`, `-c`, `-l`,
`-multiInst`, `-nosession`, `-noPlugin`, `-ro`).

## What is not ported

Toolbar, user defined languages, function list, document map, document list,
project panels and folder as workspace, shortcut mapper (shortcuts are fixed),
style configurator dialog (themes are selected from the menu), printing,
localisation, auto-completion from API files and function call tips, the
column editor, saved macros, plugin admin, auto-update, encoding detection
by uchardet (BOM and UTF-8 validation only, otherwise the ANSI code page),
cloud settings, floating docked panels.

## Test status

Everything above was exercised under Wine 9 with the MinGW build: unit tests,
interactive runs driven by simulated input, and the ABI test plugin. Nothing
was run on real Windows. Two things in particular could not be checked under
Wine and need a look on Windows: DirectWrite rendering (on by default as in
the original; can be turned off in Preferences) and the dark-mode theming of
menus and standard controls, which relies on Windows 10/11 theme APIs that
Wine does not implement.
