import { describe, expect, it } from "vitest";
import { parsePostman } from "./postman";
import { renderImportedHttp } from "./renderHttp";

function collection(overrides: Record<string, unknown> = {}): string {
  return JSON.stringify({
    info: {
      name: "Demo API",
      schema: "https://schema.getpostman.com/json/collection/v2.1.0/collection.json",
    },
    item: [],
    ...overrides,
  });
}

describe("parsePostman", () => {
  it("flattens folders and maps URLs, headers and bodies", () => {
    const text = collection({
      variable: [
        { key: "baseUrl", value: "https://api.test" },
        { key: "token", value: "s3cret", type: "secret" },
        { key: "empty", value: "" },
      ],
      auth: {
        type: "bearer",
        bearer: [{ key: "token", value: "{{token}}" }],
      },
      item: [
        {
          name: "Folder",
          item: [
            {
              name: "Create",
              request: {
                method: "POST",
                url: {
                  raw: "{{baseUrl}}/items/:id",
                  variable: [{ key: "id", value: "7" }],
                },
                header: [
                  { key: "Content-Type", value: "application/json" },
                  { key: "X-Off", value: "1", disabled: true },
                ],
                body: {
                  mode: "raw",
                  raw: '{"a":1}',
                  options: { raw: { language: "json" } },
                },
              },
            },
            {
              name: "Form",
              request: {
                method: "POST",
                url: "{{baseUrl}}/form",
                body: {
                  mode: "urlencoded",
                  urlencoded: [
                    { key: "a", value: "1" },
                    { key: "b", value: "x y" },
                  ],
                },
              },
            },
          ],
        },
        {
          name: "Get",
          request: { method: "GET", url: "https://api.test/get" },
        },
      ],
    });

    const result = parsePostman(text);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.title).toBe("Demo API");
    expect(result.result.requests.map((req) => req.name)).toEqual([
      "Folder / Create",
      "Folder / Form",
      "Get",
    ]);

    const create = result.result.requests[0];
    expect(create.url).toBe("{{baseUrl}}/items/{{id}}");
    expect(create.body).toBe('{\n  "a": 1\n}');
    expect(create.headers).toEqual([
      ["Content-Type", "application/json"],
      ["Authorization", "Bearer {{token}}"],
    ]);

    const form = result.result.requests[1];
    expect(form.body).toBe("a = 1 &\nb = x y");
    expect(form.headers).toContainEqual([
      "Content-Type",
      "application/x-www-form-urlencoded",
    ]);

    expect(result.result.variables.map((variable) => variable.name)).toEqual(
      expect.arrayContaining(["baseUrl", "token", "id"]),
    );
    expect(result.result.variableRefs).toEqual(
      expect.arrayContaining(["baseUrl", "id", "token"]),
    );
    expect(result.result.warnings.map((warning) => warning.code)).toContain(
      "secretVariables",
    );
  });

  it("encodes basic auth when values are concrete", () => {
    const text = collection({
      item: [
        {
          name: "Basic",
          request: {
            method: "GET",
            url: "https://api.test/basic",
            auth: {
              type: "basic",
              basic: [
                { key: "username", value: "bob" },
                { key: "password", value: "pw" },
              ],
            },
          },
        },
      ],
    });
    const result = parsePostman(text);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].headers).toContainEqual([
      "Authorization",
      "Basic Ym9iOnB3",
    ]);
  });

  it("uses a credentials placeholder when basic auth has variables", () => {
    const text = collection({
      item: [
        {
          name: "Basic",
          request: {
            method: "GET",
            url: "https://api.test/basic",
            auth: {
              type: "basic",
              basic: [
                { key: "username", value: "{{user}}" },
                { key: "password", value: "{{pass}}" },
              ],
            },
          },
        },
      ],
    });
    const result = parsePostman(text);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].headers).toContainEqual([
      "Authorization",
      "Basic {{credentials}}",
    ]);
    expect(result.result.warnings.map((warning) => warning.code)).toContain(
      "securityPlaceholder",
    );
  });

  it("maps graphql bodies to JSON", () => {
    const text = collection({
      item: [
        {
          name: "GraphQL",
          request: {
            method: "POST",
            url: "https://api.test/gql",
            body: {
              mode: "graphql",
              graphql: {
                query: "query { ping }",
                variables: '{"id":1}',
              },
            },
          },
        },
      ],
    });
    const result = parsePostman(text);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    const req = result.result.requests[0];
    expect(req.body).toBe(
      '{\n  "query": "query { ping }",\n  "variables": {\n    "id": 1\n  }\n}',
    );
    expect(req.headers).toContainEqual(["Content-Type", "application/json"]);
  });

  it("warns about ignored scripts and multipart bodies", () => {
    const text = collection({
      event: [{ listen: "prerequest", script: {} }],
      item: [
        {
          name: "Upload",
          event: [{ listen: "test", script: {} }],
          request: {
            method: "POST",
            url: "https://api.test/upload",
            body: {
              mode: "formdata",
              formdata: [{ key: "f", type: "file", src: "a.bin" }],
            },
          },
        },
      ],
    });
    const result = parsePostman(text);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    const codes = result.result.warnings.map((warning) => warning.code);
    expect(codes).toContain("scriptsIgnored");
    expect(codes).toContain("multipartSkipped");
    expect(result.result.requests[0].body).toBeNull();
  });

  it("supports v2.0 collections", () => {
    const text = JSON.stringify({
      info: {
        name: "Old",
        schema: "https://schema.getpostman.com/json/collection/v2.0.0/collection.json",
      },
      item: [
        { name: "Ping", request: { method: "GET", url: "https://api.test/ping" } },
      ],
    });
    expect(parsePostman(text).ok).toBe(true);
  });

  it("detects Apifox native exports", () => {
    const result = parsePostman(
      JSON.stringify({ name: "Apifox", apiCollection: [] }),
      "demo.apifox.json",
    );
    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.error.code).toBe("apifoxNative");
  });

  it("reports a source mismatch for OpenAPI documents", () => {
    const result = parsePostman(
      JSON.stringify({ openapi: "3.0.0", paths: {} }),
    );
    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.error.code).toBe("sourceMismatch");
    expect(result.error.detail).toBe("openapi");
  });

  it("rejects invalid JSON and empty documents", () => {
    expect(parsePostman("").ok).toBe(false);
    expect(parsePostman("{nope").ok).toBe(false);
    expect(parsePostman(JSON.stringify({})).ok).toBe(false);
  });

  it("renders imported requests as .http", () => {
    const text = collection({
      item: [
        {
          name: "Ping",
          request: {
            method: "GET",
            url: "https://api.test/ping",
            header: [{ key: "Accept", value: "application/json" }],
          },
        },
      ],
    });
    const result = parsePostman(text);
    if (!result.ok) throw new Error("parse failed");
    expect(renderImportedHttp(result.result.requests).text).toBe(
      "### Ping\nGET https://api.test/ping\nAccept: application/json\n",
    );
  });
});
