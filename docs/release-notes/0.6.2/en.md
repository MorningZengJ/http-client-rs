httpc 0.6.2

- Ctrl+Click on a variable now resolves environment files only for the selected environment; when no environment is selected or it does not define the name, the editor opens the environment picker, for both `.http` tabs and header-rule files
- External file changes are reconciled when the window regains focus or the active tab switches, with debug counters for file-change events and silent disk reloads
- The editor now syncs store content once it becomes ready and after Monaco swaps in a reused model, so the buffer no longer drifts from the store
- Running a request now reveals the Exchange window and expands a collapsed Response section
- Path containment checks now resolve paths through their nearest existing ancestor, so save targets under short-named or symlinked directories are compared consistently with workspace roots
- CI and release automation: GitHub Actions runs the Rust and frontend checks plus version consistency on Windows for pushes and pull requests, and pushing a `v<major>.<minor>.<patch>` tag reruns the checks, builds the NSIS installer, and publishes the GitHub Release with `latest.json`; `scripts/release.mjs` gained `--notes-from-tag` and `--publish` now pushes the version commit and tag
