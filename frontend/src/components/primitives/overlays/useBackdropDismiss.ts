import * as React from "react";
import { useFocusTrap, useScrollLock } from "@/lib/a11y";

/**
 * Shared backdrop-dismiss guard for modal overlays.
 *
 * A drag that starts inside the panel and releases outside dispatches its click
 * on the nearest common ancestor (the backdrop container). Treating any backdrop
 * click as dismissal would close the overlay mid-selection, so dismissal requires
 * both the press and the click to land on the backdrop itself.
 */
export function useBackdropDismiss(onClose: () => void): {
  trackPress: (e: React.PointerEvent<HTMLButtonElement>) => void;
  closeFromBackdrop: (e: React.MouseEvent<HTMLButtonElement>) => void;
} {
  const pressedOnBackdrop = React.useRef(false);

  const trackPress = React.useCallback((e: React.PointerEvent<HTMLButtonElement>) => {
    pressedOnBackdrop.current = e.target === e.currentTarget;
  }, []);

  const closeFromBackdrop = React.useCallback(
    (e: React.MouseEvent<HTMLButtonElement>) => {
      if (e.target === e.currentTarget && pressedOnBackdrop.current) onClose();
    },
    [onClose],
  );

  return { trackPress, closeFromBackdrop };
}

/** Shared modal shell: focus trap, scroll lock, backdrop-dismiss guard, and stable ids/refs. */
export function useModalShell(open: boolean, onClose: () => void) {
  const panelRef = React.useRef<HTMLDialogElement>(null);
  const titleId = React.useId();
  useFocusTrap(panelRef, open, onClose);
  useScrollLock(open);
  const backdrop = useBackdropDismiss(onClose);
  return { panelRef, titleId, ...backdrop };
}
