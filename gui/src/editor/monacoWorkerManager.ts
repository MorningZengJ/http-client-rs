import type * as Monaco from "monaco-editor";

/**
 * Monaco 0.57 compatibility shim for `monaco-worker-manager`.
 *
 * monaco-yaml@5.5.1 depends on monaco-worker-manager@2.0.1, which calls
 * the pre-0.57 API:
 *
 *     monaco.editor.createWebWorker({ label, moduleId, createData })
 *
 * Monaco 0.57 removed that form: `createWebWorker` now requires an
 * already-created `worker` (the `label`/`moduleId` bootstrap moved into
 * an internal wrapper). Using the old call silently produces a generic
 * editor worker, so every monaco-yaml request fails with
 * "Missing requestHandler or method: getFoldingRanges".
 *
 * This module re-implements the tiny worker manager against the 0.57
 * API. The monaco-yaml worker script itself is already the foreign
 * module (it calls `initialize(...)`), so `moduleId` is not needed.
 */

type ForeignModule = Record<string, (...args: unknown[]) => unknown>;

interface WorkerManagerOptions {
  createData: unknown;
  interval?: number;
  label: string;
  moduleId: string;
  stopWhenIdleFor?: number;
}

interface MonacoEnvironmentLike {
  getWorker?(moduleId: string, label: string): Worker | Promise<Worker>;
}

export interface WorkerManager {
  dispose(): void;
  getWorker(...resources: Monaco.Uri[]): Promise<ForeignModule>;
  updateCreateData(createData: unknown): void;
}

export function createWorkerManager(
  monaco: typeof Monaco,
  options: WorkerManagerOptions,
): WorkerManager {
  const { interval = 30_000, label, stopWhenIdleFor = 120_000 } = options;
  let createData = options.createData;
  let worker: Monaco.editor.MonacoWebWorker<ForeignModule> | undefined;
  let lastUsedTime = 0;
  let disposed = false;

  const stopWorker = () => {
    worker?.dispose();
    worker = undefined;
  };

  const intervalId = setInterval(() => {
    if (!worker) return;
    if (Date.now() - lastUsedTime > stopWhenIdleFor) stopWorker();
  }, interval);

  const startWorker = (): Monaco.editor.MonacoWebWorker<ForeignModule> => {
    const environment = (globalThis as { MonacoEnvironment?: MonacoEnvironmentLike })
      .MonacoEnvironment;
    const getWorker = environment?.getWorker;
    if (!getWorker) throw new Error("MonacoEnvironment.getWorker is not configured");
    const created = getWorker("workerMain.js", label);
    if (!created) throw new Error(`No Monaco worker registered for label "${label}"`);

    // Monaco's internal wrapper posts these two bootstrap messages before
    // handing the worker to createWebWorker; the public 0.57 API does not.
    const ready = Promise.resolve(created).then((raw) => {
      raw.postMessage("ignore");
      raw.postMessage(createData);
      return raw;
    });

    return monaco.editor.createWebWorker<ForeignModule>({
      worker: ready,
      keepIdleModels: false,
    });
  };

  return {
    dispose() {
      disposed = true;
      clearInterval(intervalId);
      stopWorker();
    },
    getWorker(...resources: Monaco.Uri[]) {
      if (disposed) throw new Error("Worker manager has been disposed");
      lastUsedTime = Date.now();
      worker ??= startWorker();
      return worker.withSyncedResources(resources);
    },
    updateCreateData(next: unknown) {
      createData = next;
      stopWorker();
    },
  };
}
