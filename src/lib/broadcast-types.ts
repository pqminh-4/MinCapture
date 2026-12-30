import type { MonitorInfo, WindowRectInfo } from "./types";

export type SourceKind =
  | {
      type: "display";
      monitor_id: number | null;
      monitor_index: number;
      capture_cursor: boolean;
    }
  | {
      type: "window";
      hwnd: number;
      title: string;
      process_name: string;
      capture_cursor: boolean;
    }
  | {
      type: "webcam";
      device_index: number;
      device_name: string;
    }
  | {
      type: "image";
      file_path: string;
    }
  | {
      type: "text";
      content: string;
      font_size: number;
      color: string;
      bg_color: string;
      bg_opacity: number;
      bold: boolean;
    }
  | {
      type: "color";
      color_a: string;
      color_b: string;
      gradient_angle: number;
    }
  | {
      type: "media";
      file_path: string;
      looping: boolean;
      volume?: number;
      muted?: boolean;
    };

export interface SourceTransform {
  x: number;
  y: number;
  width: number;
  height: number;
  rotationDeg: number;
  cropLeft: number;
  cropTop: number;
  cropRight: number;
  cropBottom: number;
  flipH: boolean;
  flipV: boolean;
}

export interface ChromaKeyFilter {
  enabled: boolean;
  keyColor: string;
  similarity: number;
  smoothness: number;
  spillReduction: number;
}

export interface ColorCorrectionFilter {
  brightness: number;
  contrast: number;
  saturation: number;
  gamma: number;
}

export interface SourceFilters {
  opacity: number;
  cornerRadius: number;
  borderWidth: number;
  borderColor: string;
  chromaKey: ChromaKeyFilter;
  colorCorrection: ColorCorrectionFilter;
}

export interface SceneSource {
  id: string;
  name: string;
  kind: SourceKind;
  visible: boolean;
  locked: boolean;
  transform: SourceTransform;
  filters: SourceFilters;
}

export interface Scene {
  id: string;
  name: string;
  hotkey: string | null;
  sources: SceneSource[];
}

export interface TransitionConfig {
  kind: "cut" | "fade" | "slide_left" | "slide_right" | "obsidian_wipe" | "zoom" | string;
  durationMs: number;
}

export interface AudioDspConfig {
  rnnoiseEnabled: boolean;
  noiseGateEnabled: boolean;
  gateCloseDb: number;
  gateOpenDb: number;
  gateAttackMs: number;
  gateHoldMs: number;
  gateReleaseMs: number;
  compressorEnabled: boolean;
  compThresholdDb: number;
  compRatio: number;
  compAttackMs: number;
  compReleaseMs: number;
  compMakeupDb: number;
  limiterEnabled: boolean;
  limiterCeilingDb: number;
}

export interface AudioChannelConfig {
  id: string;
  name: string;
  kind: "desktop_loopback" | "mic_input" | string;
  deviceName: string | null;
  gainDb: number;
  muted: boolean;
  mono: boolean;
  syncOffsetMs: number;
  tracks: [boolean, boolean, boolean, boolean];
  dsp: AudioDspConfig;
}

export interface RtmpConfig {
  service: "youtube" | "twitch" | "facebook" | "kick" | "custom" | string;
  serverUrl: string;
  streamKey: string;
  hasStreamKey?: boolean;
}

export interface VirtualCamConfig {
  target: "program" | "preview" | "scene" | string;
  sceneId: string | null;
  fps: number;
  mirrorHorizontal: boolean;
}

export interface VirtualCamDriverStatus {
  registered: boolean;
  dllAvailable: boolean;
  bundledDllPath: string | null;
  registeredDllPath: string | null;
  friendlyName: string;
  clsid: string;
}

export interface BroadcastOutputProfile {
  encoder: string;
  rateControl: "vbr" | "cbr" | "cqp" | string;
  bitrateKbps: number;
  cqpLevel: number;
  keyintSec: number;
  nvencPreset: string;
  profile: string;
  container: "mkv" | "mp4" | "mov" | "webm" | string;
  autoRemuxMp4: boolean;
  audioBitrateKbps: number;
  enabledTracks: [boolean, boolean, boolean, boolean];
  replayDurationSec: number;
  replayHotkey: string;
  rtmp: RtmpConfig;
  virtualCam?: VirtualCamConfig;
}

export interface BroadcastProject {
  activeCollection: string;
  canvasWidth: number;
  canvasHeight: number;
  fps: number;
  studioMode: boolean;
  programSceneId: string;
  previewSceneId: string;
  transition: TransitionConfig;
  scenes: Scene[];
  audioChannels: AudioChannelConfig[];
  output: BroadcastOutputProfile;
}

export interface WebcamDeviceInfo {
  index: number;
  name: string;
  description: string;
}

export interface BroadcastDeviceInventory {
  monitors: MonitorInfo[];
  windows: WindowRectInfo[];
  webcams: WebcamDeviceInfo[];
  audioOutputs: string[];
  audioInputs: string[];
  encoders: string[];
  recommendedEncoder: string;
}

export interface BroadcastRuntimeStatus {
  previewActive: boolean;
  recording: boolean;
  paused: boolean;
  streaming: boolean;
  streamReconnecting?: boolean;
  streamReconnectAttempt?: number;
  replayBufferActive: boolean;
  virtualCamActive: boolean;
  virtualCamClients: number;
  recordElapsedMs: number;
  streamElapsedMs: number;
  activeEncoder: string;
  fpsActual: number;
  fpsTarget: number;
  renderTimeMs: number;
  droppedFrames: number;
  totalFrames: number;
  bitrateKbps: number;
  outputBytes: number;
  diskFreeGb: number;
}

export interface ChannelMeterReading {
  channelId: string;
  peakLeftDb: number;
  peakRightDb: number;
  rmsLeftDb: number;
  rmsRightDb: number;
  muted: boolean;
}
