httpc 0.2.0

- Added automatic update checks and in-app updates (GitHub Releases, official tauri-plugin-updater)
- Settings → Updates: current version, check now, auto-check toggle, auto-download toggle
- The user confirms download and install after an update is found; "Later" and "Skip this version" are supported
- Added the update banner, status-bar entry, and release notes / progress dialog
- Saves unsaved files before installing; a failed install stays retryable
