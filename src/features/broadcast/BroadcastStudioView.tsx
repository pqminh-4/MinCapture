import { useEffect, useState } from "react";
import { safeListen } from "../../lib/tauri-runtime";
import {
  Plus,
  Trash2,
  Copy,
  Eye,
  EyeOff,
  Lock,
  Unlock,
  ArrowUp,
  ArrowDown,
  Sliders,
  Volume2,
  VolumeX,
  Mic,
  Settings2,
  Radio,
  Circle,
  Square,
  Pause,
  Play,
  History,
  BookmarkCheck,
  Columns2,
  ExternalLink,
  Activity,
  Wand2,
  Monitor,
  AppWindow,
  Camera,
  Image as ImageIcon,
  Type,
  Palette,
  Film,
  RefreshCw,
  Pencil,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "../../lib/tauri-api";
import { getEditableScene, useBroadcastStore } from "../../stores/useBroadcastStore";
import { useAppStore } from "../../stores/useAppStore";
import { GlassButton } from "../../components/obsidian/GlassPrimitives";
import { ModalShell } from "../../components/obsidian/ModalShell";
import {
  LiquidSegmented,
  LiquidSelect,
  LiquidSlider,
  SegmentedVuMeter,
} from "../../components/obsidian/LiquidControls";
import { ViewportCanvas } from "./ViewportCanvas";
import { AddSourceModal } from "./AddSourceModal";
import { SourceFiltersModal } from "./SourceFiltersModal";
import {
  AddAudioChannelModal,
  AudioFiltersModal,
  AdvancedAudioModal,
} from "./AudioModals";
import { OutputSettingsModal } from "./OutputSettingsModal";
import { VirtualCameraModal } from "./VirtualCameraModal";
import type {
  BroadcastProject,
  BroadcastRuntimeStatus,
  ChannelMeterReading,
  SceneSource,
  VirtualCamConfig,
} from "../../lib/broadcast-types";

function dbToPercent(db: number): number {
  const clamped = Math.max(-60, Math.min(0, db));
  return ((clamped + 60) / 60) * 100;
}

function fmtTime(ms: number): string {
  const s = Math.floor(ms / 1000);
  const hh = Math.floor(s / 3600);
  const mm = Math.floor((s % 3600) / 60);
  const ss = s % 60;
  return `${String(hh).padStart(2, "0")}:${String(mm).padStart(2, "0")}:${String(ss).padStart(2, "0")}`;
}

function sourceIcon(kind: SceneSource["kind"]["type"]) {
  switch (kind) {
    case "display":
      return Monitor;
    case "window":
      return AppWindow;
    case "webcam":
      return Camera;
    case "image":
      return ImageIcon;
    case "text":
      return Type;
    case "color":
      return Palette;
    default:
      return Film;
  }
}

const TRANSITION_OPTIONS = [
  { value: "obsidian_wipe", label: "Obsidian Wipe" },
  { value: "fade", label: "Fade (Crossfade)" },
  { value: "cut", label: "Cut (Instant)" },
  { value: "slide_left", label: "Slide Left" },
  { value: "slide_right", label: "Slide Right" },
  { value: "zoom", label: "Zoom Fade" },
];

export function BroadcastStudioView({ isPopout = false }: { isPopout?: boolean }) {
  const { t } = useTranslation();
  const pushToast = useAppStore((s) => s.pushToast);
  const refreshLibrary = useAppStore((s) => s.refreshLibrary);
  const setActiveCapture = useAppStore((s) => s.setActiveCapture);

  const {
    project,
    devices,
    status,
    vcamDriver,
    meters,
    selectedSourceId,
    loadProject,
    setProject,
    refreshDevices,
    refreshStatus,
    refreshVcamDriver,
    setVcamDriver,
    setStatus,
    setMeters,
    setSelectedSourceId,
    selectScene,
    addScene,
    duplicateScene,
    renameScene,
    setSceneHotkey,
    deleteScene,
    addSource,
    updateSource,
    updateSourceTransform,
    updateSourceFilters,
    reorderSource,
    deleteSource,
    addAudioChannel,
    updateAudioChannel,
    deleteAudioChannel,
    setStudioMode,
    updateTransition,
    updateOutput,
    setCanvasPreset,
  } = useBroadcastStore();

  const [addSourceOpen, setAddSourceOpen] = useState(false);
  const [editSourceId, setEditSourceId] = useState<string | null>(null);
  const [filterSourceId, setFilterSourceId] = useState<string | null>(null);
  const [addAudioOpen, setAddAudioOpen] = useState(false);
  const [dspChannelId, setDspChannelId] = useState<string | null>(null);
  const [advAudioOpen, setAdvAudioOpen] = useState(false);
  const [outputOpen, setOutputOpen] = useState(false);
  const [vcamModalOpen, setVcamModalOpen] = useState(false);
  const [busyOp, setBusyOp] = useState(false);
  const [gpuError, setGpuError] = useState<string | null>(null);

  // Inline Obsidian modal for Add / Rename Scene + Scene Hotkey (replaces window.prompt)
  const [sceneModal, setSceneModal] = useState<{
    mode: "add" | "edit";
    sceneId?: string;
    name: string;
    hotkey: string;
  } | null>(null);

  useEffect(() => {
    let cancelled = false;
    void loadProject();
    void refreshDevices();
    void refreshStatus();
    void refreshVcamDriver();
    api.broadcastStartPreview().catch((err) => {
      if (!cancelled) setGpuError(String(err));
    });

    const unStats = safeListen<BroadcastRuntimeStatus>(
      "mincapture://broadcast-stats",
      (ev) => {
        if (!cancelled) setStatus(ev.payload);
      }
    );
    const unMeters = safeListen<ChannelMeterReading[]>(
      "mincapture://broadcast-meters",
      (ev) => {
        if (!cancelled) setMeters(ev.payload);
      }
    );
    const unProj = safeListen<BroadcastProject>(
      "mincapture://broadcast-project-updated",
      (ev) => {
        if (!cancelled) setProject(ev.payload);
      }
    );
    const unErr = safeListen<string>("mincapture://broadcast-error", (ev) => {
      if (!cancelled) {
        setGpuError(ev.payload);
        if (isPopout) {
          pushToast(ev.payload, "error");
        }
      }
    });
    const unUpdateAbort = safeListen<void>("mincapture://update-install-aborted", () => {
      if (!cancelled) {
        // Recover compositor preview cleanly if user cancelled the elevated OTA UAC prompt
        api.broadcastStartPreview().catch(() => {});
        void refreshStatus();
      }
    });

    return () => {
      cancelled = true;
      unStats.then((u) => u()).catch(() => {});
      unMeters.then((u) => u()).catch(() => {});
      unProj.then((u) => u()).catch(() => {});
      unErr.then((u) => u()).catch(() => {});
      unUpdateAbort.then((u) => u()).catch(() => {});
      api.broadcastStopPreview().catch(() => {});
    };
  }, []);

  if (!project) {
    return (
      <div className="flex h-full items-center justify-center gap-2 text-xs text-[var(--text-secondary)]">
        <div className="h-4 w-4 rounded-full border-2 border-[var(--accent-primary)]/40 border-t-[var(--accent-primary)] animate-spin" />
        Loading MinCapture Broadcast Studio...
      </div>
    );
  }

  const editableScene = getEditableScene(project);
  const displaySources = [...(editableScene?.sources ?? [])].reverse();
  const editSource =
    editableScene?.sources.find((s) => s.id === editSourceId) ?? null;
  const filterSource =
    editableScene?.sources.find((s) => s.id === filterSourceId) ?? null;
  const dspChannel =
    project.audioChannels.find((c) => c.id === dspChannelId) ?? null;

  const handleSaveSceneModal = async () => {
    if (!sceneModal) return;
    const trimmed = sceneModal.name.trim();
    if (!trimmed) return;
    const hk = sceneModal.hotkey.trim() || null;
    if (sceneModal.mode === "add") {
      await addScene(trimmed, hk);
    } else if (sceneModal.sceneId) {
      await renameScene(sceneModal.sceneId, trimmed);
      await setSceneHotkey(sceneModal.sceneId, hk);
    }
    setSceneModal(null);
  };

  const handleToggleRecord = async () => {
    setBusyOp(true);
    try {
      if (status.recording) {
        const rec = await api.broadcastStopRecord();
        await refreshLibrary();
        const openStudio = useAppStore.getState().settings?.openStudioAfterCapture ?? true;
        if (!isPopout) {
          setActiveCapture(rec, openStudio);
        }
        pushToast(`${t("toast.recordSaved")}: ${rec.title}`, "success");
      } else {
        setStatus(await api.broadcastStartRecord());
      }
    } catch (err) {
      pushToast(String(err), "error");
    } finally {
      setBusyOp(false);
    }
  };

  const handleTogglePause = async () => {
    try {
      if (status.paused) {
        setStatus(await api.broadcastResumeRecord());
      } else {
        setStatus(await api.broadcastPauseRecord());
      }
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  const handleToggleReplay = async () => {
    try {
      if (status.replayBufferActive) {
        setStatus(await api.broadcastStopReplay());
      } else {
        setStatus(await api.broadcastStartReplay());
        pushToast(`Replay Buffer (${project.output.replayDurationSec}s)`, "success");
      }
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  const handleSaveReplay = async () => {
    try {
      const clip = await api.broadcastSaveReplay();
      await refreshLibrary();
      pushToast(t("toast.replaySaved", { title: clip.title }), "success");
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  const handleToggleStream = async () => {
    setBusyOp(true);
    try {
      if (status.streaming) {
        setStatus(await api.broadcastStopStream());
        pushToast(t("broadcast.stopStream"), "info");
      } else {
        if (!project.output.rtmp.streamKey.trim()) {
          setOutputOpen(true);
          pushToast(t("broadcast.missingStreamKey"), "warning");
          return;
        }
        setStatus(await api.broadcastStartStream());
        pushToast("Livestream LIVE!", "success");
      }
    } catch (err) {
      pushToast(String(err), "error");
    } finally {
      setBusyOp(false);
    }
  };

  const handleToggleVirtualCam = async () => {
    setBusyOp(true);
    try {
      if (status.virtualCamActive) {
        setStatus(await api.broadcastStopVirtualCam());
        pushToast(t("broadcast.stopVirtualCam"), "info");
      } else {
        const drv = (await refreshVcamDriver()) ?? vcamDriver;
        if (!drv?.registered) {
          setVcamModalOpen(true);
          pushToast(t("broadcast.virtualCamNotRegistered"), "warning");
          return;
        }
        setStatus(await api.broadcastStartVirtualCam());
        pushToast("MinCapture Virtual Camera LIVE!", "success");
      }
    } catch (err) {
      pushToast(String(err), "error");
    } finally {
      setBusyOp(false);
    }
  };

  const handleRegisterVcamDriver = async () => {
    try {
      const next = await api.broadcastRegisterVcam();
      setVcamDriver(next);
      pushToast(t("broadcast.virtualCamRegistered"), "success");
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  const handleUnregisterVcamDriver = async () => {
    try {
      const next = await api.broadcastUnregisterVcam();
      setVcamDriver(next);
      pushToast(t("broadcast.virtualCamUnregister"), "info");
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  const handleUpdateVcamConfig = (next: VirtualCamConfig) => {
    void updateOutput({ virtualCam: next });
  };

  const activeEncRaw =
    status.recording || status.streaming || status.replayBufferActive
      ? status.activeEncoder
      : project.output.encoder === "auto"
        ? devices?.recommendedEncoder ?? status.activeEncoder
        : project.output.encoder;
  const encoderBadge = activeEncRaw
    .replace(/^h264_/, "")
    .replace(/^lib/, "")
    .toUpperCase();

  const outputsActive =
    status.recording || status.streaming || status.replayBufferActive;

  return (
    <div className="flex h-full flex-col overflow-hidden">
      {/* Slim Floating Top Studio Toolbar */}
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 px-4 pt-3 pb-1.5">
        <div className="flex items-center gap-2">
          <LiquidSegmented
            size="xs"
            value={project.studioMode ? "studio" : "standard"}
            onChange={(mode) => setStudioMode(mode === "studio")}
            options={[
              { value: "standard", label: t("broadcast.standardMode") },
              {
                value: "studio",
                label: t("broadcast.studioMode"),
                icon: <Columns2 className="h-3 w-3" />,
              },
            ]}
          />

          <button
            onClick={() => refreshDevices()}
            title="Refresh Displays / Windows / Webcams / Audio Devices"
            className="liquid-pill flex h-8 w-8 items-center justify-center rounded-xl text-[var(--text-secondary)] hover:border-[var(--accent-primary)]/40 hover:text-[var(--text-primary)] transition-[border-color] cursor-pointer"
          >
            <RefreshCw className="h-3.5 w-3.5" />
          </button>

          <button
            onClick={() => setOutputOpen(true)}
            title={t("broadcast.outputSettings")}
            className="liquid-pill inline-flex h-8 items-center gap-1.5 rounded-xl px-2.5 text-[11px] font-medium text-[var(--text-secondary)] hover:border-[var(--accent-primary)]/40 hover:text-[var(--text-primary)] transition-[border-color] cursor-pointer"
          >
            <Settings2 className="h-3.5 w-3.5 text-[var(--accent-primary-soft)]" />
            <span className="hidden lg:inline">{t("broadcast.outputSettings")}</span>
          </button>
        </div>

        {/* Right Telemetry Pills + Pop-Out */}
        <div className="flex items-center gap-2">
          <div className="liquid-pill flex items-center gap-2 rounded-full px-3 py-1 font-mono-tabular text-[10.5px]">
            <span className="flex items-center gap-1.5 text-emerald-300 font-semibold">
              <Activity className="h-3 w-3" />
              DX12 {status.fpsActual.toFixed(1)}/{status.fpsTarget} FPS
            </span>
            <span className="text-white/20">•</span>
            <span className="text-[var(--accent-primary-soft)]">
              {status.renderTimeMs.toFixed(1)}ms
            </span>
            <span className="text-white/20">•</span>
            <span className={status.droppedFrames > 0 ? "text-rose-400" : "text-white/75"}>
              Drop {status.droppedFrames}
            </span>
            {status.recording && (
              <>
                <span className="text-white/20">•</span>
                <span className="font-semibold text-rose-400">
                  REC {fmtTime(status.recordElapsedMs)}
                </span>
              </>
            )}
            {status.streaming && (
              <>
                <span className="text-white/20">•</span>
                <span className="font-semibold text-sky-300">
                  LIVE {fmtTime(status.streamElapsedMs)}
                </span>
              </>
            )}
            {status.virtualCamActive && (
              <>
                <span className="text-white/20">•</span>
                <span className="font-semibold text-[var(--accent-primary-soft)]">
                  VCAM{status.virtualCamClients > 0 ? ` (${status.virtualCamClients})` : ""}
                </span>
              </>
            )}
            <span className="hidden xl:inline text-white/20">•</span>
            <span className="hidden xl:inline text-[var(--text-muted)]">
              {status.diskFreeGb.toFixed(0)}GB
            </span>
          </div>

          <span className="hidden sm:inline-flex items-center rounded-full border border-emerald-400/35 bg-emerald-500/15 px-2.5 py-1 font-mono-tabular text-[10px] font-semibold text-emerald-300">
            {encoderBadge}
          </span>

          {!isPopout && (
            <GlassButton
              size="sm"
              variant="primary"
              onClick={() => api.openBroadcastPopout()}
              title="Open standalone Broadcast window for Monitor 2"
              className="rounded-full px-3 py-1 text-[11px]"
            >
              <ExternalLink className="h-3 w-3" />
              {t("broadcast.popOut")}
            </GlassButton>
          )}
        </div>
      </div>

      {/* Center Live Viewport (Single OR Studio Mode Preview / T-Bar / Program) */}
      <ViewportCanvas
        project={project}
        gpuError={gpuError}
        onOpenEdit={(srcId) => setEditSourceId(srcId)}
        onOpenFilters={(srcId) => setFilterSourceId(srcId)}
      />

      {/* Bottom 4-Module Liquid Glass Production Console */}
      {/* Bottom 4-Dock OBS Studio Console (Responsive height for 960x640 / HiDPI 150-200%) */}
      <div className="grid h-[216px] xl:h-[268px] shrink-0 grid-cols-12 gap-2.5 px-4 pb-3 pt-1">
        {/* Dock 1: Scenes (2 cols) */}
        <section className="obsidian-panel col-span-2 flex min-h-0 flex-col rounded-2xl overflow-hidden">
          <div className="flex items-center justify-between border-b border-[var(--border-hairline)] px-3 py-2">
            <span className="text-[11px] font-semibold tracking-wide text-[var(--text-primary)] truncate">
              {t("broadcast.scenes")}
            </span>
            <button
              onClick={() =>
                setSceneModal({
                  mode: "add",
                  name: `Scene ${project.scenes.length + 1}`,
                  hotkey: "",
                })
              }
              title={t("broadcast.addScene")}
              className="rounded-lg p-1 text-[var(--accent-primary-soft)] hover:bg-white/10 cursor-pointer"
            >
              <Plus className="h-3.5 w-3.5" />
            </button>
          </div>
          <div className="flex-1 overflow-y-auto p-2 space-y-1.5">
            {project.scenes.map((sc) => {
              const isProg = sc.id === project.programSceneId;
              const isPrev = project.studioMode && sc.id === project.previewSceneId;
              return (
                <div
                  key={sc.id}
                  onClick={() => void selectScene(sc.id)}
                  onDoubleClick={() =>
                    setSceneModal({
                      mode: "edit",
                      sceneId: sc.id,
                      name: sc.name,
                      hotkey: sc.hotkey ?? "",
                    })
                  }
                  className={`group relative flex items-center justify-between gap-1 overflow-hidden rounded-xl px-2.5 py-2 text-xs transition cursor-pointer ${
                    isProg
                      ? "border border-[var(--accent-primary)]/45 bg-gradient-to-r from-[var(--accent-primary)]/20 via-[var(--accent-secondary)]/12 to-transparent text-white shadow-[0_0_18px_-6px_var(--accent-primary-glow)]"
                      : isPrev
                        ? "border border-sky-400/40 bg-sky-500/14 text-white"
                        : "border border-white/[0.06] bg-black/25 text-[var(--text-secondary)] hover:border-white/15 hover:bg-white/[0.06] hover:text-white"
                  }`}
                >
                  {(isProg || isPrev) && (
                    <span
                      className={`absolute bottom-1.5 left-0.5 top-1.5 w-[3px] rounded-full ${
                        isProg
                          ? "bg-[var(--accent-primary)] shadow-[0_0_8px_var(--accent-primary)]"
                          : "bg-sky-400"
                      }`}
                    />
                  )}
                  <div className="min-w-0 pl-1">
                    <div className="truncate font-medium">{sc.name}</div>
                    {sc.hotkey && (
                      <div className="font-mono-tabular truncate text-[9px] text-[var(--accent-titanium)]">
                        {sc.hotkey}
                      </div>
                    )}
                  </div>
                  <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 transition-opacity shrink-0">
                    <button
                      onClick={(e) => {
                        e.stopPropagation();
                        setSceneModal({
                          mode: "edit",
                          sceneId: sc.id,
                          name: sc.name,
                          hotkey: sc.hotkey ?? "",
                        });
                      }}
                      title={t("broadcast.editScene")}
                      className="rounded p-0.5 hover:bg-white/10 cursor-pointer"
                    >
                      <Pencil className="h-3 w-3" />
                    </button>
                    <button
                      onClick={(e) => {
                        e.stopPropagation();
                        void duplicateScene(sc.id);
                      }}
                      title="Duplicate"
                      className="rounded p-0.5 hover:bg-white/10 cursor-pointer"
                    >
                      <Copy className="h-3 w-3" />
                    </button>
                    {project.scenes.length > 1 && (
                      <button
                        onClick={(e) => {
                          e.stopPropagation();
                          void deleteScene(sc.id);
                        }}
                        title={t("library.delete")}
                        className="rounded p-0.5 text-rose-300 hover:bg-rose-500/20 cursor-pointer"
                      >
                        <Trash2 className="h-3 w-3" />
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </section>

        {/* Dock 2: Sources Z-Order Stack (3 cols) */}
        <section className="obsidian-panel col-span-3 flex min-h-0 flex-col rounded-2xl overflow-hidden">
          <div className="flex items-center justify-between border-b border-[var(--border-hairline)] px-3 py-2">
            <span className="text-[11px] font-semibold tracking-wide text-[var(--text-primary)] truncate">
              {t("broadcast.sources")}
            </span>
            <button
              onClick={() => setAddSourceOpen(true)}
              title={t("broadcast.addSource")}
              className="rounded-lg p-1 text-[var(--accent-primary-soft)] hover:bg-white/10 cursor-pointer"
            >
              <Plus className="h-3.5 w-3.5" />
            </button>
          </div>

          <div className="flex-1 overflow-y-auto p-2 space-y-1.5">
            {displaySources.length === 0 ? (
              <div className="p-3 text-center text-[11px] text-[var(--text-muted)]">
                {t("broadcast.noSources")}
              </div>
            ) : (
              displaySources.map((src) => {
                const Icon = sourceIcon(src.kind.type);
                const selected = src.id === selectedSourceId;
                const mediaKind = src.kind.type === "media" ? src.kind : null;
                return (
                  <div
                    key={src.id}
                    onClick={() => setSelectedSourceId(src.id)}
                    onDoubleClick={() => setEditSourceId(src.id)}
                    title={src.name}
                    className={`rounded-xl px-2.5 py-1.5 text-xs transition cursor-pointer ${
                      selected
                        ? "border border-[var(--accent-primary)]/45 bg-[var(--accent-primary-bg)] text-white shadow-[0_0_16px_-6px_var(--accent-primary-glow)]"
                        : "border border-white/[0.05] bg-black/20 text-[var(--text-secondary)] hover:border-white/15 hover:bg-white/[0.06] hover:text-white"
                    }`}
                  >
                    <div className="flex items-center justify-between gap-1.5">
                      <div className="flex min-w-0 items-center gap-2">
                        <Icon className="h-3.5 w-3.5 shrink-0 text-[var(--accent-primary-soft)]" />
                        <span className="truncate font-medium">{src.name}</span>
                        {src.filters.chromaKey.enabled && (
                          <span className="rounded-md bg-emerald-500/20 px-1.5 py-0.5 font-mono-tabular text-[9px] text-emerald-300">
                            CK
                          </span>
                        )}
                      </div>
                      <div className="flex items-center gap-0.5 shrink-0">
                        {mediaKind && (
                          <button
                            onClick={(e) => {
                              e.stopPropagation();
                              void updateSource(src.id, {
                                kind: { ...mediaKind, muted: !mediaKind.muted },
                              });
                            }}
                            title={mediaKind.muted ? t("broadcast.unmuteMedia") : t("broadcast.muteMedia")}
                            className={`rounded-md p-1 cursor-pointer ${
                              mediaKind.muted
                                ? "text-rose-300 hover:bg-rose-500/20"
                                : "text-emerald-300 hover:bg-white/10"
                            }`}
                          >
                            {mediaKind.muted ? (
                              <VolumeX className="h-3 w-3" />
                            ) : (
                              <Volume2 className="h-3 w-3" />
                            )}
                          </button>
                        )}
                        <button
                          onClick={(e) => {
                            e.stopPropagation();
                            void updateSource(src.id, { visible: !src.visible });
                          }}
                          className={`rounded-md p-1 cursor-pointer ${
                            src.visible
                              ? "text-[var(--accent-primary-soft)] hover:bg-white/10"
                              : "text-white/25 hover:text-white/60"
                          }`}
                        >
                          {src.visible ? (
                            <Eye className="h-3.5 w-3.5" />
                          ) : (
                            <EyeOff className="h-3.5 w-3.5" />
                          )}
                        </button>
                        <button
                          onClick={(e) => {
                            e.stopPropagation();
                            void updateSource(src.id, { locked: !src.locked });
                          }}
                          className={`rounded-md p-1 cursor-pointer ${
                            src.locked
                              ? "text-amber-300 hover:bg-white/10"
                              : "text-white/30 hover:text-white/70"
                          }`}
                        >
                          {src.locked ? (
                            <Lock className="h-3 w-3" />
                          ) : (
                            <Unlock className="h-3 w-3" />
                          )}
                        </button>
                      </div>
                    </div>
                    {mediaKind && selected && (
                      <div
                        onClick={(e) => e.stopPropagation()}
                        className="mt-1.5 flex items-center gap-2 border-t border-white/[0.06] pt-1.5"
                      >
                        <LiquidSlider
                          size="sm"
                          min={0}
                          max={150}
                          step={5}
                          value={Math.round((mediaKind.volume ?? 1) * 100)}
                          onChange={(pct) =>
                            void updateSource(src.id, {
                              kind: { ...mediaKind, volume: pct / 100, muted: pct === 0 },
                            })
                          }
                          className="flex-1"
                          ariaLabel="Media Volume"
                        />
                        <span className="font-mono-tabular w-8 text-right text-[10px] text-[var(--text-muted)]">
                          {mediaKind.muted ? "0%" : `${Math.round((mediaKind.volume ?? 1) * 100)}%`}
                        </span>
                      </div>
                    )}
                  </div>
                );
              })
            )}
          </div>

          {selectedSourceId && (
            <div className="flex items-center justify-between border-t border-[var(--border-hairline)] bg-[var(--surface-subtle)] px-2 py-1">
              <div className="flex items-center gap-0.5">
                <button
                  onClick={() => void reorderSource(selectedSourceId, "up")}
                  title={t("broadcast.moveUp")}
                  className="rounded-md p-1 text-[var(--text-secondary)] hover:bg-[var(--surface-control-hover)] hover:text-[var(--text-primary)] cursor-pointer"
                >
                  <ArrowUp className="h-3.5 w-3.5" />
                </button>
                <button
                  onClick={() => void reorderSource(selectedSourceId, "down")}
                  title={t("broadcast.moveDown")}
                  className="rounded-md p-1 text-[var(--text-secondary)] hover:bg-[var(--surface-control-hover)] hover:text-[var(--text-primary)] cursor-pointer"
                >
                  <ArrowDown className="h-3.5 w-3.5" />
                </button>
                <button
                  onClick={() => setEditSourceId(selectedSourceId)}
                  title={t("broadcast.editSource")}
                  className="rounded-md p-1 text-sky-300 hover:bg-[var(--surface-control-hover)] cursor-pointer"
                >
                  <Pencil className="h-3.5 w-3.5" />
                </button>
                <button
                  onClick={() => setFilterSourceId(selectedSourceId)}
                  title={t("broadcast.filters")}
                  className="rounded-md p-1 text-[var(--accent-titanium)] hover:bg-[var(--surface-control-hover)] cursor-pointer"
                >
                  <Sliders className="h-3.5 w-3.5" />
                </button>
              </div>
              <button
                onClick={() => void deleteSource(selectedSourceId)}
                title={t("library.delete")}
                className="rounded-md p-1 text-rose-300 hover:bg-rose-500/20 cursor-pointer"
              >
                <Trash2 className="h-3.5 w-3.5" />
              </button>
            </div>
          )}
        </section>

        {/* Dock 3: Pro Multi-Channel Audio Mixer (4 cols — Dual Peak + RMS VU + Liquid Faders) */}
        <section className="obsidian-panel col-span-4 flex min-h-0 flex-col rounded-2xl overflow-hidden">
          <div className="flex items-center justify-between border-b border-[var(--border-hairline)] px-3 py-2">
            <span className="text-[11px] font-semibold tracking-wide text-[var(--text-primary)] truncate">
              {t("broadcast.audioMixer")}
            </span>
            <div className="flex items-center gap-0.5">
              <button
                onClick={() => setAddAudioOpen(true)}
                title={t("broadcast.addAudio")}
                className="rounded-lg p-1 text-[var(--accent-primary-soft)] hover:bg-white/10 cursor-pointer"
              >
                <Plus className="h-3.5 w-3.5" />
              </button>
              <button
                onClick={() => setAdvAudioOpen(true)}
                title={t("broadcast.advancedAudio")}
                className="rounded-lg p-1 text-[var(--accent-titanium)] hover:bg-white/10 cursor-pointer"
              >
                <Settings2 className="h-3.5 w-3.5" />
              </button>
            </div>
          </div>

          <div className="flex-1 overflow-y-auto p-2 space-y-2">
            {project.audioChannels.length === 0 ? (
              <div className="p-3 text-center text-[11px] text-[var(--text-muted)]">
                {t("broadcast.noAudioChannels")}
              </div>
            ) : (
              project.audioChannels.map((ch) => {
                const m = meters[ch.id];
                const leftPct = ch.muted ? 0 : dbToPercent(m?.peakLeftDb ?? -60);
                const rightPct = ch.muted ? 0 : dbToPercent(m?.peakRightDb ?? -60);
                const rmsLeftPct = ch.muted ? 0 : dbToPercent(m?.rmsLeftDb ?? -60);
                const rmsRightPct = ch.muted ? 0 : dbToPercent(m?.rmsRightDb ?? -60);
                const hasDsp =
                  ch.dsp.rnnoiseEnabled ||
                  ch.dsp.noiseGateEnabled ||
                  ch.dsp.compressorEnabled;

                return (
                  <div
                    key={ch.id}
                    className="rounded-xl border border-white/[0.07] bg-black/30 px-3 py-2 space-y-1.5"
                  >
                    <div className="flex items-center justify-between gap-2 text-[11px]">
                      <div className="flex min-w-0 items-center gap-1.5">
                        {ch.kind === "desktop_loopback" ? (
                          <Volume2 className="h-3.5 w-3.5 shrink-0 text-sky-300" />
                        ) : (
                          <Mic className="h-3.5 w-3.5 shrink-0 text-[var(--accent-primary-soft)]" />
                        )}
                        <span className="truncate font-medium text-white">{ch.name}</span>
                        {hasDsp && (
                          <span className="rounded-md border border-[var(--accent-primary)]/35 bg-[var(--accent-primary-bg)] px-1.5 py-0.5 font-mono-tabular text-[9px] text-[var(--accent-primary-soft)]">
                            DSP
                          </span>
                        )}
                      </div>
                      <span className="font-mono-tabular text-[10px] text-[var(--text-secondary)]">
                        {ch.gainDb > 0 ? `+${ch.gainDb.toFixed(0)}` : ch.gainDb.toFixed(0)} dB
                      </span>
                    </div>

                    {/* Studio Dual Peak + RMS Segmented LED Stereo VU Meter */}
                    <SegmentedVuMeter
                      leftPct={leftPct}
                      rightPct={rightPct}
                      rmsLeftPct={rmsLeftPct}
                      rmsRightPct={rmsRightPct}
                      muted={ch.muted}
                      segments={24}
                    />

                    {/* Precision Metallic Fader + Mute + DSP + Delete */}
                    <div className="flex items-center gap-2 pt-0.5">
                      <LiquidSlider
                        size="sm"
                        min={-60}
                        max={20}
                        step={1}
                        value={ch.gainDb}
                        tone={ch.kind === "desktop_loopback" ? "sapphire" : "cyan"}
                        onChange={(v) => void updateAudioChannel(ch.id, { gainDb: v })}
                        className="flex-1"
                        ariaLabel={`${ch.name} Gain`}
                      />
                      <button
                        onClick={() => void updateAudioChannel(ch.id, { muted: !ch.muted })}
                        className={`rounded-lg p-1 transition cursor-pointer ${
                          ch.muted
                            ? "bg-rose-500/25 text-rose-300"
                            : "text-white/70 hover:bg-white/10 hover:text-white"
                        }`}
                      >
                        {ch.muted ? (
                          <VolumeX className="h-3.5 w-3.5" />
                        ) : (
                          <Volume2 className="h-3.5 w-3.5" />
                        )}
                      </button>
                      <button
                        onClick={() => setDspChannelId(ch.id)}
                        title={t("broadcast.audioFilters")}
                        className="rounded-lg p-1 text-[var(--accent-primary-soft)] hover:bg-white/10 cursor-pointer"
                      >
                        <Wand2 className="h-3.5 w-3.5" />
                      </button>
                      <button
                        onClick={() => void deleteAudioChannel(ch.id)}
                        title={t("broadcast.deleteAudio")}
                        className="rounded-lg p-1 text-rose-400 hover:bg-rose-500/20 hover:text-rose-200 cursor-pointer"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  </div>
                );
              })
            )}
          </div>
        </section>

        {/* Dock 4: Studio Controls + Transition Selector (3 cols) */}
        <section className="obsidian-panel col-span-3 flex min-h-0 flex-col rounded-2xl overflow-hidden">
          <div className="flex items-center justify-between border-b border-[var(--border-hairline)] px-3 py-2">
            <span className="text-[11px] font-semibold tracking-wide text-[var(--text-primary)] truncate">
              {t("broadcast.controls")}
            </span>
            <span className="font-mono-tabular text-[10px] text-[var(--text-muted)]">
              {project.output.enabledTracks.filter(Boolean).length}T •{" "}
              {project.output.autoRemuxMp4 ? "MP4" : project.output.container.toUpperCase()}
            </span>
          </div>

          <div className="flex flex-1 flex-col justify-between gap-1.5 p-2.5">
            {/* Primary Record + Pause */}
            <div className="flex gap-1.5">
              <GlassButton
                size="sm"
                variant="crimson"
                disabled={busyOp}
                onClick={handleToggleRecord}
                className={`flex-1 rounded-full py-1 text-xs ${
                  status.recording
                    ? "ring-2 ring-rose-300/60 shadow-[0_0_24px_rgba(244,63,94,0.65)]"
                    : ""
                }`}
              >
                {status.recording ? (
                  <Square className="h-3 w-3 fill-current" />
                ) : (
                  <Circle className="h-3 w-3 fill-current" />
                )}
                <span className="truncate">
                  {status.recording ? t("broadcast.stopRecord") : t("broadcast.startRecord")}
                </span>
              </GlassButton>
              {status.recording && (
                <GlassButton
                  size="sm"
                  onClick={handleTogglePause}
                  title={status.paused ? t("broadcast.resumeRecord") : t("broadcast.pauseRecord")}
                  className="rounded-full px-2.5 py-1"
                >
                  {status.paused ? <Play className="h-3.5 w-3.5" /> : <Pause className="h-3.5 w-3.5" />}
                </GlassButton>
              )}
            </div>

            {/* Virtual Camera Toggle + Config Gear */}
            <div className="flex gap-1.5">
              <GlassButton
                size="sm"
                variant={status.virtualCamActive ? "primary" : "titanium"}
                disabled={busyOp}
                onClick={handleToggleVirtualCam}
                className={`flex-1 rounded-full py-1 text-xs ${
                  status.virtualCamActive ? "ring-2 ring-[var(--accent-primary-soft)]/60" : ""
                }`}
              >
                <Camera className="h-3.5 w-3.5" />
                <span className="truncate">
                  {status.virtualCamActive
                    ? `${t("broadcast.stopVirtualCam")}${
                        status.virtualCamClients > 0 ? ` (${status.virtualCamClients})` : ""
                      }`
                    : t("broadcast.startVirtualCam")}
                </span>
              </GlassButton>
              <GlassButton
                size="sm"
                variant="default"
                onClick={() => setVcamModalOpen(true)}
                title={t("broadcast.virtualCamSettings")}
                className="rounded-full px-2.5 py-1"
              >
                <Settings2 className="h-3.5 w-3.5 text-[var(--accent-primary-soft)]" />
              </GlassButton>
            </div>

            {/* Replay Buffer + Save Clip + RTMP Stream */}
            <div className="flex gap-1.5">
              <GlassButton
                size="sm"
                variant="sapphire"
                onClick={handleToggleReplay}
                className={`flex-1 rounded-full py-1 text-xs ${
                  status.replayBufferActive
                    ? "ring-2 ring-[var(--accent-secondary-soft)]/60"
                    : "opacity-90 hover:opacity-100"
                }`}
              >
                <History className="h-3.5 w-3.5" />
                <span className="truncate">
                  {status.replayBufferActive ? "Replay ON" : "Replay Buffer"}
                </span>
              </GlassButton>
              {status.replayBufferActive && (
                <GlassButton
                  size="sm"
                  variant="primary"
                  onClick={handleSaveReplay}
                  title={t("broadcast.saveReplay")}
                  className="rounded-full px-2.5 py-1"
                >
                  <BookmarkCheck className="h-3.5 w-3.5" />
                </GlassButton>
              )}
              <GlassButton
                size="sm"
                variant={status.streaming || status.streamReconnecting ? "primary" : "default"}
                disabled={busyOp}
                onClick={handleToggleStream}
                title={
                  status.streamReconnecting
                    ? t("broadcast.reconnecting", { attempt: status.streamReconnectAttempt ?? 1 })
                    : status.streaming
                      ? t("broadcast.stopStream")
                      : t("broadcast.startStream")
                }
                className="rounded-full px-2.5 py-1 text-xs"
              >
                <Radio className={`h-3.5 w-3.5 ${status.streamReconnecting ? "animate-pulse" : ""}`} />
                <span className="hidden xl:inline truncate">
                  {status.streamReconnecting
                    ? `${status.streamReconnectAttempt ?? 1}/5`
                    : status.streaming
                      ? "LIVE"
                      : "Stream"}
                </span>
              </GlassButton>
            </div>

            {/* Scene Transition Pill + Duration Slider */}
            <div className="space-y-1 border-t border-white/[0.07] pt-1.5">
              <div className="flex items-center gap-1.5">
                <LiquidSelect
                  size="sm"
                  value={project.transition.kind}
                  options={TRANSITION_OPTIONS}
                  onChange={(kind) => void updateTransition({ kind })}
                  className="flex-1 rounded-full"
                />
                <span className="font-mono-tabular shrink-0 rounded-full border border-white/10 bg-black/40 px-2 py-1 text-[10px] text-[var(--accent-primary-soft)]">
                  {project.transition.durationMs}ms
                </span>
              </div>
              <LiquidSlider
                size="sm"
                min={100}
                max={1500}
                step={50}
                value={project.transition.durationMs}
                onChange={(durationMs) => void updateTransition({ durationMs })}
                ariaLabel="Transition Duration"
              />
            </div>
          </div>
        </section>
      </div>

      {/* Add / Edit Scene & Hotkey Modal */}
      {sceneModal && (
        <ModalShell
          onClose={() => setSceneModal(null)}
          panelClassName="obsidian-elevated w-full max-w-sm rounded-2xl p-5 space-y-4"
        >
          <div className="flex items-center justify-between border-b border-white/[0.08] pb-3">
            <h3 className="text-sm font-semibold text-white">
              {sceneModal.mode === "add"
                ? t("broadcast.addScene")
                : t("broadcast.editScene")}
            </h3>
            <button
              onClick={() => setSceneModal(null)}
              className="rounded-lg p-1 text-[var(--text-muted)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
          <label className="block space-y-1.5 text-xs">
            <span className="text-[var(--text-secondary)]">
              {t("broadcast.sceneName")}
            </span>
            <input
              type="text"
              autoFocus
              value={sceneModal.name}
              onChange={(e) =>
                setSceneModal({ ...sceneModal, name: e.target.value })
              }
              onKeyDown={(e) => {
                if (e.key === "Enter") void handleSaveSceneModal();
              }}
              className="liquid-input w-full rounded-xl px-3 py-2 text-xs"
            />
          </label>
          <label className="block space-y-1.5 text-xs">
            <span className="text-[var(--text-secondary)]">
              {t("broadcast.sceneHotkey")}
            </span>
            <input
              type="text"
              value={sceneModal.hotkey}
              onChange={(e) =>
                setSceneModal({ ...sceneModal, hotkey: e.target.value })
              }
              placeholder="Ctrl+Alt+1"
              className="liquid-input font-mono-tabular w-full rounded-xl px-3 py-2 text-xs text-[var(--accent-primary-soft)]"
            />
          </label>
          <div className="flex justify-end gap-2 pt-1">
            <GlassButton size="sm" variant="ghost" onClick={() => setSceneModal(null)}>
              {t("overlay.cancel")}
            </GlassButton>
            <GlassButton
              size="sm"
              variant="primary"
              onClick={() => void handleSaveSceneModal()}
            >
              {t("broadcast.saveChanges")}
            </GlassButton>
          </div>
        </ModalShell>
      )}

      {/* Modals */}
      {(addSourceOpen || editSource) && (
        <AddSourceModal
          key={editSource?.id ?? "new-source"}
          canvasWidth={project.canvasWidth}
          canvasHeight={project.canvasHeight}
          devices={devices}
          editingSource={editSource}
          onRefreshDevices={() => void refreshDevices()}
          onAdd={(src) => void addSource(src)}
          onSave={(srcId, partial) => void updateSource(srcId, partial)}
          onClose={() => {
            setAddSourceOpen(false);
            setEditSourceId(null);
          }}
        />
      )}

      {filterSource && (
        <SourceFiltersModal
          source={filterSource}
          onChange={(filters) => void updateSourceFilters(filterSource.id, filters)}
          onTransformChange={(transform) =>
            void updateSourceTransform(filterSource.id, transform)
          }
          onClose={() => setFilterSourceId(null)}
        />
      )}

      {addAudioOpen && (
        <AddAudioChannelModal
          devices={devices}
          existingCount={project.audioChannels.length}
          onAdd={(ch) => void addAudioChannel(ch)}
          onClose={() => setAddAudioOpen(false)}
        />
      )}

      {dspChannel && (
        <AudioFiltersModal
          channel={dspChannel}
          onChange={(dsp) => void updateAudioChannel(dspChannel.id, { dsp })}
          onClose={() => setDspChannelId(null)}
        />
      )}

      {advAudioOpen && (
        <AdvancedAudioModal
          channels={project.audioChannels}
          devices={devices}
          onUpdateChannel={updateAudioChannel}
          onDeleteChannel={deleteAudioChannel}
          onClose={() => setAdvAudioOpen(false)}
        />
      )}

      {outputOpen && (
        <OutputSettingsModal
          project={project}
          devices={devices}
          outputsActive={outputsActive}
          onUpdateOutput={updateOutput}
          onUpdateCanvas={(w, h, fps) => void setCanvasPreset(w, h, fps)}
          onClose={() => setOutputOpen(false)}
        />
      )}

      {vcamModalOpen && (
        <VirtualCameraModal
          project={project}
          status={status}
          driver={vcamDriver}
          onUpdateConfig={handleUpdateVcamConfig}
          onRegisterDriver={handleRegisterVcamDriver}
          onUnregisterDriver={handleUnregisterVcamDriver}
          onToggleVirtualCam={handleToggleVirtualCam}
          onClose={() => setVcamModalOpen(false)}
        />
      )}
    </div>
  );
}
