"use client";

import { useEffect } from "react";
import { readServerPreference } from "@/lib/preferences";
import { applyDensity, applyThemeMode, isThemeMode } from "@/lib/theme";

/** Keeps light/dark/system preferences synchronized with SurrealDB after initial paint. */
export function ThemeController() {
  useEffect(() => {
    const media = window.matchMedia?.("(prefers-color-scheme: dark)");
    let currentMode: string = "system";

    const applyCurrent = () => {
      applyThemeMode(isThemeMode(currentMode) ? currentMode : "system");
    };

    const onThemeEvent = (e: Event) => {
      const detail = (e as CustomEvent<{ mode?: string }>).detail;
      if (detail?.mode && isThemeMode(detail.mode)) {
        currentMode = detail.mode;
      }
      applyCurrent();
    };

    // A failed read keeps whatever the operator is looking at right now. Only
    // a server-confirmed value may change the theme or density.
    void readServerPreference<{ mode?: string }>("ui.theme").then((result) => {
      if (!result.ok) return;
      if (result.value?.mode && isThemeMode(result.value.mode)) {
        currentMode = result.value.mode;
        applyCurrent();
      }
    });
    // Density is a server preference too — apply it on load so the checkbox
    // state matches the actual layout after a reload.
    void readServerPreference<{ density?: string }>("ui.density").then((result) => {
      if (!result.ok) return;
      if (result.value?.density) applyDensity(result.value.density === "compact" ? "compact" : "comfortable");
    });

    applyCurrent();
    window.addEventListener("phoenix:theme-changed", onThemeEvent);
    media?.addEventListener?.("change", applyCurrent);
    return () => {
      window.removeEventListener("phoenix:theme-changed", onThemeEvent);
      media?.removeEventListener?.("change", applyCurrent);
    };
  }, []);

  return null;
}
