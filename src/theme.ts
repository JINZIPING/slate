import { useCallback, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

export type ThemePreference = "system" | "light" | "dark";

const STORAGE_KEY = "slate.theme";
const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");

export function getThemePreference(): ThemePreference {
  const stored = window.localStorage.getItem(STORAGE_KEY);
  return stored === "light" || stored === "dark" ? stored : "system";
}

function applyTheme(pref: ThemePreference) {
  const dark = pref === "dark" || (pref === "system" && darkQuery.matches);
  const root = document.documentElement;
  root.classList.toggle("dark", dark);
  root.style.colorScheme = dark ? "dark" : "light";

  // Keep the native window chrome (traffic lights, vibrancy) in step.
  if ("__TAURI_INTERNALS__" in window) {
    getCurrentWindow()
      .setTheme(pref === "system" ? null : pref)
      .catch(() => {
        // Not fatal: the web content is already themed.
      });
  }
}

/** Apply the saved theme before first paint and follow OS changes in System mode. */
export function initTheme() {
  applyTheme(getThemePreference());
  darkQuery.addEventListener("change", () => {
    if (getThemePreference() === "system") applyTheme("system");
  });
}

export function useThemePreference() {
  const [pref, setPref] = useState<ThemePreference>(getThemePreference);
  const update = useCallback((next: ThemePreference) => {
    if (next === "system") {
      window.localStorage.removeItem(STORAGE_KEY);
    } else {
      window.localStorage.setItem(STORAGE_KEY, next);
    }
    applyTheme(next);
    setPref(next);
  }, []);
  return [pref, update] as const;
}
