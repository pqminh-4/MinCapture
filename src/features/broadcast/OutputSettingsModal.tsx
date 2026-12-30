import { useEffect, useRef, useState } from "react";
import { X, Radio, Film, History, MonitorPlay, Eye, EyeOff, Lock, ShieldCheck } from "lucide-react";
import { useTranslation } from "react-i18next";
import { GlassButton } from "../../components/obsidian/GlassPrimitives";
import { ModalShell } from "../../components/obsidian/ModalShell";
import {
  LiquidSelect,
  LiquidSlider,
  LiquidToggle,
} from "../../components/obsidian/LiquidControls";
import { api } from "../../lib/tauri-api";
import type {
  BroadcastDeviceInventory,
  BroadcastOutputProfile,
  BroadcastProject,
} from "../../lib/broadcast-types";

const RTMP_PRESETS: Record<string, string> = {
  youtube: "rtmp://a.rtmp.youtube.com/live2",
  twitch: "rtmp://live.twitch.tv/app",
  facebook: "rtmps://live-api-s.facebook.com:443/rtmp/",
  kick: "rtmps://fa723fc1b171.global-contribute.live-video.net/app/",
};

export function OutputSettingsModal({
  project,
  devices,
  outputsActive = false,
  onUpdateOutput,
  onUpdateCanvas,
  onClose,
}: {
  project: BroadcastProject;
  devices: BroadcastDeviceInventory | null;
  outputsActive?: boolean;
  onUpdateOutput: (partial: Partial<BroadcastOutputProfile>) => void;
  onUpdateCanvas: (w: number, h: number, fps: number) => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const [tab, setTab] = useState<"video" | "recording" | "replay" | "stream">("recording");
  const [showKey, setShowKey] = useState(false);
  const [streamKeyDraft, setStreamKeyDraft] = useState("");
  const [streamKeyLoaded, setStreamKeyLoaded] = useState(false);
  const [streamKeyDirty, setStreamKeyDirty] = useState(false);
  const keySaveTimerRef = useRef<number | null>(null);

  const out = project.output;

  useEffect(() => {
    if (tab !== "stream" || streamKeyLoaded) return;
    let cancelled = false;
    void api
      .broadcastGetRtmpStreamKey()
      .then((key) => {
        if (!cancelled) {
          setStreamKeyDraft(key);
          setStreamKeyLoaded(true);
        }
      })
      .catch(() => {
        if (!cancelled) setStreamKeyLoaded(true);
      });
    return () => {
      cancelled = true;
    };
  }, [tab, streamKeyLoaded]);

  useEffect(() => {
    return () => {
      if (keySaveTimerRef.current !== null) {
        window.clearTimeout(keySaveTimerRef.current);
      }
    };
  }, []);

  const persistStreamKey = (val: string) => {
    if (keySaveTimerRef.current !== null) {
      window.clearTimeout(keySaveTimerRef.current);
      keySaveTimerRef.current = null;
    }
    setStreamKeyDirty(false);
    void api.broadcastSetRtmpStreamKey(val).catch(console.error);
  };

  const handleClose = () => {
    if (streamKeyDirty) {
      persistStreamKey(streamKeyDraft);
    }
    onClose();
  };

  const clampInt = (raw: string, min: number, max: number, fallback: number) => {
    const n = Math.round(Number(raw));
    if (!Number.isFinite(n)) return fallback;
    return Math.max(min, Math.min(max, n));
  };

  return (
    <ModalShell
      onClose={handleClose}
      panelClassName="obsidian-elevated flex w-full max-w-2xl overflow-hidden rounded-2xl"
    >
        <div className="w-48 shrink-0 border-r border-white/[0.08] bg-black/35 p-3 space-y-1">
          <div className="px-2 pb-2 text-[11px] font-semibold uppercase tracking-wider text-[var(--text-muted)]">
            {t("broadcast.outputSettings")}
          </div>
          {(
            [
              ["video", t("broadcast.modals.tabVideo"), MonitorPlay],
              ["recording", t("broadcast.modals.tabRecording"), Film],
              ["replay", t("broadcast.modals.tabReplay"), History],
              ["stream", t("broadcast.modals.tabStream"), Radio],
            ] as const
          ).map(([id, label, Icon]) => (
            <button
              key={id}
              onClick={() => setTab(id)}
              className={`flex w-full items-center gap-2 rounded-xl px-2.5 py-2 text-xs font-medium transition cursor-pointer ${
                tab === id
                  ? "bg-[var(--accent-primary-bg)] text-white border border-[var(--accent-primary)]/45 shadow-[0_0_16px_-6px_var(--accent-primary-glow)]"
                  : "text-[var(--text-secondary)] hover:bg-white/[0.06] hover:text-white border border-transparent"
              }`}
            >
              <Icon className="h-3.5 w-3.5 text-[var(--accent-primary-soft)]" />
              <span>{label}</span>
            </button>
          ))}
        </div>

        <div className="flex flex-1 flex-col justify-between p-5 space-y-4">
          <div className="space-y-4">
            <div className="flex items-center justify-between">
              <h3 className="text-sm font-semibold text-white">
                {tab === "video"
                  ? "Video Canvas & Frame Rate"
                  : tab === "recording"
                    ? "Hardware Encoder & Multi-Track Output"
                    : tab === "replay"
                      ? "Instant Replay Buffer"
                      : "RTMP Live Streaming"}
              </h3>
              <button
                onClick={onClose}
                className="rounded-lg p-1 text-[var(--text-muted)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            {tab === "video" && (
              <div className="space-y-4 text-xs">
                {outputsActive && (
                  <div className="flex items-center gap-2 rounded-xl border border-amber-400/35 bg-amber-500/12 px-3 py-2 text-[11px] text-amber-200">
                    <Lock className="h-3.5 w-3.5 shrink-0" />
                    <span>{t("broadcast.canvasLockedNotice")}</span>
                  </div>
                )}

                <div className="space-y-1.5">
                  <span className="text-[var(--text-secondary)]">Canvas Resolution Preset</span>
                  <div className="grid grid-cols-2 gap-2">
                    {[
                      { label: "1080p Full HD (16:9)", w: 1920, h: 1080 },
                      { label: "1440p QHD (16:9)", w: 2560, h: 1440 },
                      { label: "4K UHD (16:9)", w: 3840, h: 2160 },
                      { label: "Vertical Shorts/TikTok (9:16)", w: 1080, h: 1920 },
                    ].map((p) => {
                      const active =
                        project.canvasWidth === p.w && project.canvasHeight === p.h;
                      return (
                        <button
                          key={p.label}
                          disabled={outputsActive}
                          onClick={() => onUpdateCanvas(p.w, p.h, project.fps)}
                          className={`rounded-xl border px-3 py-2 text-left transition cursor-pointer disabled:opacity-45 disabled:cursor-not-allowed ${
                            active
                              ? "border-[var(--accent-primary)]/60 bg-[var(--accent-primary-bg)] text-white"
                              : "border-white/10 bg-black/30 text-[var(--text-secondary)] hover:border-white/25"
                          }`}
                        >
                          <div className="font-medium text-white">{p.label}</div>
                          <div className="font-mono-tabular text-[10px] text-[var(--text-muted)]">
                            {p.w} × {p.h}
                          </div>
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="space-y-1.5">
                  <span className="block text-[var(--text-secondary)]">Target Frame Rate (FPS)</span>
                  <LiquidSelect
                    disabled={outputsActive}
                    value={project.fps}
                    onChange={(fps) =>
                      onUpdateCanvas(project.canvasWidth, project.canvasHeight, fps)
                    }
                    options={[
                      { value: 30, label: "30 FPS" },
                      { value: 60, label: "60 FPS (Recommended)" },
                      { value: 120, label: "120 FPS (High-Refresh)" },
                    ]}
                    className="w-full"
                  />
                </div>
              </div>
            )}

            {tab === "recording" && (
              <div className="space-y-3 text-xs">
                <div className="grid grid-cols-2 gap-3">
                  <div className="space-y-1">
                    <span className="block text-[var(--text-secondary)]">Video Encoder</span>
                    <LiquidSelect
                      value={out.encoder}
                      onChange={(encoder) => onUpdateOutput({ encoder })}
                      options={[
                        {
                          value: "auto",
                          label: `Auto (${devices?.recommendedEncoder ?? "h264_nvenc"})`,
                        },
                        { value: "h264_nvenc", label: "NVIDIA NVENC H.264" },
                        { value: "hevc_nvenc", label: "NVIDIA NVENC HEVC (H.265)" },
                        { value: "av1_nvenc", label: "NVIDIA NVENC AV1" },
                        { value: "h264_qsv", label: "Intel QuickSync H.264" },
                        { value: "h264_amf", label: "AMD AMF H.264" },
                        { value: "libx264", label: "CPU x264" },
                      ]}
                      className="w-full"
                    />
                  </div>

                  <div className="space-y-1">
                    <span className="block text-[var(--text-secondary)]">Rate Control</span>
                    <LiquidSelect
                      value={out.rateControl}
                      onChange={(rateControl) => onUpdateOutput({ rateControl })}
                      options={[
                        { value: "vbr", label: "VBR (Variable Bitrate)" },
                        { value: "cbr", label: "CBR (Constant — Livestream)" },
                        { value: "cqp", label: "CQP (Constant Quality)" },
                      ]}
                      className="w-full"
                    />
                  </div>

                  <div className="space-y-1">
                    <span className="block text-[var(--text-secondary)]">
                      {out.rateControl === "cqp"
                        ? `CQ Quality (${out.cqpLevel})`
                        : `Bitrate (${out.bitrateKbps} Kbps)`}
                    </span>
                    {out.rateControl === "cqp" ? (
                      <div className="pt-1">
                        <LiquidSlider
                          min={14}
                          max={28}
                          value={out.cqpLevel}
                          onChange={(cqpLevel) => onUpdateOutput({ cqpLevel })}
                        />
                      </div>
                    ) : (
                      <input
                        type="number"
                        min={1500}
                        max={80000}
                        step={500}
                        value={out.bitrateKbps}
                        onChange={(e) =>
                          onUpdateOutput({
                            bitrateKbps: clampInt(e.target.value, 1500, 80000, 10000),
                          })
                        }
                        className="liquid-input font-mono-tabular w-full rounded-xl px-3 py-2 text-xs"
                      />
                    )}
                  </div>

                  <div className="space-y-1">
                    <span className="block text-[var(--text-secondary)]">NVENC Preset</span>
                    <LiquidSelect
                      value={out.nvencPreset}
                      onChange={(nvencPreset) => onUpdateOutput({ nvencPreset })}
                      options={[
                        { value: "p1", label: "P1 (Fastest / Low Latency)" },
                        { value: "p4", label: "P4 (Balanced HQ)" },
                        { value: "p6", label: "P6 (High Quality)" },
                        { value: "p7", label: "P7 (Maximum Quality)" },
                      ]}
                      className="w-full"
                    />
                  </div>

                  <div className="space-y-1">
                    <span className="block text-[var(--text-secondary)]">Container</span>
                    <LiquidSelect
                      value={out.container}
                      onChange={(container) => onUpdateOutput({ container })}
                      options={[
                        { value: "mkv", label: "MKV (Crash-safe)" },
                        { value: "mp4", label: "MP4" },
                        { value: "mov", label: "MOV" },
                        { value: "webm", label: "WebM (VP9 + Opus)" },
                      ]}
                      className="w-full"
                    />
                  </div>

                  <div className="space-y-1">
                    <span className="block text-[var(--text-secondary)]">Audio Bitrate</span>
                    <LiquidSelect
                      value={out.audioBitrateKbps}
                      onChange={(audioBitrateKbps) => onUpdateOutput({ audioBitrateKbps })}
                      options={[
                        { value: 128, label: "128 Kbps AAC" },
                        { value: 192, label: "192 Kbps AAC" },
                        { value: 256, label: "256 Kbps AAC" },
                        { value: 320, label: "320 Kbps AAC (Studio)" },
                      ]}
                      className="w-full"
                    />
                  </div>
                </div>

                <div className="flex items-center justify-between rounded-xl border border-white/[0.08] bg-black/30 px-3.5 py-2.5">
                  <span className="text-white/90">
                    Automatically remux crash-safe MKV → MP4 when recording stops
                  </span>
                  <LiquidToggle
                    size="sm"
                    checked={out.autoRemuxMp4}
                    onChange={(autoRemuxMp4) => onUpdateOutput({ autoRemuxMp4 })}
                  />
                </div>

                <div className="flex items-center justify-between rounded-xl border border-white/[0.08] bg-black/30 px-3.5 py-2.5">
                  <span className="text-white/90">Multi-Track Audio Export</span>
                  <div className="flex items-center gap-1.5">
                    {[0, 1, 2, 3].map((idx) => {
                      const active = out.enabledTracks[idx];
                      return (
                        <button
                          key={idx}
                          type="button"
                          onClick={() => {
                            const next: [boolean, boolean, boolean, boolean] = [
                              ...out.enabledTracks,
                            ];
                            next[idx] = !active;
                            // Ensure at least Track 1 remains enabled
                            if (!next.some(Boolean)) next[0] = true;
                            onUpdateOutput({ enabledTracks: next });
                          }}
                          className={`font-mono-tabular rounded-lg border px-2 py-1 text-[11px] font-semibold transition cursor-pointer ${
                            active
                              ? "border-[var(--accent-primary)]/50 bg-[var(--accent-primary-bg)] text-[var(--accent-primary-soft)]"
                              : "border-white/10 bg-black/35 text-[var(--text-muted)] hover:text-white"
                          }`}
                        >
                          T{idx + 1}
                        </button>
                      );
                    })}
                  </div>
                </div>
              </div>
            )}

            {tab === "replay" && (
              <div className="space-y-4 text-xs">
                <p className="text-[var(--text-secondary)] leading-relaxed">
                  {t("broadcast.replayDesc")}
                </p>
                <div className="grid grid-cols-2 gap-3">
                  <div className="space-y-1">
                    <span className="block text-[var(--text-secondary)]">Replay Length</span>
                    <LiquidSelect
                      value={out.replayDurationSec}
                      onChange={(replayDurationSec) => onUpdateOutput({ replayDurationSec })}
                      options={[
                        { value: 15, label: "15 seconds" },
                        { value: 30, label: "30 seconds (Recommended)" },
                        { value: 60, label: "60 seconds" },
                        { value: 120, label: "120 seconds (2 min)" },
                      ]}
                      className="w-full"
                    />
                  </div>
                  <label className="space-y-1">
                    <span className="block text-[var(--text-secondary)]">Save Replay Hotkey</span>
                    <input
                      type="text"
                      value={out.replayHotkey}
                      onChange={(e) => onUpdateOutput({ replayHotkey: e.target.value })}
                      className="liquid-input font-mono-tabular w-full rounded-xl px-3 py-2 text-xs text-[var(--accent-primary-soft)]"
                    />
                  </label>
                </div>
              </div>
            )}

            {tab === "stream" && (
              <div className="space-y-3 text-xs">
                <div className="space-y-1">
                  <span className="block text-[var(--text-secondary)]">Streaming Service</span>
                  <LiquidSelect
                    value={out.rtmp.service}
                    onChange={(srv) =>
                      onUpdateOutput({
                        rtmp: {
                          ...out.rtmp,
                          service: srv,
                          serverUrl: RTMP_PRESETS[srv] ?? out.rtmp.serverUrl,
                        },
                      })
                    }
                    options={[
                      { value: "youtube", label: "YouTube Live (RTMP)" },
                      { value: "twitch", label: "Twitch" },
                      { value: "facebook", label: "Facebook Live (RTMPS)" },
                      { value: "kick", label: "Kick (RTMPS)" },
                      { value: "custom", label: "Custom RTMP Server" },
                    ]}
                    className="w-full"
                  />
                </div>

                <label className="block space-y-1">
                  <span className="text-[var(--text-secondary)]">Server URL</span>
                  <input
                    type="text"
                    value={out.rtmp.serverUrl}
                    onChange={(e) =>
                      onUpdateOutput({ rtmp: { ...out.rtmp, serverUrl: e.target.value } })
                    }
                    className="liquid-input font-mono-tabular w-full rounded-xl px-3 py-2 text-xs"
                  />
                </label>

                <label className="block space-y-1">
                  <div className="flex items-center justify-between">
                    <span className="text-[var(--text-secondary)]">Stream Key</span>
                    <span className="inline-flex items-center gap-1 text-[10px] text-emerald-400">
                      <ShieldCheck className="h-3 w-3" />
                      DPAPI
                    </span>
                  </div>
                  <div className="flex gap-2">
                    <input
                      type={showKey ? "text" : "password"}
                      value={streamKeyDraft}
                      onChange={(e) => {
                        const val = e.target.value;
                        setStreamKeyDraft(val);
                        setStreamKeyDirty(true);
                        if (keySaveTimerRef.current !== null) {
                          window.clearTimeout(keySaveTimerRef.current);
                        }
                        keySaveTimerRef.current = window.setTimeout(() => {
                          persistStreamKey(val);
                        }, 300);
                      }}
                      onBlur={() => {
                        if (streamKeyDirty) persistStreamKey(streamKeyDraft);
                      }}
                      placeholder="xxxx-xxxx-xxxx-xxxx"
                      className="liquid-input font-mono-tabular flex-1 rounded-xl px-3 py-2 text-xs"
                    />
                    <GlassButton size="sm" onClick={() => setShowKey((s) => !s)}>
                      {showKey ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
                    </GlassButton>
                  </div>
                </label>
              </div>
            )}
          </div>

          <div className="flex justify-end border-t border-white/[0.08] pt-3">
            <GlassButton variant="primary" size="sm" onClick={handleClose}>
              {t("common.done")}
            </GlassButton>
          </div>
        </div>
    </ModalShell>
  );
}
