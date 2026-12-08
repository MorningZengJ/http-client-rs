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
    expect(form.headers).toContainEqual(["Content-Type", "application/x-www-form-urlencoded"]);

    expect(result.result.variables.map((variable) => variable.name)).toEqual(
      expect.arrayContaining(["baseUrl", "token", "id"]),
    );
    expect(result.result.variableRefs).toEqual(expect.arrayContaining(["baseUrl", "id", "token"]));
    expect(result.result.warnings.map((warning) => warning.code)).toContain("secretVariables");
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
    expect(result.result.requests[0].headers).toContainEqual(["Authorization", "Basic Ym9iOnB3"]);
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
    expect(result.result.warnings.map((warning) => warning.code)).toContain("securityPlaceholder");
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
    expect(req.body).toBe('{\n  "query": "query { ping }",\n  "variables": {\n    "id": 1\n  }\n}');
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
      item: [{ name: "Ping", request: { method: "GET", url: "https://api.test/ping" } }],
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
    const result = parsePostman(JSON.stringify({ openapi: "3.0.0", paths: {} }));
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

describe("parsePostman body and header boundaries", () => {
  const request = (overrides: Record<string, unknown>) =>
    collection({
      item: [{ name: "R", request: { method: "POST", url: "https://api.test/x", ...overrides } }],
    });

  it("parses string headers and maps every raw language", () => {
    const text = collection({
      item: [
        {
          name: "Raw",
          request: {
            method: "POST",
            url: "https://api.test/t",
            header: "Accept: application/json\r\n\r\nBadLine\r\nX: 1:2",
            body: { mode: "raw", raw: "hello", options: { raw: { language: "text" } } },
          },
        },
        {
          name: "Empty",
          request: {
            method: "POST",
            url: "https://api.test/e",
            body: { mode: "raw", raw: "   ", options: { raw: { language: "xml" } } },
          },
        },
        {
          name: "BadJson",
          request: {
            method: "POST",
            url: "https://api.test/b",
            body: { mode: "raw", raw: "{nope", options: { raw: { language: "json" } } },
          },
        },
        { name: "NoUrl", request: {} },
      ],
    });

    const result = parsePostman(text);
    expect(result.ok).toBe(true);
    if (!result.ok) return;

    const raw = result.result.requests.find((entry) => entry.name === "Raw")!;
    expect(raw.headers).toEqual([
      ["Accept", "application/json"],
      ["X", "1:2"],
      ["Content-Type", "text/plain"],
    ]);
    expect(raw.body).toBe("hello");

    const empty = result.result.requests.find((entry) => entry.name === "Empty")!;
    expect(empty.body).toBeNull();
    expect(empty.headers).toContainEqual(["Content-Type", "application/xml"]);

    const badJson = result.result.requests.find((entry) => entry.name === "BadJson")!;
    expect(badJson.body).toBe("{nope");

    expect(result.result.requests.some((entry) => entry.name === "NoUrl")).toBe(false);
    expect(result.result.warnings.map((warning) => warning.code)).toContain("emptyUrl");
  });

  it("skips empty header names and non-scalar values", () => {
    const result = parsePostman(
      request({
        header: [
          { key: "", value: "x" },
          { key: "X-Obj", value: { a: 1 } },
          { key: "X-Ok", value: 7 },
        ],
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].headers).toEqual([
      ["X-Obj", ""],
      ["X-Ok", "7"],
    ]);
  });

  it("handles empty, ampersand, graphql and file bodies", () => {
    const text = collection({
      item: [
        {
          name: "EmptyForm",
          request: {
            method: "POST",
            url: "https://api.test/e",
            body: { mode: "urlencoded", urlencoded: [{ key: "a", disabled: true }] },
          },
        },
        {
          name: "Amp",
          request: {
            method: "POST",
            url: "https://api.test/a",
            body: {
              mode: "urlencoded",
              urlencoded: [
                { key: "a", value: "1&2" },
                { key: "skip", value: "x", disabled: true },
                { key: "", value: "y" },
              ],
            },
          },
        },
        {
          name: "GqlEmpty",
          request: {
            method: "POST",
            url: "https://api.test/g",
            body: { mode: "graphql", graphql: { query: "  " } },
          },
        },
        {
          name: "GqlBadVars",
          request: {
            method: "POST",
            url: "https://api.test/g2",
            body: { mode: "graphql", graphql: { query: "query { x }", variables: "{bad" } },
          },
        },
        {
          name: "File",
          request: {
            method: "POST",
            url: "https://api.test/f",
            body: { mode: "file", file: { src: "a.bin" } },
          },
        },
        {
          name: "Binary",
          request: {
            method: "POST",
            url: "https://api.test/bin",
            body: { mode: "binary" },
          },
        },
        {
          name: "Unknown",
          request: {
            method: "POST",
            url: "https://api.test/u",
            body: { mode: "carrier-pigeon" },
          },
        },
      ],
    });

    const result = parsePostman(text);
    expect(result.ok).toBe(true);
    if (!result.ok) return;

    const byName = new Map(result.result.requests.map((entry) => [entry.name, entry]));
    expect(byName.get("EmptyForm")!.body).toBeNull();
    expect(byName.get("Amp")!.body).toBe("a = 1&2");
    expect(byName.get("GqlEmpty")!.body).toBeNull();
    expect(JSON.parse(byName.get("GqlBadVars")!.body!)).toEqual({
      query: "query { x }",
      variables: {},
    });
    expect(byName.get("File")!.body).toBeNull();
    expect(byName.get("Binary")!.body).toBeNull();
    expect(byName.get("Unknown")!.body).toBeNull();

    const codes = result.result.warnings.map((warning) => warning.code);
    expect(codes).toContain("formValueAmpersand");
    expect(codes).toContain("fileBodySkipped");
    expect(codes).toContain("binaryBodySkipped");
  });

  it("applies bearer, cookie/query apikey, unsupported and inherited auth", () => {
    const text = collection({
      auth: { type: "bearer", bearer: [{ key: "token", value: "t" }] },
      item: [
        {
          name: "BearerEmpty",
          request: {
            url: "https://api.test/b",
            auth: { type: "bearer", bearer: [] },
          },
        },
        {
          name: "CookieExisting",
          request: {
            url: "https://api.test/c",
            header: [{ key: "Cookie", value: "sid=1" }],
            auth: {
              type: "apikey",
              apikey: [
                { key: "key", value: "ck" },
                { key: "value", value: "v" },
                { key: "in", value: "cookie" },
              ],
            },
          },
        },
        {
          name: "CookieNew",
          request: {
            url: "https://api.test/c2",
            auth: {
              type: "apikey",
              apikey: [
                { key: "key", value: "ck" },
                { key: "value", value: "v" },
                { key: "in", value: "cookie" },
              ],
            },
          },
        },
        {
          name: "QueryDuplicate",
          request: {
            url: "https://api.test/q?k=1",
            auth: {
              type: "apikey",
              apikey: [
                { key: "key", value: "k" },
                { key: "value", value: "2" },
                { key: "in", value: "query" },
              ],
            },
          },
        },
        {
          name: "QueryHash",
          request: {
            url: "https://api.test/q#top",
            auth: {
              type: "apikey",
              apikey: [
                { key: "key", value: "k" },
                { key: "value", value: "v" },
                { key: "in", value: "query" },
              ],
            },
          },
        },
        {
          name: "Unsupported",
          request: {
            url: "https://api.test/u",
            auth: { type: "oauth1" },
          },
        },
        {
          name: "Inherited",
          auth: { type: "inherit" },
          request: { url: "https://api.test/i" },
        },
      ],
    });

    const result = parsePostman(text);
    expect(result.ok).toBe(true);
    if (!result.ok) return;

    const byName = new Map(result.result.requests.map((entry) => [entry.name, entry]));
    expect(byName.get("BearerEmpty")!.headers).toContainEqual([
      "Authorization",
      "Bearer {{token}}",
    ]);
    expect(byName.get("CookieExisting")!.headers).toContainEqual(["Cookie", "sid=1; ck=v"]);
    expect(byName.get("CookieNew")!.headers).toContainEqual(["Cookie", "ck=v"]);
    expect(byName.get("QueryDuplicate")!.url).toBe("https://api.test/q?k=1");
    expect(byName.get("QueryHash")!.url).toBe("https://api.test/q?k=v#top");
    expect(byName.get("Unsupported")!.headers).toEqual([]);
    expect(byName.get("Inherited")!.headers).toContainEqual(["Authorization", "Bearer t"]);

    const codes = result.result.warnings.map((warning) => warning.code);
    expect(codes).toContain("securityPlaceholder");
    expect(codes).toContain("unsupportedAuth");
  });

  it("merges variables, overrides folder values, and skips non-request items", () => {
    const text = JSON.stringify({
      info: {
        name: "Vars",
        schema: "https://schema.getpostman.com/json/collection/v2.1.0/collection.json",
      },
      variables: [{ key: "a", value: "collection" }, { value: "no-key" }],
      item: [
        {
          name: "Folder",
          variable: [{ key: "a", value: "folder" }],
          item: [{ name: "Req", request: { url: "https://api.test/x/{{a}}" } }],
        },
        { name: "NoRequest" },
      ],
    });

    const result = parsePostman(text);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests).toHaveLength(1);
    expect(result.result.requests[0].name).toBe("Folder / Req");
    expect(result.result.variables.find((variable) => variable.name === "a")?.value).toBe("folder");
  });
});

describe("parsePostman auth and query boundaries", () => {
  const request = (overrides: Record<string, unknown>) =>
    collection({
      item: [{ name: "R", request: { method: "GET", url: "https://api.test/x", ...overrides } }],
    });

  it("places an apikey in the query string", () => {
    const result = parsePostman(
      request({
        auth: {
          type: "apikey",
          apikey: [
            { key: "key", value: "api_key" },
            { key: "value", value: "v1" },
            { key: "in", value: "query" },
          ],
        },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].url).toBe("https://api.test/x?api_key=v1");
  });

  it("warns and skips an apikey without a key", () => {
    const result = parsePostman(
      request({
        auth: {
          type: "apikey",
          apikey: [{ key: "value", value: "v1" }],
        },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].url).toBe("https://api.test/x");
    expect(result.result.warnings.some((warning) => warning.code === "unsupportedAuth")).toBe(true);
  });

  it("uses a placeholder header when an apikey value is missing", () => {
    const result = parsePostman(
      request({
        auth: {
          type: "apikey",
          apikey: [{ key: "key", value: "X-Key" }],
        },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].headers).toContainEqual(["X-Key", "{{X-Key}}"]);
    expect(result.result.warnings.some((warning) => warning.code === "securityPlaceholder")).toBe(
      true,
    );
  });

  it("drops disabled query parameters", () => {
    const result = parsePostman(
      request({
        url: {
          protocol: "https",
          host: ["api", "test"],
          path: ["x"],
          query: [
            { key: "a", value: "1" },
            { key: "b", value: "2", disabled: true },
          ],
        },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].url).toBe("https://api.test/x?a=1");
  });
});
