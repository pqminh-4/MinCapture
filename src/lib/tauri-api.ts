import { invoke } from "@tauri-apps/api/core";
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

export const api = {
  // Settings & Window Controls
  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (newSettings: AppSettings) =>
    invoke<AppSettings>("save_settings", { newSettings }),
  copyText: (text: string) => invoke<void>("copy_text", { text }),
  copyImageFile: (path: string) => invoke<void>("copy_image_file", { path }),
  openPinWindow: (params: {
    filePath: string;
    captureId?: string | null;
    width: number;
    height: number;
  }) => invoke<PinWindowData>("open_pin_window", params),
  setPinOpacity: (pinId: string, opacity: number) =>
    invoke<void>("set_pin_opacity", { pinId, opacity }),
  getPinData: (pinId: string) => invoke<PinWindowData>("get_pin_data", { pinId }),
  closePinWindow: (pinId: string) => invoke<void>("close_pin_window", { pinId }),
  showMainWindow: () => invoke<void>("show_main_window"),
  hideOverlayWindow: (restoreMain = true) =>
    invoke<void>("hide_overlay_window", { restoreMain }),
  setWindowClickThrough: (label: string, ignore: boolean) =>
    invoke<void>("set_window_click_through", { label, ignore }),

  // Library & FTS5 Search
  listCaptures: (query: LibraryQuery) =>
    invoke<CaptureRecord[]>("list_captures", { query }),
  getCapture: (id: string) => invoke<CaptureRecord | null>("get_capture", { id }),
  updateCaptureMeta: (params: {
    id: string;
    title?: string;
    tags?: string;
    isFavorite?: boolean;
  }) => invoke<void>("update_capture_meta", params),
  deleteCapture: (id: string, deleteFile = true) =>
    invoke<void>("delete_capture", { id, deleteFile }),
  getLibraryStats: () => invoke<LibraryStats>("get_library_stats"),
  revealInExplorer: (path: string) => invoke<void>("reveal_in_explorer", { path }),

  // Capture Engine (Phase 2 & 3)
  startCaptureSession: (mode: string, delaySeconds?: number) =>
    invoke<CaptureSessionPayload>("start_capture_session", { mode, delaySeconds }),
  cancelCaptureCountdown: () => invoke<void>("cancel_capture_countdown"),
  getActiveSession: () =>
    invoke<CaptureSessionPayload | null>("get_active_session"),
  listMonitors: () => invoke<MonitorInfo[]>("list_monitors"),
  captureFullscreenNow: (params?: {
    delaySeconds?: number;
    monitorId?: number;
    captureAll?: boolean;
  }) => invoke<CaptureRecord>("capture_fullscreen_now", params ?? {}),
  commitRegionCapture: (params: {
    sessionId: string;
    x: number;
    y: number;
    width: number;
    height: number;
    action: "save" | "copy" | "studio" | "pin";
    sourceApp?: string | null;
  }) => invoke<CaptureRecord>("commit_region_capture", params),
  saveAnnotatedImage: (params: {
    base64Png: string;
    captureId?: string | null;
    title?: string;
    copyToClipboard: boolean;
    saveAsNew: boolean;
    clipboardOnly?: boolean;
  }) => invoke<CaptureRecord | null>("save_annotated_image", params),
  scanQrInSession: (params: {
    sessionId: string;
    x: number;
    y: number;
    width: number;
    height: number;
  }) => invoke<string | null>("scan_qr_in_session", params),
  sampleSessionPixel: (params: { sessionId: string; x: number; y: number }) =>
    invoke<{ r: number; g: number; b: number; hex: string }>(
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
  }) => invoke<CaptureRecord>("run_scrolling_capture", params),

  // Local OCR Engine (Phase 4)
  getOcrModelStatus: () => invoke<OcrModelStatus>("get_ocr_model_status"),
  downloadOcrModels: () => invoke<OcrModelStatus>("download_ocr_models"),
  importLocalOcrModels: (params: {
    detPath: string;
    recPath: string;
    dictPath: string;
  }) => invoke<OcrModelStatus>("import_local_ocr_models", params),
  ocrSessionRegion: (params: {
    sessionId: string;
    x: number;
    y: number;
    width: number;
    height: number;
    preserveCodeIndent?: boolean;
  }) => invoke<OcrResult>("ocr_session_region", params),
  ocrCaptureFile: (params: {
    captureId: string;
    preserveCodeIndent?: boolean;
  }) => invoke<OcrResult>("ocr_capture_file", params),
  ocrImagePath: (params: {
    filePath: string;
    preserveCodeIndent?: boolean;
  }) => invoke<OcrResult>("ocr_image_path", params),

  // Screen Recorder & Audio Mixer (Phase 5)
  probeHardware: () => invoke<HardwareProbe>("probe_hardware"),
  inspectSystemComponents: () =>
    invoke<SystemComponentsReport>("inspect_system_components"),
  downloadFfmpegComponent: () =>
    invoke<SystemComponentsReport>("download_ffmpeg_component"),
  importLocalFfmpeg: (sourcePath: string) =>
    invoke<SystemComponentsReport>("import_local_ffmpeg", { sourcePath }),
  startRecording: (params: {
    x: number;
    y: number;
    width: number;
    height: number;
  }) => invoke<RecordingStatePayload>("start_recording", params),
  pauseRecording: () => invoke<RecordingStatePayload>("pause_recording"),
  resumeRecording: () => invoke<RecordingStatePayload>("resume_recording"),
  stopRecording: () => invoke<CaptureRecord>("stop_recording"),
  getRecordingState: () => invoke<RecordingStatePayload>("get_recording_state"),
  setRecorderMute: (params: { micMuted?: boolean; systemMuted?: boolean }) =>
    invoke<RecordingStatePayload>("set_recorder_mute", params),
  toggleWebcamWindow: (visible?: boolean) =>
    invoke<boolean>("toggle_webcam_window", { visible }),
  toggleInputHud: (enabled?: boolean) =>
    invoke<boolean>("toggle_input_hud", { enabled }),
  exportTrimmedVideo: (params: {
    captureId: string;
    startSec: number;
    endSec: number;
    format: "mp4" | "gif" | "webp";
    gifFps?: number;
    gifWidth?: number;
  }) => invoke<CaptureRecord>("export_trimmed_video", params),
  cancelVideoExport: () => invoke<void>("cancel_video_export"),

  // OBS-Class Broadcast Studio Engine
  broadcastGetProject: () => invoke<BroadcastProject>("broadcast_get_project"),
  broadcastUpdateProject: (project: BroadcastProject) =>
    invoke<BroadcastProject>("broadcast_update_project", { project }),
  broadcastListDevices: () =>
    invoke<BroadcastDeviceInventory>("broadcast_list_devices"),
  broadcastGetStatus: () =>
    invoke<BroadcastRuntimeStatus>("broadcast_get_status"),
  broadcastStartPreview: () =>
    invoke<BroadcastRuntimeStatus>("broadcast_start_preview"),
  broadcastStopPreview: () =>
    invoke<BroadcastRuntimeStatus>("broadcast_stop_preview"),
  broadcastTriggerTransition: (targetSceneId?: string, instant?: boolean) =>
    invoke<void>("broadcast_trigger_transition", { targetSceneId, instant }),
  broadcastSetTBar: (progress: number) =>
    invoke<void>("broadcast_set_tbar", { progress }),
  broadcastStartRecord: () =>
    invoke<BroadcastRuntimeStatus>("broadcast_start_record"),
  broadcastPauseRecord: () =>
    invoke<BroadcastRuntimeStatus>("broadcast_pause_record"),
  broadcastResumeRecord: () =>
    invoke<BroadcastRuntimeStatus>("broadcast_resume_record"),
  broadcastStopRecord: () =>
    invoke<CaptureRecord>("broadcast_stop_record"),
  broadcastStartReplay: () =>
    invoke<BroadcastRuntimeStatus>("broadcast_start_replay"),
  broadcastSaveReplay: () =>
    invoke<CaptureRecord>("broadcast_save_replay"),
  broadcastStopReplay: () =>
    invoke<BroadcastRuntimeStatus>("broadcast_stop_replay"),
  broadcastStartStream: () =>
    invoke<BroadcastRuntimeStatus>("broadcast_start_stream"),
  broadcastStopStream: () =>
    invoke<BroadcastRuntimeStatus>("broadcast_stop_stream"),
  broadcastVcamDriverStatus: () =>
    invoke<VirtualCamDriverStatus>("broadcast_vcam_driver_status"),
  broadcastRegisterVcam: () =>
    invoke<VirtualCamDriverStatus>("broadcast_register_vcam"),
  broadcastUnregisterVcam: () =>
    invoke<VirtualCamDriverStatus>("broadcast_unregister_vcam"),
  broadcastStartVirtualCam: () =>
    invoke<BroadcastRuntimeStatus>("broadcast_start_virtual_cam"),
  broadcastStopVirtualCam: () =>
    invoke<BroadcastRuntimeStatus>("broadcast_stop_virtual_cam"),
  openBroadcastPopout: () => invoke<void>("open_broadcast_popout"),
  closeBroadcastPopout: () => invoke<void>("close_broadcast_popout"),

  // Auto-Updater (Tauri v2 Ed25519 Signed GitHub Releases)
  getAppVersion: () => invoke<string>("get_app_version"),
  checkForUpdates: (manual = true) =>
    invoke<UpdateCheckResult>("check_for_updates", { manual }),
  downloadAndInstallUpdate: () => invoke<void>("download_and_install_update"),
  skipUpdateVersion: (version: string | null) =>
    invoke<void>("skip_update_version", { version }),
};
