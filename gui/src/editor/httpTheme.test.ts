import { describe, expect, it } from "vitest";
import {
  DEFAULT_EDITOR_COLORS,
  buildHttpTheme,
  isValidHexColor,
  resolveEditorColors,
} from "./httpTheme";

describe("editor color scheme", () => {
  it("keeps the built-in defaults (white header values, amber variables)", () => {
    expect(DEFAULT_EDITOR_COLORS.attribute_value).toBe("#E7E9EE");
    expect(DEFAULT_EDITOR_COLORS.variable).toBe("#F2A93B");
    expect(DEFAULT_EDITOR_COLORS.editor_background).toBe("#0E1116");
    expect(DEFAULT_EDITOR_COLORS.scrollbar_slider_background).toBe("#2A314066");
    expect(Object.keys(DEFAULT_EDITOR_COLORS)).toHaveLength(32);
  });

  it("validates 6- and 8-digit hex colors", () => {
    expect(isValidHexColor("#F2A93B")).toBe(true);
    expect(isValidHexColor("#2A314066")).toBe(true);
    expect(isValidHexColor("#abc")).toBe(false);
    expect(isValidHexColor("F2A93B")).toBe(false);
    expect(isValidHexColor("nope")).toBe(false);
  });

  it("falls back to defaults for missing or invalid entries", () => {
    expect(resolveEditorColors()).toEqual(DEFAULT_EDITOR_COLORS);
    expect(resolveEditorColors(null)).toEqual(DEFAULT_EDITOR_COLORS);

    const resolved = resolveEditorColors({
      variable: "#123456",
      comment: "not-a-color",
      unknown_slot: "#FFFFFF",
    } as Partial<typeof DEFAULT_EDITOR_COLORS>);
    expect(resolved.variable).toBe("#123456");
    expect(resolved.comment).toBe(DEFAULT_EDITOR_COLORS.comment);
    expect(resolved.attribute_value).toBe("#E7E9EE");
  });

  it("accepts alpha colors for the scrollbar sliders", () => {
    const resolved = resolveEditorColors({
      scrollbar_slider_background: "#11223344",
    });
    expect(resolved.scrollbar_slider_background).toBe("#11223344");
  });

  it("builds the Monaco theme from the scheme", () => {
    const theme = buildHttpTheme(DEFAULT_EDITOR_COLORS);
    const valueRule = theme.rules.find((rule) => rule.token === "attribute.value");
    expect(valueRule?.foreground).toBe("E7E9EE");
    expect(theme.rules.every((rule) => /^[0-9A-Fa-f]{6}$/.test(rule.foreground ?? ""))).toBe(true);

    expect(theme.inherit).toBe(false);
    expect(theme.colors["editor.background"]).toBe("#0E1116");
    expect(theme.colors["editor.foreground"]).toBe("#E7E9EE");
    expect(theme.colors["focusBorder"]).toBe("#F2A93B");
    expect(theme.colors["scrollbarSlider.background"]).toBe("#2A314066");
  });

  it("maps every scheme category into the theme", () => {
    const theme = buildHttpTheme(DEFAULT_EDITOR_COLORS);
    expect(new Set(theme.rules.map((rule) => rule.token))).toEqual(
      new Set([
        "separator",
        "comment",
        "keyword",
        "variable",
        "annotation",
        "attribute.name",
        "attribute.value",
        "string",
        "number",
        "keyword.constant",
        // Other language features and header semantic tokens.
        "type",
        "operators",
        "tag",
        "key",
        "metatag",
        "delimiter",
        "punctuation",
        "string.key.json",
        "keyword.json",
        "knownHeader",
        "customHeader",
      ]),
    );
    expect(Object.keys(theme.colors)).toHaveLength(21);
  });

  it("colors known header names separately from custom ones", () => {
    const theme = buildHttpTheme(DEFAULT_EDITOR_COLORS);
    const known = theme.rules.find((rule) => rule.token === "knownHeader");
    const custom = theme.rules.find((rule) => rule.token === "customHeader");
    expect(known?.foreground).toBe(DEFAULT_EDITOR_COLORS.keyword.replace("#", ""));
    expect(known?.fontStyle).toBe("bold");
    expect(custom?.foreground).toBe(DEFAULT_EDITOR_COLORS.header_custom.replace("#", ""));
  });
});
