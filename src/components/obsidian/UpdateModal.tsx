import { useEffect } from "react";
import {
  AlertTriangle,
  ArrowRight,
  Download,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { GlassButton } from "./GlassPrimitives";
import { useAppStore } from "../../stores/useAppStore";
import { useBroadcastStore } from "../../stores/useBroadcastStore";

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 MB";
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function UpdateModal() {
  const { t } = useTranslation();
  const open = useAppStore((s) => s.updateModalOpen);
  const update = useAppStore((s) => s.availableUpdate);
  const progress = useAppStore((s) => s.updateProgress);
  const installing = useAppStore((s) => s.installingUpdate);
  const quickRecorder = useAppStore((s) => s.quickRecorder);
  const broadcastStatus = useBroadcastStore((s) => s.status);
  const setUpdateModalOpen = useAppStore((s) => s.setUpdateModalOpen);
  const installAvailableUpdate = useAppStore((s) => s.installAvailableUpdate);
  const skipAvailableUpdate = useAppStore((s) => s.skipAvailableUpdate);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !installing) {
        setUpdateModalOpen(false);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, installing, setUpdateModalOpen]);

  if (!open || !update || !update.available || !update.version) return null;

  const isSessionActive =
    quickRecorder?.status === "recording" ||
    quickRecorder?.status === "paused" ||
    quickRecorder?.status === "finalizing" ||
    broadcastStatus.recording ||
    broadcastStatus.streaming;

  return (
    <div
      className="fixed inset-0 z-[70] flex items-center justify-center bg-black/65 p-4 backdrop-blur-md"
      onClick={() => {
        if (!installing) setUpdateModalOpen(false);
      }}
    >
      <div
        className="obsidian-elevated w-full max-w-lg rounded-2xl border border-white/[0.12] p-5 shadow-2xl space-y-4"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-3">
            <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl border border-[var(--accent-primary)]/40 bg-[var(--accent-primary-bg)] text-[var(--accent-primary-soft)] shadow-[0_0_18px_-4px_var(--accent-primary-glow)]">
              <Sparkles className="h-5 w-5" />
            </div>
            <div>
              <h3 className="text-sm font-semibold text-white">
                {t("updater.modalTitle")}
              </h3>
              <div className="mt-1 flex flex-wrap items-center gap-2 font-mono-tabular text-[11px]">
                <span className="rounded-md bg-white/[0.06] px-2 py-0.5 text-white/75">
                  v{update.currentVersion}
                </span>
                <ArrowRight className="h-3 w-3 text-white/45" />
                <span className="rounded-md border border-[var(--accent-primary)]/40 bg-[var(--accent-primary-bg)] px-2 py-0.5 font-semibold text-[var(--accent-primary-soft)]">
                  v{update.version}
                </span>
                {update.date && (
                  <span className="text-white/45">• {update.date}</span>
                )}
              </div>
            </div>
          </div>

          {!installing && (
            <button
              type="button"
              onClick={() => setUpdateModalOpen(false)}
              className="flex h-7 w-7 items-center justify-center rounded-lg text-[var(--text-muted)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
              aria-label="Close"
            >
              <X className="h-4 w-4" />
            </button>
          )}
        </div>

        {/* Release notes */}
        <div className="space-y-1.5">
          <div className="flex items-center justify-between text-[11px] font-medium text-[var(--text-secondary)]">
            <span>{t("updater.releaseNotes")}</span>
            <span className="inline-flex items-center gap-1 text-emerald-300/90">
              <ShieldCheck className="h-3.5 w-3.5" />
              Ed25519 Signed
            </span>
          </div>
          <div className="max-h-52 overflow-y-auto rounded-xl border border-white/[0.08] bg-black/35 p-3.5 text-xs leading-relaxed text-white/85 whitespace-pre-wrap">
            {update.body && update.body.trim().length > 0
              ? update.body
              : t("updater.noNotes")}
          </div>
        </div>

        {/* Active capture/stream safety guard */}
        {isSessionActive && (
          <div className="flex items-start gap-2.5 rounded-xl border border-amber-400/35 bg-amber-500/12 px-3.5 py-2.5 text-xs text-amber-200">
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-300" />
            <span>{t("updater.activeSessionBlocked")}</span>
          </div>
        )}

        {/* Download / verify / install progress */}
        {installing && progress && (
          <div className="space-y-1.5 rounded-xl border border-white/[0.08] bg-black/35 p-3">
            <div className="flex items-center justify-between gap-2 text-[11px]">
              <span className="truncate text-[var(--accent-primary-soft)]">
                {progress.stage === "verifying"
                  ? t("updater.stageVerifying")
                  : progress.stage === "installing"
                    ? t("updater.stageInstalling")
                    : t("updater.stageDownloading")}
              </span>
              <span className="shrink-0 font-mono-tabular text-white/85">
                {progress.totalBytes
                  ? `${formatBytes(progress.downloadedBytes)} / ${formatBytes(progress.totalBytes)} (${Math.round(progress.percent)}%)`
                  : `${Math.round(progress.percent)}%`}
              </span>
            </div>
            <div className="h-2 w-full overflow-hidden rounded-full border border-white/10 bg-black/55">
              <div
                className="h-full rounded-full bg-gradient-to-r from-[var(--accent-secondary)] to-[var(--accent-primary)] shadow-[0_0_12px_var(--accent-primary-glow)] transition-[width] duration-150"
                style={{ width: `${Math.max(4, Math.min(100, progress.percent))}%` }}
              />
            </div>
          </div>
        )}

        {/* Actions */}
        <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
          <button
            type="button"
            disabled={installing}
            onClick={() => void skipAvailableUpdate()}
            className="text-xs text-[var(--text-muted)] hover:text-[var(--text-primary)] disabled:opacity-40 cursor-pointer"
          >
            {t("updater.skipBtn")}
          </button>

          <div className="flex items-center gap-2">
            <GlassButton
              size="sm"
              variant="ghost"
              disabled={installing}
              onClick={() => setUpdateModalOpen(false)}
            >
              {t("updater.laterBtn")}
            </GlassButton>
            <GlassButton
              size="sm"
              variant="primary"
              disabled={installing || isSessionActive}
              onClick={() => void installAvailableUpdate()}
            >
              {installing ? (
                <RefreshCw className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Download className="h-3.5 w-3.5" />
              )}
              {installing ? t("updater.installingBtn") : t("updater.installNowBtn")}
            </GlassButton>
          </div>
        </div>
      </div>
    </div>
  );
}
