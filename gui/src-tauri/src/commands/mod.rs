//! Tauri IPC surface for the GUI.
//!
//! Commands are thin wrappers over `httpc-core`: they map errors to
//! strings, assemble editor context (environment + session variables),
//! and pass in-memory buffers so unsaved edits can be analyzed and run.
//! Positions crossing this boundary are 0-based (Monaco positions are
//! converted in the frontend).
//!
//! Commands are grouped by domain; `lib.rs` registers each command by
//! its module path, so command names and payloads are unchanged.

pub(crate) mod editor;
pub(crate) mod execution;
pub(crate) mod file_io;
pub(crate) mod history;
pub(crate) mod ipc;
pub(crate) mod settings;
pub(crate) mod system;
#[cfg(test)]
mod test_support;
pub(crate) mod workspace;
