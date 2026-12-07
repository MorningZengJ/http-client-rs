//! Stable, grouped re-exports for CLI and GUI consumers.
//!
//! Consumers import from a facade group instead of reaching into
//! internal modules. Everything else in the crate is private (only
//! [`parser`](crate::parser) and [`exec`](crate::exec) remain public as
//! the shared data-model/transport layer), so this module is the
//! supported surface.

/// Running requests: the orchestration entry points, their options
/// and results, and the transport types they consume.
pub mod run {
    pub use crate::chain::{
        RunReport, context_vars, context_vars_union, run_all, run_all_str, run_file, run_str,
    };
    pub use crate::env::{
        Environments, PRIVATE_ENV_FILE, SHARED_ENV_FILE, load_environments, parse_var_assignments,
    };
    pub use crate::exec::{
        ExecOptions, ExecResponse, ProbeResult, ProxySetting, effective_proxy_url,
        manual_proxy_url, probe_connection,
    };
    pub use crate::session::SESSION_FILE;
    pub use crate::{FileAccessPolicy, RunOptions, RunResult, SavedFile};
}

/// Live streams: the observer seam used by the GUI Stream panel.
pub mod stream {
    pub use crate::text_stream::{
        StreamDirection, StreamEvent, StreamHandle, StreamInfo, StreamKind, StreamObserver,
        StreamObserverHandle,
    };
}

/// Errors and their user-facing rendering.
pub mod error {
    pub use crate::error::{ErrorInfo, HttpcError, display_chain};
}

/// Atomic writes and size-capped reads (settings, history, sessions).
pub mod fs {
    pub use crate::fs_io::{
        FileStamp, ReadError, file_stamp, read_bytes_capped, read_to_string_capped, write_atomic,
    };
}

/// Editor support: diagnostics, completions, navigation, and the
/// shared request-resolution pipeline.
pub mod editor {
    pub use crate::analyze::{
        CompletionItem, CompletionKind, Diagnostic, Severity, completions, diagnostics,
    };
    pub use crate::context::{ContextSnapshot, SourceStamp, StampState, context_snapshot};
    pub use crate::header_rules::InheritedHeader;
    pub use crate::navigate::{
        Definition, EnvironmentDefinition, environment_definitions, jumpable_variables,
        resolve_file_reference, variable_definition,
    };
    pub use crate::resolve::{
        InheritedHeadersBlock, InheritedHeadersPreview, Resolution, SoftResolution,
        load_resolution, preview_inherited_headers, resolve_request, resolve_soft,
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
