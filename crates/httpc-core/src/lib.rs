//! httpc-core: parse and execute IDEA-style `.http` request files.
//!
//! The crate is organized as small, independently usable pieces so a CLI,
//! GUI, or editor integration can share the same pipeline:
//!
//! 1. [`parser`] — turn `.http` text into [`parser::HttpRequest`]s.
//! 2. [`env`] — load `http-client.env.json` / `http-client.private.env.json`
//!    with directory-scoped private isolation.
//! 3. [`vars`] — resolve `{{variable}}` placeholders.
//! 4. [`exec`] — send the request with reqwest.
//!
//! [`run_file`] wires all four steps together for the common case.

use std::path::Path;

use crate::env::Environments;
use crate::error::Result;
use crate::exec::{ExecOptions, ExecResponse};
use crate::parser::{HttpFile, HttpRequest};
use crate::vars::VarMap;

pub mod env;
pub mod error;
pub mod exec;
pub mod parser;
pub mod vars;

pub use error::HttpcError;

/// High-level options for [`run_file`].
#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    /// Environment name; auto-selected when the file set has exactly one.
    pub env_name: Option<String>,
    /// CLI-level variable overrides (highest precedence).
    pub cli_vars: VarMap,
    /// Transport options.
    pub exec: ExecOptions,
}

/// Result of [`run_file`].
#[derive(Debug)]
pub struct RunResult {
    /// Environment that was selected, if any.
    pub selected_environment: Option<String>,
    /// The request after variable substitution.
    pub request: HttpRequest,
    /// The HTTP response.
    pub response: ExecResponse,
}

/// Parse `path`, select a request, resolve variables, and execute it.
///
/// Selection: `name` wins over `index`; both `None` picks the first
/// request in the file.
///
/// Variable precedence (lowest → highest): shared env files, private env
/// files, `options.cli_vars`.
pub async fn run_file(
    path: impl AsRef<Path>,
    name: Option<&str>,
    index: Option<usize>,
    options: &RunOptions,
) -> Result<RunResult> {
    let (file, _) = parse_and_select(path, name, index)?;
    let (selected_environment, request) = resolve_request(&file, name, index, options)?;
    let response = exec::execute(&request, &options.exec).await?;
    Ok(RunResult {
        selected_environment,
        request,
        response,
    })
}

/// Parse a `.http` file and select one request.
pub fn parse_and_select(
    path: impl AsRef<Path>,
    name: Option<&str>,
    index: Option<usize>,
) -> Result<(HttpFile, HttpRequest)> {
    let file = parser::parse_file(path)?;
    let request = file.select(name, index)?.clone();
    Ok((file, request))
}

/// Load environments for `file` and substitute variables into the selected
/// request. Returns the selected environment name and the resolved request.
pub fn resolve_request(
    file: &HttpFile,
    name: Option<&str>,
    index: Option<usize>,
    options: &RunOptions,
) -> Result<(Option<String>, HttpRequest)> {
    let request = file.select(name, index)?;
    let environments: Environments = env::load_environments(&file.path)?;
    let (env_name, env_vars) = env::resolve_environment(&environments, options.env_name.as_deref())?;

    // Layered merge: env variables first, CLI overrides last (highest).
    let mut merged = env_vars.clone();
    merged.extend(options.cli_vars.iter().map(|(k, v)| (k.clone(), v.clone())));

    let resolved = vars::substitute_request(request, &merged)?;
    Ok((env_name.map(str::to_string), resolved))
}
