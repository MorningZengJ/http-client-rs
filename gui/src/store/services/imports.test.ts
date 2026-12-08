import { beforeEach, describe, expect, it, vi } from "vitest";

import i18n from "../../i18n";
import { writeImportEnvironment } from "./imports";

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    readFile: vi.fn(),
    createFile: vi.fn(),
    saveFile: vi.fn(),
  },
}));

vi.mock("../../api", () => ({ api: apiMock }));

const deps = {
  isDirty: vi.fn(() => false),
  rescan: vi.fn(async () => {}),
  refreshEnvironments: vi.fn(async () => {}),
};

beforeEach(() => {
  apiMock.readFile.mockReset();
  apiMock.createFile.mockReset();
  apiMock.saveFile.mockReset();
  deps.isDirty.mockReset().mockReturnValue(false);
  deps.rescan.mockReset().mockResolvedValue(undefined);
  deps.refreshEnvironments.mockReset().mockResolvedValue(undefined);
});

describe("writeImportEnvironment", () => {
  it("refuses to overwrite an environment file with unsaved edits", async () => {
    deps.isDirty.mockReturnValue(true);
    await expect(writeImportEnvironment(deps, "/ws", "dev", { a: "1" })).resolves.toBe(
      i18n.t("import.envFileDirty"),
    );
    expect(apiMock.readFile).not.toHaveBeenCalled();
  });

  it("reports a read failure without touching the file", async () => {
    apiMock.readFile.mockRejectedValue(new Error("denied"));
    await expect(writeImportEnvironment(deps, "/ws", "dev", { a: "1" })).resolves.toBe(
      "Error: denied",
    );
    expect(apiMock.createFile).not.toHaveBeenCalled();
    expect(apiMock.saveFile).not.toHaveBeenCalled();
  });

  it("creates the environment file when none exists and rescans", async () => {
    apiMock.readFile.mockResolvedValue(null);
    apiMock.createFile.mockResolvedValue(undefined);

    await expect(writeImportEnvironment(deps, "/ws", "dev", { a: "1" })).resolves.toBeNull();
    expect(apiMock.createFile).toHaveBeenCalledWith(
      "/ws/http-client.env.json",
      '{\n  "dev": {\n    "a": "1"\n  }\n}\n',
    );
    expect(deps.rescan).toHaveBeenCalledWith({ silent: true });
    expect(deps.refreshEnvironments).toHaveBeenCalledTimes(1);
  });

  it("merges into an existing file with a compare-and-swap save", async () => {
    const existing = '{\n  "prod": {\n    "b": "2"\n  }\n}\n';
    apiMock.readFile.mockResolvedValue(existing);
    apiMock.saveFile.mockResolvedValue({ status: "saved" });

    await expect(writeImportEnvironment(deps, "/ws", "dev", { a: "1" })).resolves.toBeNull();
    const [path, text, expected] = apiMock.saveFile.mock.calls[0];
    expect(path).toBe("/ws/http-client.env.json");
    expect(expected).toBe(existing);
    expect(JSON.parse(text)).toEqual({ prod: { b: "2" }, dev: { a: "1" } });
    expect(deps.refreshEnvironments).toHaveBeenCalledTimes(1);
  });

  it("reports a lost compare-and-swap race as unsaved edits", async () => {
    apiMock.readFile.mockResolvedValue("{}");
    apiMock.saveFile.mockResolvedValue({ status: "conflict", disk_content: "{}" });

    await expect(writeImportEnvironment(deps, "/ws", "dev", { a: "1" })).resolves.toBe(
      i18n.t("import.envFileDirty"),
    );
    expect(deps.refreshEnvironments).not.toHaveBeenCalled();
  });

  it("maps invalid JSON, document and environment shapes to localized errors", async () => {
    apiMock.readFile.mockResolvedValue("{not json");
    await expect(writeImportEnvironment(deps, "/ws", "dev", { a: "1" })).resolves.toBe(
      i18n.t("import.errors.invalidJson"),
    );

    apiMock.readFile.mockResolvedValue("[]");
    await expect(writeImportEnvironment(deps, "/ws", "dev", { a: "1" })).resolves.toBe(
      i18n.t("import.errors.invalidDocument"),
    );

    apiMock.readFile.mockResolvedValue('{"dev": 3}');
    await expect(writeImportEnvironment(deps, "/ws", "dev", { a: "1" })).resolves.toBe(
      i18n.t("import.errors.invalidEnvironment"),
    );
    expect(apiMock.saveFile).not.toHaveBeenCalled();
    expect(apiMock.createFile).not.toHaveBeenCalled();
  });

  it("uses the `imported` environment for an empty name", async () => {
    apiMock.readFile.mockResolvedValue(null);
    apiMock.createFile.mockResolvedValue(undefined);

    await expect(writeImportEnvironment(deps, "/ws", "   ", { a: "1" })).resolves.toBeNull();
    expect(JSON.parse(apiMock.createFile.mock.calls[0][1])).toEqual({
      imported: { a: "1" },
    });
  });
});
