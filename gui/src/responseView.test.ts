import { describe, expect, it } from "vitest";

import { responseView } from "./responseView";

/** UTF-8 bytes for a body, which is how Tauri sends response bodies. */
function bytes(text: string): number[] {
  return [...new TextEncoder().encode(text)];
}

describe("responseView", () => {
  it("decodes UTF-8 bytes and pretty-prints JSON", () => {
    const view = responseView({ body: bytes('{"a":1,"b":[2,3]}') });

    expect(view.raw).toBe('{"a":1,"b":[2,3]}');
    expect(view.pretty).toBe('{\n  "a": 1,\n  "b": [\n    2,\n    3\n  ]\n}');
    expect(view.isJson).toBe(true);
  });

  it("keeps non-JSON bodies raw", () => {
    const view = responseView({ body: bytes("plain text ✓") });

    expect(view.raw).toBe("plain text ✓");
    expect(view.pretty).toBe("plain text ✓");
    expect(view.isJson).toBe(false);
  });

  it("computes once per response object", () => {
    const response = { body: bytes('{"n":1}') };
    const first = responseView(response);
    const second = responseView(response);

    expect(second).toBe(first);
    expect(responseView({ body: bytes('{"n":1}') })).not.toBe(first);
  });
});
