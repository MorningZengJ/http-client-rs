//! `httpc` — run IDEA-style `.http` request files from the command line.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use colored::Colorize;
use httpc_core::facade::http as parser;
use httpc_core::facade::run::{ExecOptions, RunOptions, parse_var_assignments};

#[derive(Parser)]
#[command(
    name = "httpc",
    version,
    about = "Run IDEA-style .http request files",
    long_about = None
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List the requests contained in a .http file
    List {
        /// Path to the .http file
        file: PathBuf,
    },
    /// Execute a request from a .http file
    Run(RunArgs),
}

#[derive(Args)]
struct RunArgs {
    /// Path to the .http file
    file: PathBuf,

    /// Select by the name written after ###
    #[arg(long, conflicts_with = "index", conflicts_with = "all")]
    name: Option<String>,

    /// Select by 0-based index (see `httpc list`)
    #[arg(long, conflicts_with = "all")]
    index: Option<usize>,

    /// Run every request in the file in order; extracted variables flow
    /// to subsequent requests and are stored in .httpc-session.json
    #[arg(long, conflicts_with = "name", conflicts_with = "index")]
    all: bool,

    /// Iterate a JSON-array variable over every request; requires --all
    #[arg(long = "iterate", value_name = "VAR", requires = "all")]
    iterate: Option<String>,

    /// Environment name from http-client.env.json
    #[arg(short = 'e', long)]
    env: Option<String>,

    /// Override a variable; repeatable, e.g. --var token=abc
    #[arg(long = "var", value_name = "KEY=VALUE")]
    vars: Vec<String>,

    /// Request timeout in seconds
    #[arg(long, default_value_t = 30)]
    timeout: u64,

    /// Accept invalid TLS certificates
    #[arg(long)]
    insecure: bool,

    /// Do not follow redirects
    #[arg(long)]
    no_follow: bool,

    /// Include response headers in the output
    #[arg(short = 'v', long)]
    verbose: bool,

    /// Disable directory interceptors and inline handler scripts
    #[arg(long)]
    no_interceptor: bool,

    /// Handler-script timeout in seconds
    #[arg(long = "script-timeout", default_value_t = 30)]
    script_timeout: u64,

    /// Allow handler scripts to run shell commands (HIGH RISK: arbitrary
    /// command execution with your user privileges; off by default)
    #[arg(long = "allow-script-exec")]
    allow_script_exec: bool,

    /// Trace interceptor hook lifecycle: `trace:` lines with phase,
    /// duration, and a request/response snapshot per hook
    #[arg(long)]
    script_debug: bool,
}

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("{} {err:#}", "error:".red().bold());
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    match Cli::parse().command {
        Command::List { file } => list(&file),
        Command::Run(args) => {
            if args.all {
                run_all(args).await
            } else {
                run_single(args).await
            }
        }
    }
}

fn list(file: &PathBuf) -> Result<()> {
    let http_file =
        parser::parse_file(file).with_context(|| format!("failed to parse {}", file.display()))?;
    for (index, request) in http_file.requests.iter().enumerate() {
        let name = request.name.as_deref().unwrap_or("-");
        println!(
            "{index:>3}  {} {}  ({})",
            request.method.bold(),
            request.url.cyan(),
            name
        );
    }
    Ok(())
}

async fn run_single(args: RunArgs) -> Result<()> {
    let options = build_options(&args)?;
    let name = args.name.as_deref();
    let report = httpc_core::facade::run::run_file(&args.file, name, args.index, &options).await;

    for result in &report.results {
        print_request_line(result);
        print_logs(&result.logs);
        print_traces(&result.traces);
        print_response(&result.response, args.verbose);
        print_saved(&result.saved);
    }
    finish_report(report, &args)
}

async fn run_all(args: RunArgs) -> Result<()> {
    let options = build_options(&args)?;
    let report = httpc_core::facade::run::run_all(&args.file, &options).await;

    for (position, result) in report.results.iter().enumerate() {
        if position > 0 {
            println!();
        }
        print_request_line(result);
        print_logs(&result.logs);
        print_traces(&result.traces);
        print_response(&result.response, args.verbose);
        print_saved(&result.saved);
    }
    finish_report(report, &args)
}

/// Print the failed phase's buffered console output and source
/// excerpt, then surface the error (the caller returns it to `main`).
fn finish_report(report: httpc_core::facade::run::RunReport, args: &RunArgs) -> Result<()> {
    let Some(error) = report.error else {
        return Ok(());
    };
    if !report.results.is_empty() {
        println!();
    }
    print_logs(&report.pending_logs);
    print_traces(&report.pending_traces);
    print_error_snippet(&error);
    Err(anyhow::Error::new(error).context(format!("request failed for {}", args.file.display())))
}

fn build_options(args: &RunArgs) -> Result<RunOptions> {
    let cli_vars = parse_var_assignments(&args.vars).context("invalid --var assignment")?;
    Ok(RunOptions {
        env_name: args.env.clone(),
        cli_vars,
        exec: ExecOptions {
            timeout: Some(Duration::from_secs(args.timeout)),
            insecure: args.insecure,
            follow_redirects: !args.no_follow,
            // CLI keeps reqwest's env-var detection (HTTP_PROXY etc.);
            // the three-mode proxy setting belongs to the GUI config.
            proxy: Default::default(),
        },
        interceptors: httpc_core::facade::intercept::InterceptorMode::from_enabled(
            !args.no_interceptor,
        ),
        // One-shot CLI runs keep any module/TS cache in-memory only.
        script_cache_dir: None,
        // The CLI never auto-saves — `>>` is its only save channel.
        auto_save: false,
        auto_save_dir: None,
        trace_scripts: args.script_debug,
        // The CLI is a local power tool: request file references are not
        // sandboxed (the GUI supplies a workspace policy).
        file_access: None,
        // One process = one IDEA session; values survive only this command.
        script_globals: None,
        // No GUI live-stream panel in the CLI; streams stay script-only.
        stream_observer: None,
        script_timeout: Some(Duration::from_secs(args.script_timeout)),
        script_exec_enabled: args.allow_script_exec,
        iteration_variable: args.iterate.clone(),
    })
}

fn print_request_line(result: &httpc_core::facade::run::RunResult) {
    let label = result.request.name.as_deref().unwrap_or("-");
    let mut line = format!(
        "{} {} {}",
        "→".dimmed(),
        result.request.method.bold(),
        result.request.url.cyan()
    );
    if let Some(env) = &result.selected_environment {
        line.push_str(&format!("  {} {env}", "env:".dimmed()));
    }
    if label != "-" {
        line.push_str(&format!("  {}", format!("({label})").dimmed()));
    }
    println!("{line}");
}

fn print_response(response: &httpc_core::facade::run::ExecResponse, verbose: bool) {
    let status_text = format!("{} {}", response.status, response.reason);
    let colored_status = match response.status {
        200..=299 => status_text.green().bold(),
        300..=399 => status_text.cyan().bold(),
        400..=499 => status_text.yellow().bold(),
        _ => status_text.red().bold(),
    };
    println!(
        "{} {} {}",
        "←".dimmed(),
        colored_status,
        format!("({})", format_duration(response.elapsed)).dimmed()
    );
    if verbose {
        for (header, value) in &response.headers {
            println!("   {}: {}", header.dimmed(), value);
        }
    }

    println!();
    let text = response
        .pretty_body()
        .unwrap_or_else(|| response.body_text());
    println!("{text}");
}

/// Interceptor `console.*` output, one line per entry: `log: [file
/// phase] level message` — printed between the request line and the
/// response so script context reads top-down.
fn print_logs(logs: &[httpc_core::facade::intercept::ScriptLog]) {
    for entry in logs {
        let level = match entry.level.as_str() {
            "error" => entry.level.red(),
            "warn" => entry.level.yellow(),
            other => other.dimmed(),
        };
        let origin = match (&entry.file, &entry.phase) {
            (Some(file), Some(phase)) => {
                let name = std::path::Path::new(file)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| file.clone());
                format!("{} ", format!("[{name} {phase}]").dimmed())
            }
            _ => String::new(),
        };
        println!("{} {level} {origin}{}", "log:".dimmed(), entry.message);
    }
}

fn print_saved(saved: &[httpc_core::facade::run::SavedFile]) {
    for file in saved {
        if file.written {
            println!("{} {}", "saved:".dimmed(), file.path.display());
        } else {
            println!(
                "{} {} (exists, use >>! to overwrite)",
                "kept:".dimmed(),
                file.path.display()
            );
        }
    }
}

/// `trace:` lines — hook lifecycle rows from `--script-debug`
/// (`trace: onRequest [file] ok 12ms — GET url (3 headers, 128 B)`).
fn print_traces(traces: &[httpc_core::facade::intercept::ScriptTrace]) {
    use httpc_core::facade::intercept::TraceStatus;
    for trace in traces {
        let status = match trace.status {
            TraceStatus::Ok => "ok".green(),
            TraceStatus::Error => "error".red(),
            TraceStatus::Timeout => "timeout".yellow(),
        };
        let origin = match (&trace.file, &trace.phase) {
            (Some(file), phase) => {
                let name = std::path::Path::new(file)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| file.clone());
                format!(" [{name} {phase}]")
            }
            (None, phase) => format!(" [{phase}]"),
        };
        let elapsed = trace
            .elapsed_ms
            .map(|ms| format!(" {ms}ms"))
            .unwrap_or_default();
        let summary = trace
            .summary
            .as_ref()
            .map(format_summary)
            .unwrap_or_default();
        println!("{} {status}{origin}{elapsed}{summary}", "trace:".dimmed());
    }
}

/// ` — GET url (3 headers, 128 B)` / ` — 200 url (…)` for a trace
/// summary; absent pieces are simply left out.
fn format_summary(summary: &httpc_core::facade::intercept::TraceSummary) -> String {
    let head = match (&summary.method, summary.status) {
        (Some(method), _) => method.clone(),
        (None, Some(status)) => status.to_string(),
        (None, None) => String::new(),
    };
    let url = summary.url.as_deref().unwrap_or("");
    if head.is_empty() && url.is_empty() {
        return String::new();
    }
    format!(
        " — {head} {url} ({} headers, {} B)",
        summary.headers, summary.body_bytes
    )
}

/// Best-effort source excerpt around a structured script error: two
/// context lines, the failing line, and a caret under the column.
fn print_error_snippet(error: &httpc_core::facade::error::HttpcError) {
    let (file, position) = match error {
        httpc_core::facade::error::HttpcError::Interceptor { file, position, .. } => {
            (file, position)
        }
        httpc_core::facade::error::HttpcError::Script { path, position, .. } => (path, position),
        _ => return,
    };
    let Some(position) = position else {
        return;
    };
    let Ok(source) = std::fs::read_to_string(file) else {
        return;
    };
    let lines: Vec<&str> = source.lines().collect();
    let failing = position.line as usize;
    if failing == 0 || failing > lines.len() {
        return;
    }
    eprintln!("{} {}:{}", "at:".dimmed(), file.display(), position.line);
    let start = failing.saturating_sub(2);
    let end = (failing + 1).min(lines.len());
    for (offset, line) in lines[start..end].iter().enumerate() {
        let number = start + offset + 1;
        eprintln!("{number:>4} | {line}");
        if number == failing {
            let width = line.chars().count();
            let pad = (position.column as usize).saturating_sub(1).min(width);
            eprintln!("     | {}^", " ".repeat(pad));
        }
    }
}

fn format_duration(duration: Duration) -> String {
    let millis = duration.as_millis();
    if millis < 1_000 {
        format!("{millis}ms")
    } else {
        format!("{:.2}s", duration.as_secs_f64())
    }
}
