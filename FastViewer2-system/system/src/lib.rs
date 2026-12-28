//! FastViewer 2.0's system parts for phase 4d, built ahead of the phase in their own crate (like FastViewer2-engine
//! and FastViewer2-captions): no UI, no sound, nothing on screen. The app calls these from worker threads and shows
//! `SysError::plain()` sentences in its messages.
//!
//! - [`update`]: GitHub releases of real4tk/FastViewer, download only from that repo's release downloads, verified
//!   (size, SHA-256 from GitHub, zip checksums, the exe's version, a self-check run), safe swap of the running exe
//!   (old file kept until the new version is up), roll-back if it doesn't start.
//! - [`assoc`]: "Open with" + Default apps registration for photos, videos and music, status, clean undo, repair.
//! - [`report`]: errors.txt (1.x's format), panic + crash handlers, the scrubbed error report, "closed last time".
//! - [`credits`]: the About > Credits text.
//! - [`SysError`]: every error, with a plain sentence.

pub mod assoc;
pub mod credits;
mod error;
pub mod ffi;
pub mod json;
pub mod net;
pub mod pe;
pub mod reg;
pub mod report;
pub mod sha256;
pub mod update;
pub mod util;
pub mod version;
pub mod zip;

pub use error::{SysError, drive_of, size_words};
pub use version::Version;
