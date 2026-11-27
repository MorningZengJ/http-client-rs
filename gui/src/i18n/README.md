# App i18n

English (`en.ts`) is the **source language and type source**. Every other
locale is a translation derived from it and must keep the same key shape.

## Adding a language

1. Create `<code>.ts` (for example `ja.ts`) from `en.ts` and translate every
   value. Keep plural suffixes shaped like English; the target language's
   i18next plural rule decides which form is used at runtime.
2. Register it in `languages.ts`:

   ```ts
   { code: "ja", nativeName: "日本語", resource: ja, aliases: ["ja"], prefixes: ["ja-"] },
   ```

   `nativeName` is shown in the settings picker as-is.
3. Run `npm run lint && npm test`. The key-parity test automatically includes
   the new locale and fails on missing/extra keys.
4. Add `README.<code>.md` at the repo root, mirroring `README.md` (same heading
   levels and code-fence count), and add it to the language switcher at the top
   of every README.

Unmatched locales and unknown persisted values fall back to English. Partial
translations are not expected: `satisfies typeof en` plus the parity test make
missing keys a compile/test failure.
