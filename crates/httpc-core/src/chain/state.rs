use std::path::Path;
use std::sync::{Arc, RwLock};

use crate::env::{self, Environments};
use crate::error::Result;
use crate::exec::ExecResponse;
use crate::intercept;
use crate::parser::{HttpFile, HttpRequest};
use crate::session::{self, Session};
use crate::vars::VarMap;
use crate::{HttpcError, RunOptions, ScriptGlobals};

pub(crate) struct ChainState {
    pub(crate) environment: Option<String>,
    pub(crate) env_vars: VarMap,
    pub(crate) session: Session,
    /// File-scoped `@name = value` definitions.
    pub(crate) file_vars: VarMap,
}

impl ChainState {
    pub(crate) fn load(http_path: &Path, options: &RunOptions) -> Result<Self> {
        let environments: Environments = env::load_environments(http_path)?;
        let (environment, env_vars) =
            env::resolve_environment(&environments, options.env_name.as_deref())?;
        let session = Session::load(http_path)?;
        Ok(Self {
            environment: environment.map(str::to_string),
            env_vars: env_vars.clone(),
            session,
            file_vars: VarMap::new(),
        })
    }

    pub(crate) fn session_key(&self) -> String {
        session::env_key(self.environment.as_deref())
    }

    /// Variables for one request: env files < session < in-place <
    /// globals < CLI, plus the `$historyFolder` built-in (relative to the
    /// `.http` file).
    pub(crate) fn vars_for_with_globals(&self, options: &RunOptions, globals: &VarMap) -> VarMap {
        let mut vars = crate::context::merge_context_vars(
            &self.env_vars,
            self.session.values_ref(&self.session_key()),
        );
        vars.extend(self.file_vars.iter().map(|(k, v)| (k.clone(), v.clone())));
        vars.extend(globals.iter().map(|(k, v)| (k.clone(), v.clone())));
        vars.extend(options.cli_vars.iter().map(|(k, v)| (k.clone(), v.clone())));
        vars
    }

    pub(crate) fn extract_updates(
        &self,
        request: &HttpRequest,
        response: &ExecResponse,
    ) -> Result<VarMap> {
        let mut updates = VarMap::new();
        if request.extract.is_empty() {
            return Ok(updates);
        }
        // Several rules commonly read the same body: decode/parse once.
        let view = super::ResponseView::new(response);
        for rule in &request.extract {
            let value = super::evaluate_source_view(&rule.source, &view).map_err(|reason| {
                HttpcError::Extract {
                    var: rule.name.clone(),
                    from: rule.source.clone(),
                    reason,
                }
            })?;
            updates.insert(rule.name.clone(), value);
        }
        Ok(updates)
    }
}

/// Extract `> name = source` values and publish them to the running
/// chain **without touching disk**. The returned map is accumulated by
/// the caller and persisted once by [`flush_session`]; this keeps
/// `run_all` from rewriting the session file per request while still
/// letting later requests see earlier extractions.
pub(crate) fn apply_extracts(
    chain: &RwLock<ChainState>,
    request: &HttpRequest,
    response: &ExecResponse,
) -> Result<VarMap> {
    let (updates, session_key) = {
        let guard = chain.read().unwrap_or_else(|poison| poison.into_inner());
        (
            guard.extract_updates(request, response)?,
            guard.session_key(),
        )
    };
    chain
        .write()
        .unwrap_or_else(|poison| poison.into_inner())
        .session
        .update(&session_key, &updates);
    Ok(updates)
}

/// Merge every accumulated extraction into the on-disk session in one
/// locked read-modify-write, then publish the merged view to the chain.
pub(crate) fn flush_session(
    chain: &RwLock<ChainState>,
    file: &HttpFile,
    updates: VarMap,
) -> Result<()> {
    if updates.is_empty() {
        return Ok(());
    }
    let session_key = chain
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .session_key();
    let session = Session::update_and_save(&file.path, &session_key, &updates)?;
    chain
        .write()
        .unwrap_or_else(|poison| poison.into_inner())
        .session = session;
    Ok(())
}

/// Live variable view handed to the interceptor engine. Invoked on
/// every `runRequest` call, so variables extracted mid-`run_all` are
/// visible to later hooks. The read guard is taken and released
/// inside the closure — never held across an `.await` (std `RwLock`
/// read locks are not recursively acquirable on Windows).
pub(crate) fn vars_provider(
    chain: &Arc<RwLock<ChainState>>,
    options: &RunOptions,
    globals: &Arc<RwLock<ScriptGlobals>>,
) -> intercept::VarsProvider {
    let chain = Arc::clone(chain);
    let globals = Arc::clone(globals);
    let options = options.clone();
    Arc::new(move || {
        let global_vars = Arc::clone(
            &globals
                .read()
                .unwrap_or_else(|poison| poison.into_inner())
                .variables,
        );
        chain
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .vars_for_with_globals(&options, &global_vars)
    })
}
