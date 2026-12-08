import { useEffect, useRef, type RefObject } from "react";

import { useStore } from "../../../store";

/** Register the active tab's formatter for the status-bar button. */
export function useFormatRegistration(
  formatBuffer: () => void,
  isActiveFile: boolean,
): RefObject<() => void> {
  const formatRef = useRef(formatBuffer);
  useEffect(() => {
    formatRef.current = formatBuffer;
  });
  const formatterOwnedRef = useRef(false);
  useEffect(() => {
    if (isActiveFile) {
      useStore.getState().registerFormatter(() => formatRef.current());
      formatterOwnedRef.current = true;
    } else if (formatterOwnedRef.current) {
      useStore.getState().registerFormatter(null);
      formatterOwnedRef.current = false;
    }
    return () => {
      if (formatterOwnedRef.current) {
        useStore.getState().registerFormatter(null);
        formatterOwnedRef.current = false;
      }
    };
  }, [isActiveFile]);
  return formatRef;
}
