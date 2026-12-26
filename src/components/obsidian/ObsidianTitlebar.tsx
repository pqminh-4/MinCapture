import { useEffect, useMemo, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Minus, Square, Copy, X, Globe, Search, ArrowUpCircle, Sun, Moon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { ObsidianApertureLogo, KbdShortcut } from "./GlassPrimitives";
import { useAppStore } from "../../stores/useAppStore";
import { useBroadcastStore } from "../../stores/useBroadcastStore";
import { api } from "../../lib/tauri-api";

export function ObsidianTitlebar({
  onOpenCommandPalette,
}: {
  onOpenCommandPalette?: () => void;
}) {
  const { t, i18n } = useTranslation();
  const activeTab = useAppStore((s) => s.activeTab);
  const activeCapture = useAppStore((s) => s.activeCapture);
  const settings = useAppStore((s) => s.settings);
  const systemReport = useAppStore((s) => s.systemReport);
  const quickRecorder = useAppStore((s) => s.quickRecorder);
  const availableUpdate = useAppStore((s) => s.availableUpdate);
  const setUpdateModalOpen = useAppStore((s) => s.setUpdateModalOpen);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const openSettingsSection = useAppStore((s) => s.openSettingsSection);
  const broadcastStatus = useBroadcastStore((s) => s.status);
  const broadcastProject = useBroadcastStore((s) => s.project);
  const [maximized, setMaximized] = useState(false);
  const [surfaceTheme, setSurfaceTheme] = useState<"dark" | "light">(() => {
    try {
      return window.localStorage.getItem("mincapture-theme") === "light" ? "light" : "dark";
    } catch {
      return "dark";
    }
  });

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", surfaceTheme);
    document.documentElement.classList.toggle("dark", surfaceTheme === "dark");
    try {
      window.localStorage.setItem("mincapture-theme", surfaceTheme);
    } catch {
      // ignore
    }
  }, [surfaceTheme]);

  // Memoize Tauri window handle safely (allows graceful browser preview outside Tauri runtime)
  const appWin = useMemo(() => {
    try {
      return getCurrentWindow();
    } catch {
      return null;
    }
  }, []);

  useEffect(() => {
    if (!appWin) return;
    let mounted = true;
    appWin
      .isMaximized()
      .then((m) => mounted && setMaximized(m))
      .catch(() => {});
    const unlistenPromise = appWin.onResized(async () => {
      try {
        const m = await appWin.isMaximized();
        if (mounted) setMaximized(m);
      } catch {
        // ignore
      }
    });
    return () => {
      mounted = false;
      unlistenPromise.then((u) => u()).catch(() => {});
    };
  }, [appWin]);

  const isVi = i18n.language.startsWith("vi");

  const toggleLanguage = async () => {
    const nextLang = isVi ? "en" : "vi";
    if (settings) {
      await updateSettings({ ...settings, language: nextLang });
    } else {
      await i18n.changeLanguage(nextLang);
    }
  };

  const isQuickRec =
    quickRecorder?.status === "recording" || quickRecorder?.status === "paused";
  const isLive = broadcastStatus.recording || broadcastStatus.streaming || isQuickRec;
  const isVcam = broadcastStatus.virtualCamActive;

  const hwChipLabel = isLive
    ? broadcastStatus.streaming
      ? "LIVE"
      : "REC LIVE"
    : isVcam
      ? "VCAM ON"
      : systemReport
        ? systemReport.dx12RuntimeReady
          ? `${systemReport.gpu.backend || "DX12"} ${t("app.ready")}`
          : t("settings.components.missing")
        : t("app.ready");

  return (
    <header
      data-tauri-drag-region
      className="relative flex h-12 shrink-0 items-center justify-between border-b border-[var(--border-hairline)] bg-[var(--obsidian-rail)] px-3.5 select-none"
    >
      {/* Left: Flagship 3D Liquid "M" Brand Identity */}
      <div
        data-tauri-drag-region
        className="flex items-center gap-2.5 pointer-events-none"
      >
        <ObsidianApertureLogo size={26} recording={isLive} />
        <span className="text-[14px] font-semibold tracking-tight text-white">
          {t("app.name")}
        </span>
      </div>

      {/* Center: Interactive Contextual Telemetry / Ctrl+K Search Pill */}
      <div className="hidden md:flex items-center justify-center">
        {activeTab === "broadcast" ? (
          <button
            type="button"
            onClick={onOpenCommandPalette}
            className="liquid-pill flex items-center gap-2.5 rounded-full px-4 py-1 text-[11px] font-medium tracking-wider text-white/90 hover:border-[var(--accent-primary)]/40 transition-[border-color] cursor-pointer"
          >
            <span
              className={`h-1.5 w-1.5 rounded-full ${
                isLive
                  ? "bg-rose-500 animate-pulse"
                  : "bg-[var(--accent-primary)]"
              }`}
            />
            <span className="font-mono-tabular uppercase">
              {t("broadcast.title")} • {broadcastProject?.canvasWidth ?? 1920}×
              {broadcastProject?.canvasHeight ?? 1080} {broadcastProject?.fps ?? 60} FPS
            </span>
          </button>
        ) : activeTab === "studio" ? (
          <button
            type="button"
            onClick={onOpenCommandPalette}
            className="liquid-pill flex items-center gap-2.5 rounded-full px-4 py-1 text-[11px] font-medium tracking-wider text-white/90 hover:border-[var(--accent-primary)]/40 transition-[border-color] cursor-pointer"
          >
            <span className="h-1.5 w-1.5 rounded-full bg-[var(--accent-primary)]" />
            <span className="font-mono-tabular uppercase">
              {t("nav.studio")}
              {activeCapture ? ` • ${activeCapture.width}×${activeCapture.height}` : ""}
            </span>
          </button>
        ) : (
          <button
            type="button"
            onClick={onOpenCommandPalette}
            className="liquid-pill group flex w-[310px] items-center justify-between gap-2 rounded-full px-3.5 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--accent-primary)]/40 hover:text-[var(--text-primary)] transition-[border-color] cursor-pointer"
          >
            <span className="flex items-center gap-2 truncate">
              <Search className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)] group-hover:text-[var(--accent-primary-soft)] transition" />
              <span className="truncate">{t("command.searchPill")}</span>
            </span>
            <KbdShortcut keys="Ctrl+K" />
          </button>
        )}
      </div>

      {/* Right: Update Pill + Hardware Status Chip + Language + Native-feel Window Controls */}
      <div className="flex items-center gap-1.5">
        {availableUpdate?.available && availableUpdate.version && (
          <button
            type="button"
            onClick={() => setUpdateModalOpen(true)}
            title={t("updater.pillTooltip", { version: availableUpdate.version })}
            className="inline-flex items-center gap-1.5 rounded-full border border-[var(--accent-primary)]/50 bg-[var(--accent-primary-bg)] px-2.5 py-0.5 font-mono-tabular text-[10px] font-semibold text-[var(--accent-primary-soft)] shadow-[0_0_16px_-4px_var(--accent-primary-glow)] hover:brightness-115 transition cursor-pointer"
          >
            <ArrowUpCircle className="h-3 w-3 shrink-0" />
            <span>v{availableUpdate.version}</span>
          </button>
        )}
        <button
          type="button"
          onClick={() => {
            if (isQuickRec) {
              void api.stopRecording().catch(() => {});
            } else {
              openSettingsSection("components");
            }
          }}
          title={isQuickRec ? t("recorder.stop") : t("settings.tabs.components")}
          className={`hidden sm:inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 font-mono-tabular text-[10px] font-medium transition cursor-pointer ${
            isLive
              ? "border-rose-400/40 bg-rose-500/15 text-rose-200 shadow-[0_0_14px_-4px_rgba(244,63,94,0.6)]"
              : isVcam
                ? "border-[var(--accent-primary)]/45 bg-[var(--accent-primary-bg)] text-[var(--accent-primary-soft)] shadow-[0_0_14px_-4px_var(--accent-primary-glow)]"
                : systemReport && !systemReport.dx12RuntimeReady
                  ? "border-amber-400/35 bg-amber-500/15 text-amber-200"
                  : "border-emerald-400/30 bg-emerald-500/12 text-emerald-300"
          }`}
        >
          <span
            className={`h-1.5 w-1.5 rounded-full ${
              isLive
                ? "bg-rose-400 animate-pulse"
                : isVcam
                  ? "bg-[var(--accent-primary)] animate-pulse"
                  : systemReport && !systemReport.dx12RuntimeReady
                    ? "bg-amber-400"
                    : "bg-emerald-400"
            }`}
          />
          {hwChipLabel}
        </button>

        <button
          type="button"
          onClick={() => setSurfaceTheme((m) => (m === "dark" ? "light" : "dark"))}
          title={surfaceTheme === "dark" ? "Warm Porcelain Light" : "Studio Dark"}
          className="inline-flex h-7 w-7 items-center justify-center rounded-full border border-[var(--border-hairline)] bg-[var(--obsidian-panel)] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] cursor-pointer"
        >
          {surfaceTheme === "dark" ? (
            <Sun className="h-3.5 w-3.5 text-amber-400" />
          ) : (
            <Moon className="h-3.5 w-3.5 text-slate-600" />
          )}
        </button>

        <button
          onClick={toggleLanguage}
          title={t("settings.language")}
          className="inline-flex h-7 items-center gap-1.5 rounded-full border border-[var(--border-hairline)] bg-[var(--obsidian-panel)] px-2.5 text-[11px] font-medium text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] cursor-pointer"
        >
          <Globe className="h-3 w-3 text-[var(--accent-primary-soft)]" />
          <span className="font-mono-tabular uppercase">
            {isVi ? "VI" : "EN"}
          </span>
        </button>

        <div className="mx-0.5 h-4 w-px bg-[var(--border-hairline)]" />

        <button
          onClick={() => appWin?.minimize()}
          className="flex h-7 w-8 items-center justify-center rounded-lg text-[var(--text-secondary)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
          title={t("window.minimize")}
        >
          <Minus className="h-3.5 w-3.5" />
        </button>
        <button
          onClick={async () => {
            if (!appWin) return;
            await appWin.toggleMaximize();
            setMaximized(await appWin.isMaximized());
          }}
          className="flex h-7 w-8 items-center justify-center rounded-lg text-[var(--text-secondary)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
          title={maximized ? t("window.restore") : t("window.maximize")}
        >
          {maximized ? (
            <Copy className="h-3 w-3" />
          ) : (
            <Square className="h-3 w-3" />
          )}
        </button>
        <button
          onClick={() => appWin?.close()}
          className="flex h-7 w-8 items-center justify-center rounded-lg text-[var(--text-secondary)] hover:bg-rose-500/85 hover:text-white cursor-pointer"
          title={settings?.minimizeToTray ? t("app.trayHint") : t("window.close")}
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>
    </header>
  );
}
