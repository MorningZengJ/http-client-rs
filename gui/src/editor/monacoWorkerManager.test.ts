import { afterEach, describe, expect, it, vi } from "vitest";
import type * as Monaco from "monaco-editor";
import { createWorkerManager } from "./monacoWorkerManager";

type GlobalWithEnvironment = typeof globalThis & {
  MonacoEnvironment?: { getWorker: (moduleId: string, label: string) => Worker };
};

function fakeMonaco() {
  const proxy = { getFoldingRanges: vi.fn(async () => []) };
  const withSyncedResources = vi.fn(async () => proxy);
  const dispose = vi.fn();
  const createWebWorker = vi.fn((_options: unknown) => ({ withSyncedResources, dispose }));
  return {
    monaco: { editor: { createWebWorker } } as unknown as typeof Monaco,
    createWebWorker,
    withSyncedResources,
    dispose,
    proxy,
  };
}

afterEach(() => {
  delete (globalThis as GlobalWithEnvironment).MonacoEnvironment;
});

describe("createWorkerManager (Monaco 0.57 shim)", () => {
  it("creates the worker through MonacoEnvironment and posts the bootstrap messages", async () => {
    const posted: unknown[] = [];
    const rawWorker = {
      postMessage: vi.fn((message: unknown) => posted.push(message)),
      terminate: vi.fn(),
    } as unknown as Worker;
    const getWorker = vi.fn(() => rawWorker);
    (globalThis as GlobalWithEnvironment).MonacoEnvironment = { getWorker };

    const fake = fakeMonaco();
    const manager = createWorkerManager(fake.monaco, {
      createData: { enableSchemaRequest: false },
      label: "yaml",
      moduleId: "monaco-yaml/yaml.worker",
    });

    const result = await manager.getWorker();
    expect(result).toBe(fake.proxy);
    expect(getWorker).toHaveBeenCalledWith("workerMain.js", "yaml");

    // 0.57 needs an already-created worker, not the old label/moduleId form.
    const options = fake.createWebWorker.mock.calls[0]?.[0] as unknown as {
      worker: Promise<Worker>;
    };
    expect(options.worker).toBeInstanceOf(Promise);
    await options.worker;
    expect(posted).toEqual(["ignore", { enableSchemaRequest: false }]);

    manager.dispose();
    expect(fake.dispose).toHaveBeenCalled();
  });

  it("recreates the worker after createData changes", async () => {
    const rawWorker = {
      postMessage: vi.fn(),
      terminate: vi.fn(),
    } as unknown as Worker;
    (globalThis as GlobalWithEnvironment).MonacoEnvironment = {
      getWorker: vi.fn(() => rawWorker),
    };

    const fake = fakeMonaco();
    const manager = createWorkerManager(fake.monaco, {
      createData: { version: 1 },
      label: "yaml",
      moduleId: "monaco-yaml/yaml.worker",
    });

    await manager.getWorker();
    manager.updateCreateData({ version: 2 });
    expect(fake.dispose).toHaveBeenCalled();
    await manager.getWorker();
    expect(fake.createWebWorker).toHaveBeenCalledTimes(2);

    manager.dispose();
  });
});
