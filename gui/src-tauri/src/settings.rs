//! GUI settings: typed model + TOML persistence at the app config dir.
//!
//! The file is the single source of truth — `run` / `completions` /
//! `scan_workspace` read the in-memory copy managed by [`SettingsStore`],
//! and the frontend only mirrors it for live UI effects (font, editor,
//! shortcuts, auto-save). Layout mirrors the proven `config.toml`
//! pattern from the sibling ani-rs project: one serde struct tree with
//! `#[serde(default)]` everywhere, so missing files and unknown/absent
//! fields self-heal to factory defaults.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use httpc_core::facade::run::{ExecOptions, ProxySetting};
use serde::{Deserialize, Serialize};

/// Visual skin — pure presentation data; the frontend applies it.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SkinKind {
    /// The stock "network operations console" (ink + lamp amber).
    #[default]
    Console,
    /// Sheet-metal bevels, LED accents (warm orange).
    Rack,
    /// Flat, neutral, high density (steel blue).
    Ide,
}

/// Proxy mode — the three user-facing choices.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    /// Follow the OS proxy (Windows registry; elsewhere env vars).
    #[default]
    System,
    /// Never proxy.
    Direct,
    /// Use the manual entry below.
    Manual,
}

/// Protocol of a manually configured proxy.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ProxyProtocol {
    #[default]
    Http,
    /// TLS to the proxy itself (`https://` proxy URL).
    Https,
    Socks5,
}

/// Where imported requests are inserted when appending to an existing
/// `.http` file (single-request imports, or "append" for multi-request).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ImportAppendPosition {
    /// Insert before the first existing request.
    Head,
    /// Append after the last existing request.
    #[default]
    Tail,
}

/// One manually configured proxy server.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct ManualProxy {
    pub protocol: ProxyProtocol,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl Default for ManualProxy {
    fn default() -> Self {
        Self {
            protocol: ProxyProtocol::Http,
            host: "127.0.0.1".to_string(),
            port: 7890,
            username: None,
            password: None,
        }
    }
}

impl ManualProxy {
    /// Full proxy URL for reqwest, with percent-encoded credentials.
    /// URL assembly lives in core so the CLI shares the same encoding.
    pub fn to_url(&self) -> String {
        let scheme = match self.protocol {
            ProxyProtocol::Http => "http",
            ProxyProtocol::Https => "https",
            ProxyProtocol::Socks5 => "socks5",
        };
        httpc_core::facade::run::manual_proxy_url(
            scheme,
            &self.host,
            self.port,
            self.username.as_deref(),
            self.password.as_deref(),
        )
    }
}

/// Proxy settings block (persisted as its own TOML table).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ProxySettings {
    pub mode: ProxyMode,
    pub manual: ManualProxy,
    /// Last connection-test URL — persisted so the field echoes back
    /// on the next open (empty/`None` by default, by design).
    pub last_test_url: Option<String>,
}

/// One directory-scoped response-output override.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct OutputRule {
    /// Directory the rule applies to, recursively. Absolute, or
    /// relative to a mounted workspace root (e.g. `A/AA`).
    pub dir: String,
    /// Output directory. Absolute, or relative to the workspace root
    /// that matched the rule. Empty = no override (inherit the nearest
    /// ancestor or the default); the tree UI never stores empty paths.
    pub path: String,
}

/// Response-body output (the files referenced by `<>`).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ResponseOutputSettings {
    /// Write response bodies and insert `<>` references at all.
    /// Off by default; when off a run produces neither.
    pub enabled: bool,
    /// Default output directory; empty = beside the `.http` file.
    /// Absolute, or relative to the workspace root containing the file.
    pub dir: String,
    /// Directory-scoped overrides. The most specific matching `dir`
    /// wins; row order only breaks exact ties.
    pub rules: Vec<OutputRule>,
}

/// Configurable `.http` editor colors (one hex string per theme slot).
///
/// Every field is `#[serde(default)]`, so a partial or hand-edited
/// `[editor_colors]` table heals to the built-in `httpc-dark` palette.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct EditorColorScheme {
    // Syntax tokens
    pub separator: String,
    pub comment: String,
    pub keyword: String,
    pub variable: String,
    pub annotation: String,
    pub attribute_name: String,
    pub attribute_value: String,
    pub string: String,
    pub number: String,
    pub keyword_constant: String,
    /// Custom header names in `.headers.*` rule files.
    pub header_custom: String,
    // Editor chrome
    pub editor_background: String,
    pub editor_foreground: String,
    pub editor_line_highlight_background: String,
    pub editor_line_number_foreground: String,
    pub editor_line_number_active_foreground: String,
    pub editor_cursor_foreground: String,
    pub editor_selection_background: String,
    pub editor_inactive_selection_background: String,
    pub editor_indent_guide_background: String,
    pub editor_indent_guide_active_background: String,
    pub editor_widget_background: String,
    pub editor_widget_border: String,
    pub editor_suggest_widget_background: String,
    pub editor_suggest_widget_border: String,
    pub editor_suggest_widget_selected_background: String,
    pub input_background: String,
    pub input_border: String,
    pub focus_border: String,
    pub scrollbar_slider_background: String,
    pub scrollbar_slider_hover_background: String,
    pub scrollbar_slider_active_background: String,
}

impl Default for EditorColorScheme {
    fn default() -> Self {
        Self {
            separator: "#F2A93B".to_string(),
            comment: "#5F6675".to_string(),
            keyword: "#6BA3F7".to_string(),
            variable: "#F2A93B".to_string(),
            annotation: "#A78BFA".to_string(),
            attribute_name: "#8B93A3".to_string(),
            attribute_value: "#E7E9EE".to_string(),
            string: "#5BD69A".to_string(),
            number: "#FF9F43".to_string(),
            keyword_constant: "#FF9F43".to_string(),
            header_custom: "#4FC3D9".to_string(),
            editor_background: "#0E1116".to_string(),
            editor_foreground: "#E7E9EE".to_string(),
            editor_line_highlight_background: "#161B24".to_string(),
            editor_line_number_foreground: "#3A4254".to_string(),
            editor_line_number_active_foreground: "#8B93A3".to_string(),
            editor_cursor_foreground: "#F2A93B".to_string(),
            editor_selection_background: "#2A3548".to_string(),
            editor_inactive_selection_background: "#1E2633".to_string(),
            editor_indent_guide_background: "#1E242F".to_string(),
            editor_indent_guide_active_background: "#2A3140".to_string(),
            editor_widget_background: "#1A1F29".to_string(),
            editor_widget_border: "#262C38".to_string(),
            editor_suggest_widget_background: "#1A1F29".to_string(),
            editor_suggest_widget_border: "#262C38".to_string(),
            editor_suggest_widget_selected_background: "#2A3140".to_string(),
            input_background: "#13171E".to_string(),
            input_border: "#262C38".to_string(),
            focus_border: "#F2A93B".to_string(),
            scrollbar_slider_background: "#2A314066".to_string(),
            scrollbar_slider_hover_background: "#3A4254AA".to_string(),
            scrollbar_slider_active_background: "#3A4254DD".to_string(),
        }
    }
}

/// The whole settings tree (one `settings.toml`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct AppSettings {
    /// Request timeout in seconds (`run` transport).
    pub request_timeout_secs: u64,
    /// Save all dirty buffers after this many seconds without edits.
    /// `0` disables the idle save entirely (IDEA-style default): saves
    /// then happen on window blur, before a run, on close, and via Ctrl+S.
    pub auto_save_idle_secs: u64,
    /// Monaco `fontFamily`.
    pub font_family: String,
    /// Monaco `fontSize`.
    pub font_size: u32,
    /// Completion prefix matching ignores case when `true`.
    pub completion_ignore_case: bool,
    /// Monaco word wrap.
    pub word_wrap: bool,
    /// Skip TLS certificate validation for outgoing requests
    /// (dangerous; off by default).
    pub trust_all_certs: bool,
    /// Run directory interceptors (`*.interceptor.js|ts`) for requests
    /// (trusted local scripts with network access; on by default).
    pub interceptors_enabled: bool,
    /// Trace interceptor hook lifecycle into each run's results
    /// (phase, duration, boundary snapshot — the execution timeline).
    /// Off by default; script preview runs always trace.
    pub script_debug: bool,
    /// Wall-clock budget per inline handler script, in seconds.
    pub script_timeout_secs: u64,
    /// Allow handler scripts to run shell commands. This is a separate
    /// high-risk opt-in and is **off by default**: enabling interceptors
    /// never enables shell execution.
    pub script_exec_enabled: bool,
    /// Automatically check GitHub Releases at startup and when the
    /// settings dialog opens. Manual "check now" is unaffected.
    pub auto_check_updates: bool,
    /// Download an available update in the background after a check.
    /// Installation always requires explicit confirmation.
    pub auto_download_updates: bool,
    /// Directory names skipped by workspace scans.
    pub ignored_dirs: Vec<String>,
    /// Mounted workspace roots (absolute paths). Backend-owned: roots are
    /// added by the native folder picker (or the one-time localStorage
    /// migration), never by `save_settings`.
    #[serde(default)]
    pub workspace_roots: Vec<String>,
    /// Where imported requests are inserted when appending to a `.http`
    /// file (tail by default).
    pub import_append_position: ImportAppendPosition,
    /// Keyboard shortcut overrides: command id → binding list. The
    /// command registry (ids, defaults, conflict rules) lives in the
    /// frontend (`gui/src/keymap/commands.ts`); this map only persists
    /// what the user changed. An absent command keeps its factory
    /// default, an empty list means explicitly unbound. Keys are
    /// snake_case so TOML emits them as bare keys.
    pub keybindings: BTreeMap<String, Vec<String>>,
    /// Editor shortcut: run the current request (`"ctrl+enter"` form).
    /// Deprecated: superseded by `keybindings`; kept so files written
    /// by older builds still deserialize (resolved as a fallback in the
    /// frontend) and downgrades keep working.
    pub run_request_key: String,
    /// Deprecated: see [`AppSettings::run_request_key`].
    pub run_all_key: String,
    /// Deprecated: see [`AppSettings::run_request_key`].
    pub trigger_suggest_key: String,
    /// Deprecated: see [`AppSettings::run_request_key`].
    pub format_key: String,
    /// Visual skin (see `src/skins/` in the frontend).
    pub skin: SkinKind,
    /// UI language: `"auto"` follows the OS locale; otherwise a
    /// registered language code such as `"en"` or `"zh-CN"`. Kept as a
    /// string so a hand-edited unknown value cannot make the whole
    /// settings file fail to deserialize (which would reset defaults).
    pub language: String,
    pub proxy: ProxySettings,
    /// Auto-saved response bodies and the `<>` references they back.
    pub response_output: ResponseOutputSettings,
    /// Configurable `.http` editor colors.
    pub editor_colors: EditorColorScheme,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            request_timeout_secs: 30,
            auto_save_idle_secs: 0,
            font_family: "'JetBrains Mono', ui-monospace, 'Cascadia Code', Consolas, monospace"
                .to_string(),
            font_size: 13,
            completion_ignore_case: true,
            word_wrap: true,
            trust_all_certs: false,
            interceptors_enabled: true,
            script_debug: false,
            script_timeout_secs: 30,
            script_exec_enabled: false,
            auto_check_updates: true,
            auto_download_updates: false,
            ignored_dirs: [
                "node_modules",
                "target",
                "dist",
                "build",
                "__pycache__",
                ".idea",
            ]
            .iter()
            .map(|name| name.to_string())
            .collect(),
            workspace_roots: Vec::new(),
            import_append_position: ImportAppendPosition::Tail,
            keybindings: BTreeMap::new(),
            run_request_key: "ctrl+enter".to_string(),
            run_all_key: "ctrl+alt+enter".to_string(),
            trigger_suggest_key: "alt+/".to_string(),
            format_key: "ctrl+alt+l".to_string(),
            skin: SkinKind::default(),
            language: "auto".to_string(),
            proxy: ProxySettings::default(),
            response_output: ResponseOutputSettings::default(),
            editor_colors: EditorColorScheme::default(),
        }
    }
}

impl AppSettings {
    /// Transport options for `run` / connection probes, derived from
    /// the current settings (timeout, TLS policy, proxy mode).
    pub fn exec_options(&self) -> ExecOptions {
        let proxy = match self.proxy.mode {
            ProxyMode::Direct => ProxySetting::Direct,
            ProxyMode::System => ProxySetting::System,
            ProxyMode::Manual => {
                let manual = &self.proxy.manual;
                if manual.host.trim().is_empty() {
                    // Misconfiguration: better to follow the system than
                    // fail every request (mirrors ani-rs behavior).
                    ProxySetting::System
                } else {
                    ProxySetting::Manual(manual.to_url())
                }
            }
        };
        ExecOptions {
            timeout: Some(std::time::Duration::from_secs(
                self.request_timeout_secs.max(1),
            )),
            insecure: self.trust_all_certs,
            proxy,
            ..ExecOptions::default()
        }
    }
}

/// In-memory settings cache backed by `settings.toml`.
///
/// Every mutation goes through [`SettingsStore::save_from_frontend`] or
/// [`SettingsStore::set_last_test_url`] so the file and the lock never
/// diverge; reads are lock-only (completions fire per keystroke and must
/// not touch the disk). The inner state is shared by clones so commands
/// can move the store onto a blocking thread.
#[derive(Clone)]
pub struct SettingsStore {
    inner: Arc<SettingsInner>,
}

/// Result of the one-time legacy-root migration.
///
/// `roots` is the effective backend-owned list after the call; `adopted`
/// contains only the roots this call actually added. Callers must grant
/// filesystem access for `adopted` — never for the raw renderer input —
/// so a compromised webview cannot extend the path allowlist by calling
/// the migration command with arbitrary directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationOutcome {
    pub roots: Vec<String>,
    pub adopted: Vec<String>,
}

struct SettingsInner {
    path: PathBuf,
    /// Immutable snapshots: a save publishes a new `Arc` instead of
    /// mutating in place, so readers never hold a lock while using it.
    settings: RwLock<Arc<AppSettings>>,
    /// Serializes disk writes. Reads never take this lock.
    write_lock: Mutex<()>,
}

/// A settings file larger than this is treated as corrupt and heals to
/// defaults instead of stalling startup.
const MAX_SETTINGS_BYTES: u64 = 1024 * 1024;

impl SettingsStore {
    /// Load `path`, falling back to defaults when missing or corrupt
    /// (a corrupt file is only replaced on the next explicit save).
    pub fn open(path: PathBuf) -> Self {
        let settings = httpc_core::facade::fs::read_to_string_capped(&path, MAX_SETTINGS_BYTES)
            .ok()
            .and_then(|text| toml::from_str::<AppSettings>(&text).ok())
            .unwrap_or_default();
        Self {
            inner: Arc::new(SettingsInner {
                path,
                settings: RwLock::new(Arc::new(settings)),
                write_lock: Mutex::new(()),
            }),
        }
    }

    /// Clone of the current settings for callers that need to own or
    /// mutate a copy (settings dialog drafts, tests).
    pub fn get(&self) -> AppSettings {
        self.snapshot().as_ref().clone()
    }

    /// Cheap snapshot of the current settings.
    ///
    /// Readers share one immutable `Arc`, so a save publishes a new
    /// value instead of mutating in place; no lock is held while the
    /// caller reads fields or moves the snapshot onto a blocking thread.
    pub fn snapshot(&self) -> Arc<AppSettings> {
        Arc::clone(
            &self
                .inner
                .settings
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }

    fn write_guard(&self) -> std::sync::MutexGuard<'_, ()> {
        self.inner
            .write_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn current_last_test_url(&self) -> Option<String> {
        self.inner
            .settings
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .proxy
            .last_test_url
            .clone()
    }

    fn current_workspace_roots(&self) -> Vec<String> {
        self.inner
            .settings
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .workspace_roots
            .clone()
    }

    /// Snapshot of the backend-owned workspace roots.
    pub fn workspace_roots(&self) -> Vec<String> {
        self.current_workspace_roots()
    }

    /// Add one root chosen by the native folder picker and persist it.
    /// Deduplicates by comparison key so `C:\ws` and `c:/ws/` agree.
    pub fn add_workspace_root(&self, path: &str) -> Result<Vec<String>, String> {
        let _write = self.write_guard();
        let mut snapshot = self.get();
        let key = httpc_core::facade::workspace::path_key(Path::new(path));
        if !snapshot
            .workspace_roots
            .iter()
            .any(|root| httpc_core::facade::workspace::path_key(Path::new(root)) == key)
        {
            snapshot.workspace_roots.push(path.to_string());
            self.persist_and_publish(snapshot)?;
        }
        Ok(self.current_workspace_roots())
    }

    /// Drop one root (removed from the workspace or deleted from disk).
    pub fn remove_workspace_root(&self, path: &str) -> Result<Vec<String>, String> {
        let _write = self.write_guard();
        let mut snapshot = self.get();
        let key = httpc_core::facade::workspace::path_key(Path::new(path));
        let before = snapshot.workspace_roots.len();
        snapshot
            .workspace_roots
            .retain(|root| httpc_core::facade::workspace::path_key(Path::new(root)) != key);
        if snapshot.workspace_roots.len() != before {
            self.persist_and_publish(snapshot)?;
        }
        Ok(self.current_workspace_roots())
    }

    /// One-time migration of roots that older builds kept in localStorage.
    /// A non-empty backend list wins, so a compromised/replayed call
    /// cannot replace roots the user already has.
    pub fn migrate_workspace_roots(&self, roots: Vec<String>) -> Result<MigrationOutcome, String> {
        let _write = self.write_guard();
        let mut snapshot = self.get();
        if !snapshot.workspace_roots.is_empty() || roots.is_empty() {
            return Ok(MigrationOutcome {
                roots: snapshot.workspace_roots,
                adopted: Vec::new(),
            });
        }
        let mut adopted = Vec::new();
        for root in roots {
            let key = httpc_core::facade::workspace::path_key(Path::new(&root));
            if !snapshot
                .workspace_roots
                .iter()
                .any(|existing| httpc_core::facade::workspace::path_key(Path::new(existing)) == key)
            {
                snapshot.workspace_roots.push(root.clone());
                adopted.push(root);
            }
        }
        if !adopted.is_empty() {
            self.persist_and_publish(snapshot)?;
        }
        Ok(MigrationOutcome {
            roots: self.current_workspace_roots(),
            adopted,
        })
    }

    /// Atomically write `snapshot` to `settings.toml`: temp file + rename,
    /// so a crash mid-write leaves the previous file intact.
    fn persist(&self, snapshot: &AppSettings) -> Result<(), String> {
        let text = toml::to_string_pretty(snapshot).map_err(|err| err.to_string())?;
        if let Some(parent) = self.inner.path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        httpc_core::facade::fs::write_atomic(&self.inner.path, text.as_bytes())
            .map_err(|err| err.to_string())
    }

    /// Persist `settings` under the writer lock, then publish it.
    ///
    /// The caller is responsible for taking [`Self::write_guard`] first.
    fn persist_and_publish(&self, settings: AppSettings) -> Result<(), String> {
        self.persist(&settings)?;
        *self
            .inner
            .settings
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::new(settings);
        Ok(())
    }

    /// Save a settings snapshot arriving from the frontend.
    ///
    /// `last_test_url` and `workspace_roots` are backend-owned: a
    /// connection test or folder picker may have finished while the
    /// settings draft was open, and saving the draft must not roll those
    /// values back or let the renderer grant itself arbitrary roots.
    pub fn save_from_frontend(&self, mut settings: AppSettings) -> Result<(), String> {
        let _write = self.write_guard();
        settings.proxy.last_test_url = self.current_last_test_url();
        settings.workspace_roots = self.current_workspace_roots();
        self.persist_and_publish(settings)
    }

    /// Remember the connection-test URL without touching other (maybe
    /// unsaved) settings — used by `test_connection`.
    pub fn set_last_test_url(&self, url: &str) -> Result<(), String> {
        let _write = self.write_guard();
        let mut snapshot = self.get();
        snapshot.proxy.last_test_url = Some(url.to_string());
        // Publish only after the write succeeds: a failed save must not
        // expose a value the disk does not have.
        self.persist_and_publish(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_url_builds_and_encodes_auth() {
        let mut manual = ManualProxy {
            port: 7897,
            ..ManualProxy::default()
        };
        assert_eq!(manual.to_url(), "http://127.0.0.1:7897");

        manual.protocol = ProxyProtocol::Socks5;
        assert_eq!(manual.to_url(), "socks5://127.0.0.1:7897");

        manual.protocol = ProxyProtocol::Https;
        assert_eq!(manual.to_url(), "https://127.0.0.1:7897");

        manual.protocol = ProxyProtocol::Http;
        manual.username = Some("us:er".into());
        manual.password = Some("p@ss".into());
        assert_eq!(manual.to_url(), "http://us%3Aer:p%40ss@127.0.0.1:7897");
    }

    #[test]
    fn settings_roundtrip_and_default_healing() {
        let dir = std::env::temp_dir().join(format!(
            "httpc-settings-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.toml");

        // Missing file → factory defaults.
        let store = SettingsStore::open(path.clone());
        assert_eq!(store.get(), AppSettings::default());

        // The probe URL is backend-owned; seed it before saving a full
        // snapshot so the roundtrip represents the real command path.
        store.set_last_test_url("https://example.com/ping").unwrap();

        // Save, reload, compare.
        let settings = AppSettings {
            font_size: 15,
            interceptors_enabled: false,
            format_key: "ctrl+shift+f".into(),
            language: "en".into(),
            proxy: ProxySettings {
                mode: ProxyMode::Manual,
                last_test_url: Some("https://example.com/ping".into()),
                ..ProxySettings::default()
            },
            response_output: ResponseOutputSettings {
                enabled: true,
                dir: "D:/http-out".into(),
                rules: vec![OutputRule {
                    dir: "A/AA".into(),
                    path: "D:/http-out/aa".into(),
                }],
            },
            editor_colors: EditorColorScheme {
                variable: "#123456".into(),
                ..EditorColorScheme::default()
            },
            ..AppSettings::default()
        };
        store.save_from_frontend(settings.clone()).unwrap();
        let reloaded = SettingsStore::open(path.clone()).get();
        assert_eq!(reloaded, settings);

        // Unknown field + missing fields → healed defaults, no error.
        std::fs::write(&path, "request_timeout_secs = 5\nfuture_flag = true\n").unwrap();
        let healed = SettingsStore::open(path.clone()).get();
        assert_eq!(healed.request_timeout_secs, 5);
        assert_eq!(healed.font_size, AppSettings::default().font_size);
        assert_eq!(healed.format_key, "ctrl+alt+l");
        assert!(
            healed.interceptors_enabled,
            "missing field heals to the default (enabled)"
        );
        assert_eq!(healed.language, "auto", "missing language heals to auto");
        assert_eq!(healed.auto_save_idle_secs, 0, "idle save is off by default");
        assert!(
            healed.auto_check_updates,
            "automatic update checks default on"
        );
        assert!(
            !healed.auto_download_updates,
            "automatic update downloads default off"
        );
        assert!(
            !healed.response_output.enabled,
            "response output is off when the field is absent"
        );
        assert!(healed.response_output.dir.is_empty());
        assert!(healed.response_output.rules.is_empty());
        assert_eq!(
            healed.editor_colors,
            EditorColorScheme::default(),
            "missing editor colors heal to the built-in palette"
        );

        // An unknown language value is a plain String, so it must not
        // make the whole settings tree fail to deserialize/reset.
        std::fs::write(&path, "request_timeout_secs = 7\nlanguage = \"fr\"\n").unwrap();
        let unknown_language = SettingsStore::open(path.clone()).get();
        assert_eq!(unknown_language.request_timeout_secs, 7);
        assert_eq!(unknown_language.language, "fr");

        // last_test_url persists independently.
        store.save_from_frontend(AppSettings::default()).unwrap();
        store.set_last_test_url("https://x.test/").unwrap();
        let echoed = SettingsStore::open(path).get();
        assert_eq!(
            echoed.proxy.last_test_url.as_deref(),
            Some("https://x.test/")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keybindings_roundtrip_and_heal_missing_table() {
        let dir = std::env::temp_dir().join(format!(
            "httpc-settings-keymap-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.toml");

        let mut settings = AppSettings::default();
        settings.keybindings.insert(
            "run_request".into(),
            vec!["ctrl+shift+enter".into(), "f5".into()],
        );
        settings
            .keybindings
            .insert("trigger_suggest".into(), Vec::new());
        // Unknown ids are forward-compatible: the frontend ignores them,
        // the file round-trips them without error.
        settings
            .keybindings
            .insert("future_command".into(), vec!["ctrl+k".into()]);

        let store = SettingsStore::open(path.clone());
        store.save_from_frontend(settings.clone()).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("[keybindings]"),
            "keybindings are written as a TOML table:\n{text}"
        );
        assert!(
            text.contains("run_request = [")
                && text.contains("\"ctrl+shift+enter\"")
                && text.contains("\"f5\""),
            "binding lists are written as string arrays:\n{text}"
        );

        let reloaded = SettingsStore::open(path.clone()).get();
        assert_eq!(reloaded, settings);
        assert_eq!(
            reloaded.keybindings.get("trigger_suggest"),
            Some(&Vec::new()),
            "an empty list survives as an explicit unbind"
        );

        // A file without the table heals to an empty override map; the
        // frontend registry supplies the factory defaults.
        std::fs::write(&path, "font_size = 15\n").unwrap();
        let healed = SettingsStore::open(path).get();
        assert_eq!(healed.font_size, 15);
        assert!(healed.keybindings.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_auto_save_ms_key_is_ignored() {
        let settings: AppSettings =
            toml::from_str("auto_save_ms = 800\n").expect("unknown keys are ignored");
        assert_eq!(settings.auto_save_idle_secs, 0);
    }

    #[test]
    fn response_output_heals_partial_tables_and_roundtrips_rules() {
        let settings: AppSettings = toml::from_str(
            "[response_output]\nenabled = true\n\n\
             [[response_output.rules]]\ndir = \"B\"\n",
        )
        .expect("a partial response-output table loads");
        assert!(settings.response_output.enabled);
        assert!(settings.response_output.dir.is_empty());
        assert_eq!(settings.response_output.rules.len(), 1);
        assert_eq!(settings.response_output.rules[0].dir, "B");
        assert_eq!(settings.response_output.rules[0].path, "");

        let text = toml::to_string_pretty(&settings).unwrap();
        let reparsed: AppSettings = toml::from_str(&text).unwrap();
        assert_eq!(reparsed, settings, "rules survive a TOML roundtrip");
    }

    #[test]
    fn editor_colors_heal_partial_tables_and_roundtrip() {
        let defaults = EditorColorScheme::default();
        assert_eq!(defaults.attribute_value, "#E7E9EE");
        assert_eq!(defaults.variable, "#F2A93B");
        assert_eq!(defaults.editor_background, "#0E1116");
        assert_eq!(defaults.scrollbar_slider_background, "#2A314066");
        assert_eq!(defaults.header_custom, "#4FC3D9");

        let settings: AppSettings =
            toml::from_str("[editor_colors]\nvariable = \"#123456\"\nfuture_slot = \"#FFFFFF\"\n")
                .expect("a partial editor-color table loads and ignores unknown keys");
        assert_eq!(settings.editor_colors.variable, "#123456");
        assert_eq!(settings.editor_colors.attribute_value, "#E7E9EE");
        assert_eq!(settings.editor_colors.editor_background, "#0E1116");
        assert_eq!(settings.editor_colors.header_custom, "#4FC3D9");

        let text = toml::to_string_pretty(&settings).unwrap();
        let reparsed: AppSettings = toml::from_str(&text).unwrap();
        assert_eq!(reparsed, settings, "editor colors survive a TOML roundtrip");
    }

    #[test]
    fn import_append_position_defaults_to_tail_and_roundtrips() {
        let default: AppSettings = toml::from_str("").expect("empty settings use defaults");
        assert_eq!(
            default.import_append_position,
            ImportAppendPosition::Tail,
            "append at the tail by default"
        );

        let head: AppSettings =
            toml::from_str("import_append_position = \"head\"").expect("head is a valid position");
        assert_eq!(head.import_append_position, ImportAppendPosition::Head);

        let serialized = toml::to_string(&head).expect("serialize settings");
        assert!(
            serialized.contains("import_append_position = \"head\""),
            "position persists as a lowercase string: {serialized}"
        );
    }

    #[test]
    fn exec_options_derive_from_settings() {
        let settings = AppSettings {
            request_timeout_secs: 7,
            trust_all_certs: true,
            ..AppSettings::default()
        };
        let exec = settings.exec_options();
        assert_eq!(exec.timeout, Some(std::time::Duration::from_secs(7)));
        assert!(exec.insecure);
        assert_eq!(exec.proxy, ProxySetting::System);

        let mut settings = settings;
        settings.proxy.mode = ProxyMode::Direct;
        assert_eq!(settings.exec_options().proxy, ProxySetting::Direct);

        settings.proxy.mode = ProxyMode::Manual;
        settings.proxy.manual.host = "10.0.0.2".into();
        settings.proxy.manual.port = 8080;
        assert_eq!(
            settings.exec_options().proxy,
            ProxySetting::Manual("http://10.0.0.2:8080".into())
        );

        // Empty manual host falls back to system rather than failing.
        settings.proxy.manual.host = " ".into();
        assert_eq!(settings.exec_options().proxy, ProxySetting::System);
    }

    fn temp_settings_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "httpc-settings-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn frontend_save_preserves_backend_owned_test_url() {
        let dir = temp_settings_dir("frontend-url");
        let path = dir.join("settings.toml");
        let store = SettingsStore::open(path.clone());
        store.set_last_test_url("http://probe").unwrap();

        // The draft still carries the pre-test URL (None here).
        let draft = AppSettings {
            font_size: 17,
            ..AppSettings::default()
        };
        store.save_from_frontend(draft).unwrap();

        assert_eq!(
            store.get().proxy.last_test_url.as_deref(),
            Some("http://probe")
        );
        let reloaded = SettingsStore::open(path).get();
        assert_eq!(
            reloaded.proxy.last_test_url.as_deref(),
            Some("http://probe")
        );
        assert_eq!(reloaded.font_size, 17);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn workspace_roots_are_backend_owned_and_deduplicated() {
        let dir = temp_settings_dir("workspace-roots");
        let path = dir.join("settings.toml");
        let store = SettingsStore::open(path.clone());

        assert_eq!(
            store.add_workspace_root("C:/ws").unwrap(),
            vec!["C:/ws".to_string()]
        );
        assert_eq!(
            store.add_workspace_root("C:/ws/").unwrap().len(),
            1,
            "separator-only differences dedupe"
        );

        // A frontend save cannot replace or clear backend roots.
        let draft = AppSettings {
            workspace_roots: vec!["C:/evil".into()],
            font_size: 17,
            ..AppSettings::default()
        };
        store.save_from_frontend(draft).unwrap();
        assert_eq!(store.workspace_roots(), vec!["C:/ws".to_string()]);
        assert_eq!(
            SettingsStore::open(path.clone()).workspace_roots(),
            vec!["C:/ws".to_string()]
        );

        // Migration is a no-op once roots exist, and adopts nothing.
        let outcome = store
            .migrate_workspace_roots(vec!["C:/legacy".into()])
            .unwrap();
        assert_eq!(outcome.roots, vec!["C:/ws".to_string()]);
        assert!(outcome.adopted.is_empty());
        assert!(store.remove_workspace_root("C:/ws").unwrap().is_empty());

        // With no backend roots, the one-time migration adopts the list.
        let fresh = SettingsStore::open(dir.join("fresh.toml"));
        let outcome = fresh
            .migrate_workspace_roots(vec!["C:/legacy".into(), "C:/legacy/".into()])
            .unwrap();
        assert_eq!(outcome.roots, vec!["C:/legacy".to_string()]);
        assert_eq!(outcome.adopted, vec!["C:/legacy".to_string()]);
        let outcome = fresh
            .migrate_workspace_roots(vec!["C:/later".into()])
            .unwrap();
        assert_eq!(
            outcome.roots,
            vec!["C:/legacy".to_string()],
            "a second migration cannot replace existing roots"
        );
        assert!(
            outcome.adopted.is_empty(),
            "a second migration adopts nothing"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_save_and_test_url_keep_both_values() {
        let dir = temp_settings_dir("concurrent");
        let path = dir.join("settings.toml");
        let store = SettingsStore::open(path.clone());

        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..50 {
                    let settings = AppSettings {
                        font_size: 18,
                        ..AppSettings::default()
                    };
                    store.save_from_frontend(settings).unwrap();
                }
            });
            scope.spawn(|| {
                for index in 0..50 {
                    store
                        .set_last_test_url(&format!("http://probe/{index}"))
                        .unwrap();
                }
            });
        });

        let settings = store.get();
        assert_eq!(settings.font_size, 18);
        assert_eq!(
            settings.proxy.last_test_url.as_deref(),
            Some("http://probe/49")
        );

        // The on-disk file agrees with the in-memory snapshot.
        let reloaded = SettingsStore::open(path).get();
        assert_eq!(reloaded.font_size, 18);
        assert_eq!(
            reloaded.proxy.last_test_url.as_deref(),
            Some("http://probe/49")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn snapshots_are_shared_until_the_next_publish() {
        let dir = temp_settings_dir("snapshot");
        let path = dir.join("settings.toml");
        let store = SettingsStore::open(path);

        let first = store.snapshot();
        let second = store.snapshot();
        assert!(Arc::ptr_eq(&first, &second), "reads share one snapshot");

        store
            .save_from_frontend(AppSettings {
                font_size: 15,
                ..AppSettings::default()
            })
            .unwrap();
        let third = store.snapshot();
        assert!(
            !Arc::ptr_eq(&second, &third),
            "a save publishes a new value"
        );
        assert_eq!(third.font_size, 15);
        assert_eq!(
            second.font_size,
            AppSettings::default().font_size,
            "old snapshots stay immutable"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
