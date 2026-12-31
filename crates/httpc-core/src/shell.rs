//! High-risk shell execution for handler scripts.
//!
//! This module is only reachable when [`crate::RunOptions::script_exec_enabled`]
//! is on. It mirrors the Node `child_process` surface IDEA exposes:
//! `exec`, `execFile`, `spawn`, and their `*Sync` variants.
//!
//! Async calls buffer stdout/stderr and settle once; streams are emitted
//! after completion (not incrementally). A process is killed when its
//! `timeout` fires, when `maxBuffer` is exceeded, or when the run's script
//! deadline drops the future (`kill_on_drop`).

use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::{Map, Value as JsonValue, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

const DEFAULT_MAX_BUFFER: usize = 1024 * 1024;
const MAX_MAX_BUFFER: usize = 64 * 1024 * 1024;
const READER_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

/// Which Node `child_process` entry point the call came through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecOp {
    Exec,
    ExecFile,
    Spawn,
}

impl ExecOp {
    fn parse(op: &str) -> Result<Self, String> {
        match op {
            "exec" => Ok(Self::Exec),
            "execFile" => Ok(Self::ExecFile),
            "spawn" => Ok(Self::Spawn),
            other => Err(format!("unknown shell operation: {other}")),
        }
    }

    fn uses_shell(self, choice: &Option<ShellChoice>) -> bool {
        match self {
            Self::Exec => true,
            Self::ExecFile | Self::Spawn => match choice {
                None | Some(ShellChoice::Bool(false)) => false,
                Some(ShellChoice::Bool(true)) | Some(ShellChoice::Text(_)) => true,
            },
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum ShellChoice {
    Bool(bool),
    Text(String),
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShellOptions {
    cwd: Option<String>,
    env: Option<Map<String, JsonValue>>,
    timeout: Option<u64>,
    max_buffer: Option<usize>,
    shell: Option<ShellChoice>,
    input: Option<String>,
    // Node's child_process option; only Windows hides the console window.
    // Kept in the shared shape so JS options deserialize on every platform,
    // but the field and its accessor are only read on Windows.
    #[cfg(windows)]
    windows_hide: Option<bool>,
    signal: Option<JsonValue>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExecArgs {
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    options: ShellOptions,
}

#[derive(Debug, Clone)]
pub struct ExecRequest {
    op: ExecOp,
    command: String,
    args: Vec<String>,
    options: ShellOptions,
}

impl ExecRequest {
    fn max_buffer(&self) -> usize {
        match self.options.max_buffer {
            Some(0) | None => DEFAULT_MAX_BUFFER,
            Some(value) => value.min(MAX_MAX_BUFFER),
        }
    }

    fn timeout(&self, hard_timeout: Duration) -> Duration {
        match self.options.timeout {
            Some(0) | None => hard_timeout,
            Some(milliseconds) => Duration::from_millis(milliseconds).min(hard_timeout),
        }
    }

    #[cfg(windows)]
    fn windows_hide(&self) -> bool {
        self.options.windows_hide.unwrap_or(true)
    }
}

/// Parse the host arguments. Errors are returned as a JSON envelope by the
/// host layer, so scripts get a clear message instead of a crash.
pub fn parse(op: &str, args: &str) -> Result<ExecRequest, String> {
    let op = ExecOp::parse(op)?;
    let args: ExecArgs =
        serde_json::from_str(args).map_err(|err| format!("invalid shell arguments: {err}"))?;
    if args.command.trim().is_empty() {
        return Err("shell: command must be a non-empty string".to_string());
    }
    if args
        .options
        .signal
        .as_ref()
        .is_some_and(|value| !value.is_null())
    {
        return Err(
            "shell: the 'signal' option is not supported; use the 'timeout' option instead"
                .to_string(),
        );
    }
    if let Some(env) = &args.options.env {
        for (name, value) in env {
            if name.is_empty() || name.contains('=') || name.contains('\0') {
                return Err(format!("shell: invalid environment variable name {name:?}"));
            }
            match value {
                JsonValue::String(_) | JsonValue::Number(_) | JsonValue::Bool(_) => {}
                JsonValue::Null => {}
                _ => {
                    return Err(format!(
                        "shell: environment variable {name} must be a string, number, or boolean"
                    ));
                }
            }
        }
    }
    Ok(ExecRequest {
        op,
        command: args.command,
        args: args.args,
        options: args.options,
    })
}

/// One finished (or failed) child process.
#[derive(Debug, Default)]
pub struct ProcessResult {
    pub pid: Option<u32>,
    pub status: Option<i32>,
    pub signal: Option<String>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
    pub max_buffer_exceeded: bool,
    pub error: Option<String>,
}

/// Run one request. `hard_timeout` is the run's per-inline-script budget;
/// a per-call `timeout` can only shorten it.
pub async fn execute(request: ExecRequest, hard_timeout: Duration) -> ProcessResult {
    let mut command = build_command(&request);
    if let Some(cwd) = &request.options.cwd {
        command.current_dir(cwd);
    }
    if let Some(env) = &request.options.env {
        for (name, value) in env {
            if let Some(value) = env_value(value) {
                command.env(name, value);
            }
        }
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    command.stdin(if request.options.input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    command.kill_on_drop(true);
    #[cfg(windows)]
    if request.windows_hide() {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return ProcessResult {
                error: Some(format!(
                    "shell: cannot start {:?}: {error}",
                    request.command
                )),
                ..Default::default()
            };
        }
    };
    let pid = child.id();

    if let Some(input) = &request.options.input
        && let Some(mut stdin) = child.stdin.take()
    {
        // A broken stdin (the child exited) is not a spawn failure.
        let _ = stdin.write_all(input.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }

    let max_buffer = request.max_buffer();
    let overflow = Arc::new(AtomicBool::new(false));
    let (overflow_tx, mut overflow_rx) = tokio::sync::mpsc::channel::<()>(1);
    let stdout_task = tokio::spawn(read_capped(
        child.stdout.take(),
        max_buffer,
        overflow.clone(),
        overflow_tx.clone(),
    ));
    let stderr_task = tokio::spawn(read_capped(
        child.stderr.take(),
        max_buffer,
        overflow.clone(),
        overflow_tx,
    ));

    let timeout = request.timeout(hard_timeout);
    let deadline = tokio::time::Instant::now() + timeout;
    let mut timed_out = false;
    let mut overflowed = false;
    let mut exit_status = None;
    tokio::select! {
        result = child.wait() => {
            exit_status = Some(result);
        }
        Some(()) = overflow_rx.recv() => {
            overflowed = true;
        }
        _ = tokio::time::sleep_until(deadline) => {
            timed_out = true;
        }
    }

    if timed_out || overflowed {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }

    let stdout = drain_reader(stdout_task).await;
    let stderr = drain_reader(stderr_task).await;
    // The child can exit just as a reader hits the cap, so `child.wait()`
    // may win the select before the overflow message arrives. The shared
    // flag is set before that message is sent and is authoritative once the
    // readers have drained.
    let max_buffer_exceeded = overflowed || overflow.load(Ordering::SeqCst);

    let mut result = ProcessResult {
        pid,
        stdout,
        stderr,
        timed_out,
        max_buffer_exceeded,
        ..Default::default()
    };
    if timed_out {
        result.signal = Some("SIGTERM".to_string());
    } else if max_buffer_exceeded {
        result.signal = Some("SIGKILL".to_string());
        result.error = Some(format!("shell: maxBuffer ({max_buffer} bytes) exceeded"));
    } else {
        match exit_status {
            Some(Ok(status)) => {
                result.status = status.code();
                result.signal = exit_signal(&status);
            }
            Some(Err(error)) => {
                result.error = Some(format!("shell: waiting for the process failed: {error}"));
            }
            None => {
                result.error = Some("shell: the process ended without a status".to_string());
            }
        }
    }
    result
}

/// JSON envelope returned to the JS facade. Byte output is Base64 so both
/// text and `encoding: "buffer"` callers can decode it.
pub fn envelope(result: &ProcessResult) -> JsonValue {
    json!({
        "pid": result.pid,
        "status": result.status,
        "signal": result.signal,
        "stdout": STANDARD.encode(&result.stdout),
        "stderr": STANDARD.encode(&result.stderr),
        "timedOut": result.timed_out,
        "maxBufferExceeded": result.max_buffer_exceeded,
        "error": result.error,
    })
}

pub fn disabled_envelope() -> JsonValue {
    json!({
        "error": "shell execution is disabled; enable it in Settings > General > Allow shell execution, or pass --allow-script-exec",
    })
}

fn build_command(request: &ExecRequest) -> Command {
    if request.op.uses_shell(&request.options.shell) {
        let shell = match &request.options.shell {
            Some(ShellChoice::Text(shell)) if !shell.trim().is_empty() => shell.clone(),
            _ => default_shell(),
        };
        let line = if request.op == ExecOp::Exec {
            request.command.clone()
        } else {
            join_command(&request.command, &request.args)
        };
        let mut command = Command::new(&shell);
        if is_cmd_shell(&shell) {
            command.arg("/C");
        } else {
            command.arg("-c");
        }
        command.arg(line);
        command
    } else {
        let mut command = Command::new(&request.command);
        command.args(&request.args);
        command
    }
}

fn default_shell() -> String {
    #[cfg(windows)]
    {
        std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".to_string())
    }
    #[cfg(not(windows))]
    {
        "/bin/sh".to_string()
    }
}

fn is_cmd_shell(shell: &str) -> bool {
    let name = std::path::Path::new(shell)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(shell)
        .to_ascii_lowercase();
    name == "cmd" || name == "cmd.exe"
}

fn join_command(command: &str, args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push(quote_arg(command));
    for arg in args {
        parts.push(quote_arg(arg));
    }
    parts.join(" ")
}

#[cfg(windows)]
fn quote_arg(arg: &str) -> String {
    if arg.is_empty() {
        return "\"\"".to_string();
    }
    if !arg.chars().any(|ch| {
        ch.is_whitespace() || ch == '"' || ch == '&' || ch == '|' || ch == '<' || ch == '>'
    }) {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => {
                backslashes += 1;
                out.push('\\');
            }
            '"' => {
                out.push_str(&"\\".repeat(backslashes));
                out.push('\\');
                out.push('"');
                backslashes = 0;
            }
            other => {
                out.push(other);
                backslashes = 0;
            }
        }
    }
    out.push('"');
    out
}

#[cfg(not(windows))]
fn quote_arg(arg: &str) -> String {
    if arg.is_empty() {
        return "''".to_string();
    }
    if !arg.chars().any(|ch| {
        ch.is_whitespace() || ch == '\'' || ch == '"' || ch == '$' || ch == '`' || ch == '\\'
    }) {
        return arg.to_string();
    }
    format!("'{}'", arg.replace('\'', "'\\''"))
}

fn env_value(value: &JsonValue) -> Option<String> {
    match value {
        JsonValue::String(text) => Some(text.clone()),
        JsonValue::Number(number) => Some(number.to_string()),
        JsonValue::Bool(flag) => Some(flag.to_string()),
        JsonValue::Null => None,
        _ => None,
    }
}

async fn read_capped<R>(
    reader: Option<R>,
    max_buffer: usize,
    overflow: Arc<AtomicBool>,
    overflow_tx: tokio::sync::mpsc::Sender<()>,
) -> Vec<u8>
where
    R: AsyncRead + Unpin,
{
    let Some(mut reader) = reader else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        match reader.read(&mut buffer).await {
            Ok(0) => return out,
            Ok(read) => {
                let remaining = max_buffer.saturating_sub(out.len());
                if read > remaining {
                    out.extend_from_slice(&buffer[..remaining]);
                    overflow.store(true, Ordering::SeqCst);
                    let _ = overflow_tx.try_send(());
                    return out;
                }
                out.extend_from_slice(&buffer[..read]);
            }
            Err(_) => return out,
        }
    }
}

async fn drain_reader<T>(mut task: tokio::task::JoinHandle<T>) -> T
where
    T: Default,
{
    match tokio::time::timeout(READER_DRAIN_TIMEOUT, &mut task).await {
        Ok(Ok(value)) => value,
        _ => {
            task.abort();
            T::default()
        }
    }
}

#[cfg(unix)]
fn exit_signal(status: &std::process::ExitStatus) -> Option<String> {
    use std::os::unix::process::ExitStatusExt;
    status.signal().map(|signal| match signal {
        1 => "SIGHUP".to_string(),
        2 => "SIGINT".to_string(),
        3 => "SIGQUIT".to_string(),
        6 => "SIGABRT".to_string(),
        9 => "SIGKILL".to_string(),
        11 => "SIGSEGV".to_string(),
        13 => "SIGPIPE".to_string(),
        15 => "SIGTERM".to_string(),
        other => format!("SIG{other}"),
    })
}

#[cfg(not(unix))]
fn exit_signal(_status: &std::process::ExitStatus) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(command: &str, args: &[&str], options: JsonValue) -> String {
        json!({
            "command": command,
            "args": args,
            "options": options,
        })
        .to_string()
    }

    #[test]
    fn parse_rejects_empty_commands_and_signals() {
        assert!(parse("exec", &args("", &[], json!({}))).is_err());
        let error = parse("exec", &args("echo", &[], json!({ "signal": {} }))).unwrap_err();
        assert!(error.contains("signal"));
    }

    #[test]
    fn parse_rejects_invalid_environment_values() {
        let error = parse(
            "exec",
            &args("echo", &[], json!({ "env": { "BAD": [1, 2] } })),
        )
        .unwrap_err();
        assert!(error.contains("environment variable"));
    }

    #[test]
    fn timeout_is_capped_by_the_script_budget() {
        let request = parse("exec", &args("echo", &[], json!({ "timeout": 60_000 }))).unwrap();
        assert_eq!(
            request.timeout(Duration::from_secs(5)),
            Duration::from_secs(5)
        );
        let request = parse("exec", &args("echo", &[], json!({ "timeout": 50 }))).unwrap();
        assert_eq!(
            request.timeout(Duration::from_secs(5)),
            Duration::from_millis(50)
        );
        let request = parse("exec", &args("echo", &[], json!({ "timeout": 0 }))).unwrap();
        assert_eq!(
            request.timeout(Duration::from_secs(5)),
            Duration::from_secs(5)
        );
    }

    #[test]
    fn max_buffer_defaults_and_caps() {
        let request = parse("exec", &args("echo", &[], json!({}))).unwrap();
        assert_eq!(request.max_buffer(), DEFAULT_MAX_BUFFER);
        let request = parse("exec", &args("echo", &[], json!({ "maxBuffer": 0 }))).unwrap();
        assert_eq!(request.max_buffer(), DEFAULT_MAX_BUFFER);
        let request = parse(
            "exec",
            &args("echo", &[], json!({ "maxBuffer": MAX_MAX_BUFFER * 2 })),
        )
        .unwrap();
        assert_eq!(request.max_buffer(), MAX_MAX_BUFFER);
    }

    #[test]
    fn exec_always_uses_a_shell_and_spawn_does_not() {
        let exec = parse("exec", &args("echo hi", &[], json!({}))).unwrap();
        assert!(exec.op.uses_shell(&exec.options.shell));
        let spawn = parse("spawn", &args("echo", &["hi"], json!({}))).unwrap();
        assert!(!spawn.op.uses_shell(&spawn.options.shell));
        let spawn = parse("spawn", &args("echo", &["hi"], json!({ "shell": true }))).unwrap();
        assert!(spawn.op.uses_shell(&spawn.options.shell));
    }
}

#[cfg(test)]
mod envelope_and_quote_tests {
    use super::*;

    #[test]
    fn envelope_base64_encodes_output_and_carries_flags() {
        let result = ProcessResult {
            pid: Some(7),
            status: Some(0),
            signal: None,
            stdout: b"hello".to_vec(),
            stderr: b"oops".to_vec(),
            timed_out: true,
            max_buffer_exceeded: false,
            error: Some("detail".to_string()),
        };
        let json = envelope(&result);
        assert_eq!(json["pid"], 7);
        assert_eq!(json["status"], 0);
        assert_eq!(json["stdout"], STANDARD.encode(b"hello"));
        assert_eq!(json["stderr"], STANDARD.encode(b"oops"));
        assert_eq!(json["timedOut"], true);
        assert_eq!(json["maxBufferExceeded"], false);
        assert_eq!(json["error"], "detail");
    }

    #[test]
    fn disabled_envelope_explains_the_setting() {
        let json = disabled_envelope();
        let error = json["error"].as_str().expect("error");
        assert!(error.contains("disabled"), "{error}");
        assert!(error.contains("Settings"), "{error}");
    }

    #[test]
    fn env_values_accept_scalars_and_skip_null() {
        assert_eq!(env_value(&json!("x")), Some("x".to_string()));
        assert_eq!(env_value(&json!(5)), Some("5".to_string()));
        assert_eq!(env_value(&json!(true)), Some("true".to_string()));
        assert_eq!(env_value(&JsonValue::Null), None);
    }

    #[test]
    fn cmd_shell_detection_uses_the_file_name() {
        assert!(is_cmd_shell("cmd"));
        assert!(is_cmd_shell("C:/Windows/System32/cmd.exe"));
        assert!(!is_cmd_shell("/bin/sh"));
        assert!(!default_shell().is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn windows_quoting_handles_empty_spaces_and_quotes() {
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(quote_arg("plain"), "plain");
        assert_eq!(quote_arg("a b"), "\"a b\"");
        assert_eq!(quote_arg("a\"b"), "\"a\\\"b\"");
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_quoting_handles_empty_spaces_and_quotes() {
        assert_eq!(quote_arg(""), "''");
        assert_eq!(quote_arg("plain"), "plain");
        assert_eq!(quote_arg("a b"), "'a b'");
        assert_eq!(quote_arg("a'b"), r"'a'\''b'");
    }
}
