//! fvmigrate: FastViewer 2.0 reading and writing FastViewer 1.x's own files in place, in 1.x's own format, so going
//! back to 1.x keeps working (phase 5, built ahead). See HANDOFF.md.
//!
//! - `store`     settings.ini shared with 1.x, plus settings-2.0.ini for what 1.x can't hold
//! - `catalog`   every 1.x setting and what 2.0 does with it (SETTINGS-1x.md is made from it)
//! - `v1`        1.x's reading and writing of settings.ini, line by line (the oracle for the tests)
//! - `map`       a 2.0 value -> the line 1.x gets
//! - `look`      the Custom look block and .fvlook files
//! - `lists`     positions.txt, rotations.txt, recent.txt in 1.x's format
//! - `loudness`  loudness.txt in 1.x's format
//! - `ini`, `netfmt`  byte-exact text files and .NET's number formats
pub mod catalog;
pub mod ini;
pub mod lists;
pub mod look;
pub mod loudness;
pub mod map;
pub mod netfmt;
pub mod store;
pub mod testdata;
pub mod v1;
