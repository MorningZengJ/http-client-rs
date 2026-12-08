import { describe, expect, it } from "vitest";
import { parseOpenApi } from "./openapi";

describe("parseOpenApi — OpenAPI 3", () => {
  const spec = {
    openapi: "3.0.0",
    info: { title: "Pet API" },
    servers: [
      {
        url: "https://api.test/{version}",
        variables: { version: { default: "v1" } },
      },
    ],
    security: [{ bearerAuth: [] }],
    components: {
      securitySchemes: { bearerAuth: { type: "http", scheme: "bearer" } },
      schemas: {
        Pet: {
          type: "object",
          properties: {
            name: { type: "string" },
            age: { type: "integer" },
          },
        },
      },
    },
    paths: {
      "/pets/{id}": {
        parameters: [{ name: "id", in: "path", required: true, schema: { type: "string" } }],
        get: {
          tags: ["Pets"],
          summary: "Get pet",
          parameters: [
            {
              name: "verbose",
              in: "query",
              schema: { type: "boolean", default: true },
            },
            {
              name: "X-Trace",
              in: "header",
              required: true,
              schema: { type: "string" },
            },
          ],
          responses: {},
        },
        post: {
          tags: ["Pets"],
          summary: "Update pet",
          requestBody: {
            content: {
              "application/json": {
                schema: { $ref: "#/components/schemas/Pet" },
              },
            },
          },
          responses: {},
        },
      },
    },
  };

  it("maps servers, parameters, bodies and security", async () => {
    const result = await parseOpenApi(JSON.stringify(spec), "api.json");
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.title).toBe("Pet API");
    expect(result.result.requests).toHaveLength(2);

    const get = result.result.requests[0];
    expect(get.name).toBe("Pets / Get pet");
    expect(get.method).toBe("GET");
    expect(get.url).toBe("https://api.test/v1/pets/{{id}}?verbose=true");
    expect(get.headers).toContainEqual(["X-Trace", "{{X-Trace}}"]);
    expect(get.headers).toContainEqual(["Authorization", "Bearer {{token}}"]);
    expect(get.body).toBeNull();

    const post = result.result.requests[1];
    expect(post.name).toBe("Pets / Update pet");
    expect(post.method).toBe("POST");
    expect(post.body).toBe('{\n  "name": "string",\n  "age": 0\n}');
    expect(post.headers).toContainEqual(["Content-Type", "application/json"]);

    const codes = result.result.warnings.map((warning) => warning.code);
    expect(codes).toContain("pathParameter");
    expect(codes).toContain("securityPlaceholder");
    expect(result.result.variableRefs).toEqual(expect.arrayContaining(["id", "X-Trace", "token"]));
  });

  it("falls back to {{baseUrl}} when no server is declared", async () => {
    const result = await parseOpenApi(
      JSON.stringify({
        openapi: "3.0.0",
        info: { title: "Bare" },
        paths: { "/ping": { get: { responses: {} } } },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].url).toBe("{{baseUrl}}/ping");
    expect(result.result.warnings.map((warning) => warning.code)).toContain("missingServer");
  });

  it("parses YAML documents", async () => {
    const yaml = `
openapi: 3.0.0
info:
  title: YAML API
servers:
  - url: https://y.test
paths:
  /ping:
    get:
      summary: Ping
      responses: {}
`;
    const result = await parseOpenApi(yaml, "api.yaml");
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.title).toBe("YAML API");
    expect(result.result.requests[0].url).toBe("https://y.test/ping");
  });

  it("merges allOf and resolves nested refs for body examples", async () => {
    const result = await parseOpenApi(
      JSON.stringify({
        openapi: "3.0.0",
        info: { title: "Refs" },
        servers: [{ url: "https://r.test" }],
        components: {
          schemas: {
            Base: { type: "object", properties: { id: { type: "integer" } } },
            Pet: {
              allOf: [
                { $ref: "#/components/schemas/Base" },
                { type: "object", properties: { name: { type: "string" } } },
              ],
            },
          },
        },
        paths: {
          "/pets": {
            post: {
              summary: "Create pet",
              requestBody: {
                content: {
                  "application/json": {
                    schema: { $ref: "#/components/schemas/Pet" },
                  },
                },
              },
              responses: {},
            },
          },
        },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].body).toBe('{\n  "id": 0,\n  "name": "string"\n}');
  });

  it("warns about external refs instead of throwing", async () => {
    const result = await parseOpenApi(
      JSON.stringify({
        openapi: "3.0.0",
        info: { title: "External" },
        paths: {
          "/x": {
            post: {
              requestBody: {
                content: {
                  "application/json": { schema: { $ref: "other.yaml#/Pet" } },
                },
              },
              responses: {},
            },
          },
        },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.warnings.map((warning) => warning.code)).toContain("externalRef");
  });

  it("reports a source mismatch for Postman collections", async () => {
    const result = await parseOpenApi(JSON.stringify({ info: { name: "P" }, item: [] }));
    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.error.code).toBe("sourceMismatch");
    expect(result.error.detail).toBe("postman");
  });

  it("rejects invalid and empty documents", async () => {
    expect((await parseOpenApi("")).ok).toBe(false);
    expect((await parseOpenApi("{nope")).ok).toBe(false);
    expect((await parseOpenApi("openapi: [", "a.yaml")).ok).toBe(false);
    expect((await parseOpenApi("{}")).ok).toBe(false);
  });
});

describe("parseOpenApi — Swagger 2.0", () => {
  it("maps host/basePath, body parameters and apiKey security", async () => {
    const spec = {
      swagger: "2.0",
      info: { title: "Old API" },
      host: "api.old",
      basePath: "/v2",
      schemes: ["https"],
      securityDefinitions: {
        api_key: { type: "apiKey", name: "X-Key", in: "header" },
      },
      security: [{ api_key: [] }],
      paths: {
        "/items/{id}": {
          post: {
            summary: "Create item",
            consumes: ["application/json"],
            parameters: [
              {
                name: "id",
                in: "path",
                required: true,
                type: "string",
                default: "42",
              },
              {
                name: "body",
                in: "body",
                schema: {
                  type: "object",
                  properties: { name: { type: "string" } },
                },
              },
            ],
            responses: {},
          },
        },
      },
    };
    const result = await parseOpenApi(JSON.stringify(spec), "swagger.json");
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    const req = result.result.requests[0];
    expect(req.url).toBe("https://api.old/v2/items/42");
    expect(req.body).toBe('{\n  "name": "string"\n}');
    expect(req.headers).toContainEqual(["X-Key", "{{api_key}}"]);
    expect(result.result.warnings.map((warning) => warning.code)).toContain("securityPlaceholder");
  });

  it("maps formData parameters to a form body", async () => {
    const spec = {
      swagger: "2.0",
      info: { title: "Forms" },
      host: "api.old",
      consumes: ["application/x-www-form-urlencoded"],
      paths: {
        "/form": {
          post: {
            summary: "Submit",
            parameters: [
              { name: "a", in: "formData", type: "string", default: "1" },
              { name: "b", in: "formData", type: "string", default: "x" },
            ],
            responses: {},
          },
        },
      },
    };
    const result = await parseOpenApi(JSON.stringify(spec));
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].body).toBe("a = 1 &\nb = x");
  });

  it("uses csv as the Swagger 2 default for array query parameters", async () => {
    const spec = {
      swagger: "2.0",
      info: { title: "Arrays" },
      host: "api.old",
      paths: {
        "/items": {
          get: {
            summary: "List",
            parameters: [
              {
                name: "ids",
                in: "query",
                type: "array",
                items: { type: "string" },
                default: ["a", "b"],
              },
            ],
            responses: {},
          },
        },
      },
    };
    const result = await parseOpenApi(JSON.stringify(spec));
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].url).toBe("https://api.old/items?ids=a%2Cb");
  });
});

describe("parseOpenApi — schema example generation", () => {
  const schemas = {
    WithExampleProperty: { type: "object", example: { z: 1 } },
    WithExamples: { type: "object", examples: { first: { value: { a: 1 } }, second: 2 } },
    WithDefault: { type: "string", default: "dv" },
    Kind: { enum: ["red", "blue"] },
    One: { oneOf: [{ type: "string", format: "date" }] },
    Any: { anyOf: [{ type: "string", format: "uuid" }] },
    List: { type: "array", items: { type: "integer" } },
    EmptyList: { type: "array" },
    TypeArray: { type: ["null", "string"] },
    Formats: {
      type: "object",
      properties: {
        dt: { type: "string", format: "date-time" },
        d: { type: "string", format: "date" },
        u: { type: "string", format: "uuid" },
        e: { type: "string", format: "email" },
        s: { type: "string" },
        b: { type: "boolean" },
        n: { type: "number" },
        extra: { type: "object", additionalProperties: { type: "string" } },
      },
    },
    NoType: { properties: { x: { type: "string" } } },
    AllOfOwn: {
      allOf: [{ type: "object", properties: { a: { type: "string" } } }],
      properties: { b: { type: "integer" } },
    },
  };

  const ref = (name: string) => ({
    post: {
      requestBody: {
        content: { "application/json": { schema: { $ref: `#/components/schemas/${name}` } } },
      },
      responses: {},
    },
  });

  it("covers every schema-derived example form", async () => {
    const result = await parseOpenApi(
      JSON.stringify({
        openapi: "3.0.0",
        info: { title: "Examples" },
        servers: [{ url: "https://s.test" }],
        components: { schemas },
        paths: {
          "/example-property": ref("WithExampleProperty"),
          "/examples": ref("WithExamples"),
          "/default": ref("WithDefault"),
          "/enum": ref("Kind"),
          "/one": ref("One"),
          "/any": ref("Any"),
          "/list": ref("List"),
          "/empty-list": ref("EmptyList"),
          "/type-array": ref("TypeArray"),
          "/formats": ref("Formats"),
          "/no-type": ref("NoType"),
          "/all-of-own": ref("AllOfOwn"),
        },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;

    const body = (path: string) =>
      result.result.requests.find((request) => request.url.endsWith(path))!.body;
    const parsed = (path: string) => JSON.parse(body(path)!) as unknown;

    expect(parsed("/example-property")).toEqual({ z: 1 });
    expect(parsed("/examples")).toEqual({ a: 1 });
    expect(parsed("/default")).toBe("dv");
    expect(parsed("/enum")).toBe("red");
    expect(parsed("/one")).toBe("1970-01-01");
    expect(parsed("/any")).toBe("00000000-0000-0000-0000-000000000000");
    expect(parsed("/list")).toEqual([0]);
    expect(parsed("/empty-list")).toEqual([]);
    expect(parsed("/type-array")).toBe("string");
    expect(parsed("/formats")).toEqual({
      dt: "1970-01-01T00:00:00Z",
      d: "1970-01-01",
      u: "00000000-0000-0000-0000-000000000000",
      e: "user@example.com",
      s: "string",
      b: false,
      n: 0,
      extra: { key: "string" },
    });
    expect(parsed("/no-type")).toEqual({ x: "string" });
    expect(parsed("/all-of-own")).toEqual({ a: "string", b: 0 });
  });
});

describe("parseOpenApi — media selection and bodies", () => {
  const requestBody = (content: Record<string, unknown>) => ({
    post: { requestBody: { content }, responses: {} },
  });

  it("handles json, form, multipart, text, xml and unknown media", async () => {
    const result = await parseOpenApi(
      JSON.stringify({
        openapi: "3.0.0",
        info: { title: "Media" },
        servers: [{ url: "https://m.test" }],
        paths: {
          "/vnd": requestBody({ "application/vnd.api+json": { example: { a: 1 } } }),
          "/form-media": requestBody({
            "application/x-www-form-urlencoded": { example: { a: 1, b: "x y" } },
          }),
          "/form-schema": requestBody({
            "application/x-www-form-urlencoded": {
              schema: { type: "object", properties: { a: { type: "string", default: "1" } } },
            },
          }),
          "/multipart": requestBody({
            "multipart/form-data": { schema: { type: "object" } },
          }),
          "/text": requestBody({ "text/plain": { example: "hello" } }),
          "/text-examples": requestBody({
            "text/plain": { examples: { one: { value: "hi" } } },
          }),
          "/text-plain-example": requestBody({
            "text/plain": { examples: { one: "plain" } },
          }),
          "/xml": requestBody({ "application/xml": { example: "<x/>" } }),
          "/xml-object": requestBody({ "application/xml": { example: { a: 1 } } }),
          "/binary": requestBody({ "application/octet-stream": { example: "xx" } }),
          "/empty-content": requestBody({}),
          "/json-undefined": requestBody({
            "application/json": { schema: { type: "mystery" } },
          }),
          "/form-empty": requestBody({ "application/x-www-form-urlencoded": { example: {} } }),
          "/form-props": requestBody({
            "application/x-www-form-urlencoded": {
              schema: { example: [], properties: { a: { type: "integer" } } },
            },
          }),
          "/form-key-amp": requestBody({
            "application/x-www-form-urlencoded": { example: { "a&b": 1 } },
          }),
          "/text-undefined": requestBody({
            "text/plain": { schema: { type: "mystery" } },
          }),
        },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;

    const request = (path: string) =>
      result.result.requests.find((entry) => entry.url.endsWith(path))!;
    expect(request("/vnd").body).toBe('{\n  "a": 1\n}');
    expect(request("/form-media").body).toBe("a = 1 &\nb = x y");
    expect(request("/form-media").headers).toContainEqual([
      "Content-Type",
      "application/x-www-form-urlencoded",
    ]);
    expect(request("/form-schema").body).toBe("a = 1");
    expect(request("/multipart").body).toBeNull();
    expect(request("/text").body).toBe("hello");
    expect(request("/text").headers).toContainEqual(["Content-Type", "text/plain"]);
    expect(request("/text-examples").body).toBe("hi");
    expect(request("/text-plain-example").body).toBe("plain");
    expect(request("/xml").body).toBe("<x/>");
    expect(request("/xml-object").body).toBeNull();
    expect(request("/binary").body).toBeNull();
    expect(request("/empty-content").body).toBeNull();
    expect(request("/json-undefined").body).toBeNull();
    expect(request("/form-empty").body).toBeNull();
    expect(request("/form-props").body).toBe("a = 0");
    expect(request("/form-key-amp").body).toBe("a&b = 1");
    expect(request("/text-undefined").body).toBeNull();

    const codes = result.result.warnings.map((warning) => warning.code);
    expect(codes).toContain("multipartSkipped");
    expect(codes).toContain("formValueAmpersand");
    expect(codes.filter((code) => code === "unsupportedMedia").length).toBeGreaterThanOrEqual(2);
  });
});

describe("parseOpenApi — parameter styles", () => {
  const query = (name: string, extra: Record<string, unknown> = {}) => ({
    get: {
      parameters: [{ name, in: "query", ...extra }],
      responses: {},
    },
  });

  it("serializes array styles, object styles, headers, cookies and fragments", async () => {
    const result = await parseOpenApi(
      JSON.stringify({
        openapi: "3.0.0",
        info: { title: "Params" },
        servers: [{ url: "https://p.test" }],
        paths: {
          "": query("root", { schema: { type: "string", default: "r" } }),
          "/arr-form": query("ids", { schema: { type: "array", default: ["a", "b"] } }),
          "/arr-space": query("ids", {
            style: "spaceDelimited",
            schema: { type: "array", default: ["a", "b"] },
          }),
          "/arr-pipe": query("ids", {
            style: "pipeDelimited",
            schema: { type: "array", default: ["a", "b"] },
          }),
          "/arr-noexplode": query("ids", {
            explode: false,
            schema: { type: "array", default: ["a", "b"] },
          }),
          "/arr-unknown": query("ids", {
            style: "matrix",
            schema: { type: "array", default: ["a", "b"] },
          }),
          "/obj-deep": query("filter", {
            style: "deepObject",
            schema: { type: "object", default: { a: "1", b: "2" } },
          }),
          "/obj-explode": query("filter", {
            schema: { type: "object", default: { a: "1", b: "2" } },
          }),
          "/obj-plain": query("filter", {
            explode: false,
            schema: { type: "object", default: { a: "1", b: "2" } },
          }),
          "/obj-unknown": query("filter", {
            style: "matrix",
            schema: { type: "object", default: { a: "1", b: "2" } },
          }),
          "/examples": {
            get: {
              parameters: [
                { name: "pe", in: "query", example: "e1" },
                { name: "pen", in: "query", enum: ["en1"] },
                {
                  name: "se",
                  in: "query",
                  schema: { type: "string", example: "se1" },
                },
                {
                  name: "sen",
                  in: "query",
                  schema: { type: "string", enum: ["sen1"] },
                },
                { name: "missing", in: "query", required: true },
                { in: "query" },
                { name: "bodyish", in: "body" },
                { $ref: "#/components/parameters/nope" },
              ],
              responses: {},
            },
          },
          "/hdrs": {
            get: {
              parameters: [
                { name: "X-Trace", in: "header", required: true, schema: { type: "string" } },
                { name: "x-trace", in: "header", schema: { type: "string", default: "dup" } },
                { name: "X-Off", in: "header", schema: { type: "string" } },
                { name: "sid", in: "cookie", required: true, schema: { type: "string" } },
                { name: "cid", in: "cookie", schema: { type: "string", default: "c1" } },
                { name: "skip", in: "query", schema: { type: "string" } },
                { name: "cskip", in: "cookie", schema: { type: "string" } },
              ],
              responses: {},
            },
          },
          "/empty-base": {
            get: {
              servers: [{ url: "{prefix}", variables: { prefix: { default: "" } } }],
              responses: {},
            },
          },
          "/frag#top": query("q", { schema: { type: "string", default: "1" } }),
        },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;

    const url = (path: string) =>
      result.result.requests.find((request) => request.url.includes(path))!.url;
    expect(url("")).toMatch(/^https:\/\/p\.test\?root=r/);
    expect(url("/arr-form")).toMatch(/\?ids=a&ids=b$/);
    expect(url("/arr-space")).toMatch(/\?ids=a%20b$/);
    expect(url("/arr-pipe")).toMatch(/\?ids=a%7Cb$/);
    expect(url("/arr-noexplode")).toMatch(/\?ids=a%2Cb$/);
    expect(url("/arr-unknown")).toMatch(/\?ids=a%2Cb$/);
    expect(url("/obj-deep")).toMatch(/\?filter%5Ba%5D=1&filter%5Bb%5D=2$/);
    expect(url("/obj-explode")).toMatch(/\?a=1&b=2$/);
    expect(url("/obj-plain")).toMatch(/\?filter=a%2C1%2Cb%2C2$/);
    expect(url("/obj-unknown")).toMatch(/\?filter=a%3D1%2Cb%3D2$/);
    expect(url("/examples")).toContain("pe=e1");
    expect(url("/examples")).toContain("pen=en1");
    expect(url("/examples")).toContain("se=se1");
    expect(url("/examples")).toContain("sen=sen1");
    expect(url("/examples")).toContain("missing={{missing}}");

    const headers = result.result.requests.find((request) =>
      request.url.endsWith("/hdrs"),
    )!.headers;
    expect(headers).toContainEqual(["X-Trace", "{{X-Trace}}"]);
    expect(headers).toContainEqual(["Cookie", "sid={{sid}}; cid=c1"]);

    expect(url("/frag")).toBe("https://p.test/frag?q=1#top");
    expect(url("/empty-base")).toMatch(/^\/empty-base$/);

    const codes = result.result.warnings.map((warning) => warning.code);
    expect(codes.filter((code) => code === "parameterStyle").length).toBe(2);
    expect(codes).toContain("externalRef");
  });

  it("maps Swagger 2 collectionFormat variants", async () => {
    const result = await parseOpenApi(
      JSON.stringify({
        swagger: "2.0",
        info: { title: "Swagger arrays" },
        host: "api.old",
        paths: {
          "/arrays": {
            get: {
              parameters: [
                { name: "csv", in: "query", type: "array", default: ["a", "b"] },
                {
                  name: "multi",
                  in: "query",
                  type: "array",
                  collectionFormat: "multi",
                  default: ["a", "b"],
                },
                {
                  name: "ssv",
                  in: "query",
                  type: "array",
                  collectionFormat: "ssv",
                  default: ["a", "b"],
                },
                {
                  name: "tsv",
                  in: "query",
                  type: "array",
                  collectionFormat: "tsv",
                  default: ["a", "b"],
                },
                {
                  name: "pipes",
                  in: "query",
                  type: "array",
                  collectionFormat: "pipes",
                  default: ["a", "b"],
                },
                {
                  name: "weird",
                  in: "query",
                  type: "array",
                  collectionFormat: "weird",
                  default: ["a", "b"],
                },
              ],
              responses: {},
            },
          },
        },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;

    const request = result.result.requests[0];
    expect(request.url).toContain("csv=a%2Cb");
    expect(request.url).toContain("multi=a&multi=b");
    expect(request.url).toContain("ssv=a%20b");
    expect(request.url).toContain("tsv=a%09b");
    expect(request.url).toContain("pipes=a%7Cb");
    expect(request.url).toContain("weird=a%2Cb");
    expect(
      result.result.warnings.filter((warning) => warning.code === "parameterStyle"),
    ).toHaveLength(1);
  });
});

describe("parseOpenApi — Swagger bodies and security", () => {
  it("maps body/formData media, warnings and defaults", async () => {
    const result = await parseOpenApi(
      JSON.stringify({
        swagger: "2.0",
        info: { title: "Swagger bodies" },
        host: "api.old",
        paths: {
          "/upload": {
            post: {
              consumes: ["multipart/form-data"],
              parameters: [{ name: "f", in: "formData", type: "file" }],
              responses: {},
            },
          },
          "/form": {
            post: {
              consumes: ["application/x-www-form-urlencoded"],
              parameters: [
                { name: "a", in: "formData", type: "string", default: "1" },
                { name: "b", in: "formData", type: "string", default: "x&y" },
              ],
              responses: {},
            },
          },
          "/form-missing": {
            post: {
              consumes: ["application/x-www-form-urlencoded"],
              parameters: [{ name: "c", in: "formData", type: "string" }],
              responses: {},
            },
          },
          "/text": {
            post: {
              consumes: ["text/plain"],
              parameters: [
                { name: "body", in: "body", schema: { type: "string", example: "hello" } },
              ],
              responses: {},
            },
          },
          "/xml": {
            post: {
              consumes: ["application/xml"],
              parameters: [
                { name: "body", in: "body", schema: { type: "string", example: "<x/>" } },
              ],
              responses: {},
            },
          },
          "/urlenc": {
            post: {
              consumes: ["application/x-www-form-urlencoded"],
              parameters: [
                {
                  name: "body",
                  in: "body",
                  schema: { type: "object", properties: { a: { type: "string" } } },
                },
              ],
              responses: {},
            },
          },
          "/urlenc-bad": {
            post: {
              consumes: ["application/x-www-form-urlencoded"],
              parameters: [{ name: "body", in: "body", example: 5 }],
              responses: {},
            },
          },
          "/json": {
            post: {
              parameters: [{ name: "body", in: "body", example: { a: 1 } }],
              responses: {},
            },
          },
          "/no-example": {
            post: {
              parameters: [{ name: "body", in: "body", schema: { type: "mystery" } }],
              responses: {},
            },
          },
        },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;

    const request = (path: string) =>
      result.result.requests.find((entry) => entry.url.endsWith(path))!;
    expect(request("/upload").body).toBeNull();
    expect(request("/form").body).toBe("a = 1 &\nb = x&y");
    expect(request("/form-missing").body).toBe("c = {{c}}");
    expect(request("/text").body).toBe("hello");
    expect(request("/xml").body).toBe("<x/>");
    expect(request("/urlenc").body).toBe("a = string");
    expect(request("/urlenc-bad").body).toBe("5");
    expect(request("/json").body).toBe('{\n  "a": 1\n}');
    expect(request("/json").headers).toContainEqual(["Content-Type", "application/json"]);
    expect(request("/no-example").body).toBeNull();

    const codes = result.result.warnings.map((warning) => warning.code);
    expect(codes).toContain("multipartSkipped");
    expect(codes).toContain("formValueAmpersand");
  });

  it("handles missing Swagger hosts and empty schemes", async () => {
    const result = await parseOpenApi(
      JSON.stringify({
        swagger: "2.0",
        info: { title: "No host" },
        paths: { "/x": { get: { responses: {} } } },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.result.requests[0].url).toBe("{{baseUrl}}/x");
    expect(result.result.warnings.map((warning) => warning.code)).toContain("missingServer");

    const withHost = await parseOpenApi(
      JSON.stringify({
        swagger: "2.0",
        info: { title: "Scheme" },
        host: "api.old",
        paths: { "/x": { get: { responses: {} } } },
      }),
    );
    expect(withHost.ok).toBe(true);
    if (!withHost.ok) return;
    expect(withHost.result.requests[0].url).toBe("https://api.old/x");
  });

  it("applies every security scheme family and its guards", async () => {
    const result = await parseOpenApi(
      JSON.stringify({
        openapi: "3.0.0",
        info: { title: "Security" },
        servers: [{ url: "https://sec.test" }],
        security: [{ bearer: [] }],
        components: {
          securitySchemes: {
            query: { type: "apikey", name: "api_key", in: "query" },
            cookie: { type: "apikey", name: "sid", in: "cookie" },
            headerKey: { type: "apikey", name: "X-Key", in: "header" },
            basic: { type: "http", scheme: "basic" },
            bearer: { type: "http", scheme: "bearer" },
            empty: { type: "http", scheme: "" },
            digest: { type: "http", scheme: "digest" },
            legacy: { type: "basic" },
            oidc: { type: "openidconnect" },
            unknown: { type: "mutualTLS" },
            missing: { $ref: "#/components/securitySchemes/nope" },
          },
        },
        paths: {
          "/cookie-with-param": {
            get: {
              security: [{ cookie: [] }],
              parameters: [{ name: "sid", in: "cookie", schema: { type: "string", default: "x" } }],
              responses: {},
            },
          },
          "/header-existing": {
            get: {
              security: [{ headerKey: [] }],
              parameters: [
                { name: "X-Key", in: "header", schema: { type: "string", default: "v" } },
              ],
              responses: {},
            },
          },
          "/basic-existing": {
            get: {
              security: [{ basic: [] }],
              parameters: [
                {
                  name: "Authorization",
                  in: "header",
                  schema: { type: "string", default: "Bearer z" },
                },
              ],
              responses: {},
            },
          },
          "/empty-scheme": { get: { security: [{ empty: [] }], responses: {} } },
          "/digest": { get: { security: [{ digest: [] }], responses: {} } },
          "/legacy": { get: { security: [{ legacy: [] }], responses: {} } },
          "/oidc": { get: { security: [{ oidc: [] }], responses: {} } },
          "/unknown": { get: { security: [{ unknown: [] }], responses: {} } },
          "/missing": { get: { security: [{ missing: [] }], responses: {} } },
          "/query-key": { get: { security: [{ query: [] }], responses: {} } },
          "/no-security": { get: { security: [], responses: {} } },
          "/inherited": { get: { responses: {} } },
        },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;

    const request = (path: string) =>
      result.result.requests.find((entry) => entry.url.endsWith(path))!;

    expect(request("/cookie-with-param").headers).toContainEqual([
      "Cookie",
      "sid=x; sid={{cookie}}",
    ]);
    expect(request("/header-existing").headers).toContainEqual(["X-Key", "v"]);
    expect(request("/basic-existing").headers).toContainEqual(["Authorization", "Bearer z"]);
    expect(request("/empty-scheme").headers).toContainEqual(["Authorization", "Bearer {{token}}"]);
    expect(request("/legacy").headers).toContainEqual(["Authorization", "Basic {{credentials}}"]);
    expect(request("/oidc").headers).toContainEqual(["Authorization", "Bearer {{token}}"]);
    expect(request("/inherited").headers).toContainEqual(["Authorization", "Bearer {{token}}"]);
    const queryKey = result.result.requests.find((entry) => entry.url.includes("/query-key"))!;
    expect(queryKey.url).toContain("api_key={{query}}");
    expect(request("/digest").headers).toEqual([]);
    expect(request("/unknown").headers).toEqual([]);
    expect(request("/missing").headers).toEqual([]);
    expect(request("/no-security").headers).toEqual([]);

    const codes = result.result.warnings.map((warning) => warning.code);
    expect(codes.filter((code) => code === "unsupportedAuth").length).toBe(2);
  });
});

describe("parseOpenApi — naming and document forms", () => {
  it("names requests from tags, summaries, operation ids, and warns on deprecation", async () => {
    const result = await parseOpenApi(
      JSON.stringify({
        openapi: "3.0.0",
        info: { title: "Names" },
        servers: [{ url: "https://n.test" }],
        paths: {
          "/summary": { get: { summary: "Only summary", responses: {} } },
          "/tags": { post: { tags: ["Things"], responses: {} } },
          "/none": { put: { responses: {} } },
          "/operation-id": { delete: { operationId: "Drop", responses: {} } },
          "/deprecated": { patch: { summary: "Old", deprecated: true, responses: {} } },
          "/null-item": null,
          "/bad-operation": { get: "nope" },
        },
      }),
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;

    const names = result.result.requests.map((request) => request.name);
    expect(names).toContain("Only summary");
    expect(names).toContain("Things / POST /tags");
    expect(names).toContain("PUT /none");
    expect(names).toContain("Drop");
    expect(names).toContain("Old");
    expect(names).toHaveLength(5);
    expect(result.result.warnings.map((warning) => warning.code)).toContain("deprecatedOperation");
  });

  it("accepts BOM JSON, OpenAPI 3.1, YAML scalars, and reports broken documents", async () => {
    const bom = `﻿${JSON.stringify({
      openapi: "3.1.0",
      info: { title: "BOM" },
      paths: { "/ping": { get: { responses: {} } } },
    })}`;
    const bomResult = await parseOpenApi(bom, "api.json");
    expect(bomResult.ok).toBe(true);
    if (!bomResult.ok) return;
    expect(bomResult.result.title).toBe("BOM");
    expect(bomResult.result.requests).toHaveLength(1);

    const badJson = await parseOpenApi("{nope", "api.json");
    expect(badJson.ok).toBe(false);
    if (badJson.ok) return;
    expect(badJson.error.code).toBe("invalidJson");

    const badYaml = await parseOpenApi("openapi: [", "api.yaml");
    expect(badYaml.ok).toBe(false);
    if (badYaml.ok) return;
    expect(badYaml.error.code).toBe("invalidYaml");

    const scalarYaml = await parseOpenApi("42", "api.yaml");
    expect(scalarYaml.ok).toBe(false);
    if (scalarYaml.ok) return;
    expect(scalarYaml.error.code).toBe("invalidDocument");

    const arrayJson = await parseOpenApi("[1,2]", "api.json");
    expect(arrayJson.ok).toBe(false);
    if (arrayJson.ok) return;
    expect(arrayJson.error.code).toBe("invalidDocument");

    const apifox = await parseOpenApi(
      JSON.stringify({ name: "Apifox", apiCollection: [] }),
      "demo.apifox.json",
    );
    expect(apifox.ok).toBe(false);
    if (apifox.ok) return;
    expect(apifox.error.code).toBe("apifoxNative");
  });

  it("ignores security without schemes and documents without paths", async () => {
    const secured = await parseOpenApi(
      JSON.stringify({
        openapi: "3.0.0",
        info: { title: "No schemes" },
        security: [{ token: [] }],
        paths: { "/x": { get: { responses: {} } } },
      }),
    );
    expect(secured.ok).toBe(true);
    if (!secured.ok) return;
    expect(secured.result.requests[0].url).toBe("{{baseUrl}}/x");
    expect(secured.result.requests[0].headers).toEqual([]);

    const noPaths = await parseOpenApi(
      JSON.stringify({ openapi: "3.0.0", info: { title: "Empty" } }),
    );
    expect(noPaths.ok).toBe(false);
    if (noPaths.ok) return;
    expect(noPaths.error.code).toBe("noRequests");
  });
});

describe("parseOpenApi — security scheme boundaries", () => {
  const spec = {
    openapi: "3.0.0",
    info: { title: "Auth API" },
    paths: {
      "/q": {
        get: {
          security: [{ qk: [] }],
          parameters: [{ name: "sid", in: "cookie", required: true, schema: { type: "string" } }],
          responses: {},
        },
      },
      "/c": { get: { security: [{ ck: [] }], responses: {} } },
      "/basic": { get: { security: [{ basicAuth: [] }], responses: {} } },
      "/digest": { get: { security: [{ digestAuth: [] }], responses: {} } },
      "/oauth": { get: { security: [{ oauth: [] }], responses: {} } },
    },
    components: {
      securitySchemes: {
        qk: { type: "apikey", name: "api_key", in: "query" },
        ck: { type: "apikey", name: "sid", in: "cookie" },
        basicAuth: { type: "http", scheme: "basic" },
        digestAuth: { type: "http", scheme: "digest" },
        oauth: { type: "oauth2", flows: {} },
      },
    },
  };

  it("maps apikey query/cookie, basic, oauth2 and rejects unsupported schemes", async () => {
    const result = await parseOpenApi(JSON.stringify(spec), "auth.json");
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    const byUrl = new Map(result.result.requests.map((request) => [request.url, request]));

    const query = byUrl.get("{{baseUrl}}/q?api_key={{qk}}")!;
    expect(query).toBeTruthy();
    expect(query.headers).toContainEqual(["Cookie", "sid={{sid}}"]);

    const cookie = byUrl.get("{{baseUrl}}/c")!;
    expect(cookie.headers).toContainEqual(["Cookie", "sid={{ck}}"]);

    expect(byUrl.get("{{baseUrl}}/basic")!.headers).toContainEqual([
      "Authorization",
      "Basic {{credentials}}",
    ]);
    expect(byUrl.get("{{baseUrl}}/digest")!.headers).toEqual([]);
    expect(byUrl.get("{{baseUrl}}/oauth")!.headers).toContainEqual([
      "Authorization",
      "Bearer {{token}}",
    ]);

    const codes = result.result.warnings.map((warning) => warning.code);
    expect(codes).toContain("securityPlaceholder");
    expect(codes).toContain("unsupportedAuth");
  });
});
