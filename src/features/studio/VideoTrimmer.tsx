import { useEffect, useRef, useState } from "react";
import { safeListen } from "../../lib/tauri-runtime";
import {
  Play,
  Pause,
  Scissors,
  Sparkles,
  Loader2,
  FolderOpen,
  X,
  AlertTriangle,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { captureMediaUrl } from "../../lib/media-url";
import { api } from "../../lib/tauri-api";
import { useAppStore } from "../../stores/useAppStore";
import { GlassButton, GlassPanel } from "../../components/obsidian/GlassPrimitives";
import { LiquidSegmented, LiquidSlider } from "../../components/obsidian/LiquidControls";
import type { CaptureRecord, ExportProgressEvent } from "../../lib/types";

export function VideoTrimmer({ capture }: { capture: CaptureRecord }) {
  const { t } = useTranslation();
  const pushToast = useAppStore((s) => s.pushToast);
  const refreshLibrary = useAppStore((s) => s.refreshLibrary);
  const setActiveCapture = useAppStore((s) => s.setActiveCapture);

  const videoRef = useRef<HTMLVideoElement | null>(null);
  const timelineRef = useRef<HTMLDivElement | null>(null);
  const initialDur = capture.durationMs ? Math.max(0.2, capture.durationMs / 1000) : 10;

  const [duration, setDuration] = useState(initialDur);
  const [currentTime, setCurrentTime] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [startSec, setStartSec] = useState(0);
  const [endSec, setEndSec] = useState(initialDur);
  const [gifFps, setGifFps] = useState(15);
  const [gifWidth, setGifWidth] = useState(720);
  const [exportFormat, setExportFormat] = useState<"mp4" | "gif" | "webp" | null>(null);
  const [exportProgress, setExportProgress] = useState<ExportProgressEvent | null>(null);
  const [videoError, setVideoError] = useState<string | null>(null);

  useEffect(() => {
    const dur = capture.durationMs ? Math.max(0.2, capture.durationMs / 1000) : 10;
    setDuration(dur);
    setCurrentTime(0);
    setStartSec(0);
    setEndSec(dur);
    setPlaying(false);
    setVideoError(null);
  }, [capture.id, capture.durationMs]);

  useEffect(() => {
    let cancelled = false;
    const unlisten = safeListen<ExportProgressEvent>(
      "mincapture://export-progress",
      (ev) => {
        if (cancelled) return;
        if (ev.payload.captureId === capture.id) {
          setExportProgress(ev.payload);
        }
      }
    );
    return () => {
      cancelled = true;
      unlisten.then((u) => u()).catch(() => {});
    };
  }, [capture.id]);

  const togglePlay = () => {
    const v = videoRef.current;
    if (!v) return;
    if (v.paused) {
      if (v.currentTime < startSec || v.currentTime >= endSec - 0.05) {
        v.currentTime = startSec;
      }
      void v.play();
      setPlaying(true);
    } else {
      v.pause();
      setPlaying(false);
    }
  };

  const handleTimelineSeek = (e: React.MouseEvent<HTMLDivElement>) => {
    const el = timelineRef.current;
    const v = videoRef.current;
    if (!el || !v) return;
    const rect = el.getBoundingClientRect();
    const pct = Math.max(0, Math.min(1, (e.clientX - rect.left) / Math.max(rect.width, 1)));
    const targetSec = pct * duration;
    v.currentTime = targetSec;
    setCurrentTime(targetSec);
  };

  const handleExport = async (format: "mp4" | "gif" | "webp") => {
    setExportFormat(format);
    setExportProgress({
      captureId: capture.id,
      format,
      percent: 1,
      stage: "encoding",
    });
    try {
      const created = await api.exportTrimmedVideo({
        captureId: capture.id,
        startSec,
        endSec,
        format,
        gifFps,
        gifWidth,
      });
      await refreshLibrary();
      pushToast(
        t("studio.trimmer.exportSuccess", {
          format: format.toUpperCase(),
          title: created.title,
        }),
        "success"
      );
      if (format === "mp4") {
        setActiveCapture(created, true);
      }
    } catch (err) {
      pushToast(String(err), "error");
    } finally {
      setExportFormat(null);
      setExportProgress(null);
    }
  };

  const handleCancelExport = async () => {
    try {
      await api.cancelVideoExport();
    } catch {
      // ignore
    }
  };

  const fmt = (sec: number) => {
    const safe = Math.max(0, sec);
    const m = Math.floor(safe / 60);
    const s = (safe % 60).toFixed(1).padStart(4, "0");
    return `${String(m).padStart(2, "0")}:${s}`;
  };

  const safeDur = Math.max(0.2, duration);
  const leftPct = Math.min(100, (startSec / safeDur) * 100);
  const widthPct = Math.max(0, Math.min(100 - leftPct, ((endSec - startSec) / safeDur) * 100));
  const playPct = Math.min(100, (currentTime / safeDur) * 100);
  const exporting = exportFormat !== null;

  return (
    <div className="flex h-full flex-col gap-4 p-5 overflow-hidden">
      {/* Recessed Liquid Studio Video Stage */}
      <div className="liquid-stage relative flex min-h-0 flex-1 items-center justify-center rounded-2xl p-4 overflow-hidden">
        {videoError ? (
          <div className="obsidian-panel flex max-w-md flex-col items-center gap-3 rounded-2xl p-6 text-center">
            <AlertTriangle className="h-8 w-8 text-amber-400" />
            <p className="text-xs leading-relaxed text-white/90">{videoError}</p>
            <GlassButton
              size="sm"
              onClick={() => api.revealInExplorer(capture.filePath)}
            >
              <FolderOpen className="h-3.5 w-3.5" />
              {t("library.reveal")}
            </GlassButton>
          </div>
        ) : (
          <video
            key={capture.id}
            ref={videoRef}
            src={captureMediaUrl(capture.id)}
            onLoadedMetadata={(e) => {
              const dur = Number.isFinite(e.currentTarget.duration) && e.currentTarget.duration > 0
                ? e.currentTarget.duration
                : initialDur;
              setDuration(dur);
              setStartSec(0);
              setEndSec(dur);
              setCurrentTime(0);
              setVideoError(null);
            }}
            onTimeUpdate={(e) => {
              const ct = e.currentTarget.currentTime;
              setCurrentTime(ct);
              if (ct >= endSec && !e.currentTarget.paused) {
                e.currentTarget.pause();
                setPlaying(false);
              }
            }}
            onEnded={() => setPlaying(false)}
            onError={() => setVideoError(t("studio.trimmer.playbackError"))}
            className="max-h-full max-w-full rounded-xl shadow-2xl"
          />
        )}
      </div>

      {/* Liquid Glass Timeline Scrubber & Export Controls */}
      <GlassPanel className="p-4 space-y-4 shrink-0">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-3">
            <GlassButton
              variant="primary"
              size="sm"
              disabled={Boolean(videoError)}
              onClick={togglePlay}
              className="rounded-full px-4"
            >
              {playing ? <Pause className="h-3.5 w-3.5" /> : <Play className="h-3.5 w-3.5" />}
              {playing ? t("studio.trimmer.pause") : t("studio.trimmer.playTrim")}
            </GlassButton>
            <span className="font-mono-tabular text-xs text-white">
              {fmt(currentTime)}{" "}
              <span className="text-[var(--text-muted)]">/ {fmt(duration)}</span>
            </span>
            <span className="font-mono-tabular rounded-full border border-[var(--accent-primary)]/35 bg-[var(--accent-primary-bg)] px-2.5 py-0.5 text-[11px] text-[var(--accent-primary-soft)]">
              {t("studio.trimmer.trimSpan")}: {fmt(Math.max(0, endSec - startSec))}
            </span>
          </div>

          <GlassButton
            size="sm"
            onClick={() => api.revealInExplorer(capture.filePath)}
            className="rounded-full"
          >
            <FolderOpen className="h-3.5 w-3.5" />
            {t("library.reveal")}
          </GlassButton>
        </div>

        {/* Clickable Visual Active Trim Span Indicator */}
        <div
          ref={timelineRef}
          onClick={handleTimelineSeek}
          title={t("studio.trimmer.clickSeek")}
          className="relative h-3 w-full cursor-pointer overflow-hidden rounded-full border border-white/[0.08] bg-black/55"
        >
          <div
            style={{ left: `${leftPct}%`, width: `${widthPct}%` }}
            className="absolute bottom-0 top-0 rounded-full bg-gradient-to-r from-[var(--accent-secondary)] to-[var(--accent-primary)] opacity-85"
          />
          <span
            style={{ left: `${playPct}%` }}
            className="absolute bottom-0 top-0 w-0.5 bg-white shadow-[0_0_8px_#fff]"
          />
        </div>

        {/* Unified [0..duration] In / Out Liquid Sliders */}
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <div className="space-y-1">
            <div className="flex justify-between text-[11px]">
              <span className="text-[var(--text-secondary)]">
                {t("studio.trimmer.inPoint")}
              </span>
              <span className="font-mono-tabular text-white">{fmt(startSec)}</span>
            </div>
            <LiquidSlider
              size="sm"
              min={0}
              max={safeDur}
              step={0.1}
              value={startSec}
              onChange={(v) => {
                const clamped = Math.max(0, Math.min(endSec - 0.1, v));
                setStartSec(clamped);
                if (videoRef.current) videoRef.current.currentTime = clamped;
              }}
            />
          </div>

          <div className="space-y-1">
            <div className="flex justify-between text-[11px]">
              <span className="text-[var(--text-secondary)]">
                {t("studio.trimmer.outPoint")}
              </span>
              <span className="font-mono-tabular text-white">{fmt(endSec)}</span>
            </div>
            <LiquidSlider
              size="sm"
              tone="sapphire"
              min={0}
              max={safeDur}
              step={0.1}
              value={endSec}
              onChange={(v) => {
                const clamped = Math.min(safeDur, Math.max(startSec + 0.1, v));
                setEndSec(clamped);
                if (videoRef.current) videoRef.current.currentTime = clamped;
              }}
            />
          </div>
        </div>

        {/* Live FFmpeg Export Progress Bar + Cancel */}
        {exporting && exportProgress && (
          <div className="space-y-1.5 rounded-xl border border-[var(--accent-primary)]/30 bg-black/35 px-3.5 py-2.5">
            <div className="flex items-center justify-between text-[11px]">
              <span className="flex items-center gap-2 text-[var(--accent-primary-soft)]">
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                {t("studio.trimmer.exporting")} ({exportProgress.format.toUpperCase()} —{" "}
                {exportProgress.stage})
              </span>
              <div className="flex items-center gap-2">
                <span className="font-mono-tabular text-white">
                  {Math.round(exportProgress.percent)}%
                </span>
                <button
                  type="button"
                  onClick={handleCancelExport}
                  className="inline-flex items-center gap-1 rounded-lg bg-rose-500/20 px-2 py-0.5 text-[10px] font-medium text-rose-300 hover:bg-rose-500/35 cursor-pointer"
                >
                  <X className="h-3 w-3" />
                  {t("overlay.cancel")}
                </button>
              </div>
            </div>
            <div className="h-1.5 w-full overflow-hidden rounded-full bg-white/10">
              <div
                style={{ width: `${Math.max(3, Math.min(100, exportProgress.percent))}%` }}
                className="h-full rounded-full bg-gradient-to-r from-[var(--accent-secondary)] to-[var(--accent-primary)] transition-[width] duration-150"
              />
            </div>
          </div>
        )}

        {/* Export Actions */}
        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-white/[0.07] pt-3">
          <div className="flex flex-wrap items-center gap-3 text-xs">
            <div className="flex items-center gap-2 text-[var(--text-secondary)]">
              <span>{t("studio.trimmer.gifFps")}:</span>
              <LiquidSegmented
                size="xs"
                value={gifFps}
                onChange={setGifFps}
                options={[
                  { value: 10, label: "10" },
                  { value: 15, label: "15" },
                  { value: 24, label: "24" },
                ]}
              />
            </div>
            <div className="flex items-center gap-2 text-[var(--text-secondary)]">
              <span>{t("studio.trimmer.gifWidth")}:</span>
              <LiquidSegmented
                size="xs"
                value={gifWidth}
                onChange={setGifWidth}
                options={[
                  { value: 480, label: "480px" },
                  { value: 720, label: "720px" },
                  { value: 1080, label: "1080px" },
                ]}
              />
            </div>
          </div>

          <div className="flex items-center gap-2">
            <GlassButton
              variant="primary"
              size="sm"
              disabled={exporting}
              onClick={() => handleExport("mp4")}
              className="rounded-full px-4"
            >
              {exportFormat === "mp4" ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Scissors className="h-3.5 w-3.5" />
              )}
              {t("studio.trimmer.exportMp4")}
            </GlassButton>
            <GlassButton
              variant="sapphire"
              size="sm"
              disabled={exporting}
              onClick={() => handleExport("gif")}
              className="rounded-full"
            >
              {exportFormat === "gif" ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Sparkles className="h-3.5 w-3.5" />
              )}
              {t("studio.trimmer.exportGif")}
            </GlassButton>
            <GlassButton
              size="sm"
              disabled={exporting}
              onClick={() => handleExport("webp")}
              className="rounded-full"
            >
              {exportFormat === "webp" && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              {t("studio.trimmer.exportWebp")}
            </GlassButton>
          </div>
        </div>
      </GlassPanel>
    </div>
  );
}
