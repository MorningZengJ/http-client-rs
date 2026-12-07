// Node-style `child_process` facade for handler scripts. The Rust hosts
// fail closed unless the separate shell-execution setting is enabled.
// Async calls buffer stdout/stderr and emit their stream events after the
// process finishes (see docs/security.md).

const __httpcShellDecode = (bytes, encoding) => {
  const name = String(encoding || "utf8").toLowerCase();
  if (name === "buffer") return bytes;
  if (name === "utf8" || name === "utf-8") return __httpcUtf8Decode(bytes);
  if (name === "ascii" || name === "latin1" || name === "binary") {
    let out = "";
    for (let i = 0; i < bytes.length; i++) out += String.fromCharCode(bytes[i]);
    return out;
  }
  throw new Error(`shell: unsupported encoding ${encoding}`);
};

const __httpcShellOptions = (options) => {
  const out = {};
  if (!options || typeof options !== "object") return out;
  if (options.cwd !== undefined && options.cwd !== null) out.cwd = String(options.cwd);
  if (options.env !== undefined && options.env !== null) out.env = options.env;
  if (options.timeout !== undefined) out.timeout = Number(options.timeout);
  if (options.maxBuffer !== undefined) out.maxBuffer = Number(options.maxBuffer);
  if (options.shell !== undefined) out.shell = options.shell;
  if (options.input !== undefined && options.input !== null) out.input = String(options.input);
  if (options.windowsHide !== undefined) out.windowsHide = Boolean(options.windowsHide);
  if (options.signal !== undefined && options.signal !== null) out.signal = true;
  return out;
};

const __httpcShellResult = (envelope, stdoutEncoding, stderrEncoding) => ({
  pid: envelope.pid === undefined ? undefined : envelope.pid,
  status: envelope.status === undefined ? null : envelope.status,
  signal: envelope.signal === undefined ? null : envelope.signal,
  stdout: __httpcShellDecode(
    __httpcB64ToBytes(envelope.stdout || ""),
    stdoutEncoding,
  ),
  stderr: __httpcShellDecode(
    __httpcB64ToBytes(envelope.stderr || ""),
    stderrEncoding,
  ),
  timedOut: Boolean(envelope.timedOut),
  maxBufferExceeded: Boolean(envelope.maxBufferExceeded),
});

const __httpcShellFailed = (envelope, result) =>
  Boolean(envelope.error) ||
  result.timedOut ||
  result.maxBufferExceeded ||
  result.status !== 0;

const __httpcShellError = (envelope, result) => {
  const message =
    envelope.error ||
    (result.timedOut
      ? "shell: command timed out"
      : `shell: command failed with exit code ${result.status}`);
  const error = new Error(message);
  error.code = result.status;
  error.signal = result.signal;
  error.stdout = result.stdout;
  error.stderr = result.stderr;
  error.killed = result.timedOut || result.maxBufferExceeded;
  return error;
};

const __httpcShellSync = (op, command, args, options) => {
  const text = __httpcExecSyncHost(
    op,
    JSON.stringify({
      command,
      args,
      options: __httpcShellOptions(options),
    }),
  );
  return JSON.parse(text);
};

const __httpcShellSplitArgs = (args, options) => {
  let list = [];
  let opts = options;
  if (Array.isArray(args)) {
    list = args.map(String);
  } else if (typeof args === "function") {
    opts = options;
  } else if (args !== undefined && args !== null) {
    opts = args;
  }
  if (typeof opts === "function") opts = undefined;
  return { args: list, options: opts || {} };
};

globalThis.execSync = (command, options) => {
  const envelope = __httpcShellSync("exec", String(command), [], options || {});
  const encoding = options && options.encoding;
  const result = __httpcShellResult(envelope, encoding, encoding);
  if (__httpcShellFailed(envelope, result)) throw __httpcShellError(envelope, result);
  return result.stdout;
};

globalThis.execFileSync = (file, args, options) => {
  const split = __httpcShellSplitArgs(args, options);
  const envelope = __httpcShellSync("execFile", String(file), split.args, split.options);
  const encoding = split.options.encoding;
  const result = __httpcShellResult(envelope, encoding, encoding);
  if (__httpcShellFailed(envelope, result)) throw __httpcShellError(envelope, result);
  return result.stdout;
};

globalThis.spawnSync = (command, args, options) => {
  const split = __httpcShellSplitArgs(args, options);
  const envelope = __httpcShellSync("spawn", String(command), split.args, split.options);
  const encoding = split.options.encoding;
  const result = __httpcShellResult(envelope, encoding, encoding);
  let error = envelope.error ? new Error(envelope.error) : null;
  if (!error && result.timedOut) {
    error = new Error("shell: command timed out");
    error.code = "ETIMEDOUT";
  }
  return {
    pid: result.pid,
    output: [result.stdout, result.stderr],
    stdout: result.stdout,
    stderr: result.stderr,
    status: result.status,
    signal: result.signal,
    error,
  };
};

class __httpcShellEmitter {
  constructor() {
    this._handlers = new Map();
    this.__encoding = null;
  }

  setEncoding(encoding) {
    this.__encoding = encoding;
    return this;
  }

  on(event, listener) {
    if (!this._handlers.has(event)) this._handlers.set(event, []);
    this._handlers.get(event).push(listener);
    return this;
  }

  once(event, listener) {
    const wrapper = (...args) => {
      this.off(event, wrapper);
      listener(...args);
    };
    return this.on(event, wrapper);
  }

  off(event, listener) {
    const handlers = this._handlers.get(event);
    if (handlers) {
      this._handlers.set(
        event,
        handlers.filter((entry) => entry !== listener),
      );
    }
    return this;
  }

  emit(event, ...args) {
    const handlers = (this._handlers.get(event) || []).slice();
    for (const handler of handlers) {
      try {
        handler(...args);
      } catch (error) {
        console.error(error);
      }
    }
    return this;
  }
}

class __httpcShellChild {
  constructor(completion) {
    this.pid = undefined;
    this.stdout = new __httpcShellEmitter();
    this.stderr = new __httpcShellEmitter();
    this.killed = false;
    this._completion = completion;
    this._events = new __httpcShellEmitter();
  }

  on(event, listener) {
    this._events.on(event, listener);
    return this;
  }

  once(event, listener) {
    this._events.once(event, listener);
    return this;
  }

  off(event, listener) {
    this._events.off(event, listener);
    return this;
  }

  emit(event, ...args) {
    this._events.emit(event, ...args);
    return this;
  }

  kill(_signal) {
    // The process is owned by the Rust host; there is no stream/process
    // handle to signal here. The timeout option is the supported bound.
    this.killed = true;
    console.warn("shell: kill() is not supported; use the timeout option");
    return false;
  }

  then(resolve, reject) {
    return this._completion
      .then(({ envelope, result }) => {
        if (__httpcShellFailed(envelope, result)) {
          throw __httpcShellError(envelope, result);
        }
        return result;
      })
      .then(resolve, reject);
  }
}

const __httpcShellStart = (op, command, args, options, callback) => {
  const opts = __httpcShellOptions(options);
  const hostPromise = __httpcExecAsyncHost(
    op,
    JSON.stringify({ command, args, options: opts }),
  ).then((text) => JSON.parse(text));
  let child;
  const completion = hostPromise.then((envelope) => {
    const stdoutEncoding = child.stdout.__encoding || opts.encoding;
    const stderrEncoding = child.stderr.__encoding || opts.encoding;
    const result = __httpcShellResult(envelope, stdoutEncoding, stderrEncoding);
    child.pid = result.pid;
    child.stdout.emit("data", result.stdout);
    child.stderr.emit("data", result.stderr);
    const failed = __httpcShellFailed(envelope, result);
    const error = failed ? __httpcShellError(envelope, result) : null;
    if (error) child.emit("error", error);
    child.emit("exit", result.status, result.signal);
    child.emit("close", result.status, result.signal);
    if (typeof callback === "function") {
      callback(error, result.stdout, result.stderr);
    }
    return { envelope, result };
  });
  child = new __httpcShellChild(completion);
  completion.catch((error) => {
    const failure = error instanceof Error ? error : new Error(String(error));
    child.emit("error", failure);
    if (typeof callback === "function") callback(failure, "", "");
  });
  __httpcTrack(completion);
  return child;
};

globalThis.exec = (command, options, callback) => {
  if (typeof options === "function") {
    callback = options;
    options = undefined;
  }
  return __httpcShellStart("exec", String(command), [], options || {}, callback);
};

globalThis.execFile = (file, args, options, callback) => {
  if (typeof args === "function") {
    callback = args;
    args = undefined;
    options = undefined;
  } else if (typeof options === "function") {
    callback = options;
    options = undefined;
  }
  const split = __httpcShellSplitArgs(args, options);
  return __httpcShellStart(
    "execFile",
    String(file),
    split.args,
    split.options,
    callback,
  );
};

globalThis.spawn = (command, args, options) => {
  const split = __httpcShellSplitArgs(args, options);
  return __httpcShellStart("spawn", String(command), split.args, split.options, null);
};