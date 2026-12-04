import { describe, expect, it } from "vitest";
import { modelUriForPath } from "./modelUri";

describe("modelUriForPath", () => {
  it("normalizes Windows drive paths so schema globs can match", () => {
    expect(modelUriForPath("C:\\Users\\zengc\\w\\.headers.json")).toBe(
      "file:///C:/Users/zengc/w/.headers.json",
    );
    expect(modelUriForPath("C:/Users/zengc/w/.headers.yml")).toBe(
      "file:///C:/Users/zengc/w/.headers.yml",
    );
  });

  it("strips Windows verbatim prefixes", () => {
    expect(modelUriForPath("\\\\?\\C:\\w\\a.http")).toBe("file:///C:/w/a.http");
    expect(modelUriForPath("\\\\?\\UNC\\server\\share\\a.http")).toBe("file://server/share/a.http");
  });

  it("keeps UNC shares and POSIX paths as file URIs", () => {
    expect(modelUriForPath("\\\\server\\share\\a.http")).toBe("file://server/share/a.http");
    expect(modelUriForPath("/home/user/a.http")).toBe("file:///home/user/a.http");
  });

  it("percent-encodes URI delimiters in path segments", () => {
    expect(modelUriForPath("C:\\a b\\x.http")).toBe("file:///C:/a%20b/x.http");
    expect(modelUriForPath("C:\\a#b\\x.http")).toBe("file:///C:/a%23b/x.http");
  });

  it("is idempotent for existing URIs", () => {
    expect(modelUriForPath("file:///C:/w/a.http")).toBe("file:///C:/w/a.http");
    expect(modelUriForPath("inmemory://httpc/a")).toBe("inmemory://httpc/a");
  });
});
