//! Best-effort source positions for headers in `.headers.*` files.
//!
//! The header-rule loaders deserialize with serde and lose source spans.
//! The editor wants to jump from an inherited header row to the value in
//! the rule file, so this module rescans the same text with small,
//! format-aware scanners. It never fails: an unsupported shape simply
//! yields no position and the editor opens the file at the top.
//!
//! Positions are 0-based; `line` counts `\n`, `column` counts UTF-16 code
//! units from the line start (the unit Monaco uses). The column points at
//! the first byte of the raw value token, quotes included — the same
//! convention as the environment-variable jump.

use std::collections::HashMap;
use std::path::Path;

use crate::text::utf16_len;

/// 0-based source position of one header's value token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeaderPosition {
    pub line: usize,
    pub column: usize,
}

/// Positions for one rule file, split exactly like `RawFile`: the
/// top-level `headers` map plus one map per `rules` entry. Empty-header
/// rules still occupy a slot.
#[derive(Debug, Default)]
pub(crate) struct FilePositions {
    pub top: HashMap<String, HeaderPosition>,
    pub rules: Vec<HashMap<String, HeaderPosition>>,
}

impl FilePositions {
    fn record(&mut self, target: Target, name: &str, position: HeaderPosition) {
        let map = match target {
            Target::Top => &mut self.top,
            Target::Rule(index) => match self.rules.get_mut(index) {
                Some(map) => map,
                None => return,
            },
        };
        // Duplicate names inside one map are rejected by `RawHeaders`, so
        // the first occurrence is always the real one.
        map.entry(name.trim().to_ascii_lowercase())
            .or_insert(position);
    }
}

#[derive(Debug, Clone, Copy)]
enum Target {
    Top,
    Rule(usize),
}

/// Locate every header value in `text`. `path` only selects the format.
pub(crate) fn locate(path: &Path, text: &str) -> FilePositions {
    let index = LineIndex::new(text);
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "json" => {
            let mut positions = FilePositions::default();
            JsonScanner::new(text, &index, &mut positions).parse();
            positions
        }
        "toml" => locate_toml(&index),
        // `.headers.yml` / `.headers.yaml` (and any unknown spelling,
        // matching `header_rules::parse_file`'s YAML fallback).
        _ => locate_yaml(&index),
    }
}

/// Byte offsets of every line start, plus byte/UTF-16 position conversion.
struct LineIndex<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> LineIndex<'a> {
    fn new(text: &'a str) -> Self {
        let mut starts = Vec::with_capacity(text.len() / 32 + 1);
        starts.push(0);
        for (offset, _) in text.match_indices('\n') {
            starts.push(offset + 1);
        }
        Self { text, starts }
    }

    fn count(&self) -> usize {
        self.starts.len()
    }

    /// First content byte of `line`, skipping a UTF-8 BOM on line 0 so
    /// key detection does not see it (columns still count it, matching
    /// Monaco's buffer).
    fn content_start(&self, line: usize) -> usize {
        let start = self.starts[line];
        if line == 0
            && let Some(rest) = self.text[start..].strip_prefix('\u{feff}')
        {
            return self.text.len() - rest.len();
        }
        start
    }

    fn line_end(&self, line: usize) -> usize {
        let start = self.content_start(line);
        let mut end = match self.starts.get(line + 1) {
            // `next` is the byte after the newline; drop the newline.
            Some(&next) => next - 1,
            None => self.text.len(),
        };
        if end > start && self.text.as_bytes().get(end - 1) == Some(&b'\r') {
            end -= 1;
        }
        end
    }

    fn line(&self, line: usize) -> &'a str {
        &self.text[self.content_start(line)..self.line_end(line)]
    }

    fn position(&self, offset: usize) -> HeaderPosition {
        let offset = offset.min(self.text.len());
        let line = self
            .starts
            .partition_point(|&start| start <= offset)
            .saturating_sub(1);
        let line_start = self.starts[line];
        // Clamp an offset inside a char down to its start, matching
        // `text::utf16_column`'s tolerance for bad boundaries.
        let mut end = offset;
        while end > line_start && !self.text.is_char_boundary(end) {
            end -= 1;
        }
        HeaderPosition {
            line,
            // Count UTF-16 units only within this line instead of scanning
            // the whole file prefix twice per header (the old O(file) cost).
            column: utf16_len(&self.text[line_start..end]),
        }
    }
}

// ---------------------------------------------------------------------------
// YAML
// ---------------------------------------------------------------------------

fn locate_yaml(index: &LineIndex<'_>) -> FilePositions {
    let mut positions = FilePositions::default();

    // Locate the two top-level keys. Flow-style values (`headers: {…}`,
    // `rules: […]`) are not segmented; the editor falls back to the file
    // top for those.
    let mut top_headers = None;
    let mut rules = None;
    for line in 0..index.count() {
        let raw = index.line(line);
        let trimmed = raw.trim_start_matches([' ', '\t']);
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" || trimmed == "..." {
            continue;
        }
        if raw.len() != trimmed.len() {
            continue; // not a top-level key
        }
        let Some((key, rest)) = split_yaml_key(trimmed) else {
            continue;
        };
        if key == "headers" && rest.trim().is_empty() {
            top_headers = Some(line);
        } else if key == "rules" && rest.trim().is_empty() {
            rules = Some(line);
        }
    }

    if let Some(line) = top_headers {
        let end = yaml_block_end(index, line, 0);
        collect_yaml_headers(index, line + 1, end, 0, Target::Top, &mut positions);
    }
    if let Some(line) = rules {
        let end = yaml_rules_block_end(index, line, 0);
        collect_yaml_rules(index, line + 1, end, &mut positions);
    }
    positions
}

/// Split `key: value` / `key:` from the start of `line`. Returns the key
/// and the remainder after the colon (leading spaces removed).
fn split_yaml_key(line: &str) -> Option<(&str, &str)> {
    let bytes = line.as_bytes();
    match bytes.first().copied() {
        Some(quote @ (b'\'' | b'"')) => {
            let mut index = 1;
            while index < bytes.len() {
                if bytes[index] == quote {
                    // YAML single-quoted scalars escape a quote by doubling.
                    if quote == b'\'' && bytes.get(index + 1) == Some(&quote) {
                        index += 2;
                        continue;
                    }
                    break;
                }
                if quote == b'"' && bytes[index] == b'\\' {
                    index += 2;
                    continue;
                }
                index += 1;
            }
            if index >= bytes.len() {
                return None;
            }
            let key = &line[1..index];
            let mut after = index + 1;
            while matches!(bytes.get(after).copied(), Some(b' ' | b'\t')) {
                after += 1;
            }
            if bytes.get(after) != Some(&b':') {
                return None;
            }
            Some((key, line[after + 1..].trim_start_matches([' ', '\t'])))
        }
        Some(_) => {
            let colon = line.find(':')?;
            let after = &line[colon + 1..];
            if !after.is_empty() && !after.starts_with([' ', '\t']) {
                return None;
            }
            let key = line[..colon].trim_end();
            if key.is_empty() {
                return None;
            }
            Some((key, after.trim_start_matches([' ', '\t'])))
        }
        None => None,
    }
}

/// Exclusive end of the block opened by the key on `key_line` at
/// `key_indent`: the first following non-blank, non-comment line whose
/// indentation is not deeper.
fn yaml_block_end(index: &LineIndex<'_>, key_line: usize, key_indent: usize) -> usize {
    for line in key_line + 1..index.count() {
        let raw = index.line(line);
        let trimmed = raw.trim_start_matches([' ', '\t']);
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" || trimmed == "..." {
            continue;
        }
        if raw.len() - trimmed.len() <= key_indent {
            return line;
        }
    }
    index.count()
}

/// Exclusive end of a `rules:` block. Unlike a headers map, YAML allows
/// the sequence items to sit at the key's own indentation (indentless
/// sequences), so same-indent `- ` lines stay inside the block.
fn yaml_rules_block_end(index: &LineIndex<'_>, key_line: usize, key_indent: usize) -> usize {
    for line in key_line + 1..index.count() {
        let raw = index.line(line);
        let trimmed = raw.trim_start_matches([' ', '\t']);
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" || trimmed == "..." {
            continue;
        }
        let indent = raw.len() - trimmed.len();
        let is_item = trimmed == "-" || trimmed.starts_with("- ") || trimmed.starts_with("-\t");
        if indent == key_indent && is_item {
            continue;
        }
        if indent <= key_indent {
            return line;
        }
    }
    index.count()
}

/// Record every `Name: value` entry at the map's single entry indentation.
fn collect_yaml_headers(
    index: &LineIndex<'_>,
    start: usize,
    end: usize,
    key_indent: usize,
    target: Target,
    positions: &mut FilePositions,
) {
    let entry_indent = (start..end)
        .filter_map(|line| {
            let raw = index.line(line);
            let trimmed = raw.trim_start_matches([' ', '\t']);
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('-') {
                return None;
            }
            let indent = raw.len() - trimmed.len();
            (indent > key_indent && split_yaml_key(trimmed).is_some()).then_some(indent)
        })
        .min();
    let Some(entry_indent) = entry_indent else {
        return;
    };

    for line in start..end {
        let raw = index.line(line);
        let trimmed = raw.trim_start_matches([' ', '\t']);
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('-') {
            continue;
        }
        if raw.len() - trimmed.len() != entry_indent {
            continue;
        }
        let Some((name, rest)) = split_yaml_key(trimmed) else {
            continue;
        };
        // Structured values (maps, lists, block scalars, anchors, tags)
        // are not valid header values; a parsed file would have rejected
        // them, so do not point at them.
        if rest.starts_with(['{', '[', '|', '>', '&', '*', '!']) {
            continue;
        }
        let value_offset = index.content_start(line) + entry_indent + (trimmed.len() - rest.len());
        positions.record(target, name, index.position(value_offset));
    }
}

/// Walk the `rules:` block and segment each sequence item's `headers:`
/// map. Rule indexes match `RawFile::rules` (one slot per item).
fn collect_yaml_rules(
    index: &LineIndex<'_>,
    start: usize,
    end: usize,
    positions: &mut FilePositions,
) {
    let item_indent = (start..end)
        .filter_map(|line| {
            let raw = index.line(line);
            let trimmed = raw.trim_start_matches([' ', '\t']);
            let is_item = trimmed == "-" || trimmed.starts_with("- ") || trimmed.starts_with("-\t");
            is_item.then(|| raw.len() - trimmed.len())
        })
        .min();
    let Some(item_indent) = item_indent else {
        return;
    };

    let items: Vec<usize> = (start..end)
        .filter(|&line| {
            let raw = index.line(line);
            let trimmed = raw.trim_start_matches([' ', '\t']);
            raw.len() - trimmed.len() == item_indent
                && (trimmed == "-" || trimmed.starts_with("- ") || trimmed.starts_with("-\t"))
        })
        .collect();

    for (rule, &item_line) in items.iter().enumerate() {
        positions.rules.push(HashMap::new());
        let item_end = items.get(rule + 1).copied().unwrap_or(end);
        let raw = index.line(item_line);
        let trimmed = raw.trim_start_matches([' ', '\t']);
        let after_dash = trimmed.strip_prefix('-').unwrap_or(trimmed);
        let spaces = after_dash.len() - after_dash.trim_start_matches([' ', '\t']).len();
        let inline = after_dash.trim_start_matches([' ', '\t']);

        // `- headers:` puts the map key on the item line itself.
        if let Some((key, rest)) = split_yaml_key(inline)
            && key == "headers"
            && rest.trim().is_empty()
        {
            let key_indent = item_indent + 1 + spaces;
            let block_end = yaml_block_end(index, item_line, key_indent).min(item_end);
            collect_yaml_headers(
                index,
                item_line + 1,
                block_end,
                key_indent,
                Target::Rule(rule),
                positions,
            );
            continue;
        }

        // Otherwise the item's `headers:` key is a nested line.
        for line in item_line + 1..item_end {
            let raw = index.line(line);
            let trimmed = raw.trim_start_matches([' ', '\t']);
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let indent = raw.len() - trimmed.len();
            if indent <= item_indent {
                continue;
            }
            let Some((key, rest)) = split_yaml_key(trimmed) else {
                continue;
            };
            if key == "headers" && rest.trim().is_empty() {
                let block_end = yaml_block_end(index, line, indent).min(item_end);
                collect_yaml_headers(
                    index,
                    line + 1,
                    block_end,
                    indent,
                    Target::Rule(rule),
                    positions,
                );
                break;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// JSON
// ---------------------------------------------------------------------------

/// Minimal string/escape-aware JSON walker. The file already parsed with
/// serde_json, so this only needs to track container context and byte
/// offsets; it degrades gracefully on anything unexpected.
struct JsonScanner<'a, 'out> {
    text: &'a str,
    bytes: &'a [u8],
    index: &'a LineIndex<'a>,
    pos: usize,
    positions: &'out mut FilePositions,
}

impl<'a, 'out> JsonScanner<'a, 'out> {
    fn new(text: &'a str, index: &'a LineIndex<'a>, positions: &'out mut FilePositions) -> Self {
        Self {
            text,
            bytes: text.as_bytes(),
            index,
            pos: 0,
            positions,
        }
    }

    fn parse(mut self) {
        self.skip_whitespace();
        if self.peek() == Some(b'{') {
            self.parse_root_object();
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, byte: u8) -> bool {
        self.skip_whitespace();
        if self.peek() == Some(byte) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn parse_root_object(&mut self) {
        if !self.expect(b'{') {
            return;
        }
        loop {
            self.skip_whitespace();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return;
            }
            let Some(key) = self.parse_string() else {
                return;
            };
            if !self.expect(b':') {
                return;
            }
            self.skip_whitespace();
            match key.as_str() {
                "headers" if self.peek() == Some(b'{') => {
                    self.parse_headers_object(Target::Top);
                }
                "rules" if self.peek() == Some(b'[') => self.parse_rules_array(),
                _ => self.skip_value(),
            }
            if !self.after_value() {
                return;
            }
        }
    }

    fn parse_rules_array(&mut self) {
        if !self.expect(b'[') {
            return;
        }
        loop {
            self.skip_whitespace();
            if self.peek() == Some(b']') {
                self.pos += 1;
                return;
            }
            let rule = self.positions.rules.len();
            self.positions.rules.push(HashMap::new());
            if self.peek() == Some(b'{') {
                self.parse_rule_object(rule);
            } else {
                self.skip_value();
            }
            if !self.after_value() {
                return;
            }
        }
    }

    fn parse_rule_object(&mut self, rule: usize) {
        if !self.expect(b'{') {
            return;
        }
        loop {
            self.skip_whitespace();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return;
            }
            let Some(key) = self.parse_string() else {
                return;
            };
            if !self.expect(b':') {
                return;
            }
            self.skip_whitespace();
            if key == "headers" && self.peek() == Some(b'{') {
                self.parse_headers_object(Target::Rule(rule));
            } else {
                self.skip_value();
            }
            if !self.after_value() {
                return;
            }
        }
    }

    fn parse_headers_object(&mut self, target: Target) {
        if !self.expect(b'{') {
            return;
        }
        loop {
            self.skip_whitespace();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return;
            }
            let Some(key) = self.parse_string() else {
                return;
            };
            if !self.expect(b':') {
                return;
            }
            self.skip_whitespace();
            let value_start = self.pos;
            let structured = matches!(self.peek(), Some(b'{' | b'['));
            if !structured {
                self.positions
                    .record(target, &key, self.index.position(value_start));
            }
            self.skip_value();
            if !self.after_value() {
                return;
            }
        }
    }

    /// Consume a comma or the closing bracket. Returns false when the
    /// structure could not be followed.
    fn after_value(&mut self) -> bool {
        self.skip_whitespace();
        match self.peek() {
            Some(b',') => {
                self.pos += 1;
                true
            }
            Some(b'}' | b']') => true,
            _ => false,
        }
    }

    fn skip_value(&mut self) {
        self.skip_whitespace();
        match self.peek() {
            Some(b'{') => {
                self.pos += 1;
                loop {
                    self.skip_whitespace();
                    if self.peek() == Some(b'}') {
                        self.pos += 1;
                        return;
                    }
                    if self.parse_string().is_none() || !self.expect(b':') {
                        return;
                    }
                    self.skip_value();
                    if !self.after_value() {
                        return;
                    }
                }
            }
            Some(b'[') => {
                self.pos += 1;
                loop {
                    self.skip_whitespace();
                    if self.peek() == Some(b']') {
                        self.pos += 1;
                        return;
                    }
                    self.skip_value();
                    if !self.after_value() {
                        return;
                    }
                }
            }
            Some(b'"') => {
                let _ = self.parse_string();
            }
            Some(_) => {
                while let Some(byte) = self.peek() {
                    if matches!(byte, b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n') {
                        break;
                    }
                    self.pos += 1;
                }
            }
            None => {}
        }
    }

    fn parse_string(&mut self) -> Option<String> {
        self.skip_whitespace();
        if self.peek() != Some(b'"') {
            return None;
        }
        self.pos += 1;
        let start = self.pos;
        let mut escaped = false;
        while let Some(byte) = self.peek() {
            if escaped {
                escaped = false;
                self.pos += 1;
                continue;
            }
            match byte {
                b'\\' => {
                    escaped = true;
                    self.pos += 1;
                }
                b'"' => {
                    let raw = &self.text[start..self.pos];
                    self.pos += 1;
                    return Some(decode_json_string(raw));
                }
                _ => self.pos += 1,
            }
        }
        None
    }
}

fn decode_json_string(raw: &str) -> String {
    if !raw.contains('\\') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('/') => out.push('/'),
            Some('b') => out.push('\u{0008}'),
            Some('f') => out.push('\u{000c}'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let high = chars.by_ref().take(4).collect::<String>();
                let Ok(mut code) = u32::from_str_radix(&high, 16) else {
                    continue;
                };
                if (0xd800..=0xdbff).contains(&code)
                    && chars.next() == Some('\\')
                    && chars.next() == Some('u')
                {
                    let low = chars.by_ref().take(4).collect::<String>();
                    if let Ok(low) = u32::from_str_radix(&low, 16) {
                        code = 0x10000 + ((code - 0xd800) << 10) + (low.saturating_sub(0xdc00));
                    }
                }
                if let Some(ch) = char::from_u32(code) {
                    out.push(ch);
                }
            }
            Some(other) => out.push(other),
            None => break,
        }
    }
    out
}

// ---------------------------------------------------------------------------
// TOML
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TomlSection {
    Other,
    Top,
    RuleHeaders(usize),
}

fn locate_toml(index: &LineIndex<'_>) -> FilePositions {
    let mut positions = FilePositions::default();
    let mut section = TomlSection::Other;
    let mut current_rule = None;

    for line in 0..index.count() {
        let raw = index.line(line);
        let trimmed = raw.trim_start_matches([' ', '\t']);
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        if let Some(name) = toml_table_name(trimmed) {
            let name = name.trim();
            if name == "headers" {
                section = TomlSection::Top;
            } else if name == "rules" {
                let rule = positions.rules.len();
                positions.rules.push(HashMap::new());
                current_rule = Some(rule);
                section = TomlSection::Other;
            } else if name == "rules.headers" {
                section = match current_rule {
                    Some(rule) => TomlSection::RuleHeaders(rule),
                    None => TomlSection::Other,
                };
            } else {
                section = TomlSection::Other;
            }
            continue;
        }

        let target = match section {
            TomlSection::Top => Target::Top,
            TomlSection::RuleHeaders(rule) => Target::Rule(rule),
            TomlSection::Other => continue,
        };
        let Some((name, rest)) = split_toml_key_value(trimmed) else {
            continue;
        };
        if rest.starts_with('{')
            || rest.starts_with('[')
            || rest.starts_with("\"\"\"")
            || rest.starts_with("'''")
        {
            continue; // structured / multiline values cannot be headers
        }
        let indent = raw.len() - trimmed.len();
        let value_offset = index.content_start(line) + indent + (trimmed.len() - rest.len());
        positions.record(target, name, index.position(value_offset));
    }
    positions
}

/// Table name of a `[table]` / `[[array]]` line, or `None` when the line
/// is not a table header.
fn toml_table_name(line: &str) -> Option<&str> {
    let line = line.split('#').next().unwrap_or(line).trim_end();
    if let Some(rest) = line.strip_prefix("[[") {
        return rest.strip_suffix("]]").map(str::trim);
    }
    line.strip_prefix('[')?.strip_suffix(']').map(str::trim)
}

/// Split `key = value` from a TOML line. Returns the key and the value
/// remainder (leading spaces removed).
fn split_toml_key_value(line: &str) -> Option<(&str, &str)> {
    let bytes = line.as_bytes();
    let (key, after) = match bytes.first().copied() {
        Some(quote @ (b'\'' | b'"')) => {
            let mut index = 1;
            while index < bytes.len() {
                if bytes[index] == quote {
                    break;
                }
                index += 1;
            }
            if index >= bytes.len() {
                return None;
            }
            let mut equals = index + 1;
            while matches!(bytes.get(equals).copied(), Some(b' ' | b'\t')) {
                equals += 1;
            }
            if bytes.get(equals) != Some(&b'=') {
                return None;
            }
            (&line[1..index], &line[equals + 1..])
        }
        Some(_) => {
            let equals = line.find('=')?;
            (line[..equals].trim_end(), &line[equals + 1..])
        }
        None => return None,
    };
    if key.is_empty() {
        return None;
    }
    let after = after.trim_start_matches([' ', '\t']);
    Some((key, after))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn yaml(text: &str) -> FilePositions {
        locate(Path::new("rules.headers.yml"), text)
    }

    #[test]
    fn yaml_positions_for_top_level_and_rules() {
        let text = "headers:\n  X-Client: httpc\nrules:\n  - method: POST\n    headers:\n      Authorization: 'Bearer x'\n  - headers:\n      X-Other: 2\n";
        let positions = yaml(text);

        assert_eq!(
            positions.top.get("x-client"),
            Some(&HeaderPosition {
                line: 1,
                column: 12
            })
        );
        assert_eq!(positions.rules.len(), 2);
        assert_eq!(
            positions.rules[0].get("authorization"),
            Some(&HeaderPosition {
                line: 5,
                column: 21
            })
        );
        assert_eq!(
            positions.rules[1].get("x-other"),
            Some(&HeaderPosition {
                line: 7,
                column: 15
            })
        );
    }

    #[test]
    fn yaml_skips_commented_headers_and_non_header_keys() {
        let text = "headers:\n  # X-Fake: nope\n  method: GET\n  X-Real: '1'\n";
        let positions = yaml(text);

        assert_eq!(
            positions.top.get("x-real"),
            Some(&HeaderPosition {
                line: 3,
                column: 10
            })
        );
        assert!(!positions.top.contains_key("x-fake"));
        assert_eq!(
            positions.top.get("method"),
            Some(&HeaderPosition {
                line: 2,
                column: 10
            }),
            "a syntactically valid header name is still locatable"
        );
    }

    #[test]
    fn yaml_rule_without_headers_keeps_its_slot() {
        let text = "rules:\n  - method: GET\n  - headers:\n      X-A: 1\n";
        let positions = yaml(text);

        assert_eq!(positions.rules.len(), 2);
        assert!(positions.rules[0].is_empty());
        assert_eq!(
            positions.rules[1].get("x-a"),
            Some(&HeaderPosition {
                line: 3,
                column: 11
            })
        );
    }

    #[test]
    fn yaml_indentless_rule_sequence_is_located() {
        let text = "rules:\n- headers:\n    X-A: 1\n";
        let positions = yaml(text);
        assert_eq!(positions.rules.len(), 1);
        assert_eq!(
            positions.rules[0].get("x-a"),
            Some(&HeaderPosition { line: 2, column: 9 })
        );
    }

    #[test]
    fn json_positions_for_top_level_and_rules() {
        let text = r#"{"headers": {"X-A": "1"}, "rules": [{"headers": {"X-B": 2}}]}"#;
        let positions = locate(Path::new(".headers.json"), text);

        assert_eq!(
            positions.top.get("x-a").copied(),
            Some(HeaderPosition {
                line: 0,
                column: text.find("\"1\"").unwrap(),
            })
        );
        assert_eq!(positions.rules.len(), 1);
        assert_eq!(
            positions.rules[0].get("x-b").copied(),
            Some(HeaderPosition {
                line: 0,
                column: text.find('2').unwrap(),
            })
        );
    }

    #[test]
    fn json_positions_for_pretty_rules() {
        let text = "{\n  \"rules\": [\n    {\n      \"method\": \"POST\",\n      \"headers\": {\n        \"X-A\": \"1\"\n      }\n    },\n    {}\n  ]\n}\n";
        let positions = locate(Path::new(".headers.json"), text);

        assert_eq!(positions.rules.len(), 2);
        assert_eq!(
            positions.rules[0].get("x-a"),
            Some(&HeaderPosition {
                line: 5,
                column: 15
            })
        );
        assert!(positions.rules[1].is_empty());
    }

    #[test]
    fn toml_positions_for_tables_and_array_of_tables() {
        let text = "[headers]\nX-A = \"1\"\n[[rules]]\n[rules.headers]\nX-B = '2'\n";
        let positions = locate(Path::new(".headers.toml"), text);

        assert_eq!(
            positions.top.get("x-a"),
            Some(&HeaderPosition { line: 1, column: 6 })
        );
        assert_eq!(positions.rules.len(), 1);
        assert_eq!(
            positions.rules[0].get("x-b"),
            Some(&HeaderPosition { line: 4, column: 6 })
        );
    }

    #[test]
    fn utf16_columns_count_surrogate_pairs() {
        let index = LineIndex::new("😀x\n");
        assert_eq!(
            index.position("😀".len()),
            HeaderPosition { line: 0, column: 2 }
        );
    }

    #[test]
    fn line_text_strips_crlf() {
        let index = LineIndex::new("a\r\nb\r\n");
        assert_eq!(index.line(0), "a");
        assert_eq!(index.line(1), "b");
        assert_eq!(index.line(2), "");
    }

    #[test]
    fn crlf_and_bom_keep_line_zero_aligned() {
        let text = "\u{feff}headers:\r\n  X-A: '1'\r\n";
        let positions = yaml(text);
        assert_eq!(
            positions.top.get("x-a"),
            Some(&HeaderPosition { line: 1, column: 7 })
        );
    }

    #[test]
    fn unsupported_shapes_degrade_to_no_positions() {
        assert!(
            yaml("headers: {X-A: 1}\nrules: [{headers: {X-B: 2}}]\n")
                .top
                .is_empty()
        );
        assert!(
            locate(
                Path::new(".headers.toml"),
                "rules = [{ headers = { X-A = \"1\" } }]\n"
            )
            .rules
            .is_empty()
        );
    }
}
