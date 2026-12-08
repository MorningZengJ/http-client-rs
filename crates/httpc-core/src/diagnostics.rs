//! Shared diagnostics types for handler scripts.
//!
//! These used to live in `intercept`, which made `error` depend on the
//! interceptor engine. Keeping them in a neutral module lets the error
//! layer, the engine, and the facade share the same vocabulary without a
//! conceptual cycle.

/// A 1-based line/column position inside a script file — the
/// topmost user frame of a JS failure, or a `console.*` call site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScriptPosition {
    /// 1-based line (maps to the original `.ts` line: the type
    /// stripper preserves line layout).
    pub line: u32,
    /// 1-based column.
    pub column: u32,
}

/// One parsed frame of a JS call stack.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScriptFrame {
    /// Frame file as the engine reported it (absolute interceptor
    /// path, module specifier, or `<eval>` for internal frames).
    pub file: String,
    /// 1-based line.
    pub line: u32,
    /// 1-based column.
    pub column: u32,
    /// Calling function name when the stack line carried one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
}

/// Render parsed frames as conventional stack lines
/// (`    at fn (file:line:col)`, empty when there are none) so
/// `Display` keeps embedding the stack exactly where the raw JS
/// text used to sit.
pub fn render_stack(frames: &[ScriptFrame]) -> String {
    let mut out = String::new();
    for frame in frames {
        out.push('\n');
        out.push_str("    at ");
        match &frame.function {
            Some(function) => {
                out.push_str(function);
                out.push_str(" (");
                out.push_str(&frame.file);
                out.push(':');
                out.push_str(&frame.line.to_string());
                out.push(':');
                out.push_str(&frame.column.to_string());
                out.push(')');
            }
            None => {
                out.push_str(&frame.file);
                out.push(':');
                out.push_str(&frame.line.to_string());
                out.push(':');
                out.push_str(&frame.column.to_string());
            }
        }
    }
    out
}
