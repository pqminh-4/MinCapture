import { useEffect, useState } from "react";
import i18n from "../i18n";
import { api } from "./tauri-api";
import { safeListen } from "./tauri-runtime";
import type { AppSettings } from "./types";

export type ThemeMode = "dark" | "light" | "system";

const THEME_STORAGE_KEY = "mincapture-theme";
let activeThemeMode: ThemeMode = "dark";
let systemListenerBound = false;

export function normalizeThemeMode(mode?: string | null): ThemeMode {
  if (mode === "light" || mode === "system" || mode === "dark") {
    return mode;
  }
  return "dark";
}

export function readStoredThemeMode(): ThemeMode {
  try {
    return normalizeThemeMode(window.localStorage.getItem(THEME_STORAGE_KEY));
  } catch {
    return "dark";
  }
}

export function resolveSurfaceTheme(mode?: string | null): "dark" | "light" {
  const normalized = normalizeThemeMode(mode);
  if (normalized === "light") return "light";
  if (normalized === "dark") return "dark";
  if (typeof window !== "undefined" && typeof window.matchMedia === "function") {
    return window.matchMedia("(prefers-color-scheme: light)").matches
      ? "light"
      : "dark";
  }
  return "dark";
}

function ensureSystemThemeListener() {
  if (
    systemListenerBound ||
    typeof window === "undefined" ||
    typeof window.matchMedia !== "function"
  ) {
    return;
  }
  systemListenerBound = true;
  const mq = window.matchMedia("(prefers-color-scheme: light)");
  const onChange = () => {
    if (activeThemeMode === "system") {
      const resolved = mq.matches ? "light" : "dark";
      document.documentElement.setAttribute("data-theme", resolved);
      document.documentElement.classList.toggle("dark", resolved === "dark");
    }
  };
  if (typeof mq.addEventListener === "function") {
    mq.addEventListener("change", onChange);
  }
}

export function applySurfaceTheme(mode?: string | null): "dark" | "light" {
  const normalized = normalizeThemeMode(mode);
  activeThemeMode = normalized;
  ensureSystemThemeListener();

  const resolved = resolveSurfaceTheme(normalized);
  if (typeof document !== "undefined") {
    document.documentElement.setAttribute("data-theme", resolved);
    document.documentElement.setAttribute("data-theme-mode", normalized);
    document.documentElement.classList.toggle("dark", resolved === "dark");
  }
  try {
    window.localStorage.setItem(THEME_STORAGE_KEY, normalized);
  } catch {
    // ignore
  }
  return resolved;
}

export function applySettingsToDocument(settings: AppSettings) {
  const rawAccent = settings.accentTheme || "cyber-cyan";
  const accent = rawAccent === "aurora-glass" ? "cyber-cyan" : rawAccent;
  if (typeof document !== "undefined") {
    document.documentElement.setAttribute("data-accent", accent);
    const clamped = Math.max(140, Math.min(245, settings.glassAlpha || 214));
    document.documentElement.style.setProperty("--shell-alpha", (clamped / 255).toFixed(3));
  }

  applySurfaceTheme(settings.themeMode || "dark");

  const lang = settings.language || "vi";
  if (typeof document !== "undefined") {
    document.documentElement.lang = lang.startsWith("vi") ? "vi" : "en";
  }
  if (i18n.language !== lang) {
    void i18n.changeLanguage(lang);
  }
}

/**
 * Synchronizes theme mode (dark/light/system), language, accent theme, glass opacity,
 * and runtime preferences across all standalone auxiliary windows
 * (Overlay, Pin, Recorder HUD, Webcam, Input HUD, Broadcast Popout).
 */
export function useSyncWindowSettings(): AppSettings | null {
  const [settings, setSettings] = useState<AppSettings | null>(null);

  useEffect(() => {
    let cancelled = false;
    // Apply cached theme immediately to avoid flash before async IPC resolves
    applySurfaceTheme(readStoredThemeMode());

    api
      .getSettings()
      .then((s) => {
        if (cancelled) return;
        applySettingsToDocument(s);
        setSettings(s);
      })
      .catch(() => {});

    const unlistenPromise = safeListen<AppSettings>(
      "mincapture://settings-updated",
      (ev) => {
        if (cancelled) return;
        applySettingsToDocument(ev.payload);
        setSettings(ev.payload);
      }
    );

    return () => {
      cancelled = true;
      unlistenPromise.then((u) => u()).catch(() => {});
    };
  }, []);

  return settings;
}
