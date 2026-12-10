//! Parser for stylers.xml / theme files (the Notepad++ format).

use std::collections::HashMap;
use std::path::Path;

use crate::util::parse_hex_color;

pub const FONTSTYLE_BOLD: i32 = 1;
pub const FONTSTYLE_ITALIC: i32 = 2;
pub const FONTSTYLE_UNDERLINE: i32 = 4;

/// Number of keyword classes per language (instre1.., type1.., substyle1..8).
pub const NB_LIST: usize = 20;
pub const KW_INSTR: usize = 0;
pub const KW_INSTR2: usize = 1;
pub const KW_TYPE: usize = 2;
pub const KW_TYPE2: usize = 3;
pub const KW_SUBSTYLE1: usize = 9;

/// Maps a keyword class name of langs.xml / stylers.xml to its index.
pub fn kw_class_from_name(s: &str) -> Option<usize> {
    Some(match s {
        "instre1" => 0,
        "instre2" => 1,
        "type1" => 2,
        "type2" => 3,
        "type3" => 4,
        "type4" => 5,
        "type5" => 6,
        "type6" => 7,
        "type7" => 8,
        "substyle1" => 9,
        "substyle2" => 10,
        "substyle3" => 11,
        "substyle4" => 12,
        "substyle5" => 13,
        "substyle6" => 14,
        "substyle7" => 15,
        "substyle8" => 16,
        _ => {
            let b = s.as_bytes();
            if b.len() == 1 && (b'0'..=b'8').contains(&b[0]) {
                (b[0] - b'0') as usize
            } else {
                return None;
            }
        }
    })
}

#[derive(Clone, Debug, Default)]
pub struct Style {
    pub id: i32,
    pub name: String,
    pub fg: Option<u32>,
    pub bg: Option<u32>,
    pub font_name: String,
    /// None = not specified.
    pub font_style: Option<i32>,
    /// 0 = not specified.
    pub font_size: i32,
    pub keyword_class: Option<usize>,
    /// Extra user keywords attached to this style.
    pub keywords: String,
}

#[derive(Default)]
pub struct LexerStyle {
    /// Additional user defined extensions for the language.
    pub ext: String,
    pub styles: Vec<Style>,
}

#[derive(Default)]
pub struct Stylers {
    pub lexers: HashMap<String, LexerStyle>,
    pub global: Vec<Style>,
}

impl Stylers {
    pub fn load(path: &Path) -> Stylers {
        match std::fs::read_to_string(path) {
            Ok(text) => Stylers::parse(&text),
            Err(_) => Stylers::default(),
        }
    }

    pub fn parse(text: &str) -> Stylers {
        let mut out = Stylers::default();
        let Ok(doc) = roxmltree::Document::parse(text) else { return out };
        for n in doc.descendants() {
            match n.tag_name().name() {
                "LexerType" => {
                    let Some(name) = n.attribute("name") else { continue };
                    let mut ls = LexerStyle {
                        ext: n.attribute("ext").unwrap_or("").to_string(),
                        styles: Vec::new(),
                    };
                    for w in n.children().filter(|c| c.is_element()) {
                        ls.styles.push(parse_style(&w));
                    }
                    out.lexers.insert(name.to_string(), ls);
                }
                "GlobalStyles" => {
                    for w in n.children().filter(|c| c.is_element()) {
                        out.global.push(parse_style(&w));
                    }
                }
                _ => {}
            }
        }
        out
    }

    pub fn global_by_name(&self, name: &str) -> Option<&Style> {
        self.global.iter().find(|s| s.name == name)
    }

    pub fn global_by_id(&self, id: i32) -> Option<&Style> {
        self.global.iter().find(|s| s.id == id)
    }

    pub fn default_style(&self) -> Style {
        self.global_by_id(32).cloned().unwrap_or_else(|| Style {
            id: 32,
            name: "Default Style".into(),
            fg: Some(0),
            bg: Some(0xFFFFFF),
            font_name: "Consolas".into(),
            font_style: Some(0),
            font_size: 10,
            ..Default::default()
        })
    }

    /// True when the default background of the theme is dark.
    pub fn is_dark(&self) -> bool {
        let bg = self.default_style().bg.unwrap_or(0xFFFFFF);
        let (r, g, b) = (bg & 0xFF, (bg >> 8) & 0xFF, (bg >> 16) & 0xFF);
        (r * 299 + g * 587 + b * 114) / 1000 < 128
    }
}

fn parse_style(n: &roxmltree::Node) -> Style {
    let mut st = Style {
        id: n.attribute("styleID").and_then(|v| v.trim().parse().ok()).unwrap_or(-1),
        name: n.attribute("name").unwrap_or("").to_string(),
        ..Default::default()
    };
    st.fg = n.attribute("fgColor").and_then(parse_hex_color);
    st.bg = n.attribute("bgColor").and_then(parse_hex_color);
    // colorStyle: 1 = foreground only, 2 = background only, 3 = both.
    if let Some(mask) = n.attribute("colorStyle").and_then(|v| v.trim().parse::<u32>().ok()) {
        if mask & 1 == 0 {
            st.fg = None;
        }
        if mask & 2 == 0 {
            st.bg = None;
        }
    }
    st.font_name = n.attribute("fontName").unwrap_or("").to_string();
    st.font_style = n.attribute("fontStyle").and_then(|v| v.trim().parse().ok());
    st.font_size = n.attribute("fontSize").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    st.keyword_class = n.attribute("keywordClass").and_then(kw_class_from_name);
    if st.keyword_class.is_some() {
        if let Some(t) = n.text() {
            st.keywords = t.trim().to_string();
        }
    }
    st
}
