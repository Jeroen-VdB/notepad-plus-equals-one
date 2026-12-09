//! The built-in language table, in `LangType` order.
//!
//! Generated from `ScintillaEditView::_langNameInfoArray` of the C++ sources;
//! the order and names are part of the plugin interface (`enum LangType`).

// The L_* constants mirror the whole enum, whether referenced or not.
#![allow(dead_code)]

use crate::ids::idm;

pub struct LangInfo {
    /// Name used in langs.xml / stylers.xml.
    pub name: &'static str,
    pub short_name: &'static str,
    pub long_name: &'static str,
    /// Lexilla lexer name.
    pub lexer: &'static str,
    /// Command id of the entry in the Language menu (0 = none).
    pub menu_id: u32,
}

pub const L_TEXT: u32 = 0;
pub const L_PHP: u32 = 1;
pub const L_C: u32 = 2;
pub const L_CPP: u32 = 3;
pub const L_CS: u32 = 4;
pub const L_OBJC: u32 = 5;
pub const L_JAVA: u32 = 6;
pub const L_RC: u32 = 7;
pub const L_HTML: u32 = 8;
pub const L_XML: u32 = 9;
pub const L_MAKEFILE: u32 = 10;
pub const L_PASCAL: u32 = 11;
pub const L_BATCH: u32 = 12;
pub const L_INI: u32 = 13;
pub const L_ASCII: u32 = 14;
pub const L_USER: u32 = 15;
pub const L_ASP: u32 = 16;
pub const L_SQL: u32 = 17;
pub const L_VB: u32 = 18;
pub const L_JS_EMBEDDED: u32 = 19;
pub const L_CSS: u32 = 20;
pub const L_PERL: u32 = 21;
pub const L_PYTHON: u32 = 22;
pub const L_LUA: u32 = 23;
pub const L_TEX: u32 = 24;
pub const L_FORTRAN: u32 = 25;
pub const L_BASH: u32 = 26;
pub const L_FLASH: u32 = 27;
pub const L_NSIS: u32 = 28;
pub const L_TCL: u32 = 29;
pub const L_LISP: u32 = 30;
pub const L_SCHEME: u32 = 31;
pub const L_ASM: u32 = 32;
pub const L_DIFF: u32 = 33;
pub const L_PROPS: u32 = 34;
pub const L_PS: u32 = 35;
pub const L_RUBY: u32 = 36;
pub const L_SMALLTALK: u32 = 37;
pub const L_VHDL: u32 = 38;
pub const L_KIX: u32 = 39;
pub const L_AU3: u32 = 40;
pub const L_CAML: u32 = 41;
pub const L_ADA: u32 = 42;
pub const L_VERILOG: u32 = 43;
pub const L_MATLAB: u32 = 44;
pub const L_HASKELL: u32 = 45;
pub const L_INNO: u32 = 46;
pub const L_SEARCHRESULT: u32 = 47;
pub const L_CMAKE: u32 = 48;
pub const L_YAML: u32 = 49;
pub const L_COBOL: u32 = 50;
pub const L_GUI4CLI: u32 = 51;
pub const L_D: u32 = 52;
pub const L_POWERSHELL: u32 = 53;
pub const L_R: u32 = 54;
pub const L_JSP: u32 = 55;
pub const L_COFFEESCRIPT: u32 = 56;
pub const L_JSON: u32 = 57;
pub const L_JAVASCRIPT: u32 = 58;
pub const L_FORTRAN_77: u32 = 59;
pub const L_BAANC: u32 = 60;
pub const L_SREC: u32 = 61;
pub const L_IHEX: u32 = 62;
pub const L_TEHEX: u32 = 63;
pub const L_SWIFT: u32 = 64;
pub const L_ASN1: u32 = 65;
pub const L_AVS: u32 = 66;
pub const L_BLITZBASIC: u32 = 67;
pub const L_PUREBASIC: u32 = 68;
pub const L_FREEBASIC: u32 = 69;
pub const L_CSOUND: u32 = 70;
pub const L_ERLANG: u32 = 71;
pub const L_ESCRIPT: u32 = 72;
pub const L_FORTH: u32 = 73;
pub const L_LATEX: u32 = 74;
pub const L_MMIXAL: u32 = 75;
pub const L_NIM: u32 = 76;
pub const L_NNCRONTAB: u32 = 77;
pub const L_OSCRIPT: u32 = 78;
pub const L_REBOL: u32 = 79;
pub const L_REGISTRY: u32 = 80;
pub const L_RUST: u32 = 81;
pub const L_SPICE: u32 = 82;
pub const L_TXT2TAGS: u32 = 83;
pub const L_VISUALPROLOG: u32 = 84;
pub const L_TYPESCRIPT: u32 = 85;
pub const L_JSON5: u32 = 86;
pub const L_MSSQL: u32 = 87;
pub const L_GDSCRIPT: u32 = 88;
pub const L_HOLLYWOOD: u32 = 89;
pub const L_GOLANG: u32 = 90;
pub const L_RAKU: u32 = 91;
pub const L_TOML: u32 = 92;
pub const L_SAS: u32 = 93;
pub const L_ERRORLIST: u32 = 94;
pub const L_ESCSEQ: u32 = 95;
pub const L_STTXT: u32 = 96;
pub const L_EXTERNAL: u32 = 97;

pub const LANGS: [LangInfo; 98] = [
    LangInfo { name: "normal", short_name: "Normal text", long_name: "Normal text file", lexer: "null", menu_id: idm::IDM_LANG_TEXT },
    LangInfo { name: "php", short_name: "PHP", long_name: "PHP Hypertext Preprocessor file", lexer: "phpscript", menu_id: idm::IDM_LANG_PHP },
    LangInfo { name: "c", short_name: "C", long_name: "C source file", lexer: "cpp", menu_id: idm::IDM_LANG_C },
    LangInfo { name: "cpp", short_name: "C++", long_name: "C++ source file", lexer: "cpp", menu_id: idm::IDM_LANG_CPP },
    LangInfo { name: "cs", short_name: "C#", long_name: "C# source file", lexer: "cpp", menu_id: idm::IDM_LANG_CS },
    LangInfo { name: "objc", short_name: "Objective-C", long_name: "Objective-C source file", lexer: "objc", menu_id: idm::IDM_LANG_OBJC },
    LangInfo { name: "java", short_name: "Java", long_name: "Java source file", lexer: "cpp", menu_id: idm::IDM_LANG_JAVA },
    LangInfo { name: "rc", short_name: "RC", long_name: "Windows Resource file", lexer: "cpp", menu_id: idm::IDM_LANG_RC },
    LangInfo { name: "html", short_name: "HTML", long_name: "Hyper Text Markup Language file", lexer: "hypertext", menu_id: idm::IDM_LANG_HTML },
    LangInfo { name: "xml", short_name: "XML", long_name: "eXtensible Markup Language file", lexer: "xml", menu_id: idm::IDM_LANG_XML },
    LangInfo { name: "makefile", short_name: "Makefile", long_name: "Makefile", lexer: "makefile", menu_id: idm::IDM_LANG_MAKEFILE },
    LangInfo { name: "pascal", short_name: "Pascal", long_name: "Pascal source file", lexer: "pascal", menu_id: idm::IDM_LANG_PASCAL },
    LangInfo { name: "batch", short_name: "Batch", long_name: "Batch file", lexer: "batch", menu_id: idm::IDM_LANG_BATCH },
    LangInfo { name: "ini", short_name: "ini", long_name: "MS ini file", lexer: "props", menu_id: idm::IDM_LANG_INI },
    LangInfo { name: "nfo", short_name: "NFO", long_name: "MSDOS Style/ASCII Art", lexer: "null", menu_id: idm::IDM_LANG_ASCII },
    LangInfo { name: "udf", short_name: "udf", long_name: "User Defined language file", lexer: "user", menu_id: idm::IDM_LANG_USER },
    LangInfo { name: "asp", short_name: "ASP", long_name: "Active Server Pages script file", lexer: "hypertext", menu_id: idm::IDM_LANG_ASP },
    LangInfo { name: "sql", short_name: "SQL", long_name: "Structured Query Language file", lexer: "sql", menu_id: idm::IDM_LANG_SQL },
    LangInfo { name: "vb", short_name: "Visual Basic", long_name: "Visual Basic file", lexer: "vb", menu_id: idm::IDM_LANG_VB },
    LangInfo { name: "javascript", short_name: "Embedded JS", long_name: "Embedded JavaScript", lexer: "cpp", menu_id: 0 },
    LangInfo { name: "css", short_name: "CSS", long_name: "Cascade Style Sheets File", lexer: "css", menu_id: idm::IDM_LANG_CSS },
    LangInfo { name: "perl", short_name: "Perl", long_name: "Perl source file", lexer: "perl", menu_id: idm::IDM_LANG_PERL },
    LangInfo { name: "python", short_name: "Python", long_name: "Python file", lexer: "python", menu_id: idm::IDM_LANG_PYTHON },
    LangInfo { name: "lua", short_name: "Lua", long_name: "Lua source File", lexer: "lua", menu_id: idm::IDM_LANG_LUA },
    LangInfo { name: "tex", short_name: "TeX", long_name: "TeX file", lexer: "tex", menu_id: idm::IDM_LANG_TEX },
    LangInfo { name: "fortran", short_name: "Fortran free form", long_name: "Fortran free form source file", lexer: "fortran", menu_id: idm::IDM_LANG_FORTRAN },
    LangInfo { name: "bash", short_name: "Shell", long_name: "Unix script file", lexer: "bash", menu_id: idm::IDM_LANG_BASH },
    LangInfo { name: "actionscript", short_name: "ActionScript", long_name: "Flash ActionScript file", lexer: "cpp", menu_id: idm::IDM_LANG_FLASH },
    LangInfo { name: "nsis", short_name: "NSIS", long_name: "Nullsoft Scriptable Install System script file", lexer: "nsis", menu_id: idm::IDM_LANG_NSIS },
    LangInfo { name: "tcl", short_name: "TCL", long_name: "Tool Command Language file", lexer: "tcl", menu_id: idm::IDM_LANG_TCL },
    LangInfo { name: "lisp", short_name: "Lisp", long_name: "List Processing language file", lexer: "lisp", menu_id: idm::IDM_LANG_LISP },
    LangInfo { name: "scheme", short_name: "Scheme", long_name: "Scheme file", lexer: "lisp", menu_id: idm::IDM_LANG_SCHEME },
    LangInfo { name: "asm", short_name: "Assembly", long_name: "Assembly language source file", lexer: "asm", menu_id: idm::IDM_LANG_ASM },
    LangInfo { name: "diff", short_name: "Diff", long_name: "Diff file", lexer: "diff", menu_id: idm::IDM_LANG_DIFF },
    LangInfo { name: "props", short_name: "Properties file", long_name: "Properties file", lexer: "props", menu_id: idm::IDM_LANG_PROPS },
    LangInfo { name: "postscript", short_name: "PostScript", long_name: "PostScript file", lexer: "ps", menu_id: idm::IDM_LANG_PS },
    LangInfo { name: "ruby", short_name: "Ruby", long_name: "Ruby file", lexer: "ruby", menu_id: idm::IDM_LANG_RUBY },
    LangInfo { name: "smalltalk", short_name: "Smalltalk", long_name: "Smalltalk file", lexer: "smalltalk", menu_id: idm::IDM_LANG_SMALLTALK },
    LangInfo { name: "vhdl", short_name: "VHDL", long_name: "VHSIC Hardware Description Language file", lexer: "vhdl", menu_id: idm::IDM_LANG_VHDL },
    LangInfo { name: "kix", short_name: "KiXtart", long_name: "KiXtart file", lexer: "kix", menu_id: idm::IDM_LANG_KIX },
    LangInfo { name: "autoit", short_name: "AutoIt", long_name: "AutoIt", lexer: "au3", menu_id: idm::IDM_LANG_AU3 },
    LangInfo { name: "caml", short_name: "CAML", long_name: "Categorical Abstract Machine Language", lexer: "caml", menu_id: idm::IDM_LANG_CAML },
    LangInfo { name: "ada", short_name: "Ada", long_name: "Ada file", lexer: "ada", menu_id: idm::IDM_LANG_ADA },
    LangInfo { name: "verilog", short_name: "Verilog", long_name: "Verilog file", lexer: "verilog", menu_id: idm::IDM_LANG_VERILOG },
    LangInfo { name: "matlab", short_name: "MATLAB", long_name: "MATrix LABoratory", lexer: "matlab", menu_id: idm::IDM_LANG_MATLAB },
    LangInfo { name: "haskell", short_name: "Haskell", long_name: "Haskell", lexer: "haskell", menu_id: idm::IDM_LANG_HASKELL },
    LangInfo { name: "inno", short_name: "Inno Setup", long_name: "Inno Setup script", lexer: "inno", menu_id: idm::IDM_LANG_INNO },
    LangInfo { name: "searchResult", short_name: "Internal Search", long_name: "Internal Search", lexer: "searchResult", menu_id: 0 },
    LangInfo { name: "cmake", short_name: "CMake", long_name: "CMake file", lexer: "cmake", menu_id: idm::IDM_LANG_CMAKE },
    LangInfo { name: "yaml", short_name: "YAML", long_name: "YAML Ain't Markup Language", lexer: "yaml", menu_id: idm::IDM_LANG_YAML },
    LangInfo { name: "cobol", short_name: "COBOL", long_name: "COmmon Business Oriented Language", lexer: "COBOL", menu_id: idm::IDM_LANG_COBOL },
    LangInfo { name: "gui4cli", short_name: "Gui4Cli", long_name: "Gui4Cli file", lexer: "gui4cli", menu_id: idm::IDM_LANG_GUI4CLI },
    LangInfo { name: "d", short_name: "D", long_name: "D programming language", lexer: "d", menu_id: idm::IDM_LANG_D },
    LangInfo { name: "powershell", short_name: "PowerShell", long_name: "Windows PowerShell", lexer: "powershell", menu_id: idm::IDM_LANG_POWERSHELL },
    LangInfo { name: "r", short_name: "R", long_name: "R programming language", lexer: "r", menu_id: idm::IDM_LANG_R },
    LangInfo { name: "jsp", short_name: "JSP", long_name: "JavaServer Pages script file", lexer: "hypertext", menu_id: idm::IDM_LANG_JSP },
    LangInfo { name: "coffeescript", short_name: "CoffeeScript", long_name: "CoffeeScript file", lexer: "coffeescript", menu_id: idm::IDM_LANG_COFFEESCRIPT },
    LangInfo { name: "json", short_name: "json", long_name: "JSON file", lexer: "json", menu_id: idm::IDM_LANG_JSON },
    LangInfo { name: "javascript.js", short_name: "JavaScript", long_name: "JavaScript file", lexer: "cpp", menu_id: idm::IDM_LANG_JS },
    LangInfo { name: "fortran77", short_name: "Fortran fixed form", long_name: "Fortran fixed form source file", lexer: "f77", menu_id: idm::IDM_LANG_FORTRAN_77 },
    LangInfo { name: "baanc", short_name: "BaanC", long_name: "BaanC File", lexer: "baan", menu_id: idm::IDM_LANG_BAANC },
    LangInfo { name: "srec", short_name: "S-Record", long_name: "Motorola S-Record binary data", lexer: "srec", menu_id: idm::IDM_LANG_SREC },
    LangInfo { name: "ihex", short_name: "Intel HEX", long_name: "Intel HEX binary data", lexer: "ihex", menu_id: idm::IDM_LANG_IHEX },
    LangInfo { name: "tehex", short_name: "Tektronix extended HEX", long_name: "Tektronix extended HEX binary data", lexer: "tehex", menu_id: idm::IDM_LANG_TEHEX },
    LangInfo { name: "swift", short_name: "Swift", long_name: "Swift file", lexer: "cpp", menu_id: idm::IDM_LANG_SWIFT },
    LangInfo { name: "asn1", short_name: "ASN.1", long_name: "Abstract Syntax Notation One file", lexer: "asn1", menu_id: idm::IDM_LANG_ASN1 },
    LangInfo { name: "avs", short_name: "AviSynth", long_name: "AviSynth scripts files", lexer: "avs", menu_id: idm::IDM_LANG_AVS },
    LangInfo { name: "blitzbasic", short_name: "BlitzBasic", long_name: "BlitzBasic file", lexer: "blitzbasic", menu_id: idm::IDM_LANG_BLITZBASIC },
    LangInfo { name: "purebasic", short_name: "PureBasic", long_name: "PureBasic file", lexer: "purebasic", menu_id: idm::IDM_LANG_PUREBASIC },
    LangInfo { name: "freebasic", short_name: "FreeBasic", long_name: "FreeBasic file", lexer: "freebasic", menu_id: idm::IDM_LANG_FREEBASIC },
    LangInfo { name: "csound", short_name: "Csound", long_name: "Csound file", lexer: "csound", menu_id: idm::IDM_LANG_CSOUND },
    LangInfo { name: "erlang", short_name: "Erlang", long_name: "Erlang file", lexer: "erlang", menu_id: idm::IDM_LANG_ERLANG },
    LangInfo { name: "escript", short_name: "ESCRIPT", long_name: "ESCRIPT file", lexer: "escript", menu_id: idm::IDM_LANG_ESCRIPT },
    LangInfo { name: "forth", short_name: "Forth", long_name: "Forth file", lexer: "forth", menu_id: idm::IDM_LANG_FORTH },
    LangInfo { name: "latex", short_name: "LaTeX", long_name: "LaTeX file", lexer: "latex", menu_id: idm::IDM_LANG_LATEX },
    LangInfo { name: "mmixal", short_name: "MMIXAL", long_name: "MMIXAL file", lexer: "mmixal", menu_id: idm::IDM_LANG_MMIXAL },
    LangInfo { name: "nim", short_name: "Nim", long_name: "Nim file", lexer: "nimrod", menu_id: idm::IDM_LANG_NIM },
    LangInfo { name: "nncrontab", short_name: "Nncrontab", long_name: "extended crontab file", lexer: "nncrontab", menu_id: idm::IDM_LANG_NNCRONTAB },
    LangInfo { name: "oscript", short_name: "OScript", long_name: "OScript source file", lexer: "oscript", menu_id: idm::IDM_LANG_OSCRIPT },
    LangInfo { name: "rebol", short_name: "REBOL", long_name: "REBOL file", lexer: "rebol", menu_id: idm::IDM_LANG_REBOL },
    LangInfo { name: "registry", short_name: "registry", long_name: "registry file", lexer: "registry", menu_id: idm::IDM_LANG_REGISTRY },
    LangInfo { name: "rust", short_name: "Rust", long_name: "Rust file", lexer: "rust", menu_id: idm::IDM_LANG_RUST },
    LangInfo { name: "spice", short_name: "Spice", long_name: "spice file", lexer: "spice", menu_id: idm::IDM_LANG_SPICE },
    LangInfo { name: "txt2tags", short_name: "txt2tags", long_name: "txt2tags file", lexer: "txt2tags", menu_id: idm::IDM_LANG_TXT2TAGS },
    LangInfo { name: "visualprolog", short_name: "Visual Prolog", long_name: "Visual Prolog file", lexer: "visualprolog", menu_id: idm::IDM_LANG_VISUALPROLOG },
    LangInfo { name: "typescript", short_name: "TypeScript", long_name: "TypeScript file", lexer: "cpp", menu_id: idm::IDM_LANG_TYPESCRIPT },
    LangInfo { name: "json5", short_name: "json5", long_name: "JSON5 file", lexer: "json", menu_id: idm::IDM_LANG_JSON5 },
    LangInfo { name: "mssql", short_name: "mssql", long_name: "Microsoft Transact-SQL (SQL Server) file", lexer: "mssql", menu_id: idm::IDM_LANG_MSSQL },
    LangInfo { name: "gdscript", short_name: "GDScript", long_name: "GDScript file", lexer: "gdscript", menu_id: idm::IDM_LANG_GDSCRIPT },
    LangInfo { name: "hollywood", short_name: "Hollywood", long_name: "Hollywood script", lexer: "hollywood", menu_id: idm::IDM_LANG_HOLLYWOOD },
    LangInfo { name: "go", short_name: "Go", long_name: "Go source file", lexer: "cpp", menu_id: idm::IDM_LANG_GOLANG },
    LangInfo { name: "raku", short_name: "Raku", long_name: "Raku source file", lexer: "raku", menu_id: idm::IDM_LANG_RAKU },
    LangInfo { name: "toml", short_name: "TOML", long_name: "Tom's Obvious Minimal Language file", lexer: "toml", menu_id: idm::IDM_LANG_TOML },
    LangInfo { name: "sas", short_name: "SAS", long_name: "SAS file", lexer: "sas", menu_id: idm::IDM_LANG_SAS },
    LangInfo { name: "errorlist", short_name: "ErrorList", long_name: "ErrorList file", lexer: "errorlist", menu_id: idm::IDM_LANG_ERRORLIST },
    LangInfo { name: "escseq", short_name: "EscapeSequence (ANSI)", long_name: "Escape Sequence (ANSI) file", lexer: "escseq", menu_id: idm::IDM_LANG_ESCSEQ },
    LangInfo { name: "fcST", short_name: "Structured Text", long_name: "IEC 61131-3 Structured Text file", lexer: "fcST", menu_id: idm::IDM_LANG_STTXT },
    LangInfo { name: "ext", short_name: "External", long_name: "External", lexer: "null", menu_id: idm::IDM_LANG_EXTERNAL },
];
