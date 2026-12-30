import { useEffect, useState } from "react";
import {
  Crop,
  Monitor,
  ScanText,
  ScrollText,
  Pipette,
  Video,
  Timer,
  Pin,
  Copy,
  PenTool,
  Image as ImageIcon,
  Film,
  SearchCheck,
  Layers,
  Radio,
  ArrowRight,
  Cpu,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "../../stores/useAppStore";
import { GlassButton, KbdShortcut } from "../../components/obsidian/GlassPrimitives";
import { LiquidSegmented, SpotlightCard } from "../../components/obsidian/LiquidControls";
import { captureThumbUrl } from "../../lib/media-url";
import { api } from "../../lib/tauri-api";
import type { CaptureRecord, MonitorInfo } from "../../lib/types";

interface HubViewProps {
  monitors: MonitorInfo[];
  onTriggerCapture: (
    mode: "region" | "fullscreen" | "ocr" | "scroll" | "color" | "record",
    options?: { monitorId?: number; captureAll?: boolean }
  ) => void;
}

function RecentThumb({ rec }: { rec: CaptureRecord }) {
  const [imgFailed, setImgFailed] = useState(false);

  useEffect(() => {
    setImgFailed(false);
  }, [rec.id, rec.fileSizeBytes]);

  if (imgFailed || (rec.kind === "recording" && !rec.thumbPath)) {
    const isVideo = rec.kind === "recording";
    return (
      <div className="dark-surface flex h-full w-full flex-col items-center justify-center gap-1.5 bg-gradient-to-br from-slate-900/90 via-[#0b1325] to-black text-sky-300">
        {isVideo ? (
          <Film className="h-7 w-7 text-[var(--accent-primary-soft)]" />
        ) : (
          <ImageIcon className="h-7 w-7 text-white/30" />
        )}
        <span className="font-mono-tabular text-[11px] text-white/75">
          {isVideo
            ? rec.durationMs
              ? `${(rec.durationMs / 1000).toFixed(1)}s`
              : "VIDEO"
            : rec.kind.toUpperCase()}
        </span>
      </div>
    );
  }

  return (
    <img
      src={`${captureThumbUrl(rec.id)}?s=${rec.fileSizeBytes}`}
      alt={rec.title}
      loading="lazy"
      decoding="async"
      crossOrigin="anonymous"
      onError={() => setImgFailed(true)}
      className="h-full w-full object-cover transition-transform duration-300 group-hover:scale-105"
    />
  );
}

export function HubView({ monitors, onTriggerCapture }: HubViewProps) {
  const { t } = useTranslation();
  const settings = useAppStore((s) => s.settings);
  const stats = useAppStore((s) => s.stats);
  const systemReport = useAppStore((s) => s.systemReport);
  const recentCaptures = useAppStore((s) => s.recentCaptures);
  const delaySeconds = useAppStore((s) => s.delaySeconds);
  const setDelaySeconds = useAppStore((s) => s.setDelaySeconds);
  const setActiveCapture = useAppStore((s) => s.setActiveCapture);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const openSettingsSection = useAppStore((s) => s.openSettingsSection);
  const pushToast = useAppStore((s) => s.pushToast);

  const hk = settings?.hotkeys;

  const handlePinRecent = async (rec: CaptureRecord, e: React.MouseEvent) => {
    e.stopPropagation();
    try {
      await api.openPinWindow({
        filePath: rec.filePath,
        captureId: rec.id,
        width: rec.width,
        height: rec.height,
      });
      pushToast(t("toast.pinned"), "success");
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  const handleCopyRecent = async (rec: CaptureRecord, e: React.MouseEvent) => {
    e.stopPropagation();
    try {
      await api.copyImageFile(rec.filePath);
      pushToast(t("toast.copiedImage"), "success");
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  const isMultiMonitor = monitors.length >= 2;
  const gpuBackendLabel = systemReport?.gpu.available
    ? systemReport.gpu.backend || "DX12"
    : "GPU";
  const encoderShort = (systemReport?.recommendedEncoder || "x264")
    .replace(/^h264_/, "")
    .replace(/^lib/, "")
    .toUpperCase();

  return (
    <div className="flex h-full flex-col gap-5 overflow-y-auto px-6 py-5">
      {/* Row 1: Asymmetric Bento Hero Grid (7 cols Capture + 5 cols Broadcast Studio) */}
      <section className="grid grid-cols-1 gap-4 lg:grid-cols-12">
        {/* Left Spotlight Hero Card: Capture Studio */}
        <SpotlightCard
          hero
          className="lg:col-span-7 flex flex-col justify-between p-5"
        >
          <div className="space-y-3.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="inline-flex items-center gap-1.5 rounded-full border border-[var(--accent-primary)]/30 bg-[var(--accent-primary-bg)] px-2.5 py-0.5 text-[11px] font-medium text-[var(--accent-primary-soft)]">
                <span className="h-1.5 w-1.5 rounded-full bg-[var(--accent-primary)]" />
                Capture Studio • Local OCR
              </span>

              <div className="flex items-center gap-1.5">
                <Timer className="h-3.5 w-3.5 text-[var(--text-muted)]" />
                <LiquidSegmented
                  size="xs"
                  value={delaySeconds}
                  onChange={setDelaySeconds}
                  options={[
                    { value: 0, label: t("hub.delayNone") },
                    { value: 3, label: "3s" },
                    { value: 5, label: "5s" },
                    { value: 10, label: "10s" },
                  ]}
                />
              </div>
            </div>

            <div>
              <h1 className="text-xl font-semibold tracking-tight text-white sm:text-[22px] leading-snug">
                {t("hub.heroTitle")}
              </h1>
              <p className="mt-1 text-xs leading-relaxed text-[var(--text-secondary)] max-w-xl">
                {t("hub.heroSubtitle")}
              </p>
            </div>

            {/* Primary Luminous Capture CTA */}
            <div className="pt-1">
              <GlassButton
                variant="primary"
                size="lg"
                onClick={() => onTriggerCapture("region")}
                className="w-full justify-between px-5 py-3 text-sm"
              >
                <span className="flex items-center gap-2.5">
                  <Crop className="h-4.5 w-4.5" />
                  <span>{t("hub.actions.region")}</span>
                </span>
                <span className="font-mono-tabular rounded-lg bg-black/20 px-2 py-0.5 text-[11px] font-semibold">
                  {hk?.captureRegion ?? "Ctrl+Shift+A"}
                </span>
              </GlassButton>
            </div>
          </div>

          {/* Sub-modes Row: Fullscreen / Scrolling / OCR */}
          <div className="mt-4 grid grid-cols-1 gap-2 sm:grid-cols-3">
            {/* Fullscreen Card */}
            <div
              role="button"
              tabIndex={0}
              onClick={() => onTriggerCapture("fullscreen")}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  onTriggerCapture("fullscreen");
                }
              }}
              className="group flex flex-col justify-between rounded-xl border border-white/[0.09] bg-black/35 p-3 hover:border-[var(--accent-primary)]/45 hover:bg-white/[0.06] transition-[border-color] cursor-pointer"
            >
              <div className="flex items-center justify-between gap-1.5">
                <Monitor className="h-4 w-4 text-sky-300" />
                {isMultiMonitor ? (
                  <span className="font-mono-tabular rounded-md border border-[var(--accent-primary)]/30 bg-[var(--accent-primary-bg)] px-1.5 py-0.5 text-[9px] text-[var(--accent-primary-soft)]">
                    {monitors.length}×
                  </span>
                ) : (
                  <KbdShortcut keys={hk?.captureFullscreen ?? "Ctrl+Shift+F"} />
                )}
              </div>
              <div className="mt-2.5 text-xs font-semibold text-white group-hover:text-[var(--accent-primary-soft)] transition">
                {t("hub.actions.fullscreen")}
              </div>
              {isMultiMonitor && (
                <div
                  onClick={(e) => e.stopPropagation()}
                  className="mt-2 flex flex-wrap gap-1 border-t border-white/[0.07] pt-2"
                >
                  {monitors.map((mon, idx) => (
                    <button
                      key={mon.id}
                      type="button"
                      onClick={() =>
                        onTriggerCapture("fullscreen", { monitorId: mon.id })
                      }
                      className="rounded-md border border-white/10 bg-white/[0.05] px-1.5 py-0.5 text-[10px] text-white/85 hover:border-[var(--accent-primary)]/50 hover:text-white cursor-pointer"
                    >
                      {idx + 1}
                      {mon.is_primary ? "★" : ""}
                    </button>
                  ))}
                  <button
                    type="button"
                    onClick={() =>
                      onTriggerCapture("fullscreen", { captureAll: true })
                    }
                    className="rounded-md border border-[var(--accent-primary)]/35 bg-[var(--accent-primary-bg)] px-1.5 py-0.5 text-[10px] text-[var(--accent-primary-soft)] hover:brightness-110 cursor-pointer"
                  >
                    {t("monitors.allDisplays")}
                  </button>
                </div>
              )}
            </div>

            {/* Scrolling Capture Card */}
            <button
              type="button"
              onClick={() => onTriggerCapture("scroll")}
              className="group flex flex-col justify-between rounded-xl border border-white/[0.09] bg-black/35 p-3 text-left hover:border-[var(--accent-primary)]/45 hover:bg-white/[0.06] transition-[border-color] cursor-pointer"
            >
              <div className="flex items-center justify-between gap-1.5">
                <ScrollText className="h-4 w-4 text-blue-300" />
                <KbdShortcut keys={hk?.captureScroll ?? "Ctrl+Shift+S"} />
              </div>
              <div className="mt-2.5 text-xs font-semibold text-white group-hover:text-[var(--accent-primary-soft)] transition">
                {t("hub.actions.scroll")}
              </div>
            </button>

            {/* Local OCR Card */}
            <button
              type="button"
              onClick={() => onTriggerCapture("ocr")}
              className="group flex flex-col justify-between rounded-xl border border-white/[0.09] bg-black/35 p-3 text-left hover:border-[var(--accent-primary)]/45 hover:bg-white/[0.06] transition-[border-color] cursor-pointer"
            >
              <div className="flex items-center justify-between gap-1.5">
                <ScanText className="h-4 w-4 text-[var(--accent-primary-soft)]" />
                <KbdShortcut keys={hk?.captureOcr ?? "Ctrl+Shift+O"} />
              </div>
              <div className="mt-2.5 text-xs font-semibold text-white group-hover:text-[var(--accent-primary-soft)] transition">
                {t("hub.actions.ocr")}
              </div>
            </button>
          </div>
        </SpotlightCard>

        {/* Right Spotlight Card: Broadcast Studio */}
        <SpotlightCard className="lg:col-span-5 flex flex-col justify-between p-5">
          <div className="space-y-3">
            <div className="flex items-center justify-between gap-2">
              <span className="inline-flex items-center gap-1.5 rounded-full border border-blue-400/35 bg-blue-500/15 px-2.5 py-0.5 font-mono-tabular text-[10px] font-medium text-sky-300">
                <Radio className="h-3 w-3" />
                {gpuBackendLabel} • 60 FPS {encoderShort}
              </span>
              <KbdShortcut keys={hk?.recordToggle ?? "Ctrl+Shift+R"} />
            </div>

            <div>
              <h2 className="text-base font-semibold tracking-tight text-white">
                {t("hub.broadcastTitle")}
              </h2>
              <p className="mt-1 text-xs leading-relaxed text-[var(--text-secondary)]">
                {t("hub.broadcastDesc")}
              </p>
            </div>

            {/* Sculpted Mini Studio Stage Visual */}
            <div className="liquid-stage relative flex h-28 items-center justify-center overflow-hidden rounded-xl p-3">
              <div className="liquid-dot-grid absolute inset-0 opacity-60" />
              <div className="relative flex h-full w-full items-center justify-center">
                <div className="h-[82%] w-[78%] rounded-lg border border-white/12 bg-gradient-to-br from-slate-900/90 to-black/95 p-2 shadow-lg">
                  <div className="flex items-center gap-1">
                    <span className="h-1.5 w-1.5 rounded-full bg-rose-400/70" />
                    <span className="h-1.5 w-1.5 rounded-full bg-amber-300/70" />
                    <span className="h-1.5 w-1.5 rounded-full bg-emerald-400/70" />
                  </div>
                  <div className="mt-2 space-y-1.5">
                    <div className="h-1.5 w-2/3 rounded-full bg-white/10" />
                    <div className="h-1.5 w-1/2 rounded-full bg-[var(--accent-primary)]/25" />
                  </div>
                </div>
                <div className="absolute bottom-1 right-3 h-10 w-16 rounded-md border border-[var(--accent-primary)]/70 bg-gradient-to-br from-rose-950/75 to-slate-950 shadow-md flex items-center justify-center">
                  <Video className="h-3.5 w-3.5 text-[var(--accent-primary-soft)]" />
                </div>
              </div>
              <span className="liquid-pill absolute left-2.5 top-2 rounded-full px-2 py-0.5 font-mono-tabular text-[9px] text-emerald-300">
                {systemReport?.dx12RuntimeReady ? "GPU READY" : "STUDIO"}
              </span>
            </div>
          </div>

          <div className="mt-4 flex items-center gap-2">
            <GlassButton
              variant="sapphire"
              onClick={() => setActiveTab("broadcast")}
              className="flex-1"
            >
              <Radio className="h-4 w-4" />
              {t("hub.openBroadcast")}
            </GlassButton>
            <GlassButton
              variant="default"
              onClick={() => onTriggerCapture("record")}
              title={t("hub.actions.record")}
            >
              <Video className="h-4 w-4 text-rose-300" />
              {t("hub.quickRecord")}
            </GlassButton>
          </div>
        </SpotlightCard>
      </section>

      {/* Row 2: Compact Frosted Glass Utility & Telemetry Pills */}
      <section className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <SpotlightCard
          onClick={() => onTriggerCapture("color")}
          className="flex items-center justify-between gap-2.5 px-4 py-3 cursor-pointer"
        >
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-xl border border-emerald-400/25 bg-emerald-500/12 text-emerald-300">
              <Pipette className="h-4 w-4" />
            </div>
            <div className="min-w-0">
              <div className="truncate text-xs font-semibold text-white">
                {t("hub.actions.color")}
              </div>
              <div className="font-mono-tabular text-[10px] text-[var(--text-muted)]">
                HEX / RGB / HSL / OKLCH
              </div>
            </div>
          </div>
          <KbdShortcut keys={hk?.captureColor ?? "Ctrl+Shift+C"} />
        </SpotlightCard>

        <SpotlightCard
          onClick={() => onTriggerCapture("ocr")}
          className="flex items-center justify-between gap-2.5 px-4 py-3 cursor-pointer"
        >
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-xl border border-[var(--accent-primary)]/30 bg-[var(--accent-primary-bg)] text-[var(--accent-primary-soft)]">
              <SearchCheck className="h-4 w-4" />
            </div>
            <div className="min-w-0">
              <div className="truncate text-xs font-semibold text-white">
                {t("hub.stats.ocrIndexed")}
              </div>
              <div className="font-mono-tabular text-[10px] text-[var(--text-muted)]">
                {systemReport?.ocrReady ? "PP-OCRv5 ONNX" : "Windows OCR"}
              </div>
            </div>
          </div>
          <span className="font-mono-tabular text-sm font-semibold text-[var(--accent-primary-soft)]">
            {stats?.ocrIndexed ?? 0}
          </span>
        </SpotlightCard>

        <SpotlightCard
          onClick={() => setActiveTab("library")}
          className="flex items-center justify-between gap-2.5 px-4 py-3 cursor-pointer"
        >
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-xl border border-blue-400/30 bg-blue-500/12 text-sky-300">
              <Layers className="h-4 w-4" />
            </div>
            <div className="min-w-0">
              <div className="truncate text-xs font-semibold text-white">
                {t("nav.library")}
              </div>
              <div className="font-mono-tabular text-[10px] text-[var(--text-muted)]">
                {stats?.screenshots ?? 0} img • {stats?.recordings ?? 0} vid
              </div>
            </div>
          </div>
          <span className="font-mono-tabular text-sm font-semibold text-white">
            {stats?.totalItems ?? 0}
          </span>
        </SpotlightCard>

        <SpotlightCard
          onClick={() => openSettingsSection("components")}
          className="flex items-center justify-between gap-2.5 px-4 py-3 cursor-pointer"
        >
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-xl border border-white/12 bg-white/[0.06] text-white/85">
              <Cpu className="h-4 w-4 text-[var(--accent-primary-soft)]" />
            </div>
            <div className="min-w-0">
              <div className="truncate text-xs font-semibold text-white">
                {t("settings.tabs.components")}
              </div>
              <div
                className={`font-mono-tabular text-[10px] ${
                  systemReport && (!systemReport.ffmpegAvailable || !systemReport.dx12RuntimeReady)
                    ? "text-amber-300"
                    : "text-emerald-300"
                }`}
              >
                {monitors.length || 1} display • {gpuBackendLabel}
              </div>
            </div>
          </div>
          <ArrowRight className="h-3.5 w-3.5 text-[var(--text-muted)]" />
        </SpotlightCard>
      </section>

      {/* Row 3: Recent Captures Glass Gallery Strip */}
      <section className="space-y-3 pb-3">
        <div className="flex items-center justify-between">
          <h2 className="text-xs font-semibold uppercase tracking-widest text-[var(--text-muted)]">
            {t("hub.recentCaptures")}
          </h2>
          {recentCaptures.length > 0 && (
            <button
              type="button"
              onClick={() => setActiveTab("library")}
              className="inline-flex items-center gap-1 text-xs font-medium text-[var(--accent-primary-soft)] hover:underline cursor-pointer"
            >
              {t("hub.viewAll")}
              <ArrowRight className="h-3 w-3" />
            </button>
          )}
        </div>

        {recentCaptures.length === 0 ? (
          <div className="obsidian-panel flex flex-col items-center justify-center rounded-2xl py-10 text-center">
            <ImageIcon className="h-8 w-8 text-[var(--text-muted)]/45" />
            <p className="mt-2.5 max-w-md text-xs text-[var(--text-secondary)]">
              {t("hub.emptyRecent")}
            </p>
          </div>
        ) : (
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4">
            {recentCaptures.slice(0, 8).map((rec) => (
              <SpotlightCard
                key={rec.id}
                onClick={() => setActiveCapture(rec, true)}
                className="group cursor-pointer"
              >
                <div className="relative aspect-[16/10] w-full overflow-hidden bg-black/55">
                  <RecentThumb rec={rec} />

                  {/* Top Badges */}
                  <div className="pointer-events-none absolute right-2 top-2 flex items-center gap-1">
                    {rec.kind === "recording" && (
                      <span className="liquid-pill rounded-full px-2 py-0.5 font-mono-tabular text-[10px] text-rose-200">
                        {rec.durationMs
                          ? `${(rec.durationMs / 1000).toFixed(1)}s`
                          : "MP4"}
                      </span>
                    )}
                    {rec.ocrText && (
                      <span className="liquid-pill rounded-full px-2 py-0.5 text-[9px] font-semibold text-[var(--accent-primary-soft)]">
                        OCR
                      </span>
                    )}
                  </div>

                  {/* Frosted Hover Quick Action Dock */}
                  <div className="absolute inset-x-0 bottom-0 flex items-center justify-center gap-1 bg-gradient-to-t from-black/85 via-black/45 to-transparent px-2 pb-2 pt-6 opacity-0 transition-opacity duration-150 group-hover:opacity-100">
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        setActiveCapture(rec, true);
                      }}
                      title={t("library.openStudio")}
                      className="liquid-pill flex h-7 w-7 items-center justify-center rounded-lg text-white hover:border-[var(--accent-primary)]/60 cursor-pointer"
                    >
                      <PenTool className="h-3.5 w-3.5" />
                    </button>
                    {rec.kind !== "recording" && (
                      <>
                        <button
                          type="button"
                          onClick={(e) => void handleCopyRecent(rec, e)}
                          title={t("library.copy")}
                          className="liquid-pill flex h-7 w-7 items-center justify-center rounded-lg text-white hover:border-[var(--accent-primary)]/60 cursor-pointer"
                        >
                          <Copy className="h-3.5 w-3.5" />
                        </button>
                        <button
                          type="button"
                          onClick={(e) => void handlePinRecent(rec, e)}
                          title={t("library.pin")}
                          className="liquid-pill flex h-7 w-7 items-center justify-center rounded-lg text-[var(--accent-primary-soft)] hover:border-[var(--accent-primary)]/60 cursor-pointer"
                        >
                          <Pin className="h-3.5 w-3.5" />
                        </button>
                      </>
                    )}
                  </div>
                </div>

                <div className="flex items-center justify-between gap-2 px-3 py-2">
                  <div className="min-w-0">
                    <div className="truncate text-xs font-medium text-white">
                      {rec.title}
                    </div>
                    <div className="font-mono-tabular text-[10px] text-[var(--text-muted)]">
                      {rec.width}×{rec.height}
                    </div>
                  </div>
                </div>
              </SpotlightCard>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
