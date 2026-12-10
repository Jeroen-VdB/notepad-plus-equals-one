//! Build script.
//!
//! 1. Compiles the unmodified Scintilla, Lexilla and Boost.Regex C++ sources of
//!    this repository into one static library that gets linked into the
//!    executable (same layout as the original GCC build of Notepad++).
//! 2. Generates Rust constants from the C headers that define the public
//!    plugin/message interface, so the Rust side can never drift from them.
//! 3. Compiles the Windows resources (icon, manifest, dialogs).

use std::collections::HashMap;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo = manifest_dir.parent().unwrap().to_path_buf();
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    generate_constants(&repo, &out_dir);

    if target_os != "windows" {
        // Only the platform independent modules (and their unit tests) build
        // on other hosts; the application itself is Windows only.
        return;
    }

    build_native(&repo, &target_env);
    build_resources(&manifest_dir);
}

// ---------------------------------------------------------------------------
// Native libraries
// ---------------------------------------------------------------------------

fn cxx_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "cxx"))
        .collect();
    v.sort();
    v
}

fn build_native(repo: &Path, target_env: &str) {
    println!("cargo:rerun-if-env-changed=NPP_NATIVE_LIB_DIR");
    let sci = repo.join("scintilla");
    let lex = repo.join("lexilla");
    let boost = repo.join("boostregex");
    for d in [&sci, &lex, &boost] {
        println!("cargo:rerun-if-changed={}", d.display());
    }

    // A prebuilt copy of the native library can be supplied to skip the
    // (slow) C++ compilation, e.g. for CI caches or extra work trees.
    if let Ok(dir) = env::var("NPP_NATIVE_LIB_DIR") {
        println!("cargo:rustc-link-search=native={dir}");
        println!("cargo:rustc-link-lib=static=nppnative");
    } else {
        let mut b = cc::Build::new();
        b.cpp(true)
            .std("c++17")
            .warnings(false)
            .define("NDEBUG", None)
            .define("UNICODE", None)
            .define("_UNICODE", None)
            .define("NOMINMAX", None)
            .define("SCI_OWNREGEX", None)
            .define("BOOST_REGEX_STANDALONE", None)
            .define("_CRT_SECURE_NO_DEPRECATE", "1")
            .include(sci.join("include"))
            .include(sci.join("src"))
            .include(sci.join("win32"))
            .include(lex.join("include"))
            .include(lex.join("lexlib"))
            .include(&boost);
        if target_env == "msvc" {
            b.flag("/EHsc").flag("/utf-8");
        } else {
            b.cpp_link_stdlib(None);
        }

        b.files(cxx_files(&sci.join("src")));
        for f in ["HanjaDic", "PlatWin", "ListBox", "SurfaceGDI", "SurfaceD2D", "ScintillaWin"] {
            b.file(sci.join("win32").join(format!("{f}.cxx")));
        }
        b.files(cxx_files(&boost));
        b.file(lex.join("src").join("Lexilla.cxx"));
        b.files(cxx_files(&lex.join("lexlib")));
        b.files(cxx_files(&lex.join("lexers")));
        b.compile("nppnative");
    }

    if target_env != "msvc" {
        // Link the C++ runtime statically so the executable has no MinGW
        // runtime DLL dependencies.
        println!("cargo:rustc-link-arg=-static");
        println!("cargo:rustc-link-lib=static=stdc++");
    }
    for lib in [
        "gdi32", "user32", "imm32", "ole32", "uuid", "oleaut32", "advapi32", "msimg32", "comctl32",
        "uxtheme", "dwmapi", "shell32", "comdlg32", "shlwapi", "version",
    ] {
        println!("cargo:rustc-link-lib={lib}");
    }
}

fn build_resources(manifest_dir: &Path) {
    let res = manifest_dir.join("res");
    println!("cargo:rerun-if-changed={}", res.display());
    embed_resource::compile(res.join("app.rc"), embed_resource::NONE)
        .manifest_required()
        .expect("resource compilation failed");
}

// ---------------------------------------------------------------------------
// Constants generated from the C headers
// ---------------------------------------------------------------------------

fn generate_constants(repo: &Path, out_dir: &Path) {
    let jobs: [(&str, &[&str]); 3] = [
        ("sci_consts.rs", &["scintilla/include/Scintilla.h", "lexilla/include/SciLexer.h"]),
        ("nppm_consts.rs", &["PowerEditor/src/MISC/PluginsManager/Notepad_plus_msgs.h"]),
        ("idm_consts.rs", &["PowerEditor/src/menuCmdID.h"]),
    ];
    for (out_name, headers) in jobs {
        let mut known: HashMap<String, i64> = HashMap::new();
        known.insert("WM_USER".into(), 0x400);
        let mut out = String::from("// Generated by build.rs from the C headers. Do not edit.\n");
        for h in headers {
            let path = repo.join(h);
            println!("cargo:rerun-if-changed={}", path.display());
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
            for line in text.lines() {
                let Some((name, expr)) = parse_define(line) else { continue };
                if known.contains_key(name) {
                    continue;
                }
                let Some(value) = eval(expr, &known) else { continue };
                known.insert(name.to_string(), value);
                if (0..=u32::MAX as i64).contains(&value) {
                    let _ = writeln!(out, "pub const {name}: u32 = {value};");
                } else if (i32::MIN as i64..0).contains(&value) {
                    let _ = writeln!(out, "pub const {name}: i32 = {value};");
                }
            }
        }
        fs::write(out_dir.join(out_name), out).unwrap();
    }

    // The version reported to plugins is the one of the sources in this
    // repository (plugins use it to decide which messages are available).
    let res = repo.join("PowerEditor/src/resource.h");
    println!("cargo:rerun-if-changed={}", res.display());
    let text = fs::read_to_string(&res).unwrap_or_default();
    let digits: Vec<u32> = text
        .lines()
        .find_map(|l| l.trim_start().strip_prefix("#define VERSION_DIGITALVALUE"))
        .map(|v| v.split(',').filter_map(|d| d.trim().parse().ok()).collect())
        .unwrap_or_default();
    let d = |i: usize| digits.get(i).copied().unwrap_or(0);
    let version = format!(
        "pub const NPP_VERSION: [u32; 4] = [{}, {}, {}, {}];\n",
        d(0),
        d(1),
        d(2),
        d(3)
    );
    fs::write(out_dir.join("version.rs"), version).unwrap();
}

/// Splits `#define NAME value // comment` into (NAME, value).
fn parse_define(line: &str) -> Option<(&str, &str)> {
    let rest = line.trim_start().strip_prefix("#define")?;
    let rest = rest.trim_start();
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))?;
    let (name, mut value) = rest.split_at(end);
    if value.starts_with('(') {
        return None; // function-like macro
    }
    if let Some(i) = value.find("//") {
        value = &value[..i];
    }
    if let Some(i) = value.find("/*") {
        value = &value[..i];
    }
    let value = value.trim();
    if name.is_empty() || value.is_empty() {
        return None;
    }
    Some((name, value))
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(i64),
    Op(char),
    Shl,
}

fn tokenize(s: &str, known: &HashMap<String, i64>) -> Option<Vec<Tok>> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i] as char;
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric()) {
                i += 1;
            }
            let lit = s[start..i].trim_end_matches(['u', 'U', 'l', 'L']);
            let v = if let Some(h) = lit.strip_prefix("0x").or_else(|| lit.strip_prefix("0X")) {
                i64::from_str_radix(h, 16).ok()?
            } else {
                lit.parse().ok()?
            };
            out.push(Tok::Num(v));
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push(Tok::Num(*known.get(&s[start..i])?));
        } else if c == '<' && b.get(i + 1) == Some(&b'<') {
            out.push(Tok::Shl);
            i += 2;
        } else if "+-|()*".contains(c) {
            out.push(Tok::Op(c));
            i += 1;
        } else {
            return None;
        }
    }
    Some(out)
}

fn eval(expr: &str, known: &HashMap<String, i64>) -> Option<i64> {
    let toks = tokenize(expr, known)?;
    let mut pos = 0;
    let v = eval_or(&toks, &mut pos)?;
    (pos == toks.len()).then_some(v)
}

fn eval_or(t: &[Tok], p: &mut usize) -> Option<i64> {
    let mut v = eval_shift(t, p)?;
    while t.get(*p) == Some(&Tok::Op('|')) {
        *p += 1;
        v |= eval_shift(t, p)?;
    }
    Some(v)
}

fn eval_shift(t: &[Tok], p: &mut usize) -> Option<i64> {
    let mut v = eval_add(t, p)?;
    while t.get(*p) == Some(&Tok::Shl) {
        *p += 1;
        v <<= eval_add(t, p)?;
    }
    Some(v)
}

fn eval_add(t: &[Tok], p: &mut usize) -> Option<i64> {
    let mut v = eval_mul(t, p)?;
    loop {
        match t.get(*p) {
            Some(Tok::Op('+')) => {
                *p += 1;
                v += eval_mul(t, p)?;
            }
            Some(Tok::Op('-')) => {
                *p += 1;
                v -= eval_mul(t, p)?;
            }
            _ => return Some(v),
        }
    }
}

fn eval_mul(t: &[Tok], p: &mut usize) -> Option<i64> {
    let mut v = eval_unary(t, p)?;
    while t.get(*p) == Some(&Tok::Op('*')) {
        *p += 1;
        v *= eval_unary(t, p)?;
    }
    Some(v)
}

fn eval_unary(t: &[Tok], p: &mut usize) -> Option<i64> {
    match t.get(*p)? {
        Tok::Num(n) => {
            *p += 1;
            Some(*n)
        }
        Tok::Op('-') => {
            *p += 1;
            Some(-eval_unary(t, p)?)
        }
        Tok::Op('(') => {
            *p += 1;
            let v = eval_or(t, p)?;
            if t.get(*p) != Some(&Tok::Op(')')) {
                return None;
            }
            *p += 1;
            Some(v)
        }
        _ => None,
    }
}
