import { create } from "zustand";
import i18n from "../i18n";
import { api } from "../lib/tauri-api";
import type {
  AppSettings,
  CaptureRecord,
  LibraryStats,
  RecordingStatePayload,
  SystemComponentsReport,
} from "../lib/types";

export type NavTab = "hub" | "broadcast" | "studio" | "library" | "settings";
export type SettingsSection = "general" | "hotkeys" | "ocr" | "recorder" | "components";

export interface ToastItem {
  id: string;
  message: string;
  tone: "info" | "success" | "warning" | "error";
}

interface AppStore {
  activeTab: NavTab;
  settingsSection: SettingsSection;
  settings: AppSettings | null;
  activeCapture: CaptureRecord | null;
  recentCaptures: CaptureRecord[];
  stats: LibraryStats | null;
  systemReport: SystemComponentsReport | null;
  quickRecorder: RecordingStatePayload | null;
  delaySeconds: number;
  toasts: ToastItem[];
  isBusy: boolean;
  busyLabel: string;

  setActiveTab: (tab: NavTab) => void;
  openSettingsSection: (section: SettingsSection) => void;
  setSettingsSection: (section: SettingsSection) => void;
  setDelaySeconds: (sec: number) => void;
  setActiveCapture: (capture: CaptureRecord | null, switchToStudio?: boolean) => void;
  setQuickRecorder: (state: RecordingStatePayload | null) => void;
  setSystemReport: (report: SystemComponentsReport | null) => void;
  setBusy: (busy: boolean, label?: string) => void;
  pushToast: (message: string, tone?: ToastItem["tone"]) => void;
  dismissToast: (id: string) => void;

  bootstrap: () => Promise<void>;
  refreshLibrary: () => Promise<void>;
  refreshSystemReport: () => Promise<void>;
  updateSettings: (next: AppSettings) => Promise<void>;
}

function applyThemeAppearance(settings: AppSettings) {
  document.documentElement.setAttribute(
    "data-accent",
    settings.accentTheme || "cyber-cyan"
  );
  const clamped = Math.max(140, Math.min(245, settings.glassAlpha || 214));
  const alpha = (clamped / 255).toFixed(3);
  document.documentElement.style.setProperty("--shell-alpha", alpha);
  const lang = settings.language || "vi";
  document.documentElement.lang = lang.startsWith("vi") ? "vi" : "en";
}

export const useAppStore = create<AppStore>((set, get) => ({
  activeTab: "hub",
  settingsSection: "general",
  settings: null,
  activeCapture: null,
  recentCaptures: [],
  stats: null,
  systemReport: null,
  quickRecorder: null,
  delaySeconds: 0,
  toasts: [],
  isBusy: false,
  busyLabel: "",

  setActiveTab: (tab) => set({ activeTab: tab }),
  openSettingsSection: (section) =>
    set({ activeTab: "settings", settingsSection: section }),
  setSettingsSection: (settingsSection) => set({ settingsSection }),
  setDelaySeconds: (sec) => {
    set({ delaySeconds: sec });
    const cur = get().settings;
    if (cur && cur.delaySeconds !== sec) {
      void get()
        .updateSettings({ ...cur, delaySeconds: sec })
        .catch(() => {});
    }
  },
  setActiveCapture: (capture, switchToStudio = true) =>
    set((state) => ({
      activeCapture: capture,
      activeTab: switchToStudio && capture ? "studio" : state.activeTab,
    })),

  setQuickRecorder: (quickRecorder) => set({ quickRecorder }),
  setSystemReport: (systemReport) => set({ systemReport }),
  setBusy: (busy, label = "") => set({ isBusy: busy, busyLabel: label }),

  pushToast: (message, tone = "info") => {
    const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    set((s) => ({ toasts: [...s.toasts.slice(-3), { id, message, tone }] }));
    window.setTimeout(() => {
      get().dismissToast(id);
    }, 3600);
  },

  dismissToast: (id) =>
    set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),

  bootstrap: async () => {
    try {
      const settings = await api.getSettings();
      if (settings.language) {
        await i18n.changeLanguage(settings.language);
      }
      applyThemeAppearance(settings);
      set({ settings, delaySeconds: settings.delaySeconds || 0 });
      await get().refreshLibrary();
      // Non-blocking background hardware/GPU probe for real Hub & Titlebar telemetry
      void get().refreshSystemReport();
      api
        .getRecordingState()
        .then((rec) => set({ quickRecorder: rec }))
        .catch(() => {});
    } catch (err) {
      console.error("Bootstrap error:", err);
    }
  },

  refreshLibrary: async () => {
    try {
      const [recentCaptures, stats] = await Promise.all([
        api.listCaptures({ limit: 30, offset: 0 }),
        api.getLibraryStats(),
      ]);
      set({ recentCaptures, stats });
    } catch (err) {
      console.error("Refresh library error:", err);
    }
  },

  refreshSystemReport: async () => {
    try {
      const systemReport = await api.inspectSystemComponents();
      set({ systemReport });
    } catch {
      // Ignore if probe fails in test environments
    }
  },

  updateSettings: async (next) => {
    const saved = await api.saveSettings(next);
    if (saved.language) {
      await i18n.changeLanguage(saved.language);
    }
    applyThemeAppearance(saved);
    set({ settings: saved, delaySeconds: saved.delaySeconds || 0 });
  },
}));
