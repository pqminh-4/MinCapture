import { listen, type EventCallback, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow, type Window as TauriWindow } from "@tauri-apps/api/window";
import type {
  BroadcastDeviceInventory,
  BroadcastProject,
  BroadcastRuntimeStatus,
  VirtualCamDriverStatus,
} from "./broadcast-types";
import type {
  AppSettings,
  HardwareProbe,
  LibraryStats,
  OcrModelStatus,
  RecordingStatePayload,
  SystemComponentsReport,
} from "./types";

/**
 * Detects whether the frontend is executing inside a live Tauri v2 WebView.
 * Returns `false` in plain browser previews (`vite preview`) and Node/Vitest runs.
 */
export function isTauriRuntime(): boolean {
  if (typeof window === "undefined") return false;
  const w = window as unknown as Record<string, unknown>;
  return Boolean(w.__TAURI_INTERNALS__ || w.__TAURI__);
}

/**
 * Safe wrapper around `@tauri-apps/api/event#listen` that becomes a zero-error no-op
 * outside Tauri (e.g. `vite preview` or `vitest`).
 */
export function safeListen<T>(
  event: string,
  handler: EventCallback<T>
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return Promise.resolve(() => {});
  }
  return listen<T>(event, handler).catch(() => () => {});
}

/**
 * Safe wrapper around `@tauri-apps/api/window#getCurrentWindow` returning `null`
 * outside the Tauri runtime.
 */
export function safeGetCurrentWindow(): TauriWindow | null {
  if (!isTauriRuntime()) return null;
  try {
    return getCurrentWindow();
  } catch {
    return null;
  }
}

export const PREVIEW_APP_VERSION = "0.5.0";

export function createPreviewSettings(): AppSettings {
  let storedTheme: string = "dark";
  try {
    const raw = window.localStorage.getItem("mincapture-theme");
    if (raw === "light" || raw === "dark" || raw === "system") {
      storedTheme = raw;
    }
  } catch {
    // ignore
  }
  return {
    language: "vi",
    saveDir: "C:\\Users\\Preview\\Pictures\\MinCapture",
    fileNameTemplate: "MinCapture_{YYYY}-{MM}-{DD}_{HH}-{mm}-{ss}",
    imageFormat: "png",
    autoCopyScreenshot: true,
    openStudioAfterCapture: true,
    glassAlpha: 214,
    accentTheme: "cyber-cyan",
    themeMode: storedTheme,
    uiThemeV2Migrated: true,
    launchAtStartup: false,
    minimizeToTray: true,
    autoCheckUpdates: true,
    skippedUpdateVersion: null,
    delaySeconds: 0,
    hotkeys: {
      captureRegion: "Ctrl+Shift+A",
      captureFullscreen: "Ctrl+Shift+F",
      captureOcr: "Ctrl+Shift+O",
      captureScroll: "Ctrl+Shift+S",
      captureColor: "Ctrl+Shift+C",
      recordToggle: "Ctrl+Shift+R",
      pinLast: "Ctrl+Shift+P",
    },
    recorder: {
      fps: 60,
      encoder: "auto",
      qualityCq: 20,
      format: "mp4",
      captureSystemAudio: true,
      captureMicrophone: true,
      micDevice: null,
      showWebcam: false,
      webcamShape: "circle",
      showClickEffects: true,
      showKeystrokes: false,
      hideHudFromCapture: true,
    },
    ocr: {
      engine: "ppocr-onnx",
      language: "vi-en",
      autoCopy: true,
      autoIndexCaptures: true,
      preserveCodeIndent: true,
    },
  };
}

export const PREVIEW_LIBRARY_STATS: LibraryStats = {
  totalItems: 0,
  screenshots: 0,
  recordings: 0,
  ocrIndexed: 0,
  totalBytes: 0,
};

export const PREVIEW_RECORDING_STATE: RecordingStatePayload = {
  status: "idle",
  elapsedMs: 0,
  encoder: "h264_nvenc",
  fps: 60,
  micMuted: false,
  systemMuted: false,
  width: 1920,
  height: 1080,
};

export const PREVIEW_SYSTEM_REPORT: SystemComponentsReport = {
  gpu: {
    available: true,
    adapterName: "Preview GPU (Browser Mode)",
    backend: "DX12",
    deviceType: "DiscreteGpu",
    driver: "Preview",
    driverInfo: "Web Preview",
    error: null,
  },
  dx12RuntimeReady: true,
  ffmpegAvailable: true,
  ffmpegVersion: "7.1.1",
  ffmpegPath: "ffmpeg.exe",
  ffmpegLocalInstalled: true,
  ddagrabAvailable: true,
  encoders: ["h264_nvenc", "hevc_nvenc", "libx264"],
  recommendedEncoder: "h264_nvenc",
  ocrReady: true,
  ocrDetReady: true,
  ocrRecReady: true,
  ocrDictReady: true,
  monitorsCount: 1,
  webcamsCount: 1,
  audioOutputsCount: 1,
  audioInputsCount: 1,
  vcamRegistered: true,
  vcamDllAvailable: true,
  vcamDllPath: "mincapture-vcam64.dll",
};

export const PREVIEW_OCR_STATUS: OcrModelStatus = {
  modelsDir: "models/ocr",
  detReady: true,
  recReady: true,
  dictReady: true,
  onnxReady: true,
  winrtAvailable: true,
  winrtLanguages: ["vi", "en-US"],
  totalSizeBytes: 13_500_000,
};

export const PREVIEW_HARDWARE_PROBE: HardwareProbe = {
  ffmpegAvailable: true,
  ffmpegVersion: "7.1.1",
  ddagrabAvailable: true,
  encoders: ["h264_nvenc", "hevc_nvenc", "libx264"],
  recommendedEncoder: "h264_nvenc",
  audioOutputDevices: ["Default Speakers"],
  audioInputDevices: ["Default Microphone"],
};

export const PREVIEW_BROADCAST_PROJECT: BroadcastProject = {
  activeCollection: "Studio Default",
  canvasWidth: 1920,
  canvasHeight: 1080,
  fps: 60,
  studioMode: false,
  programSceneId: "preview-scene-1",
  previewSceneId: "preview-scene-2",
  transition: { kind: "obsidian_wipe", durationMs: 350 },
  scenes: [
    {
      id: "preview-scene-1",
      name: "Main Desktop",
      hotkey: "Ctrl+Alt+1",
      sources: [
        {
          id: "preview-src-display",
          name: "Display 1 (Primary)",
          kind: {
            type: "display",
            monitor_id: 1,
            monitor_index: 0,
            capture_cursor: true,
          },
          visible: true,
          locked: false,
          transform: {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            rotationDeg: 0,
            cropLeft: 0,
            cropTop: 0,
            cropRight: 0,
            cropBottom: 0,
            flipH: false,
            flipV: false,
          },
          filters: {
            opacity: 1,
            cornerRadius: 0,
            borderWidth: 0,
            borderColor: "#D4455D",
            chromaKey: {
              enabled: false,
              keyColor: "#00FF00",
              similarity: 0.28,
              smoothness: 0.12,
              spillReduction: 0.35,
            },
            colorCorrection: { brightness: 0, contrast: 1, saturation: 1, gamma: 1 },
          },
        },
      ],
    },
    {
      id: "preview-scene-2",
      name: "Camera Focus",
      hotkey: "Ctrl+Alt+2",
      sources: [],
    },
  ],
  audioChannels: [
    {
      id: "preview-aud-desktop",
      name: "Desktop Audio",
      kind: "desktop_loopback",
      deviceName: null,
      gainDb: 0,
      muted: false,
      mono: false,
      syncOffsetMs: 0,
      tracks: [true, true, false, false],
      dsp: {
        rnnoiseEnabled: false,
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
        compMakeupDb: 0,
        limiterEnabled: true,
        limiterCeilingDb: -1,
      },
    },
    {
      id: "preview-aud-mic",
      name: "Studio Microphone",
      kind: "mic_input",
      deviceName: null,
      gainDb: 0,
      muted: false,
      mono: true,
      syncOffsetMs: 0,
      tracks: [true, false, true, false],
      dsp: {
        rnnoiseEnabled: true,
        noiseGateEnabled: true,
        gateCloseDb: -48,
        gateOpenDb: -40,
        gateAttackMs: 20,
        gateHoldMs: 180,
        gateReleaseMs: 140,
        compressorEnabled: true,
        compThresholdDb: -18,
        compRatio: 4,
        compAttackMs: 6,
        compReleaseMs: 60,
        compMakeupDb: 3,
        limiterEnabled: true,
        limiterCeilingDb: -1,
      },
    },
  ],
  output: {
    encoder: "auto",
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
    rtmp: {
      service: "youtube",
      serverUrl: "rtmp://a.rtmp.youtube.com/live2",
      streamKey: "",
    },
    virtualCam: {
      target: "program",
      sceneId: null,
      fps: 30,
      mirrorHorizontal: false,
    },
  },
};

export const PREVIEW_BROADCAST_DEVICES: BroadcastDeviceInventory = {
  monitors: [
    {
      id: 1,
      name: "Primary Display",
      x: 0,
      y: 0,
      width: 1920,
      height: 1080,
      scale_factor: 1,
      is_primary: true,
    },
  ],
  windows: [],
  webcams: [{ index: 0, name: "Integrated Camera", description: "Preview Virtual Webcam" }],
  audioOutputs: ["Default Speakers"],
  audioInputs: ["Default Microphone"],
  encoders: ["h264_nvenc", "libx264"],
  recommendedEncoder: "h264_nvenc",
};

export const PREVIEW_BROADCAST_STATUS: BroadcastRuntimeStatus = {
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
  fpsActual: 60,
  fpsTarget: 60,
  renderTimeMs: 1.8,
  droppedFrames: 0,
  totalFrames: 0,
  bitrateKbps: 0,
  outputBytes: 0,
  diskFreeGb: 256,
};

export const PREVIEW_VCAM_DRIVER: VirtualCamDriverStatus = {
  registered: true,
  dllAvailable: true,
  bundledDllPath: "resources/mincapture-vcam64.dll",
  registeredDllPath: "resources/mincapture-vcam64.dll",
  friendlyName: "MinCapture Virtual Camera",
  clsid: "{9E7B2C41-4A1D-4D68-9F83-2A6D7E1C8B40}",
};
