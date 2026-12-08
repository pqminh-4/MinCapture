import { create } from "zustand";
import { api } from "../lib/tauri-api";
import type {
  AudioChannelConfig,
  BroadcastDeviceInventory,
  BroadcastOutputProfile,
  BroadcastProject,
  BroadcastRuntimeStatus,
  ChannelMeterReading,
  Scene,
  SceneSource,
  SourceFilters,
  SourceTransform,
  TransitionConfig,
  VirtualCamDriverStatus,
} from "../lib/broadcast-types";

const DEFAULT_STATUS: BroadcastRuntimeStatus = {
  previewActive: false,
  recording: false,
  paused: false,
  streaming: false,
  replayBufferActive: false,
  virtualCamActive: false,
  virtualCamClients: 0,
  recordElapsedMs: 0,
  streamElapsedMs: 0,
  activeEncoder: "h264_nvenc",
  fpsActual: 0,
  fpsTarget: 60,
  renderTimeMs: 0,
  droppedFrames: 0,
  totalFrames: 0,
  bitrateKbps: 0,
  outputBytes: 0,
  diskFreeGb: 0,
};

interface BroadcastStore {
  project: BroadcastProject | null;
  devices: BroadcastDeviceInventory | null;
  status: BroadcastRuntimeStatus;
  vcamDriver: VirtualCamDriverStatus | null;
  meters: Record<string, ChannelMeterReading>;
  selectedSourceId: string | null;
  tBarProgress: number;

  loadProject: () => Promise<void>;
  setProject: (project: BroadcastProject) => void;
  refreshDevices: () => Promise<void>;
  refreshStatus: () => Promise<void>;
  refreshVcamDriver: () => Promise<VirtualCamDriverStatus | null>;
  setVcamDriver: (driver: VirtualCamDriverStatus) => void;
  setStatus: (status: BroadcastRuntimeStatus) => void;
  setMeters: (readings: ChannelMeterReading[]) => void;
  setSelectedSourceId: (id: string | null) => void;
  setTBarProgress: (val: number) => void;

  commitProject: (
    updater: (prev: BroadcastProject) => BroadcastProject,
    immediate?: boolean
  ) => Promise<void>;

  // Scene helpers
  selectScene: (sceneId: string) => Promise<void>;
  addScene: (name: string, hotkey?: string | null) => Promise<void>;
  duplicateScene: (sceneId: string) => Promise<void>;
  renameScene: (sceneId: string, name: string) => Promise<void>;
  deleteScene: (sceneId: string) => Promise<void>;
  setSceneHotkey: (sceneId: string, hotkey: string | null) => Promise<void>;

  // Source helpers (operates on editable scene: previewScene in Studio Mode, programScene otherwise)
  addSource: (source: SceneSource) => Promise<void>;
  updateSource: (sourceId: string, partial: Partial<SceneSource>) => Promise<void>;
  updateSourceTransform: (sourceId: string, transform: SourceTransform) => Promise<void>;
  updateSourceFilters: (sourceId: string, filters: SourceFilters) => Promise<void>;
  reorderSource: (sourceId: string, direction: "up" | "down") => Promise<void>;
  deleteSource: (sourceId: string) => Promise<void>;

  // Audio Mixer helpers
  addAudioChannel: (channel: AudioChannelConfig) => Promise<void>;
  updateAudioChannel: (channelId: string, partial: Partial<AudioChannelConfig>) => Promise<void>;
  deleteAudioChannel: (channelId: string) => Promise<void>;

  // Transition & Studio Mode & Output
  setStudioMode: (enabled: boolean) => Promise<void>;
  updateTransition: (partial: Partial<TransitionConfig>) => Promise<void>;
  updateOutput: (partial: Partial<BroadcastOutputProfile>) => Promise<void>;
  setCanvasPreset: (width: number, height: number, fps?: number) => Promise<void>;
}

export function getEditableScene(project: BroadcastProject): Scene | undefined {
  const targetId = project.studioMode ? project.previewSceneId : project.programSceneId;
  return project.scenes.find((s) => s.id === targetId) ?? project.scenes[0];
}

let syncTimer: ReturnType<typeof setTimeout> | null = null;
function cancelPendingSync() {
  if (syncTimer !== null) {
    globalThis.clearTimeout(syncTimer);
    syncTimer = null;
  }
}

function scheduleBackendSync(next: BroadcastProject) {
  cancelPendingSync();
  syncTimer = globalThis.setTimeout(() => {
    syncTimer = null;
    Promise.resolve(api.broadcastUpdateProject(next)).catch(console.error);
  }, 40);
}

async function flushBackendSync(next: BroadcastProject) {
  cancelPendingSync();
  try {
    await api.broadcastUpdateProject(next);
  } catch (err) {
    console.error("Failed syncing broadcast project:", err);
  }
}

export const useBroadcastStore = create<BroadcastStore>((set, get) => ({
  project: null,
  devices: null,
  status: DEFAULT_STATUS,
  vcamDriver: null,
  meters: {},
  selectedSourceId: null,
  tBarProgress: 0,

  loadProject: async () => {
    try {
      const project = await api.broadcastGetProject();
      set({ project });
    } catch (err) {
      console.error("Failed loading broadcast project:", err);
    }
  },

  setProject: (project) => set({ project }),

  refreshDevices: async () => {
    try {
      const devices = await api.broadcastListDevices();
      set({ devices });
    } catch (err) {
      console.error("Failed listing broadcast devices:", err);
    }
  },

  refreshStatus: async () => {
    try {
      const status = await api.broadcastGetStatus();
      set({ status });
    } catch (err) {
      console.error("Failed getting broadcast status:", err);
    }
  },

  refreshVcamDriver: async () => {
    try {
      const vcamDriver = await api.broadcastVcamDriverStatus();
      set({ vcamDriver });
      return vcamDriver;
    } catch {
      return null;
    }
  },

  setVcamDriver: (vcamDriver) => set({ vcamDriver }),

  setStatus: (status) => set({ status }),

  setMeters: (readings) =>
    set(() => {
      const map: Record<string, ChannelMeterReading> = {};
      for (const r of readings) {
        map[r.channelId] = r;
      }
      return { meters: map };
    }),

  setSelectedSourceId: (selectedSourceId) => set({ selectedSourceId }),

  setTBarProgress: (tBarProgress) => {
    set({ tBarProgress });
    api.broadcastSetTBar(tBarProgress).catch(() => {});
  },

  commitProject: async (updater, immediate = false) => {
    const prev = get().project;
    if (!prev) return;
    const next = updater(prev);
    set({ project: next });
    if (immediate) {
      await flushBackendSync(next);
    } else {
      scheduleBackendSync(next);
    }
  },

  selectScene: async (sceneId) => {
    const proj = get().project;
    if (!proj) return;
    if (proj.studioMode) {
      await get().commitProject((p) => ({ ...p, previewSceneId: sceneId }), true);
      set({ selectedSourceId: null });
    } else {
      if (proj.programSceneId === sceneId) return;
      // Cancel any stale debounced sync so it cannot overwrite the transition target
      cancelPendingSync();
      set({
        selectedSourceId: null,
        project: { ...proj, previewSceneId: sceneId, programSceneId: sceneId },
      });
      await api.broadcastTriggerTransition(sceneId, false).catch(console.error);
    }
  },

  addScene: async (name, hotkey = null) => {
    const id = crypto.randomUUID();
    const cleanHotkey = hotkey && hotkey.trim() ? hotkey.trim() : null;
    const newScene: Scene = {
      id,
      name: name.trim() || "New Scene",
      hotkey: cleanHotkey,
      sources: [],
    };
    await get().commitProject(
      (p) => ({
        ...p,
        scenes: [...p.scenes, newScene],
        previewSceneId: p.studioMode ? id : p.previewSceneId,
        programSceneId: p.studioMode ? p.programSceneId : id,
      }),
      true
    );
    set({ selectedSourceId: null });
  },

  duplicateScene: async (sceneId) => {
    const proj = get().project;
    const target = proj?.scenes.find((s) => s.id === sceneId);
    if (!target) return;
    const dupId = crypto.randomUUID();
    const clone: Scene = {
      ...target,
      id: dupId,
      name: `${target.name} (Copy)`,
      hotkey: null,
      sources: target.sources.map((src) => ({
        ...src,
        id: crypto.randomUUID(),
        transform: { ...src.transform },
        filters: {
          ...src.filters,
          chromaKey: { ...src.filters.chromaKey },
          colorCorrection: { ...src.filters.colorCorrection },
        },
      })),
    };
    await get().commitProject(
      (p) => ({
        ...p,
        scenes: [...p.scenes, clone],
        previewSceneId: dupId,
      }),
      true
    );
  },

  renameScene: async (sceneId, name) => {
    if (!name.trim()) return;
    await get().commitProject(
      (p) => ({
        ...p,
        scenes: p.scenes.map((s) =>
          s.id === sceneId ? { ...s, name: name.trim() } : s
        ),
      }),
      true
    );
  },

  deleteScene: async (sceneId) => {
    await get().commitProject(
      (p) => {
        if (p.scenes.length <= 1) return p;
        const remaining = p.scenes.filter((s) => s.id !== sceneId);
        return {
          ...p,
          scenes: remaining,
          programSceneId:
            p.programSceneId === sceneId ? remaining[0].id : p.programSceneId,
          previewSceneId:
            p.previewSceneId === sceneId ? remaining[0].id : p.previewSceneId,
        };
      },
      true
    );
    set({ selectedSourceId: null });
  },

  setSceneHotkey: async (sceneId, hotkey) => {
    const clean = hotkey && hotkey.trim() ? hotkey.trim() : null;
    await get().commitProject(
      (p) => ({
        ...p,
        scenes: p.scenes.map((s) =>
          s.id === sceneId ? { ...s, hotkey: clean } : s
        ),
      }),
      true
    );
  },

  addSource: async (source) => {
    await get().commitProject(
      (p) => {
        const targetId = p.studioMode ? p.previewSceneId : p.programSceneId;
        return {
          ...p,
          scenes: p.scenes.map((s) =>
            s.id === targetId ? { ...s, sources: [...s.sources, source] } : s
          ),
        };
      },
      true
    );
    set({ selectedSourceId: source.id });
  },

  updateSource: async (sourceId, partial) => {
    await get().commitProject((p) => {
      const targetId = p.studioMode ? p.previewSceneId : p.programSceneId;
      return {
        ...p,
        scenes: p.scenes.map((s) =>
          s.id === targetId
            ? {
                ...s,
                sources: s.sources.map((src) =>
                  src.id === sourceId ? { ...src, ...partial } : src
                ),
              }
            : s
        ),
      };
    });
  },

  updateSourceTransform: async (sourceId, transform) => {
    await get().updateSource(sourceId, { transform });
  },

  updateSourceFilters: async (sourceId, filters) => {
    await get().updateSource(sourceId, { filters });
  },

  reorderSource: async (sourceId, direction) => {
    await get().commitProject(
      (p) => {
        const targetId = p.studioMode ? p.previewSceneId : p.programSceneId;
        return {
          ...p,
          scenes: p.scenes.map((s) => {
            if (s.id !== targetId) return s;
            const idx = s.sources.findIndex((x) => x.id === sourceId);
            if (idx < 0) return s;
            const swapIdx = direction === "up" ? idx + 1 : idx - 1;
            if (swapIdx < 0 || swapIdx >= s.sources.length) return s;
            const nextSources = [...s.sources];
            const [moved] = nextSources.splice(idx, 1);
            nextSources.splice(swapIdx, 0, moved);
            return { ...s, sources: nextSources };
          }),
        };
      },
      true
    );
  },

  deleteSource: async (sourceId) => {
    await get().commitProject(
      (p) => {
        const targetId = p.studioMode ? p.previewSceneId : p.programSceneId;
        return {
          ...p,
          scenes: p.scenes.map((s) =>
            s.id === targetId
              ? { ...s, sources: s.sources.filter((src) => src.id !== sourceId) }
              : s
          ),
        };
      },
      true
    );
    if (get().selectedSourceId === sourceId) {
      set({ selectedSourceId: null });
    }
  },

  addAudioChannel: async (channel) => {
    await get().commitProject(
      (p) => ({
        ...p,
        audioChannels: [...p.audioChannels, channel],
      }),
      true
    );
  },

  updateAudioChannel: async (channelId, partial) => {
    const safePartial: Partial<AudioChannelConfig> = { ...partial };
    if (typeof safePartial.gainDb === "number") {
      safePartial.gainDb = Number.isFinite(safePartial.gainDb)
        ? Math.max(-60, Math.min(20, safePartial.gainDb))
        : 0;
    }
    if (typeof safePartial.syncOffsetMs === "number") {
      safePartial.syncOffsetMs = Number.isFinite(safePartial.syncOffsetMs)
        ? Math.max(-500, Math.min(500, Math.round(safePartial.syncOffsetMs)))
        : 0;
    }
    await get().commitProject((p) => ({
      ...p,
      audioChannels: p.audioChannels.map((c) =>
        c.id === channelId ? { ...c, ...safePartial } : c
      ),
    }));
  },

  deleteAudioChannel: async (channelId) => {
    await get().commitProject(
      (p) => ({
        ...p,
        audioChannels: p.audioChannels.filter((c) => c.id !== channelId),
      }),
      true
    );
  },

  setStudioMode: async (studioMode) => {
    await get().commitProject(
      (p) => ({
        ...p,
        studioMode,
        previewSceneId: p.previewSceneId || p.programSceneId,
      }),
      true
    );
  },

  updateTransition: async (partial) => {
    await get().commitProject((p) => ({
      ...p,
      transition: { ...p.transition, ...partial },
    }));
  },

  updateOutput: async (partial) => {
    await get().commitProject((p) => ({
      ...p,
      output: { ...p.output, ...partial },
    }));
  },

  setCanvasPreset: async (canvasWidth, canvasHeight, fps) => {
    await get().commitProject(
      (p) => ({
        ...p,
        canvasWidth,
        canvasHeight,
        fps: fps ?? p.fps,
      }),
      true
    );
  },
}));
