//! Languages: the langs.xml model (extensions, keywords, comment markers),
//! language detection and the lexer / style setup of a Scintilla view.

use std::collections::HashMap;
use std::path::Path;

pub use crate::langs_table::*;
use crate::sci::{self, Sci};
use crate::stylers::{self, Style, Stylers, KW_INSTR, KW_INSTR2, KW_SUBSTYLE1, KW_TYPE, KW_TYPE2, NB_LIST};

#[derive(Default, Clone)]
pub struct LangDef {
    pub comment_line: String,
    pub comment_start: String,
    pub comment_end: String,
    pub keywords: [String; NB_LIST],
}

pub struct Langs {
    /// Indexed by `LangType`.
    pub defs: Vec<LangDef>,
    /// Lower case extension (without dot) -> LangType.
    ext_map: HashMap<String, u32>,
}

impl Default for Langs {
    fn default() -> Self {
        Langs { defs: vec![LangDef::default(); LANGS.len()], ext_map: HashMap::new() }
    }
}

pub fn lang_from_name(name: &str) -> Option<u32> {
    LANGS.iter().position(|l| l.name == name).map(|i| i as u32)
}

pub fn lang_from_menu_id(id: u32) -> Option<u32> {
    if id == 0 {
        return None;
    }
    LANGS.iter().position(|l| l.menu_id == id).map(|i| i as u32)
}

pub fn info(lang: u32) -> &'static LangInfo {
    LANGS.get(lang as usize).unwrap_or(&LANGS[0])
}

impl Langs {
    pub fn load(path: &Path) -> Langs {
        match std::fs::read_to_string(path) {
            Ok(text) => Langs::parse(&text),
            Err(_) => Langs::default(),
        }
    }

    pub fn parse(text: &str) -> Langs {
        let mut out = Langs::default();
        let Ok(doc) = roxmltree::Document::parse(text) else { return out };
        for n in doc.descendants().filter(|n| n.has_tag_name("Language")) {
            let Some(lang) = n.attribute("name").and_then(lang_from_name) else { continue };
            for ext in n.attribute("ext").unwrap_or("").split_ascii_whitespace() {
                out.ext_map.entry(ext.to_ascii_lowercase()).or_insert(lang);
            }
            let def = &mut out.defs[lang as usize];
            def.comment_line = n.attribute("commentLine").unwrap_or("").to_string();
            def.comment_start = n.attribute("commentStart").unwrap_or("").to_string();
            def.comment_end = n.attribute("commentEnd").unwrap_or("").to_string();
            for k in n.children().filter(|c| c.has_tag_name("Keywords")) {
                if let Some(idx) = k.attribute("name").and_then(stylers::kw_class_from_name) {
                    def.keywords[idx] = k.text().unwrap_or("").trim().to_string();
                }
            }
        }
        out
    }

    /// Adds the user defined extensions stored in stylers.xml.
    pub fn add_user_extensions(&mut self, stylers: &Stylers) {
        for (name, ls) in &stylers.lexers {
            if ls.ext.is_empty() {
                continue;
            }
            if let Some(lang) = lang_from_name(name) {
                for ext in ls.ext.split_ascii_whitespace() {
                    self.ext_map.insert(ext.to_ascii_lowercase(), lang);
                }
            }
        }
    }

    pub fn lang_from_ext(&self, ext: &str) -> Option<u32> {
        self.ext_map.get(&ext.to_ascii_lowercase()).copied()
    }

    /// Detects the language from the file name, falling back to the first
    /// bytes of the content (shebang, XML/HTML/PHP prologs).
    pub fn detect(&self, path: Option<&Path>, head: &[u8]) -> u32 {
        if let Some(p) = path {
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let by_name = match name.as_str() {
                "makefile" | "Makefile" | "GNUmakefile" => Some(L_MAKEFILE),
                "CMakeLists.txt" => Some(L_CMAKE),
                "SConstruct" | "SConscript" | "wscript" => Some(L_PYTHON),
                "Rakefile" | "Vagrantfile" | "Gemfile" => Some(L_RUBY),
                "crontab" | "PKGBUILD" | "APKBUILD" => Some(L_BASH),
                _ => None,
            };
            if let Some(l) = by_name {
                return l;
            }
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                if let Some(l) = self.lang_from_ext(ext) {
                    return l;
                }
            }
        }
        detect_from_content(head)
    }

    /// Effective keyword list: the user's additions from stylers.xml followed
    /// by the defaults of langs.xml.
    fn keywords(&self, stylers: &Stylers, lang: u32, class: usize) -> String {
        let mut out = String::new();
        if let Some(ls) = stylers.lexers.get(info(lang).name) {
            for st in ls.styles.iter().filter(|s| s.keyword_class == Some(class)) {
                if !st.keywords.is_empty() {
                    out.push_str(&st.keywords);
                    out.push(' ');
                }
            }
        }
        if let Some(def) = self.defs.get(lang as usize) {
            out.push_str(&def.keywords[class]);
        }
        out
    }
}

fn detect_from_content(head: &[u8]) -> u32 {
    let head = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    let first_line = head.split(|&b| b == b'\n' || b == b'\r').next().unwrap_or(&[]);
    let line = String::from_utf8_lossy(&first_line[..first_line.len().min(200)]);
    let line = line.trim_start();
    if let Some(rest) = line.strip_prefix("#!") {
        let interp = rest.rsplit('/').next().unwrap_or("");
        let mut words = interp.split_ascii_whitespace();
        let mut prog = words.next().unwrap_or("");
        if prog == "env" {
            prog = words.next().unwrap_or("");
        }
        let prog = prog.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        return match prog {
            "sh" | "bash" | "zsh" | "ksh" | "dash" | "ash" => L_BASH,
            "python" => L_PYTHON,
            "perl" => L_PERL,
            "ruby" => L_RUBY,
            "php" => L_PHP,
            "node" | "nodejs" => L_JAVASCRIPT,
            "lua" => L_LUA,
            "tclsh" | "wish" => L_TCL,
            _ => L_TEXT,
        };
    }
    let lower = line.to_ascii_lowercase();
    if lower.starts_with("<?xml") {
        L_XML
    } else if lower.starts_with("<?php") {
        L_PHP
    } else if lower.starts_with("<!doctype html") || lower.starts_with("<html") {
        L_HTML
    } else {
        L_TEXT
    }
}

// ---------------------------------------------------------------------------
// Applying styles and lexers
// ---------------------------------------------------------------------------

/// The fixed-width UI font used when the theme still asks for the historic
/// default ("Courier New").
const MODERN_MONO_FONT: &str = "Consolas";

pub fn apply_style(sci: &Sci, st: &Style) {
    if st.id < 0 {
        return;
    }
    let id = st.id as usize;
    if let Some(fg) = st.fg {
        sci.call(sci::SCI_STYLESETFORE, id, fg as isize);
    }
    if let Some(bg) = st.bg {
        sci.call(sci::SCI_STYLESETBACK, id, bg as isize);
    }
    if !st.font_name.is_empty() {
        let name = if st.font_name == "Courier New" { MODERN_MONO_FONT } else { &st.font_name };
        sci.call_str(sci::SCI_STYLESETFONT, id, name);
    }
    if let Some(fs) = st.font_style {
        sci.call(sci::SCI_STYLESETBOLD, id, (fs & stylers::FONTSTYLE_BOLD != 0) as isize);
        sci.call(sci::SCI_STYLESETITALIC, id, (fs & stylers::FONTSTYLE_ITALIC != 0) as isize);
        sci.call(sci::SCI_STYLESETUNDERLINE, id, (fs & stylers::FONTSTYLE_UNDERLINE != 0) as isize);
    }
    if st.font_size > 0 {
        sci.call(sci::SCI_STYLESETSIZE, id, st.font_size as isize);
    }
}

fn apply_lexer_styles(sci: &Sci, stylers: &Stylers, lang: u32) {
    if let Some(ls) = stylers.lexers.get(info(lang).name) {
        for st in &ls.styles {
            apply_style(sci, st);
        }
    }
}

/// View level setup: all style definitions for `lang`. Must be repeated when
/// another document language becomes visible in the view.
pub fn apply_styles(sci: &Sci, stylers: &Stylers, lang: u32) {
    let mut def = stylers.default_style();
    if def.fg.is_none() {
        def.fg = Some(0);
    }
    if def.bg.is_none() {
        def.bg = Some(0xFFFFFF);
    }
    if lang == L_ASCII {
        def.font_name = "Lucida Console".into();
        if let Some(d) = stylers.lexers.get("nfo").and_then(|l| l.styles.iter().find(|s| s.name == "DEFAULT")) {
            def.fg = d.fg.or(def.fg);
            def.bg = d.bg.or(def.bg);
            if !d.font_name.is_empty() {
                def.font_name = d.font_name.clone();
            }
        }
    }
    apply_style(sci, &def);
    sci.call(sci::SCI_STYLECLEARALL, 0, 0);

    // Indicator colours are stored as "styles" 21..31 in the global section.
    let indicators: [(u32, u32); 10] = [
        (sci::SCE_UNIVERSAL_FOUND_STYLE, 0x0000FF),
        (sci::SCE_UNIVERSAL_FOUND_STYLE_SMART, 0x00FF00),
        (sci::SCE_UNIVERSAL_FOUND_STYLE_INC, 0xFF0000),
        (sci::SCE_UNIVERSAL_TAGMATCH, 0xFF0080),
        (sci::SCE_UNIVERSAL_TAGATTR, 0x00FFFF),
        (sci::SCE_UNIVERSAL_FOUND_STYLE_EXT1, 0xFFFF00),
        (sci::SCE_UNIVERSAL_FOUND_STYLE_EXT2, 0x0080FF),
        (sci::SCE_UNIVERSAL_FOUND_STYLE_EXT3, 0x00FFFF),
        (sci::SCE_UNIVERSAL_FOUND_STYLE_EXT4, 0x800080),
        (sci::SCE_UNIVERSAL_FOUND_STYLE_EXT5, 0x008000),
    ];
    for (id, fallback) in indicators {
        let colour = stylers.global_by_id(id as i32).and_then(|s| s.bg).unwrap_or(fallback);
        sci.call(sci::SCI_INDICSETFORE, id as usize, colour as isize);
    }

    match lang {
        L_HTML | L_PHP | L_ASP | L_JSP => {
            for l in [L_HTML, L_JS_EMBEDDED, L_PHP, L_ASP] {
                apply_lexer_styles(sci, stylers, l);
            }
            for id in [
                sci::SCE_HJ_DEFAULT,
                sci::SCE_HJ_COMMENT,
                sci::SCE_HJ_COMMENTDOC,
                sci::SCE_HPHP_DEFAULT,
                sci::SCE_HPHP_COMMENT,
                sci::SCE_HBA_DEFAULT,
            ] {
                sci.call(sci::SCI_STYLESETEOLFILLED, id as usize, 1);
            }
        }
        L_JS_EMBEDDED => {
            // Embedded JavaScript shown on its own uses the JavaScript styles.
            apply_lexer_styles(sci, stylers, L_JAVASCRIPT);
        }
        L_JSON5 => apply_lexer_styles(sci, stylers, L_JSON),
        L_TEXT | L_ASCII | L_USER | L_EXTERNAL => {}
        _ => apply_lexer_styles(sci, stylers, lang),
    }
    match lang {
        L_INI | L_PROPS => {
            sci.call(sci::SCI_STYLESETEOLFILLED, sci::SCE_PROPS_SECTION as usize, 1);
        }
        L_RUBY => {
            sci.call(sci::SCI_STYLESETEOLFILLED, sci::SCE_RB_POD as usize, 1);
        }
        _ => {}
    }

    for id in [sci::STYLE_INDENTGUIDE, sci::STYLE_BRACELIGHT, sci::STYLE_BRACEBAD, sci::STYLE_LINENUMBER] {
        if let Some(st) = stylers.global_by_id(id as i32) {
            apply_style(sci, st);
        }
    }
}

fn set_keywords(sci: &Sci, set: usize, words: &str) {
    sci.call_str(sci::SCI_SETKEYWORDS, set, words);
}

fn substyles(sci: &Sci, langs: &Langs, stylers: &Stylers, lang: u32, base: u32, count: usize, first_class: usize) {
    let first = sci.call(sci::SCI_ALLOCATESUBSTYLES, base as usize, count as isize) & 0xFF;
    if first <= 0 {
        return;
    }
    for i in 0..count {
        let words = langs.keywords(stylers, lang, first_class + i);
        sci.call_str(sci::SCI_SETIDENTIFIERS, first as usize + i, &words);
    }
}

fn fold_props(sci: &Sci) {
    sci.set_property("fold", "1");
    sci.set_property("fold.compact", "0");
    sci.set_property("fold.comment", "1");
}

/// Document level setup: creates the lexer for the document currently shown
/// in `sci` and hands it the keyword lists.
pub fn setup_lexer(sci: &Sci, langs: &Langs, stylers: &Stylers, lang: u32) {
    let kw = |l: u32, class: usize| langs.keywords(stylers, l, class);
    let set_lexer = |l: u32| {
        sci.call(sci::SCI_SETILEXER, 0, sci::create_lexer(info(l).lexer));
    };
    let doxygen = || kw(L_CPP, KW_TYPE2);

    match lang {
        L_TEXT | L_ASCII | L_USER | L_EXTERNAL | L_SEARCHRESULT => {
            sci.call(sci::SCI_SETILEXER, 0, sci::create_lexer("null"));
        }
        L_C | L_CPP | L_CS | L_JAVA | L_RC | L_FLASH | L_SWIFT | L_GOLANG => {
            set_lexer(L_CPP);
            if lang == L_GOLANG {
                sci.set_property("lexer.cpp.backquoted.strings", "1");
            }
            if lang != L_RC {
                set_keywords(sci, 2, &doxygen());
            }
            set_keywords(sci, 0, &kw(lang, KW_INSTR));
            set_keywords(sci, 1, &kw(lang, KW_TYPE));
            set_keywords(sci, 3, &kw(lang, KW_INSTR2));
            substyles(sci, langs, stylers, lang, sci::SCE_C_IDENTIFIER, 8, KW_SUBSTYLE1);
            fold_props(sci);
            sci.set_property("fold.cpp.comment.explicit", "0");
            sci.set_property("fold.preprocessor", "1");
            sci.set_property("lexer.cpp.track.preprocessor", "0");
        }
        L_JAVASCRIPT | L_JS_EMBEDDED | L_TYPESCRIPT => {
            let l = if lang == L_TYPESCRIPT { L_TYPESCRIPT } else { L_JAVASCRIPT };
            set_lexer(l);
            set_keywords(sci, 2, &doxygen());
            set_keywords(sci, 0, &kw(l, KW_INSTR));
            set_keywords(sci, 1, &kw(l, KW_TYPE));
            if l == L_JAVASCRIPT {
                set_keywords(sci, 3, &kw(l, KW_INSTR2));
            }
            substyles(sci, langs, stylers, l, sci::SCE_C_IDENTIFIER, 8, KW_SUBSTYLE1);
            fold_props(sci);
            sci.set_property("fold.cpp.comment.explicit", "0");
            sci.set_property("fold.preprocessor", "1");
            sci.set_property("lexer.cpp.track.preprocessor", "0");
            sci.set_property("lexer.cpp.backquoted.strings", if l == L_JAVASCRIPT { "2" } else { "1" });
        }
        L_OBJC => {
            set_lexer(L_OBJC);
            set_keywords(sci, 0, &kw(lang, KW_INSTR));
            set_keywords(sci, 1, &kw(lang, KW_TYPE));
            set_keywords(sci, 2, &doxygen());
            set_keywords(sci, 3, &kw(lang, KW_INSTR2));
            set_keywords(sci, 4, &kw(lang, KW_TYPE2));
            fold_props(sci);
            sci.set_property("fold.cpp.comment.explicit", "0");
            sci.set_property("fold.preprocessor", "1");
        }
        L_XML => {
            set_lexer(L_XML);
            set_keywords(sci, 5, &kw(L_XML, KW_INSTR));
            substyles(sci, langs, stylers, L_XML, sci::SCE_H_ATTRIBUTE, 8, KW_SUBSTYLE1);
            sci.set_property("lexer.xml.allow.scripts", "0");
            sci.set_property("fold", "1");
            sci.set_property("fold.compact", "0");
            sci.set_property("fold.html", "1");
            sci.set_property("fold.hypertext.comment", "1");
        }
        L_HTML | L_PHP | L_ASP | L_JSP => {
            set_lexer(L_HTML);
            set_keywords(sci, 0, &kw(L_HTML, KW_INSTR));
            set_keywords(sci, 5, &kw(L_HTML, KW_INSTR2));
            substyles(sci, langs, stylers, L_HTML, sci::SCE_H_TAG, 4, KW_SUBSTYLE1);
            substyles(sci, langs, stylers, L_HTML, sci::SCE_H_ATTRIBUTE, 4, KW_SUBSTYLE1 + 4);
            set_keywords(sci, 1, &kw(L_JS_EMBEDDED, KW_INSTR));
            substyles(sci, langs, stylers, L_JS_EMBEDDED, sci::SCE_HJ_WORD, 8, KW_SUBSTYLE1);
            set_keywords(sci, 4, &kw(L_PHP, KW_INSTR));
            substyles(sci, langs, stylers, L_PHP, sci::SCE_HPHP_WORD, 8, KW_SUBSTYLE1);
            sci.set_property("asp.default.language", "2");
            set_keywords(sci, 2, &kw(L_VB, KW_INSTR));
            substyles(sci, langs, stylers, L_ASP, sci::SCE_HB_WORD, 8, KW_SUBSTYLE1);
            sci.set_property("fold", "1");
            sci.set_property("fold.compact", "0");
            sci.set_property("fold.html", "1");
            sci.set_property("fold.hypertext.comment", "1");
        }
        L_JSON | L_JSON5 => {
            set_lexer(lang);
            set_keywords(sci, 0, &kw(L_JSON, KW_INSTR));
            set_keywords(sci, 1, &kw(L_JSON, KW_INSTR2));
            sci.set_property("fold", "1");
            sci.set_property("fold.compact", "0");
            sci.set_property("lexer.json.escape.sequence", "1");
            if lang == L_JSON5 {
                sci.set_property("lexer.json.allow.comments", "1");
            }
        }
        L_BASH => {
            set_lexer(lang);
            set_keywords(sci, 0, &kw(lang, KW_INSTR));
            substyles(sci, langs, stylers, lang, sci::SCE_SH_IDENTIFIER, 4, KW_SUBSTYLE1);
            substyles(sci, langs, stylers, lang, sci::SCE_SH_SCALAR, 4, KW_SUBSTYLE1 + 4);
            fold_props(sci);
        }
        _ => {
            set_lexer(lang);
            // Keyword class N of langs.xml feeds keyword set N of the lexer.
            for class in 0..=8 {
                let words = kw(lang, class);
                if !words.is_empty() {
                    set_keywords(sci, class, &words);
                }
            }
            match lang {
                L_PYTHON => {
                    substyles(sci, langs, stylers, lang, sci::SCE_P_IDENTIFIER, 8, KW_SUBSTYLE1);
                    sci.set_property("fold.quotes.python", "1");
                    sci.set_property("lexer.python.decorator.attributes", "1");
                    sci.set_property("lexer.python.identifier.attributes", "1");
                }
                L_GDSCRIPT => {
                    substyles(sci, langs, stylers, lang, sci::SCE_GD_IDENTIFIER, 8, KW_SUBSTYLE1);
                    sci.set_property("lexer.gdscript.keywords2.no.sub.identifiers", "1");
                    sci.set_property("lexer.gdscript.whinge.level", "1");
                }
                L_LUA => substyles(sci, langs, stylers, lang, sci::SCE_LUA_IDENTIFIER, 4, KW_SUBSTYLE1),
                L_PASCAL | L_AU3 | L_VERILOG => sci.set_property("fold.preprocessor", "1"),
                L_ASM => {
                    sci.set_property("fold.asm.syntax.based", "1");
                    sci.set_property("fold.asm.comment.multiline", "1");
                    sci.set_property("fold.asm.comment.explicit", "1");
                }
                L_R => sci.set_property("lexer.r.escape.sequence", "1"),
                L_RAKU => {
                    sci.set_property("fold.raku.comment.multiline", "1");
                    sci.set_property("fold.raku.comment.pod", "1");
                }
                L_SQL => sci.set_property("sql.backslash.escapes", "0"),
                L_BAANC => {
                    sci.set_property("lexer.baan.styling.within.preprocessor", "1");
                    sci.set_property("fold.preprocessor", "1");
                    sci.set_property("fold.baan.syntax.based", "1");
                    sci.set_property("fold.baan.keywords.based", "1");
                    sci.set_property("fold.baan.sections", "1");
                    sci.set_property("fold.baan.inner.level", "1");
                }
                _ => {}
            }
            fold_props(sci);
        }
    }
}

/// Languages whose folding is indentation based.
pub fn is_python_style_indent(lang: u32) -> bool {
    matches!(lang, L_PYTHON | L_COFFEESCRIPT | L_HASKELL | L_C | L_CPP | L_OBJC | L_CS | L_JAVA | L_PHP | L_JS_EMBEDDED | L_JAVASCRIPT | L_MAKEFILE | L_ASN1 | L_GDSCRIPT)
}

/// Languages that get a fold margin.
pub fn has_folding(lang: u32) -> bool {
    !matches!(lang, L_ASCII | L_BATCH | L_TEXT | L_MAKEFILE | L_HASKELL | L_SMALLTALK | L_KIX | L_ADA)
}
