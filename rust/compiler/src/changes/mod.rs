//! The screens that a person has changed: the folder of changes with its signatures, records and history, what
//!
//! * `merge`: the line diff, the unified diff and its reverse, the three-way merge.
//! * `signing`: the HMAC-SHA256 signature of a file and its `.sig` sidecar.
//! * `record`: the base a change was made against and the signed record kept beside a change.
//! * `history`: the numbered versions of a screen, with undo, redo and goto.
//! * `decoders`: records and histories read back from their files.
//! * `storage`: the folder of changed files and the history store over it (folder and clock are arguments).
//! * `rules`: which screen a file name belongs to.
//! * `policy`: what to do with a change when its screen has moved on.
//! * `prelude_cache`: the signed compiled copies of screens on disk, and the index a start reads them by.
//! * `components`: what the shared components declare.
//! * `module_catalog`: the sources of the screens and the modules that they import.
//! * `waiting`: the changes of a folder that wait, are applied again or have failed.

pub mod components;
pub mod decoders;
mod drafts;
pub mod edit;
pub mod history;
pub mod merge;
pub mod module_catalog;
pub mod paths;
pub mod policy;
pub mod prelude_cache;
pub mod record;
pub mod rules;
pub mod signing;
pub mod storage;
pub mod waiting;

pub use history::{History, Move, Version};
pub use policy::{Candidate, Outcome, ReconciliationPolicy};
pub use record::{Base, OverrideRecord, State, Versioning};
pub use signing::{OverrideError, Signature, Signer};
pub use storage::{Folder, HistoryStore};
