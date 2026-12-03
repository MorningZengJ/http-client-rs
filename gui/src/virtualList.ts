import type { CSSProperties } from "react";
import type { VirtualItem } from "@tanstack/react-virtual";

/** Extra rows rendered above and below the viewport. */
export const LIST_OVERSCAN = 10;

/**
 * Absolute placement for one virtual row inside its size container.
 * `translateY` keeps rows on the compositor while the list scrolls.
 */
export function virtualRowStyle(item: VirtualItem): CSSProperties {
  return {
    position: "absolute",
    top: 0,
    left: 0,
    width: "100%",
    transform: `translateY(${item.start}px)`,
  };
}
