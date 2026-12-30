import { invoke } from "@tauri-apps/api/core";
import {
  createPreviewSettings,
  isTauriRuntime,
  PREVIEW_APP_VERSION,
  PREVIEW_BROADCAST_DEVICES,
  PREVIEW_BROADCAST_PROJECT,
  PREVIEW_BROADCAST_STATUS,
  PREVIEW_HARDWARE_PROBE,
  PREVIEW_LIBRARY_STATS,
  PREVIEW_OCR_STATUS,
  PREVIEW_RECORDING_STATE,
  PREVIEW_SYSTEM_REPORT,
  PREVIEW_VCAM_DRIVER,
} from "./tauri-runtime";
import type {
  BroadcastDeviceInventory,
  BroadcastProject,
  BroadcastRuntimeStatus,
  VirtualCamDriverStatus,
} from "./broadcast-types";
import type {
  AppSettings,
  CaptureRecord,
  CaptureSessionPayload,
  HardwareProbe,
  LibraryQuery,
  LibraryStats,
  MonitorInfo,
  OcrModelStatus,
  OcrResult,
  PinWindowData,
  RecordingStatePayload,
  SystemComponentsReport,
  UpdateCheckResult,
} from "./types";

let previewSettingsCache: AppSettings | null = null;
let previewProjectCache: BroadcastProject | null = null;

function getPreviewSettings(): AppSettings {
  if (!previewSettingsCache) {
    previewSettingsCache = createPreviewSettings();
  }
  return previewSettingsCache;
}

function getPreviewProject(): BroadcastProject {
  if (!previewProjectCache) {
    previewProjectCache = structuredClone(PREVIEW_BROADCAST_PROJECT);
  }
  return previewProjectCache;
}

function callTauri<T>(
  cmd: string,
  args?: Record<string, unknown>,
  previewFallback?: () => T
): Promise<T> {
  if (!isTauriRuntime()) {
    if (previewFallback) {
      return Promise.resolve(previewFallback());
    }
    return Promise.reject(new Error(`Tauri runtime unavailable for '${cmd}'`));
  }
  return invoke<T>(cmd, args);
}

export const api = {
  // Settings & Window Controls
  getSettings: () =>
    callTauri<AppSettings>("get_settings", undefined, () => getPreviewSettings()),
  saveSettings: (newSettings: AppSettings) =>
    callTauri<AppSettings>("save_settings", { newSettings }, () => {
      previewSettingsCache = newSettings;
      return newSettings;
    }),
  copyText: (text: string) =>
    callTauri<void>("copy_text", { text }, () => {
      if (typeof navigator !== "undefined" && navigator.clipboard) {
        void navigator.clipboard.writeText(text).catch(() => {});
      }
    }),
  copyImageFile: (path: string) => callTauri<void>("copy_image_file", { path }),
  openPinWindow: (params: {
    filePath: string;
    captureId?: string | null;
    width: number;
    height: number;
  }) => callTauri<PinWindowData>("open_pin_window", params),
  setPinOpacity: (pinId: string, opacity: number) =>
    callTauri<void>("set_pin_opacity", { pinId, opacity }, () => undefined),
  getPinData: (pinId: string) => callTauri<PinWindowData>("get_pin_data", { pinId }),
  closePinWindow: (pinId: string) =>
    callTauri<void>("close_pin_window", { pinId }, () => undefined),
  showMainWindow: () => callTauri<void>("show_main_window", undefined, () => undefined),
  hideOverlayWindow: (restoreMain = true) =>
    callTauri<void>("hide_overlay_window", { restoreMain }, () => undefined),
  setWindowClickThrough: (label: string, ignore: boolean) =>
    callTauri<void>("set_window_click_through", { label, ignore }, () => undefined),
  forceExitApp: () => callTauri<void>("force_exit_app", undefined, () => undefined),
  getStartupHotkeyWarnings: () =>
    callTauri<string[]>("get_startup_hotkey_warnings", undefined, () => []),

  // Library & FTS5 Search
  listCaptures: (query: LibraryQuery) =>
    callTauri<CaptureRecord[]>("list_captures", { query }, () => []),
  getCapture: (id: string) =>
    callTauri<CaptureRecord | null>("get_capture", { id }, () => null),
  updateCaptureMeta: (params: {
    id: string;
    title?: string;
    tags?: string;
    isFavorite?: boolean;
  }) => callTauri<void>("update_capture_meta", params, () => undefined),
  deleteCapture: (id: string, deleteFile = true) =>
    callTauri<void>("delete_capture", { id, deleteFile }, () => undefined),
  getLibraryStats: () =>
    callTauri<LibraryStats>("get_library_stats", undefined, () => PREVIEW_LIBRARY_STATS),
  revealInExplorer: (path: string) =>
    callTauri<void>("reveal_in_explorer", { path }, () => undefined),

  // Capture Engine (Phase 2 & 3)
  startCaptureSession: (mode: string, delaySeconds?: number) =>
    callTauri<CaptureSessionPayload>("start_capture_session", { mode, delaySeconds }),
  cancelCaptureCountdown: () =>
    callTauri<void>("cancel_capture_countdown", undefined, () => undefined),
  getActiveSession: () =>
    callTauri<CaptureSessionPayload | null>("get_active_session", undefined, () => null),
  listMonitors: () =>
    callTauri<MonitorInfo[]>(
      "list_monitors",
      undefined,
      () => PREVIEW_BROADCAST_DEVICES.monitors
    ),
  captureFullscreenNow: (params?: {
    delaySeconds?: number;
    monitorId?: number;
    captureAll?: boolean;
  }) => callTauri<CaptureRecord>("capture_fullscreen_now", params ?? {}),
  commitRegionCapture: (params: {
    sessionId: string;
    x: number;
    y: number;
    width: number;
    height: number;
    action: "save" | "copy" | "studio" | "pin";
    sourceApp?: string | null;
  }) => callTauri<CaptureRecord>("commit_region_capture", params),
  saveAnnotatedImage: (params: {
    base64Png: string;
    captureId?: string | null;
    title?: string;
    copyToClipboard: boolean;
    saveAsNew: boolean;
    clipboardOnly?: boolean;
  }) => callTauri<CaptureRecord | null>("save_annotated_image", params),
  scanQrInSession: (params: {
    sessionId: string;
    x: number;
    y: number;
    width: number;
    height: number;
  }) => callTauri<string | null>("scan_qr_in_session", params, () => null),
  sampleSessionPixel: (params: { sessionId: string; x: number; y: number }) =>
    callTauri<{ r: number; g: number; b: number; hex: string }>(
      "sample_session_pixel",
      params
    ),
  runScrollingCapture: (params: {
    x: number;
    y: number;
    width: number;
    height: number;
    maxFrames?: number;
    stepDelayMs?: number;
  }) => callTauri<CaptureRecord>("run_scrolling_capture", params),
  repeatLastRegionCapture: () =>
    callTauri<CaptureRecord>("repeat_last_region_capture"),
  saveImageToPath: (params: { base64Png: string; destPath: string }) =>
    callTauri<string>("save_image_to_path", params),
  importClipboardImage: () =>
    callTauri<CaptureRecord>("import_clipboard_image"),
  importImageFile: (filePath: string) =>
    callTauri<CaptureRecord>("import_image_file", { filePath }),

  // Local OCR Engine (Phase 4)
  getOcrModelStatus: () =>
    callTauri<OcrModelStatus>("get_ocr_model_status", undefined, () => PREVIEW_OCR_STATUS),
  downloadOcrModels: () => callTauri<OcrModelStatus>("download_ocr_models"),
  importLocalOcrModels: (params: {
    detPath: string;
    recPath: string;
    dictPath: string;
  }) => callTauri<OcrModelStatus>("import_local_ocr_models", params),
  ocrSessionRegion: (params: {
    sessionId: string;
    x: number;
    y: number;
    width: number;
    height: number;
    preserveCodeIndent?: boolean;
  }) => callTauri<OcrResult>("ocr_session_region", params),
  ocrCaptureFile: (params: {
    captureId: string;
    preserveCodeIndent?: boolean;
  }) => callTauri<OcrResult>("ocr_capture_file", params),
  ocrImagePath: (params: {
    filePath: string;
    preserveCodeIndent?: boolean;
  }) => callTauri<OcrResult>("ocr_image_path", params),

  // Screen Recorder & Audio Mixer (Phase 5)
  probeHardware: () =>
    callTauri<HardwareProbe>("probe_hardware", undefined, () => PREVIEW_HARDWARE_PROBE),
  inspectSystemComponents: () =>
    callTauri<SystemComponentsReport>(
      "inspect_system_components",
      undefined,
      () => PREVIEW_SYSTEM_REPORT
    ),
  downloadFfmpegComponent: () =>
    callTauri<SystemComponentsReport>("download_ffmpeg_component"),
  importLocalFfmpeg: (sourcePath: string) =>
    callTauri<SystemComponentsReport>("import_local_ffmpeg", { sourcePath }),
  startRecording: (params: {
    x: number;
    y: number;
    width: number;
    height: number;
  }) => callTauri<RecordingStatePayload>("start_recording", params),
  pauseRecording: () => callTauri<RecordingStatePayload>("pause_recording"),
  resumeRecording: () => callTauri<RecordingStatePayload>("resume_recording"),
  stopRecording: () => callTauri<CaptureRecord>("stop_recording"),
  getRecordingState: () =>
    callTauri<RecordingStatePayload>(
      "get_recording_state",
      undefined,
      () => PREVIEW_RECORDING_STATE
    ),
  setRecorderMute: (params: { micMuted?: boolean; systemMuted?: boolean }) =>
    callTauri<RecordingStatePayload>("set_recorder_mute", params),
  toggleWebcamWindow: (visible?: boolean) =>
    callTauri<boolean>("toggle_webcam_window", { visible }, () => Boolean(visible)),
  toggleInputHud: (enabled?: boolean) =>
    callTauri<boolean>("toggle_input_hud", { enabled }, () => Boolean(enabled)),
  exportTrimmedVideo: (params: {
    captureId: string;
    startSec: number;
    endSec: number;
    format: "mp4" | "gif" | "webp";
    gifFps?: number;
    gifWidth?: number;
  }) => callTauri<CaptureRecord>("export_trimmed_video", params),
  cancelVideoExport: () =>
    callTauri<void>("cancel_video_export", undefined, () => undefined),

  // OBS-Class Broadcast Studio Engine
  broadcastGetProject: () =>
    callTauri<BroadcastProject>(
      "broadcast_get_project",
      undefined,
      () => getPreviewProject()
    ),
  broadcastGetRtmpStreamKey: () =>
    callTauri<string>("broadcast_get_rtmp_stream_key", undefined, () => ""),
  broadcastSetRtmpStreamKey: (streamKey: string) =>
    callTauri<BroadcastProject>("broadcast_set_rtmp_stream_key", { streamKey }, () => {
      const p = getPreviewProject();
      p.output.rtmp.hasStreamKey = streamKey.trim().length > 0;
      return p;
    }),
  broadcastUpdateProject: (project: BroadcastProject) =>
    callTauri<BroadcastProject>("broadcast_update_project", { project }, () => {
      previewProjectCache = project;
      return project;
    }),
  broadcastListDevices: () =>
    callTauri<BroadcastDeviceInventory>(
      "broadcast_list_devices",
      undefined,
      () => PREVIEW_BROADCAST_DEVICES
    ),
  broadcastGetStatus: () =>
    callTauri<BroadcastRuntimeStatus>(
      "broadcast_get_status",
      undefined,
      () => PREVIEW_BROADCAST_STATUS
    ),
  broadcastStartPreview: () =>
    callTauri<BroadcastRuntimeStatus>(
      "broadcast_start_preview",
      undefined,
      () => PREVIEW_BROADCAST_STATUS
    ),
  broadcastStopPreview: () =>
    callTauri<BroadcastRuntimeStatus>(
      "broadcast_stop_preview",
      undefined,
      () => PREVIEW_BROADCAST_STATUS
    ),
  broadcastTriggerTransition: (targetSceneId?: string, instant?: boolean) =>
    callTauri<void>(
      "broadcast_trigger_transition",
      { targetSceneId, instant },
      () => undefined
    ),
  broadcastSetTBar: (progress: number) =>
    callTauri<void>("broadcast_set_tbar", { progress }, () => undefined),
  broadcastStartRecord: () =>
    callTauri<BroadcastRuntimeStatus>("broadcast_start_record"),
  broadcastPauseRecord: () =>
    callTauri<BroadcastRuntimeStatus>("broadcast_pause_record"),
  broadcastResumeRecord: () =>
    callTauri<BroadcastRuntimeStatus>("broadcast_resume_record"),
  broadcastStopRecord: () => callTauri<CaptureRecord>("broadcast_stop_record"),
  broadcastStartReplay: () =>
    callTauri<BroadcastRuntimeStatus>("broadcast_start_replay"),
  broadcastSaveReplay: () => callTauri<CaptureRecord>("broadcast_save_replay"),
  broadcastStopReplay: () =>
    callTauri<BroadcastRuntimeStatus>("broadcast_stop_replay"),
  broadcastStartStream: () =>
    callTauri<BroadcastRuntimeStatus>("broadcast_start_stream"),
  broadcastStopStream: () =>
    callTauri<BroadcastRuntimeStatus>("broadcast_stop_stream"),
  broadcastVcamDriverStatus: () =>
    callTauri<VirtualCamDriverStatus>(
      "broadcast_vcam_driver_status",
      undefined,
      () => PREVIEW_VCAM_DRIVER
    ),
  broadcastRegisterVcam: () =>
    callTauri<VirtualCamDriverStatus>("broadcast_register_vcam"),
  broadcastUnregisterVcam: () =>
    callTauri<VirtualCamDriverStatus>("broadcast_unregister_vcam"),
  broadcastStartVirtualCam: () =>
    callTauri<BroadcastRuntimeStatus>("broadcast_start_virtual_cam"),
  broadcastStopVirtualCam: () =>
    callTauri<BroadcastRuntimeStatus>("broadcast_stop_virtual_cam"),
  broadcastFetchPreviewFrame: (target: "program" | "preview", sinceSeq: number) =>
    callTauri<ArrayBuffer>(
      "broadcast_fetch_preview_frame",
      { target, sinceSeq },
      () => new ArrayBuffer(0)
    ),
  broadcastSetPreviewVisible: (visible: boolean) =>
    callTauri<void>("broadcast_set_preview_visible", { visible }, () => undefined),
  openBroadcastPopout: () =>
    callTauri<void>("open_broadcast_popout", undefined, () => undefined),
  closeBroadcastPopout: () =>
    callTauri<void>("close_broadcast_popout", undefined, () => undefined),

  // Auto-Updater (Tauri v2 Ed25519 Signed GitHub Releases)
  getAppVersion: () =>
    callTauri<string>("get_app_version", undefined, () => PREVIEW_APP_VERSION),
  checkForUpdates: (manual = true) =>
    callTauri<UpdateCheckResult>("check_for_updates", { manual }, () => ({
      available: false,
      currentVersion: PREVIEW_APP_VERSION,
      version: null,
      date: null,
      body: null,
    })),
  downloadAndInstallUpdate: () =>
    callTauri<void>("download_and_install_update"),
  skipUpdateVersion: (version: string | null) =>
    callTauri<void>("skip_update_version", { version }, () => undefined),
};
