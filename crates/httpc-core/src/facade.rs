//! Stable, grouped re-exports for CLI and GUI consumers.
//!
//! Consumers should import from a facade group instead of reaching
//! into internal modules. The underlying modules stay public until the
//! remaining visibility tightening lands; this module is the surface
//! that will survive it.

/// Running requests: the orchestration entry points, their options
/// and results, and the transport types they consume.
pub mod run {
    pub use crate::chain::{
        RunReport, context_vars, context_vars_union, run_all, run_all_str, run_file, run_str,
    };
    pub use crate::exec::{
        ExecOptions, ExecResponse, ProbeResult, ProxySetting, effective_proxy_url,
        manual_proxy_url, probe_connection,
    };
    pub use crate::{FileAccessPolicy, RunOptions, RunResult, SavedFile};
}

/// Editor support: diagnostics, completions, navigation, and the
/// shared request-resolution pipeline.
pub mod editor {
    pub use crate::analyze::{
        CompletionItem, CompletionKind, Diagnostic, Severity, completions, diagnostics,
    };
    pub use crate::navigate::{
        Definition, jumpable_variables, resolve_file_reference, variable_definition,
    };
    pub use crate::resolve::{
        Resolution, SoftResolution, load_resolution, resolve_request, resolve_soft,
    };
    pub use crate::vars::{VarMap, substitute};
}

/// Workspace scanning and the path predicates the GUI's policy shares.
pub mod workspace {
    pub use crate::paths::{is_within_root, normalize_lexical, path_key, path_within, strip_root};
    pub use crate::workspace::{
        ScanNode, is_external_text_file, is_ignored_dir_name, is_primary_file, is_relevant_file,
        list_directories, scan_workspace,
    };
}

/// Directory interceptors: the engine, its public report types, and
/// the script-cache controls.
pub mod intercept {
    pub use crate::intercept::{
        HttpFetcher, InterceptorMode, InterceptorSet, ScriptFrame, ScriptLog, ScriptPosition,
        ScriptPreviewOptions, ScriptPreviewReport, ScriptTrace, TraceStatus, TraceSummary,
        clear_script_cache, run_script_preview,
    };
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn facade_groups_resolve() {
        let _ = super::run::RunOptions::default();
        let _ = super::editor::VarMap::new();
        let _ = super::intercept::InterceptorMode::Enabled;
        let _ = super::workspace::path_key(Path::new("."));
    }
}
