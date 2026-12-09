//! Message and command identifiers generated from the C headers that define
//! the Notepad++ plugin interface (see build.rs).

/// NPPM_* / NPPN_* / RUNCOMMAND_USER messages (Notepad_plus_msgs.h).
#[allow(dead_code, non_upper_case_globals)]
pub mod nppm {
    include!(concat!(env!("OUT_DIR"), "/nppm_consts.rs"));
}

/// IDM_* menu command identifiers (menuCmdID.h).
#[allow(dead_code, non_upper_case_globals)]
pub mod idm {
    include!(concat!(env!("OUT_DIR"), "/idm_consts.rs"));

    // Retired in the C++ header (commented out there); the numeric values
    // are kept so that old plugins sending them keep working.
    pub const IDM_VIEW_LINENUMBER: u32 = IDM_VIEW + 12;
    pub const IDM_VIEW_SYMBOLMARGIN: u32 = IDM_VIEW + 13;
    pub const IDM_VIEW_FOLDERMARGIN: u32 = IDM_VIEW + 14;
    pub const IDM_VIEW_CURLINE_HILITING: u32 = IDM_VIEW + 21;
    pub const IDM_VIEW_DOCCHANGEMARGIN: u32 = IDM_VIEW + 45;
}
