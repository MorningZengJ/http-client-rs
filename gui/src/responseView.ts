import { decodeBody } from "./bytes";
import { tryPrettyJson } from "./format";

/** Text views of one response body, computed once per response object. */
export interface ResponseView {
  /** Body exactly as received. */
  raw: string;
  /** JSON pretty-printed when the body parses; otherwise `raw`. */
  pretty: string;
  /** True when the body is JSON (the pretty view differs meaningfully). */
  isJson: boolean;
}

const cache = new WeakMap<object, ResponseView>();

/**
 * Decode + pretty-print a response body at most once per response.
 * Bodies can be megabytes and several panels render the same history
 * entry (summary, exchange header, body pane, copy actions); repeating
 * the decode/parse on every render blocks the main thread.
 *
 * The response object is immutable once a run finishes, so identity is a
 * safe cache key.
 */
export function responseView(response: { body: number[] }): ResponseView {
  const cached = cache.get(response);
  if (cached) return cached;
  const raw = decodeBody(response.body);
  const { pretty, ok } = tryPrettyJson(raw);
  const view: ResponseView = { raw, pretty, isJson: ok };
  cache.set(response, view);
  return view;
}
