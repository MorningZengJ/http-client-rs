//! Shared state for IDEA pre-request and response handler scripts.
//!
//! `client.global` lives for the lifetime of the process (an IDEA
//! session), not on disk: the GUI holds one [`ScriptGlobals`] in its
//! app state and the CLI creates one per invocation. A `None`
//! [`RunOptions::script_globals`](crate::RunOptions::script_globals)
//! makes every run use a fresh store, which keeps tests isolated.

use std::sync::Arc;

use crate::vars::VarMap;

/// Global variables and headers set by handler scripts.
///
/// Both fields are `Arc` snapshots: `run_one` clones the whole struct
/// several times per request (pre-script, header injection, response
/// handler) and only needs a consistent view, not an owned copy.
#[derive(Debug, Clone, Default)]
pub struct ScriptGlobals {
    /// `client.global.set/get/...` values, in insertion order by name.
    pub variables: Arc<VarMap>,
    /// `client.global.headers.set/clear` values. Applied to requests
    /// that do not declare the same header explicitly.
    pub headers: Arc<Vec<(String, String)>>,
}
