// TextStream facade for SSE/NDJSON lines and WebSocket/GraphQL messages.
// The Rust host holds the live reader and hands out one item per await;
// unsubscribe() aborts that reader instead of only stopping the JS loop.
// IDEA passes `(value, unsubscribe)` to onEachLine and
// `(value, unsubscribe, output)` to onEachMessage; JSON payloads arrive
// as objects, everything else as strings.

const __httpcStreamParse = (value) => {
  if (typeof value !== "string") return value;
  const trimmed = value.trim();
  if (trimmed === "") return value;
  const first = trimmed[0];
  const last = trimmed[trimmed.length - 1];
  if ((first === "{" && last === "}") || (first === "[" && last === "]")) {
    try {
      return JSON.parse(trimmed);
    } catch {
      return value;
    }
  }
  return value;
};

const __httpcStreamOutput = (id, message) => {
  const promise = __httpcStreamSendHost(id, __httpcStr(message)).then((text) => {
    const envelope = JSON.parse(text);
    if (envelope.error) throw new Error(envelope.error);
  });
  __httpcTrack(promise);
  return promise;
};

const __httpcStreamSubscribe = (id, kind, subscriber, onFinish) => {
  const subscription = {
    active: true,
    unsubscribe() {
      if (!this.active) return;
      this.active = false;
      __httpcStreamCloseHost(id);
    },
  };
  const unsubscribe = () => subscription.unsubscribe();
  const output = (message) => __httpcStreamOutput(id, message);
  const work = (async () => {
    try {
      while (subscription.active) {
        const envelope = JSON.parse(await __httpcStreamNextHost(id));
        if (envelope.error) throw new Error(envelope.error);
        if (envelope.done) break;
        if (typeof subscriber !== "function") continue;
        const value = __httpcStreamParse(envelope.value);
        if (kind === "message") subscriber(value, unsubscribe, output);
        else subscriber(value, unsubscribe);
      }
    } catch (error) {
      if (subscription.active) console.error(error);
    } finally {
      if (subscription.active) {
        subscription.active = false;
        __httpcStreamCloseHost(id);
      }
      try {
        if (typeof onFinish === "function") onFinish();
      } catch (error) {
        console.error(error);
      }
    }
  })();
  __httpcTrack(work);
  return subscription;
};

class TextStreamResponse {
  constructor(id) {
    this.id = id;
  }

  onEachLine(subscriber, onFinish) {
    return __httpcStreamSubscribe(this.id, "line", subscriber, onFinish);
  }

  onEachMessage(subscriber, onFinish) {
    return __httpcStreamSubscribe(this.id, "message", subscriber, onFinish);
  }

  send(value) {
    return __httpcStreamOutput(this.id, value);
  }

  close() {
    __httpcStreamCloseHost(this.id);
  }
}