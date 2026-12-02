import type { FileKind } from "../store";

/**
 * File-type icons designed for the tab strip: a shared document outline
 * (folded corner) plus a per-kind mark — ⇄ request/response for .http,
 * </> for interceptors, header rows for .headers.* rules, {} for
 * env/session JSON.
 *
 * Stroke-based 16×16 to match the Tabler icons used elsewhere; colors come
 * from the caller's CSS (currentColor) so skins recolor them for free.
 */

interface FileKindIconProps {
  kind: FileKind;
  size?: number;
}

/** Shared page silhouette with a dog-eared top-right corner. */
const PAGE =
  "M4.5 1.75 h5 l3.25 3.25 v8.5 a1.5 1.5 0 0 1 -1.5 1.5 h-6.75 a1.5 1.5 0 0 1 -1.5 -1.5 v-10.25 a1.5 1.5 0 0 1 1.5 -1.5 z";
const PAGE_FOLD = "M9.5 1.75 v3.25 h3.25";

function Mark({ kind }: { kind: FileKind }) {
  if (kind === "http") {
    // ⇄ exchange: request out (top), response back (bottom).
    // Heads are 3 units tall so they survive rendering at 16px.
    return (
      <>
        <path d="M5.4 9 H10.6 M9.1 7.5 L10.6 9 L9.1 10.5" />
        <path d="M10.6 12 H5.4 M6.9 10.5 L5.4 12 L6.9 13.5" />
      </>
    );
  }
  if (kind === "interceptor") {
    // </> code brackets — chevrons only plus the slash, widened to fill
    // the page interior; finer detail just turns to mush at tab size.
    return (
      <>
        <path d="M7.0 8.2 L5.3 10.75 L7.0 13.3" />
        <path d="M10.0 8.2 L11.7 10.75 L10.0 13.3" />
        <path d="M8.9 7.6 L8.1 13.9" />
      </>
    );
  }
  if (kind === "headers") {
    // Header rules: two stacked "Name: value" rows with their colons —
    // a filled rule followed by a dotted one, reading as a list of
    // headers rather than plain document text.
    return (
      <>
        <path d="M5.4 8.7 H8.0" />
        <path d="M9.2 8.7 H10.6" />
        <path d="M5.4 11.0 H7.4" />
        <path d="M8.6 11.0 H10.6" />
        <path d="M5.4 13.3 H6.4" />
        <path d="M7.6 13.3 H8.6" />
        <path d="M9.8 13.3 H10.6" />
      </>
    );
  }
  if (kind === "file") {
    // Plain document: three text rules.
    return (
      <>
        <path d="M5.4 8.6 H10.6" />
        <path d="M5.4 10.9 H10.6" />
        <path d="M5.4 13.2 H8.8" />
      </>
    );
  }
  // env: plain {} braces, no center dot (it blurred into the curves).
  return (
    <>
      <path d="M7.5 8.2 c-1.1 0 -1.2 0.9 -1.2 1.5 c0 0.5 -0.3 0.75 -0.6 0.75 c0.3 0 0.6 0.25 0.6 0.75 c0 0.6 0.1 1.5 1.2 1.5" />
      <path d="M9.5 8.2 c1.1 0 1.2 0.9 1.2 1.5 c0 0.5 0.3 0.75 0.6 0.75 c-0.3 0 -0.6 0.25 -0.6 0.75 c0 0.6 -0.1 1.5 -1.2 1.5" />
    </>
  );
}

export function FileKindIcon({ kind, size = 16 }: FileKindIconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.5}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      <path d={PAGE} />
      <path d={PAGE_FOLD} />
      <Mark kind={kind} />
    </svg>
  );
}
