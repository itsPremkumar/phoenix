"use client";

import { useEffect } from "react";
import { getServerPreference } from "@/lib/preferences";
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

    void getServerPreference<{ mode?: string }>("ui.theme").then((pref) => {
      if (pref?.mode && isThemeMode(pref.mode)) {
        currentMode = pref.mode;
        applyCurrent();
      }
    });
    // Density is a server preference too — apply it on load so the checkbox
    // state matches the actual layout after a reload.
    void getServerPreference<{ density?: string }>("ui.density").then((pref) => {
      if (pref?.density) applyDensity(pref.density === "compact" ? "compact" : "comfortable");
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
