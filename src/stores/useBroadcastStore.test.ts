import { describe, it, expect, beforeEach, vi } from "vitest";

vi.mock("../lib/tauri-api", () => ({
  api: {
    broadcastUpdateProject: vi.fn().mockResolvedValue({}),
    broadcastTriggerTransition: vi.fn().mockResolvedValue(undefined),
    broadcastSetTBar: vi.fn().mockResolvedValue(undefined),
  },
}));

import { api } from "../lib/tauri-api";
import { useBroadcastStore, getEditableScene } from "./useBroadcastStore";
import type { BroadcastProject, SceneSource } from "../lib/broadcast-types";

function makeProject(): BroadcastProject {
  return {
    activeCollection: "Test",
    canvasWidth: 1920,
    canvasHeight: 1080,
    fps: 60,
    studioMode: false,
    programSceneId: "sc-1",
    previewSceneId: "sc-2",
    transition: { kind: "obsidian_wipe", durationMs: 350 },
    scenes: [
      { id: "sc-1", name: "Main", hotkey: null, sources: [] },
      { id: "sc-2", name: "Focus", hotkey: null, sources: [] },
    ],
    audioChannels: [],
    output: {
      encoder: "h264_nvenc",
      rateControl: "vbr",
      bitrateKbps: 12000,
      cqpLevel: 19,
      keyintSec: 2,
      nvencPreset: "p4",
      profile: "high",
      container: "mkv",
      autoRemuxMp4: true,
      audioBitrateKbps: 192,
      enabledTracks: [true, true, true, false],
      replayDurationSec: 30,
      replayHotkey: "Ctrl+Shift+B",
      rtmp: { service: "youtube", serverUrl: "", streamKey: "" },
    },
  };
}

describe("useBroadcastStore", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useBroadcastStore.setState({
      project: makeProject(),
      selectedSourceId: null,
      tBarProgress: 0,
    });
  });

  it("manages scenes, Z-order sources, and Studio Mode editable scene target", async () => {
    const store = useBroadcastStore.getState();

    const s1: SceneSource = {
      id: "src-1",
      name: "Display 1",
      kind: { type: "display", monitor_id: null, monitor_index: 0, capture_cursor: true },
      visible: true,
      locked: false,
      transform: {
        x: 0, y: 0, width: 1920, height: 1080, rotationDeg: 0,
        cropLeft: 0, cropTop: 0, cropRight: 0, cropBottom: 0, flipH: false, flipV: false,
      },
      filters: {
        opacity: 1, cornerRadius: 0, borderWidth: 0, borderColor: "#8B5CF6",
        chromaKey: { enabled: false, keyColor: "#00FF00", similarity: 0.28, smoothness: 0.12, spillReduction: 0.35 },
        colorCorrection: { brightness: 0, contrast: 1, saturation: 1, gamma: 1 },
      },
    };
    const s2: SceneSource = { ...s1, id: "src-2", name: "Webcam" };

    await store.addSource(s1);
    await store.addSource(s2);

    let active = getEditableScene(useBroadcastStore.getState().project!);
    expect(active?.id).toBe("sc-1");
    expect(active?.sources.map((x) => x.id)).toEqual(["src-1", "src-2"]);

    // Move src-2 down in Z-order
    await useBroadcastStore.getState().reorderSource("src-2", "down");
    active = getEditableScene(useBroadcastStore.getState().project!);
    expect(active?.sources.map((x) => x.id)).toEqual(["src-2", "src-1"]);

    // Edit source name, kind, and transform
    await useBroadcastStore.getState().updateSource("src-1", {
      name: "Display 2 (Edited)",
      kind: { type: "display", monitor_id: 2, monitor_index: 1, capture_cursor: false },
    });
    active = getEditableScene(useBroadcastStore.getState().project!);
    const edited = active?.sources.find((x) => x.id === "src-1");
    expect(edited?.name).toBe("Display 2 (Edited)");
    expect(edited?.kind.type === "display" ? edited.kind.monitor_index : -1).toBe(1);

    // Deleting selected source clears selection
    useBroadcastStore.getState().setSelectedSourceId("src-1");
    await useBroadcastStore.getState().deleteSource("src-1");
    expect(useBroadcastStore.getState().selectedSourceId).toBeNull();

    // Add, clamp, and delete audio channels
    await useBroadcastStore.getState().addAudioChannel({
      id: "aud-1",
      name: "Mic 1",
      kind: "mic_input",
      deviceName: null,
      gainDb: 0,
      muted: false,
      mono: true,
      syncOffsetMs: 0,
      tracks: [true, false, true, false],
      dsp: {
        rnnoiseEnabled: true,
        noiseGateEnabled: false,
        gateCloseDb: -48,
        gateOpenDb: -40,
        gateAttackMs: 20,
        gateHoldMs: 180,
        gateReleaseMs: 140,
        compressorEnabled: false,
        compThresholdDb: -18,
        compRatio: 4,
        compAttackMs: 6,
        compReleaseMs: 60,
        compMakeupDb: 3,
        limiterEnabled: true,
        limiterCeilingDb: -1,
      },
    });
    expect(useBroadcastStore.getState().project?.audioChannels.length).toBe(1);

    await useBroadcastStore.getState().updateAudioChannel("aud-1", {
      gainDb: 999,
      syncOffsetMs: -2500.7,
    });
    let ch = useBroadcastStore.getState().project?.audioChannels[0];
    expect(ch?.gainDb).toBe(20);
    expect(ch?.syncOffsetMs).toBe(-500);

    await useBroadcastStore.getState().updateAudioChannel("aud-1", {
      gainDb: Number.NaN,
      syncOffsetMs: Number.POSITIVE_INFINITY,
    });
    ch = useBroadcastStore.getState().project?.audioChannels[0];
    expect(ch?.gainDb).toBe(0);
    expect(ch?.syncOffsetMs).toBe(0);

    await useBroadcastStore.getState().deleteAudioChannel("aud-1");
    expect(useBroadcastStore.getState().project?.audioChannels.length).toBe(0);

    // Toggle Studio Mode -> edits now target previewSceneId ("sc-2")
    await useBroadcastStore.getState().setStudioMode(true);
    active = getEditableScene(useBroadcastStore.getState().project!);
    expect(active?.id).toBe("sc-2");

    // Configure Virtual Camera output target & mirror
    await useBroadcastStore.getState().updateOutput({
      virtualCam: {
        target: "scene",
        sceneId: "sc-2",
        fps: 60,
        mirrorHorizontal: true,
      },
    });
    expect(useBroadcastStore.getState().project?.output.virtualCam).toEqual({
      target: "scene",
      sceneId: "sc-2",
      fps: 60,
      mirrorHorizontal: true,
    });
  });

  it("handles scene lifecycle, hotkeys, and race-free Standard vs Studio scene switching", async () => {
    await useBroadcastStore.getState().addScene("Podcast", "Ctrl+Alt+3");
    const added = useBroadcastStore.getState().project?.scenes.find((s) => s.name === "Podcast");
    expect(added).toBeDefined();
    expect(added?.hotkey).toBe("Ctrl+Alt+3");

    await useBroadcastStore.getState().renameScene(added!.id, "Interview");
    await useBroadcastStore.getState().setSceneHotkey(added!.id, "  ");
    const updated = useBroadcastStore.getState().project?.scenes.find((s) => s.id === added!.id);
    expect(updated?.name).toBe("Interview");
    expect(updated?.hotkey).toBeNull();

    // Standard mode scene switch triggers transition directly and cancels pending debounced sync
    vi.clearAllMocks();
    await useBroadcastStore.getState().updateTransition({ durationMs: 420 }); // schedules debounced sync
    await useBroadcastStore.getState().selectScene("sc-2");
    expect(api.broadcastTriggerTransition).toHaveBeenCalledWith("sc-2", false);
    expect(useBroadcastStore.getState().project?.programSceneId).toBe("sc-2");

    // Wait past the 40ms debounce window to confirm stale sync was cancelled
    await new Promise((r) => setTimeout(r, 70));
    expect(api.broadcastUpdateProject).not.toHaveBeenCalled();

    // Studio mode scene switch updates previewSceneId via immediate project sync
    await useBroadcastStore.getState().setStudioMode(true);
    vi.clearAllMocks();
    await useBroadcastStore.getState().selectScene("sc-1");
    expect(api.broadcastUpdateProject).toHaveBeenCalledTimes(1);
    expect(useBroadcastStore.getState().project?.previewSceneId).toBe("sc-1");
    expect(useBroadcastStore.getState().project?.programSceneId).toBe("sc-2");

    // Never deletes the very last remaining scene
    await useBroadcastStore.getState().deleteScene(added!.id);
    await useBroadcastStore.getState().deleteScene("sc-2");
    expect(useBroadcastStore.getState().project?.scenes).toHaveLength(1);
    await useBroadcastStore.getState().deleteScene("sc-1");
    expect(useBroadcastStore.getState().project?.scenes).toHaveLength(1);
  });
});
