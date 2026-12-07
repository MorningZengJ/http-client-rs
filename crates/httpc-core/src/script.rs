//! Shared state for IDEA pre-request and response handler scripts.
//!
//! `client.global` lives for the lifetime of the process (an IDEA
//! session), not on disk: the GUI holds one [`ScriptGlobals`] in its
//! app state and the CLI creates one per invocation. A `None`
//! [`RunOptions::script_globals`](crate::RunOptions::script_globals)
//! makes every run use a fresh store, which keeps tests isolated.

use crate::vars::VarMap;

/// Global variables and headers set by handler scripts.
#[derive(Debug, Clone, Default)]
pub struct ScriptGlobals {
    /// `client.global.set/get/...` values, in insertion order by name.
    pub variables: VarMap,
    /// `client.global.headers.set/clear` values. Applied to requests
    /// that do not declare the same header explicitly.
    pub headers: Vec<(String, String)>,
}
