import { Tooltip, type TooltipProps } from "@mantine/core";
import { isValidElement, type ReactElement, type ReactNode, type RefObject } from "react";

type HintTarget = string | HTMLElement | RefObject<HTMLElement | null> | null;

export interface HintProps {
  /** Hover copy. An empty label renders the child without a tooltip. */
  label: ReactNode;
  /** Single element that accepts a ref (Mantine Tooltip clones it, no extra DOM). */
  children?: ReactElement;
  /**
   * Alternative to children for triggers that cannot be wrapped, such as a
   * Mantine Menu.Target child. Pass the element ref here.
   */
  target?: HintTarget;
  /** Suppress the tooltip itself (Mantine semantics), not the trigger. */
  disabled?: boolean;
  position?: TooltipProps["position"];
  multiline?: boolean;
  /** Set when the target is an inline element (for example a span). */
  inline?: boolean;
  openDelay?: number;
  closeDelay?: number;
}

/**
 * Project-wide hover hint. Every panel uses this wrapper instead of raw
 * Mantine Tooltip or native `title` so delay, arrow, wrapping and position
 * stay consistent (defaults come from the Tooltip theme entry).
 *
 * Disabled buttons do not emit pointer events, so the tooltip would never
 * open. When the child is disabled we anchor the tooltip on a shrink-to-fit
 * span around it; the button itself keeps its real disabled semantics.
 */
export function Hint({ label, children, target, disabled, ...rest }: HintProps) {
  if (!label) return children;

  const childDisabled =
    isValidElement(children) && (children.props as { disabled?: boolean }).disabled === true;

  return (
    <Tooltip label={label} target={target} disabled={disabled} {...rest}>
      {childDisabled ? <span className="hint-anchor">{children}</span> : children}
    </Tooltip>
  );
}
