import type { FileKind } from "../store";

/**
 * File-type icons designed for the tab strip: a shared document outline
 * (folded corner) plus a per-kind mark — ⇄ request/response for .http,
 * </> for interceptors, {} for env/session JSON.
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
    // ⇄ exchange: request out, response back.
    return (
      <>
        <path d="M5.75 8.5 h4.5 M9 7 l1.25 1.5 L9 10" />
        <path d="M10.25 11.5 h-4.5 M7 10 l-1.25 1.5 L7 13" />
      </>
    );
  }
  if (kind === "interceptor") {
    // </> code brackets with the slash.
    return (
      <>
        <path d="M7.1 8.4 L5.4 10.75 L7.1 13.1" />
        <path d="M9.9 8.4 L11.6 10.75 L9.9 13.1" />
        <path d="M8.9 7.9 L8.1 13.6" />
      </>
    );
  }
  // env: stylized {} around a middle dot.
  return (
    <>
      <path d="M7.6 8.6 c-1 0 -1.1 0.8 -1.1 1.4 c0 0.5 -0.3 0.75 -0.6 0.75 c0.3 0 0.6 0.25 0.6 0.75 c0 0.6 0.1 1.4 1.1 1.4" />
      <path d="M9.4 8.6 c1 0 1.1 0.8 1.1 1.4 c0 0.5 0.3 0.75 0.6 0.75 c-0.3 0 -0.6 0.25 -0.6 0.75 c0 0.6 -0.1 1.4 -1.1 1.4" />
      <circle cx="8.5" cy="10.75" r="0.55" fill="currentColor" stroke="none" />
    </>
  );
}

export function FileKindIcon({ kind, size = 14 }: FileKindIconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.4}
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
