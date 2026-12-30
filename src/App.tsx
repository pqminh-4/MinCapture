import { Suspense, lazy, useCallback, useEffect, useRef, useState } from "react";
import { safeListen } from "./lib/tauri-runtime";
import {
  Home,
  Video,
  PenTool,
  FolderKanban,
  Settings as SettingsIcon,
  Crop,
  ScanText,
  Radio,
  Loader2,
  X,
  AlertTriangle,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import i18n from "./i18n";
import { ObsidianTitlebar } from "./components/obsidian/ObsidianTitlebar";
import { ToastHost } from "./components/obsidian/GlassPrimitives";
import { MonitorPickerModal } from "./components/obsidian/MonitorPickerModal";
import { CommandPalette } from "./components/obsidian/CommandPalette";
import { UpdateModal } from "./components/obsidian/UpdateModal";
import { ModalShell } from "./components/obsidian/ModalShell";
import { HubView } from "./features/hub/HubView";
import { useAppStore, type NavTab } from "./stores/useAppStore";
import { useBroadcastStore } from "./stores/useBroadcastStore";
import { api } from "./lib/tauri-api";
import type { BroadcastRuntimeStatus } from "./lib/broadcast-types";
import type {
  CaptureCountdownEvent,
  CaptureOcrUpdatedEvent,
  CaptureRecord,
  MonitorInfo,
  RecordingStatePayload,
  UpdateCheckResult,
  UpdateProgressEvent,
} from "./lib/types";

const LibraryView = lazy(() =>
  import("./features/library/LibraryView").then((m) => ({ default: m.LibraryView }))
);
const SettingsView = lazy(() =>
  import("./features/settings/SettingsView").then((m) => ({ default: m.SettingsView }))
);
const StudioView = lazy(() =>
  import("./features/studio/StudioView").then((m) => ({ default: m.StudioView }))
);
const BroadcastStudioView = lazy(() =>
  import("./features/broadcast/BroadcastStudioView").then((m) => ({
    default: m.BroadcastStudioView,
  }))
);

export function MainApp() {
  const { t } = useTranslation();
  const activeTab = useAppStore((s) => s.activeTab);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const bootstrap = useAppStore((s) => s.bootstrap);
  const refreshLibrary = useAppStore((s) => s.refreshLibrary);
  const setActiveCapture = useAppStore((s) => s.setActiveCapture);
  const setQuickRecorder = useAppStore((s) => s.setQuickRecorder);
  const pushToast = useAppStore((s) => s.pushToast);
  const isBusy = useAppStore((s) => s.isBusy);
  const busyLabel = useAppStore((s) => s.busyLabel);
  const quickRecorder = useAppStore((s) => s.quickRecorder);
  const broadcastStatus = useBroadcastStore((s) => s.status);

  const [monitors, setMonitors] = useState<MonitorInfo[]>([]);
  const [monitorPickerOpen, setMonitorPickerOpen] = useState(false);
  const [commandOpen, setCommandOpen] = useState(false);
  const [countdown, setCountdown] = useState<CaptureCountdownEvent | null>(null);
  const [exitConfirmOpen, setExitConfirmOpen] = useState(false);
  const [exitingWithSave, setExitingWithSave] = useState(false);

  const refreshMonitors = useCallback(async (): Promise<MonitorInfo[]> => {
    try {
      const list = await api.listMonitors();
      setMonitors(list);
      return list;
    } catch {
      return [];
    }
  }, []);

  const executeFullscreenCapture = useCallback(
    async (opts?: { monitorId?: number; captureAll?: boolean }) => {
      setMonitorPickerOpen(false);
      const { delaySeconds, settings } = useAppStore.getState();
      try {
        const rec = await api.captureFullscreenNow({
          delaySeconds,
          monitorId: opts?.monitorId,
          captureAll: opts?.captureAll,
        });
        const openStudio = settings?.openStudioAfterCapture ?? true;
        setActiveCapture(rec, openStudio);
        pushToast(i18n.t("toast.savedCapture"), "success");
        void refreshLibrary();
      } catch (err) {
        const msg = String(err);
        if (!msg.toLowerCase().includes("cancelled")) {
          pushToast(msg, "error");
        }
      }
    },
    [pushToast, refreshLibrary, setActiveCapture]
  );

  const handleTriggerCapture = useCallback(
    async (
      mode: "region" | "fullscreen" | "ocr" | "scroll" | "color" | "record",
      options?: { monitorId?: number; captureAll?: boolean }
    ) => {
      const currentDelay = useAppStore.getState().delaySeconds;
      try {
        // Toggle stop if Quick Recorder is already active when user presses Ctrl+Shift+R
        if (mode === "record") {
          const recState = await api.getRecordingState().catch(() => null);
          if (recState && (recState.status === "recording" || recState.status === "paused")) {
            await api.stopRecording();
            return;
          }
        }

        if (mode === "fullscreen") {
          if (options?.monitorId !== undefined || options?.captureAll) {
            await executeFullscreenCapture(options);
            return;
          }
          const detected = await refreshMonitors();
          if (detected.length >= 2) {
            await api.showMainWindow();
            setMonitorPickerOpen(true);
            return;
          }
          await executeFullscreenCapture();
          return;
        }
        await api.startCaptureSession(mode, currentDelay);
      } catch (err) {
        const msg = String(err);
        if (!msg.toLowerCase().includes("cancelled")) {
          pushToast(msg, "error");
        }
      }
    },
    [executeFullscreenCapture, pushToast, refreshMonitors]
  );

  const triggerCaptureRef = useRef(handleTriggerCapture);
  triggerCaptureRef.current = handleTriggerCapture;

  useEffect(() => {
    let cancelled = false;
    void bootstrap();
    void refreshMonitors();
    void api
      .getStartupHotkeyWarnings()
      .then((failed) => {
        if (!cancelled && failed.length > 0) {
          pushToast(
            i18n.t("toast.hotkeyConflict", { keys: failed.join(", ") }),
            "warning"
          );
        }
      })
      .catch(() => {});

    const onWindowFocus = () => {
      void refreshMonitors();
    };
    const onGlobalKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setCommandOpen((v) => !v);
      }
    };
    window.addEventListener("focus", onWindowFocus);
    window.addEventListener("keydown", onGlobalKey);

    const register = <T,>(event: string, handler: (payload: T) => void | Promise<void>) => {
      const promise = safeListen<T>(event, (ev) => {
        if (!cancelled) void handler(ev.payload);
      });
      return () => {
        promise.then((u) => u()).catch(() => {});
      };
    };

    const cleanups = [
      register<string>("mincapture://hotkey", async (action) => {
        if (
          action === "region" ||
          action === "fullscreen" ||
          action === "ocr" ||
          action === "scroll" ||
          action === "color" ||
          action === "record"
        ) {
          await triggerCaptureRef.current(action);
        } else if (action === "save-replay") {
          try {
            const clip = await api.broadcastSaveReplay();
            await refreshLibrary();
            pushToast(
              i18n.t("toast.replaySaved", { title: clip.title }),
              "success"
            );
          } catch (err) {
            pushToast(String(err), "warning");
          }
        } else if (action === "pin-last") {
          try {
            let latest = useAppStore
              .getState()
              .recentCaptures.find((c) => c.kind !== "recording");
            if (!latest) {
              const fallback = await api.listCaptures({
                kind: "screenshot",
                limit: 1,
                offset: 0,
              });
              latest = fallback[0];
            }
            if (latest) {
              await api.openPinWindow({
                filePath: latest.filePath,
                captureId: latest.id,
                width: latest.width,
                height: latest.height,
              });
              pushToast(i18n.t("toast.pinned"), "success");
            }
          } catch (err) {
            pushToast(String(err), "error");
          }
        }
      }),

      register<{ capture: CaptureRecord; openStudio: boolean }>(
        "mincapture://capture-committed",
        async (payload) => {
          await refreshLibrary();
          if (payload.openStudio) {
            setActiveCapture(payload.capture, true);
            await api.showMainWindow();
          }
          pushToast(i18n.t("toast.savedCapture"), "success");
        }
      ),

      register<{ text: string; elapsedMs: number }>("mincapture://ocr-toast", (payload) => {
        pushToast(i18n.t("toast.ocrSuccess", { ms: payload.elapsedMs }), "success");
      }),

      register<CaptureRecord>("mincapture://recording-saved", async (payload) => {
        await refreshLibrary();
        const openStudio = useAppStore.getState().settings?.openStudioAfterCapture ?? true;
        setActiveCapture(payload, openStudio);
        if (openStudio) {
          await api.showMainWindow();
        }
        pushToast(i18n.t("toast.recordSaved"), "success");
      }),

      register<RecordingStatePayload>("mincapture://recorder-state", (payload) => {
        setQuickRecorder(payload);
      }),

      register<BroadcastRuntimeStatus>("mincapture://broadcast-stats", (payload) => {
        useBroadcastStore.getState().setStatus(payload);
      }),

      register<string>("mincapture://broadcast-error", (msg) => {
        pushToast(msg, "error");
      }),

      register<string>("mincapture://capture-error", (msg) => {
        pushToast(msg, "error");
      }),

      register<string[]>("mincapture://hotkey-warning", (failed) => {
        if (failed.length > 0) {
          pushToast(
            i18n.t("toast.hotkeyConflict", { keys: failed.join(", ") }),
            "warning"
          );
        }
      }),

      register<CaptureCountdownEvent>("mincapture://capture-countdown", (ev) => {
        setCountdown(ev.active ? ev : null);
      }),

      register<string>("mincapture://library-updated", () => {
        void refreshLibrary();
      }),

      register<CaptureOcrUpdatedEvent>("mincapture://capture-ocr-updated", (ev) => {
        void refreshLibrary();
        const cur = useAppStore.getState().activeCapture;
        if (cur && cur.id === ev.captureId) {
          setActiveCapture(
            { ...cur, ocrText: ev.ocrText, ocrBlocksJson: ev.ocrBlocksJson },
            false
          );
        }
      }),

      register<UpdateCheckResult>("mincapture://update-available", (ev) => {
        if (ev.available && ev.version) {
          useAppStore.getState().setAvailableUpdate(ev);
          pushToast(
            i18n.t("updater.availableToast", { version: ev.version }),
            "info"
          );
        }
      }),

      register<UpdateProgressEvent>("mincapture://update-progress", (ev) => {
        useAppStore.getState().setUpdateProgress(ev);
      }),

      register<void>("mincapture://trigger-update-check", () => {
        void useAppStore.getState().checkForUpdates(true);
      }),

      register<void>("mincapture://confirm-exit-while-recording", () => {
        setExitConfirmOpen(true);
      }),
    ];

    return () => {
      cancelled = true;
      window.removeEventListener("focus", onWindowFocus);
      window.removeEventListener("keydown", onGlobalKey);
      cleanups.forEach((fn) => fn());
    };
  }, [bootstrap, pushToast, refreshLibrary, refreshMonitors, setActiveCapture, setQuickRecorder]);

  const primaryNav: { id: NavTab; label: string; icon: typeof Home; tint: string }[] = [
    { id: "hub", label: t("nav.hub"), icon: Home, tint: "text-[var(--accent-primary-soft)]" },
    { id: "broadcast", label: t("nav.broadcast"), icon: Video, tint: "text-amber-400" },
    { id: "studio", label: t("nav.studio"), icon: PenTool, tint: "text-sky-400" },
    { id: "library", label: t("nav.library"), icon: FolderKanban, tint: "text-emerald-400" },
  ];

  const isBroadcasting = broadcastStatus.recording || broadcastStatus.streaming;
  const isQuickRecording =
    quickRecorder?.status === "recording" || quickRecorder?.status === "paused";

  return (
    <div className="obsidian-shell flex h-screen w-screen flex-col overflow-hidden rounded-[16px]">
      <ObsidianTitlebar onOpenCommandPalette={() => setCommandOpen(true)} />

      <div className="flex min-h-0 flex-1 overflow-hidden">
        {/* Detached Floating Liquid Glass Rail */}
        <aside className="liquid-rail m-2.5 mr-0 flex w-[62px] shrink-0 flex-col items-center justify-between rounded-2xl py-3">
          {/* Primary Navigation Icons */}
          <nav className="flex flex-col items-center gap-2">
            {primaryNav.map((item) => {
              const Icon = item.icon;
              const active = activeTab === item.id;
              return (
                <button
                  key={item.id}
                  onClick={() => setActiveTab(item.id)}
                  title={item.label}
                  className={`group relative flex h-11 w-11 items-center justify-center rounded-xl transition-[border-color,opacity,transform] duration-150 cursor-pointer ${
                    active
                      ? "liquid-rail-active"
                      : `border border-transparent ${item.tint} opacity-80 hover:opacity-100 hover:border-[var(--border-hairline)] hover:bg-[var(--obsidian-hover)]`
                  }`}
                >
                  <Icon className="h-[19px] w-[19px]" />
                  {item.id === "broadcast" && isBroadcasting && (
                    <span className="absolute right-1.5 top-1.5 h-2 w-2 rounded-full bg-rose-500 animate-pulse" />
                  )}
                </button>
              );
            })}
          </nav>

          {/* Bottom Quick-Capture Mini Triggers + Settings */}
          <div className="flex flex-col items-center gap-1.5">
            <div className="flex flex-col items-center gap-1.5 border-y border-[var(--border-hairline)] py-2.5">
              <button
                onClick={() => void handleTriggerCapture("region")}
                title={t("hub.actions.region")}
                className="flex h-9 w-9 items-center justify-center rounded-xl border border-[var(--border-hairline)] bg-[var(--surface-control)] text-[var(--accent-primary-soft)] hover:border-[var(--accent-primary)]/45 hover:bg-[var(--accent-primary-bg)] transition-[border-color] cursor-pointer"
              >
                <Crop className="h-4 w-4" />
              </button>
              <button
                onClick={() => void handleTriggerCapture("ocr")}
                title={t("hub.actions.ocr")}
                className="flex h-9 w-9 items-center justify-center rounded-xl border border-[var(--border-hairline)] bg-[var(--surface-control)] text-sky-400 hover:border-sky-400/45 hover:bg-sky-500/15 transition-[border-color] cursor-pointer"
              >
                <ScanText className="h-4 w-4" />
              </button>
              <button
                onClick={() => void handleTriggerCapture("record")}
                title={isQuickRecording ? t("recorder.stop") : t("hub.actions.record")}
                className={`relative flex h-9 w-9 items-center justify-center rounded-xl border transition-[border-color] cursor-pointer ${
                  isQuickRecording
                    ? "border-rose-400/60 bg-rose-500/25 text-rose-300 animate-pulse"
                    : "border-[var(--border-hairline)] bg-[var(--surface-control)] text-rose-400 hover:border-rose-400/45 hover:bg-rose-500/18"
                }`}
              >
                <Radio className="h-4 w-4" />
              </button>
            </div>

            <button
              onClick={() => setActiveTab("settings")}
              title={t("nav.settings")}
              className={`mt-1 flex h-10 w-10 items-center justify-center rounded-xl transition-[border-color,opacity] duration-150 cursor-pointer ${
                activeTab === "settings"
                  ? "liquid-rail-active"
                  : "border border-transparent text-[var(--text-secondary)] hover:border-[var(--border-hairline)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)]"
              }`}
            >
              <SettingsIcon className="h-[18px] w-[18px]" />
            </button>
          </div>
        </aside>

        {/* Main Workspace Canvas */}
        <main className="relative min-w-0 flex-1 overflow-hidden">
          <div key={activeTab} className="liquid-view-enter h-full w-full">
            <Suspense
              fallback={
                <div className="flex h-full items-center justify-center gap-2 text-xs text-[var(--text-secondary)]">
                  <Loader2 className="h-4 w-4 animate-spin text-[var(--accent-primary-soft)]" />
                </div>
              }
            >
              {activeTab === "hub" && (
                <HubView monitors={monitors} onTriggerCapture={handleTriggerCapture} />
              )}
              {activeTab === "broadcast" && <BroadcastStudioView />}
              {activeTab === "studio" && <StudioView />}
              {activeTab === "library" && <LibraryView />}
              {activeTab === "settings" && <SettingsView />}
            </Suspense>
          </div>

          {isBusy && (
            <div className="absolute inset-0 z-50 flex items-center justify-center bg-black/55 backdrop-blur-md">
              <div className="obsidian-elevated flex items-center gap-3 rounded-2xl px-5 py-3.5 text-sm text-white">
                <Loader2 className="h-4 w-4 animate-spin text-[var(--accent-primary-soft)]" />
                <span>{busyLabel || "..."}</span>
              </div>
            </div>
          )}

          {countdown && countdown.active && (
            <div className="absolute bottom-5 left-1/2 z-50 -translate-x-1/2">
              <div className="obsidian-elevated flex items-center gap-3 rounded-full border border-[var(--accent-primary)]/45 px-4 py-2 text-xs text-white">
                <span className="font-mono-tabular text-sm font-bold text-[var(--accent-primary-soft)]">
                  {countdown.remainingSec}s
                </span>
                <span>{t("hub.delayLabel")}...</span>
                <button
                  type="button"
                  onClick={() => void api.cancelCaptureCountdown()}
                  className="inline-flex items-center gap-1 rounded-full bg-rose-500/20 px-2 py-0.5 text-[11px] text-rose-200 hover:bg-rose-500/35 cursor-pointer"
                >
                  <X className="h-3 w-3" />
                  {t("overlay.cancel")}
                </button>
              </div>
            </div>
          )}
        </main>
      </div>

      {monitorPickerOpen && monitors.length >= 2 && (
        <MonitorPickerModal
          monitors={monitors}
          onSelectMonitor={(monitorId) => void executeFullscreenCapture({ monitorId })}
          onSelectAll={() => void executeFullscreenCapture({ captureAll: true })}
          onClose={() => setMonitorPickerOpen(false)}
        />
      )}

      <CommandPalette
        open={commandOpen}
        onClose={() => setCommandOpen(false)}
        onTriggerCapture={handleTriggerCapture}
      />

      <UpdateModal />

      {exitConfirmOpen && (
        <ModalShell
          zIndexClass="z-[70]"
          closeOnEscape={!exitingWithSave}
          closeOnBackdrop={!exitingWithSave}
          onClose={() => setExitConfirmOpen(false)}
          panelClassName="obsidian-elevated w-full max-w-md rounded-2xl p-5 space-y-4"
        >
          <div className="flex items-start gap-3">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-amber-500/15 text-amber-400">
              <AlertTriangle className="h-5 w-5" />
            </div>
            <div className="space-y-1">
              <h3 className="text-sm font-semibold text-[var(--text-primary)]">
                {t("exitConfirm.title")}
              </h3>
              <p className="text-xs leading-relaxed text-[var(--text-secondary)]">
                {t("exitConfirm.desc")}
              </p>
            </div>
          </div>
          <div className="flex items-center justify-end gap-2 pt-1">
            <button
              type="button"
              disabled={exitingWithSave}
              onClick={() => setExitConfirmOpen(false)}
              className="rounded-xl border border-[var(--border-hairline)] bg-[var(--surface-control)] px-3.5 py-1.5 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--surface-control-hover)] cursor-pointer disabled:opacity-50"
            >
              {t("exitConfirm.keepRecording")}
            </button>
            <button
              type="button"
              disabled={exitingWithSave}
              onClick={async () => {
                setExitingWithSave(true);
                try {
                  const recState = await api.getRecordingState().catch(() => null);
                  if (
                    recState &&
                    (recState.status === "recording" || recState.status === "paused")
                  ) {
                    await api.stopRecording().catch(console.error);
                  }
                  const bcStatus = await api.broadcastGetStatus().catch(() => null);
                  if (bcStatus?.recording) {
                    await api.broadcastStopRecord().catch(console.error);
                  }
                  if (bcStatus?.streaming) {
                    await api.broadcastStopStream().catch(console.error);
                  }
                } finally {
                  await api.forceExitApp();
                }
              }}
              className="btn-accent-primary inline-flex items-center gap-1.5 rounded-xl px-3.5 py-1.5 text-xs font-semibold cursor-pointer disabled:opacity-60"
            >
              {exitingWithSave && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              {exitingWithSave ? t("exitConfirm.saving") : t("exitConfirm.saveAndExit")}
            </button>
          </div>
        </ModalShell>
      )}

      <ToastHost />
    </div>
  );
}
