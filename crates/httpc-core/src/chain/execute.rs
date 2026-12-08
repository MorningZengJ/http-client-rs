use std::sync::Arc;
use std::time::Duration;

use crate::exec;
use crate::parser::HttpRequest;
use crate::{RunResult, display_chain, resolve};

use super::*;

pub(crate) async fn run_one(
    prepared: &PreparedRun<'_>,
    request: &HttpRequest,
    iteration: Option<IterationRun<'_>>,
) -> Result<RunResult> {
    let PreparedRun {
        file,
        chain,
        options,
        clients,
        headers: header_rules,
        interceptors,
        script_globals,
        ..
    } = prepared;
    let interceptors = interceptors.as_ref();
    let script_timeout = options
        .script_timeout
        .unwrap_or_else(|| Duration::from_secs(30));
    // An observed stream feeds the GUI panel even when no script reads
    // it, so its reader may outlive the response handler; give it a much
    // longer safety budget than the script deadline. The message/byte
    // caps still bound memory.
    let stream_observer = options
        .stream_observer
        .as_ref()
        .map(|observer| observer.shared());
    let stream_limits = crate::text_stream::StreamLimits {
        max_duration: if stream_observer.is_some() {
            Duration::from_secs(30 * 60)
        } else {
            script_timeout
        },
        max_messages: 10_000,
        max_bytes: 64 * 1024 * 1024,
    };
    // Statement-local read guard: dropped before any `.await` below.
    let globals_snapshot = script_globals
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone();
    let (base_vars, env_vars) = {
        let guard = chain.read().unwrap_or_else(|poison| poison.into_inner());
        (
            guard.vars_for_with_globals(options, &globals_snapshot.variables),
            guard.env_vars.clone(),
        )
    };
    let mut vars = base_vars;
    if let Some(iteration) = &iteration {
        vars.insert(iteration.variable.to_string(), iteration.value.to_string());
    }
    let mut request_vars = VarMap::new();
    // `< {% ... %}` runs before substitution so `request.variables`
    // can feed the URL/headers/body of this request.
    if let Some(interceptors) = interceptors
        && !request.pre_scripts.is_empty()
    {
        let globals = script_globals
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        let payload = pre_script_payload(
            file,
            request,
            &vars,
            &env_vars,
            &globals,
            iteration.as_ref(),
        );
        let outcome = interceptors
            .run_pre_request_scripts(
                request,
                &payload,
                &file.path,
                script_timeout,
                options.file_access.as_ref(),
                file.common_script.as_ref(),
            )
            .await?;
        {
            let mut store = script_globals
                .write()
                .unwrap_or_else(|poison| poison.into_inner());
            store.variables = Arc::new(outcome.globals);
            store.headers = Arc::new(outcome.headers);
        }
        vars.extend(outcome.request_vars.clone());
        request_vars = outcome.request_vars;
    }
    // Global headers set by a previous response handler (or this
    // pre-request script) apply when the request does not override them.
    // Only build an owned request copy when at least one is missing:
    // most runs have no script globals, so this avoids cloning the
    // body/scripts per request.
    let extra_headers: Vec<(String, String)> = {
        let store = script_globals
            .read()
            .unwrap_or_else(|poison| poison.into_inner());
        store
            .headers
            .iter()
            .filter(|(name, _)| {
                !request
                    .headers
                    .iter()
                    .any(|(existing, _)| existing.eq_ignore_ascii_case(name))
            })
            .cloned()
            .collect()
    };
    let request_with_headers;
    let request = if extra_headers.is_empty() {
        request
    } else {
        let mut owned = request.clone();
        owned.headers.extend(extra_headers);
        request_with_headers = owned;
        &request_with_headers
    };
    // Variable substitution, then directory header rules (rules match
    // the final URL/method and their values resolve against the live
    // variables) — the one pipeline every runner shares.
    let mut resolved = resolve::resolve_request(request, &vars, header_rules)?;
    if resolved.method == "GRAPHQL" && !crate::websocket::is_websocket_url(&resolved.url) {
        resolved = crate::websocket::normalize_graphql_http(resolved)?;
    }
    // Interception: after variable substitution (hooks see the exact
    // request that would go out) …
    if let Some(interceptors) = interceptors {
        resolved = interceptors.on_request(resolved).await?;
    }
    let (mut response, stream) = if resolved.method == "WEBSOCKET" {
        let (response, stream) = crate::websocket::execute_websocket(
            &resolved,
            &options.exec,
            stream_limits.clone(),
            stream_observer.clone(),
        )
        .await?;
        (response, Some(stream))
    } else if resolved.method == "GRAPHQL" && crate::websocket::is_websocket_url(&resolved.url) {
        let (response, stream) = crate::websocket::execute_graphql_ws(
            &resolved,
            &options.exec,
            stream_limits.clone(),
            stream_observer.clone(),
        )
        .await?;
        (response, Some(stream))
    } else {
        let follow = options.exec.follow_redirects && !resolved.flags.no_redirect;
        // One jar per run: `@no-cookie-jar` selects the jar-less client so
        // this request neither reads nor writes cookies.
        let cookies = !resolved.flags.no_cookie_jar;
        let client = clients.client_for_request(follow, cookies, &resolved)?;
        exec::execute_with_client_streaming(
            &resolved,
            &client,
            stream_limits.clone(),
            stream_observer.clone(),
        )
        .await?
    };
    let mut stream_id = None;
    if let Some(interceptors) = interceptors
        && let Some(stream) = stream
    {
        stream_id = Some(interceptors.register_stream(stream));
    }
    // … and after the response arrives, BEFORE `>>` saves and `>`
    // extraction — script-shaped data feeds both.
    if let Some(interceptors) = interceptors {
        response = interceptors.on_response(&resolved, response).await?;
    }
    // `> {% ... %}` handlers see the post-interceptor response and run
    // before saves/extraction, matching IDEA's response pipeline.
    let mut tests = Vec::new();
    if let Some(interceptors) = interceptors
        && !resolved.response_scripts.is_empty()
    {
        let globals = script_globals
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        let payload = script_payload(
            file,
            request,
            &resolved,
            &response,
            &ScriptPayloadData {
                environment: &env_vars,
                globals: &globals,
                request_vars: &request_vars,
                iteration: iteration.as_ref(),
                stream_id,
            },
        );
        let outcome = interceptors
            .run_response_scripts(
                &resolved,
                &payload,
                &file.path,
                options
                    .script_timeout
                    .unwrap_or_else(|| Duration::from_secs(30)),
                options.file_access.as_ref(),
                file.common_script.as_ref(),
            )
            .await?;
        {
            let mut store = script_globals
                .write()
                .unwrap_or_else(|poison| poison.into_inner());
            store.variables = Arc::new(outcome.globals);
            store.headers = Arc::new(outcome.headers);
        }
        tests = outcome.tests;
    }
    if let Some(interceptors) = interceptors
        && options.stream_observer.is_none()
    {
        // A script may leave an SSE/WebSocket stream unread; close it so
        // the connection cannot outlive the response handler. With an
        // observer the handle lives in the GUI panel, which owns closing
        // the connection (and shows its messages after the run).
        interceptors.close_streams();
    }
    let saved = save_targets(
        &resolved,
        &file.path,
        &response,
        options.file_access.as_ref(),
    )
    .await?;
    // Automatic saving is best-effort: a bad output directory must not
    // discard a successful response. The caller turns this into a
    // warning notification.
    let (auto_saved, auto_save_error) = if options.auto_save {
        match auto_save_body(&file.path, &response, options.auto_save_dir.as_deref()).await {
            Ok(saved) => (Some(saved), None),
            Err(error) => (None, Some(display_chain(&error))),
        }
    } else {
        (None, None)
    };
    // Statement-local read guard again (see above).
    let selected_environment = chain
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .environment
        .clone();
    Ok(RunResult {
        selected_environment,
        request: resolved,
        response,
        saved,
        auto_saved,
        auto_save_error,
        logs: Vec::new(),
        traces: Vec::new(),
        tests,
    })
}
