//! Text encodings: detection, conversion to/from the UTF-8 that documents
//! use inside Scintilla, and end-of-line detection.

use std::borrow::Cow;

use windows_sys::Win32::Globalization::{MultiByteToWideChar, WideCharToMultiByte, CP_ACP};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Encoding {
    /// A single/multi byte code page. 0 means the system ANSI code page.
    Ansi(u32),
    Utf8,
    Utf8Bom,
    Utf16BeBom,
    Utf16LeBom,
    Utf16Be,
    Utf16Le,
}

impl Encoding {
    /// The `UniMode` value used by the plugin interface
    /// (NPPM_GETBUFFERENCODING).
    pub fn uni_mode(self) -> i32 {
        match self {
            Encoding::Ansi(_) => 0,
            Encoding::Utf8Bom => 1,
            Encoding::Utf16BeBom => 2,
            Encoding::Utf16LeBom => 3,
            Encoding::Utf8 => 4,
            Encoding::Utf16Be => 6,
            Encoding::Utf16Le => 7,
        }
    }

    pub fn from_uni_mode(m: i32) -> Option<Encoding> {
        Some(match m {
            0 => Encoding::Ansi(0),
            1 => Encoding::Utf8Bom,
            2 => Encoding::Utf16BeBom,
            3 => Encoding::Utf16LeBom,
            4 | 5 => Encoding::Utf8,
            6 => Encoding::Utf16Be,
            7 => Encoding::Utf16Le,
            _ => return None,
        })
    }

    pub fn label(self) -> String {
        match self {
            Encoding::Ansi(0) => "ANSI".into(),
            Encoding::Ansi(cp) => code_page_name(cp).map(str::to_string).unwrap_or_else(|| format!("CP {cp}")),
            Encoding::Utf8 => "UTF-8".into(),
            Encoding::Utf8Bom => "UTF-8-BOM".into(),
            Encoding::Utf16BeBom => "UTF-16 BE BOM".into(),
            Encoding::Utf16LeBom => "UTF-16 LE BOM".into(),
            Encoding::Utf16Be => "UTF-16 Big Endian".into(),
            Encoding::Utf16Le => "UTF-16 Little Endian".into(),
        }
    }
}

/// Code pages offered in Encoding > Character sets: (code page, name).
pub const CODE_PAGES: &[(u32, &str)] = &[
    (1250, "Windows-1250"),
    (1251, "Windows-1251"),
    (1252, "Windows-1252"),
    (1253, "Windows-1253"),
    (1254, "Windows-1254"),
    (1255, "Windows-1255"),
    (1256, "Windows-1256"),
    (1257, "Windows-1257"),
    (1258, "Windows-1258"),
    (28591, "ISO 8859-1"),
    (28592, "ISO 8859-2"),
    (28593, "ISO 8859-3"),
    (28594, "ISO 8859-4"),
    (28595, "ISO 8859-5"),
    (28596, "ISO 8859-6"),
    (28597, "ISO 8859-7"),
    (28598, "ISO 8859-8"),
    (28599, "ISO 8859-9"),
    (28603, "ISO 8859-13"),
    (28604, "ISO 8859-14"),
    (28605, "ISO 8859-15"),
    (437, "OEM-US"),
    (720, "OEM 720"),
    (737, "OEM 737"),
    (775, "OEM 775"),
    (850, "OEM 850"),
    (852, "OEM 852"),
    (855, "OEM 855"),
    (857, "OEM 857"),
    (858, "OEM 858"),
    (860, "OEM 860"),
    (861, "OEM 861"),
    (862, "OEM 862"),
    (863, "OEM 863"),
    (865, "OEM 865"),
    (866, "OEM 866"),
    (869, "OEM 869"),
    (950, "Big5"),
    (936, "GB2312"),
    (932, "Shift-JIS"),
    (949, "Windows-949"),
    (51949, "EUC-KR"),
    (874, "TIS-620"),
    (10007, "Macintosh Cyrillic"),
    (21866, "KOI8-U"),
    (20866, "KOI8-R"),
];

pub fn code_page_name(cp: u32) -> Option<&'static str> {
    CODE_PAGES.iter().find(|(c, _)| *c == cp).map(|(_, n)| *n)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Eol {
    Windows,
    Unix,
    Mac,
}

impl Eol {
    pub fn sci_mode(self) -> usize {
        match self {
            Eol::Windows => 0,
            Eol::Mac => 1,
            Eol::Unix => 2,
        }
    }

    pub fn from_sci_mode(m: isize) -> Eol {
        match m {
            1 => Eol::Mac,
            2 => Eol::Unix,
            _ => Eol::Windows,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Eol::Windows => "Windows (CR LF)",
            Eol::Unix => "Unix (LF)",
            Eol::Mac => "Macintosh (CR)",
        }
    }

    pub fn bytes(self) -> &'static [u8] {
        match self {
            Eol::Windows => b"\r\n",
            Eol::Unix => b"\n",
            Eol::Mac => b"\r",
        }
    }
}

/// The first line ending found decides; `None` if the text has a single line.
pub fn detect_eol(utf8: &[u8]) -> Option<Eol> {
    let i = utf8.iter().position(|&b| b == b'\r' || b == b'\n')?;
    Some(if utf8[i] == b'\n' {
        Eol::Unix
    } else if utf8.get(i + 1) == Some(&b'\n') {
        Eol::Windows
    } else {
        Eol::Mac
    })
}

/// Guesses the encoding of raw file content.
pub fn detect(bytes: &[u8]) -> Encoding {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Encoding::Utf8Bom;
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return Encoding::Utf16LeBom;
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return Encoding::Utf16BeBom;
    }
    if std::str::from_utf8(bytes).is_ok() {
        // NUL bytes in "valid UTF-8" usually mean BOM-less UTF-16 of ASCII text.
        if let Some(e) = detect_utf16_no_bom(bytes) {
            return e;
        }
        return Encoding::Utf8;
    }
    if let Some(e) = detect_utf16_no_bom(bytes) {
        return e;
    }
    Encoding::Ansi(0)
}

fn detect_utf16_no_bom(bytes: &[u8]) -> Option<Encoding> {
    if bytes.len() < 4 || bytes.len() % 2 != 0 {
        return None;
    }
    let sample = &bytes[..bytes.len().min(4096) & !1];
    let (mut even_nul, mut odd_nul) = (0usize, 0usize);
    for pair in sample.chunks_exact(2) {
        even_nul += (pair[0] == 0) as usize;
        odd_nul += (pair[1] == 0) as usize;
    }
    let pairs = sample.len() / 2;
    if odd_nul * 10 >= pairs * 7 && even_nul * 10 <= pairs {
        Some(Encoding::Utf16Le)
    } else if even_nul * 10 >= pairs * 7 && odd_nul * 10 <= pairs {
        Some(Encoding::Utf16Be)
    } else {
        None
    }
}

/// Converts file content to UTF-8. Borrows when no conversion is needed.
pub fn decode(bytes: &[u8], enc: Encoding) -> Cow<'_, [u8]> {
    match enc {
        Encoding::Utf8 => Cow::Borrowed(bytes),
        Encoding::Utf8Bom => Cow::Borrowed(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)),
        Encoding::Utf16LeBom | Encoding::Utf16Le | Encoding::Utf16BeBom | Encoding::Utf16Be => {
            let be = matches!(enc, Encoding::Utf16BeBom | Encoding::Utf16Be);
            let body = if matches!(enc, Encoding::Utf16LeBom | Encoding::Utf16BeBom) && bytes.len() >= 2 {
                &bytes[2..]
            } else {
                bytes
            };
            let units = body.chunks_exact(2).map(|c| {
                if be {
                    u16::from_be_bytes([c[0], c[1]])
                } else {
                    u16::from_le_bytes([c[0], c[1]])
                }
            });
            let mut out = String::with_capacity(body.len() / 2 + body.len() / 8);
            out.extend(char::decode_utf16(units).map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER)));
            Cow::Owned(out.into_bytes())
        }
        Encoding::Ansi(cp) => Cow::Owned(code_page_to_utf8(bytes, cp)),
    }
}

/// Converts UTF-8 document content to the bytes to be written to disk.
/// The second value is true when characters could not be represented.
pub fn encode(utf8: &[u8], enc: Encoding) -> (Vec<u8>, bool) {
    match enc {
        Encoding::Utf8 => (utf8.to_vec(), false),
        Encoding::Utf8Bom => {
            let mut v = Vec::with_capacity(utf8.len() + 3);
            v.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            v.extend_from_slice(utf8);
            (v, false)
        }
        Encoding::Utf16LeBom | Encoding::Utf16Le | Encoding::Utf16BeBom | Encoding::Utf16Be => {
            let be = matches!(enc, Encoding::Utf16BeBom | Encoding::Utf16Be);
            let text = String::from_utf8_lossy(utf8);
            let mut v = Vec::with_capacity(utf8.len() * 2 + 2);
            if matches!(enc, Encoding::Utf16LeBom | Encoding::Utf16BeBom) {
                v.extend_from_slice(if be { &[0xFE, 0xFF] } else { &[0xFF, 0xFE] });
            }
            for u in text.encode_utf16() {
                v.extend_from_slice(&if be { u.to_be_bytes() } else { u.to_le_bytes() });
            }
            (v, false)
        }
        Encoding::Ansi(cp) => utf8_to_code_page(utf8, cp),
    }
}

fn win_cp(cp: u32) -> u32 {
    if cp == 0 {
        CP_ACP
    } else {
        cp
    }
}

pub fn code_page_to_utf8(bytes: &[u8], cp: u32) -> Vec<u8> {
    if bytes.is_empty() {
        return Vec::new();
    }
    if bytes.is_ascii() {
        return bytes.to_vec();
    }
    let mut out = Vec::with_capacity(bytes.len() + bytes.len() / 2);
    // Convert in chunks that end on a line break so that multi byte
    // sequences are never split and the API's i32 sizes are respected.
    let mut wbuf: Vec<u16> = Vec::new();
    for chunk in line_chunks(bytes, 1 << 24) {
        unsafe {
            let n = MultiByteToWideChar(win_cp(cp), 0, chunk.as_ptr(), chunk.len() as i32, std::ptr::null_mut(), 0);
            if n <= 0 {
                out.extend(chunk.iter().flat_map(|&b| {
                    let mut tmp = [0u8; 4];
                    (b as char).encode_utf8(&mut tmp).as_bytes().to_vec()
                }));
                continue;
            }
            wbuf.resize(n as usize, 0);
            MultiByteToWideChar(win_cp(cp), 0, chunk.as_ptr(), chunk.len() as i32, wbuf.as_mut_ptr(), n);
        }
        out.extend_from_slice(String::from_utf16_lossy(&wbuf).as_bytes());
    }
    out
}

pub fn utf8_to_code_page(utf8: &[u8], cp: u32) -> (Vec<u8>, bool) {
    if utf8.is_ascii() {
        return (utf8.to_vec(), false);
    }
    let mut out = Vec::with_capacity(utf8.len());
    let mut lossy = false;
    for chunk in line_chunks(utf8, 1 << 24) {
        let w: Vec<u16> = String::from_utf8_lossy(chunk).encode_utf16().collect();
        if w.is_empty() {
            continue;
        }
        unsafe {
            let mut used_default = 0i32;
            // Some code pages (UTF-7, ISO-2022, ...) reject lpUsedDefaultChar.
            let n = WideCharToMultiByte(win_cp(cp), 0, w.as_ptr(), w.len() as i32, std::ptr::null_mut(), 0, std::ptr::null(), std::ptr::null_mut());
            if n <= 0 {
                lossy = true;
                continue;
            }
            let start = out.len();
            out.resize(start + n as usize, 0);
            let r = WideCharToMultiByte(win_cp(cp), 0, w.as_ptr(), w.len() as i32, out.as_mut_ptr().add(start), n, std::ptr::null(), &mut used_default);
            if r == 0 {
                WideCharToMultiByte(win_cp(cp), 0, w.as_ptr(), w.len() as i32, out.as_mut_ptr().add(start), n, std::ptr::null(), std::ptr::null_mut());
            }
            lossy |= used_default != 0;
        }
    }
    (out, lossy)
}

/// Splits `bytes` into pieces of roughly `max` bytes that end after a '\n'.
fn line_chunks(bytes: &[u8], max: usize) -> impl Iterator<Item = &[u8]> {
    let mut rest = bytes;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let mut end = rest.len().min(max);
        if end < rest.len() {
            if let Some(i) = rest[end..].iter().position(|&b| b == b'\n') {
                end += i + 1;
            } else {
                end = rest.len();
            }
        }
        let (a, b) = rest.split_at(end);
        rest = b;
        Some(a)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_boms_and_utf8() {
        assert_eq!(detect(b"\xEF\xBB\xBFabc"), Encoding::Utf8Bom);
        assert_eq!(detect(b"\xFF\xFEa\0"), Encoding::Utf16LeBom);
        assert_eq!(detect(b"\xFE\xFF\0a"), Encoding::Utf16BeBom);
        assert_eq!(detect(b"plain ascii"), Encoding::Utf8);
        assert_eq!(detect("h\u{e9}llo".as_bytes()), Encoding::Utf8);
        assert_eq!(detect(b"h\xE9llo"), Encoding::Ansi(0));
        assert_eq!(detect(b"h\0e\0l\0l\0o\0!\0"), Encoding::Utf16Le);
        assert_eq!(detect(b"\0h\0e\0l\0l\0o\0!"), Encoding::Utf16Be);
    }

    #[test]
    fn utf16_round_trip() {
        let text = "a\u{20ac}\u{1F600}\r\nb";
        for enc in [Encoding::Utf16LeBom, Encoding::Utf16BeBom, Encoding::Utf16Le, Encoding::Utf16Be] {
            let (bytes, lossy) = encode(text.as_bytes(), enc);
            assert!(!lossy);
            assert_eq!(decode(&bytes, enc).as_ref(), text.as_bytes());
        }
    }

    #[test]
    fn code_page_round_trip() {
        let text = "caf\u{e9} \u{fc}ber";
        let (bytes, lossy) = encode(text.as_bytes(), Encoding::Ansi(1252));
        assert!(!lossy);
        assert_eq!(bytes, b"caf\xE9 \xFCber");
        assert_eq!(decode(&bytes, Encoding::Ansi(1252)).as_ref(), text.as_bytes());
        let (_, lossy) = encode("\u{4e2d}".as_bytes(), Encoding::Ansi(1252));
        assert!(lossy);
    }

    #[test]
    fn eol_detection() {
        assert_eq!(detect_eol(b"a\r\nb"), Some(Eol::Windows));
        assert_eq!(detect_eol(b"a\nb\r\n"), Some(Eol::Unix));
        assert_eq!(detect_eol(b"a\rb"), Some(Eol::Mac));
        assert_eq!(detect_eol(b"ab"), None);
    }
}
