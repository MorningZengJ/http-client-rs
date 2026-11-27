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
        parameters: [
          { name: "id", in: "path", required: true, schema: { type: "string" } },
        ],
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
    expect(result.result.variableRefs).toEqual(
      expect.arrayContaining(["id", "X-Trace", "token"]),
    );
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
    expect(result.result.warnings.map((warning) => warning.code)).toContain(
      "missingServer",
    );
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
    expect(result.result.requests[0].body).toBe(
      '{\n  "id": 0,\n  "name": "string"\n}',
    );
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
    expect(result.result.warnings.map((warning) => warning.code)).toContain(
      "externalRef",
    );
  });

  it("reports a source mismatch for Postman collections", async () => {
    const result = await parseOpenApi(
      JSON.stringify({ info: { name: "P" }, item: [] }),
    );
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
    expect(result.result.warnings.map((warning) => warning.code)).toContain(
      "securityPlaceholder",
    );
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
    expect(result.result.requests[0].url).toBe(
      "https://api.old/items?ids=a%2Cb",
    );
  });
});
