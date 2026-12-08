import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import i18n from "../i18n";
import { api } from "./tauri-api";
import type { AppSettings } from "./types";

export function applySettingsToDocument(settings: AppSettings) {
  const accent = settings.accentTheme || "cyber-cyan";
  document.documentElement.setAttribute("data-accent", accent);
  const clamped = Math.max(140, Math.min(245, settings.glassAlpha || 214));
  document.documentElement.style.setProperty("--shell-alpha", (clamped / 255).toFixed(3));

  const lang = settings.language || "vi";
  document.documentElement.lang = lang.startsWith("vi") ? "vi" : "en";
  if (i18n.language !== lang) {
    void i18n.changeLanguage(lang);
  }
}

/**
 * Synchronizes language, accent theme, glass opacity, and runtime preferences across
 * standalone auxiliary windows (Overlay, Pin, Recorder HUD, Webcam, Input HUD, Popout).
 */
export function useSyncWindowSettings(): AppSettings | null {
  const [settings, setSettings] = useState<AppSettings | null>(null);

  useEffect(() => {
    let cancelled = false;
    api
      .getSettings()
      .then((s) => {
        if (cancelled) return;
        applySettingsToDocument(s);
        setSettings(s);
      })
      .catch(() => {});

    const unlistenPromise = listen<AppSettings>("mincapture://settings-updated", (ev) => {
      if (cancelled) return;
      applySettingsToDocument(ev.payload);
      setSettings(ev.payload);
    });

    return () => {
      cancelled = true;
      unlistenPromise.then((u) => u()).catch(() => {});
    };
  }, []);

  return settings;
}
