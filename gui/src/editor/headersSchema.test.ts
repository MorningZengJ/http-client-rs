import { describe, expect, it } from "vitest";
import {
  HEADERS_SCHEMA,
  HEADERS_SCHEMA_URI,
  HTTP_METHODS,
  KNOWN_HEADERS,
  isKnownHeader,
} from "./headersSchema";

type SchemaNode = {
  type?: string | string[];
  additionalProperties?: unknown;
  properties?: Record<string, SchemaNode>;
  definitions?: Record<string, SchemaNode>;
  anyOf?: SchemaNode[];
  enum?: unknown[];
  propertyNames?: { pattern?: string };
};

const schema = HEADERS_SCHEMA as SchemaNode;

describe("headers schema", () => {
  it("lists the same common headers as the Rust analyzer", () => {
    expect(KNOWN_HEADERS).toHaveLength(22);
    expect(KNOWN_HEADERS).toContain("Content-Type");
    expect(KNOWN_HEADERS).toContain("X-Request-Id");
    expect(HTTP_METHODS).toHaveLength(9);
    expect(HTTP_METHODS).toContain("PURGE");
  });

  it("matches known header names case-insensitively", () => {
    expect(isKnownHeader("content-type")).toBe(true);
    expect(isKnownHeader("  Authorization ")).toBe(true);
    expect(isKnownHeader("X-Client")).toBe(false);
  });

  it("rejects unknown root and rule keys but allows custom headers", () => {
    expect(schema.type).toBe("object");
    expect(schema.additionalProperties).toBe(false);
    expect(schema.definitions?.rule.additionalProperties).toBe(false);
    expect(schema.definitions?.headers.properties?.["Content-Type"]).toBeDefined();
    // Custom header names remain valid through additionalProperties.
    expect(typeof schema.definitions?.headers.additionalProperties).toBe("object");
    expect(schema.definitions?.headers.propertyNames?.pattern).toBeDefined();
  });

  it("offers common methods without rejecting custom ones", () => {
    const method = schema.definitions?.rule.properties?.method;
    expect(method?.anyOf).toBeDefined();
    // No top-level enum: the loader accepts any non-empty method.
    expect(method?.enum).toBeUndefined();
    const serialized = JSON.stringify(method);
    expect(serialized).not.toContain("PROPFIND");
    expect(serialized).toContain("GET");
    expect(serialized).toMatch(/minLength/);
  });

  it("uses a stable schema identifier", () => {
    expect(HEADERS_SCHEMA_URI).toBe("httpc://schemas/headers-rules.json");
  });
});
