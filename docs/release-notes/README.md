# Release notes

One directory per version, one Markdown file per shipped locale:

```
docs/release-notes/<version>/en.md      # required: fallback language
docs/release-notes/<version>/zh-CN.md
```

Use the GUI language codes from `gui/src/i18n/languages.ts` (`en`, `zh-CN`).

- `en.md` is the fallback. Its text is written to `latest.json` as `notes`,
  so clients that do not understand `notes_i18n` still show readable notes.
- Every `<locale>.md` in the directory is embedded in `latest.json` under
  `notes_i18n`; the in-app update dialog picks the file matching the UI
  language and falls back to English.
- The GitHub Release body combines all languages into one document.
- The release scripts discover the directory automatically; override it
  with `--notes-dir` or use a single `--notes-file` as before.
- Commit the notes before running `--publish`; publishing requires a clean
  working tree.
