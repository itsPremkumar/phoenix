"use client";

import { useLayoutEffect, useState, type RefObject } from "react";

/** Resolve the nearest ancestor whose vertical overflow can scroll. */
export function useScrollParent(
  ref: RefObject<HTMLElement | null>,
): HTMLElement | null | undefined {
  const [element, setElement] = useState<HTMLElement | null | undefined>(undefined);
  useLayoutEffect(() => {
    let node = ref.current?.parentElement ?? null;
    while (node) {
      const overflowY = window.getComputedStyle(node).overflowY;
      if (overflowY === "auto" || overflowY === "scroll" || overflowY === "overlay") {
        setElement(node);
        return;
      }
      node = node.parentElement;
    }
    setElement(null);
  }, [ref]);
  return element;
}
