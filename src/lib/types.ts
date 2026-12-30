export interface HotkeyConfig {
  captureRegion: string;
  captureFullscreen: string;
  captureOcr: string;
  captureScroll: string;
  captureColor: string;
  recordToggle: string;
  pinLast: string;
}

export interface RecorderSettings {
  fps: number;
  encoder: string;
  qualityCq: number;
  format: string;
  captureSystemAudio: boolean;
  captureMicrophone: boolean;
  micDevice: string | null;
  showWebcam: boolean;
  webcamShape: "circle" | "squircle" | "rounded" | string;
  showClickEffects: boolean;
  showKeystrokes: boolean;
  hideHudFromCapture: boolean;
}

export interface OcrSettings {
  engine: "ppocr-onnx" | "winrt" | string;
  language: "vi-en" | "cjk-en" | "en" | string;
  autoCopy: boolean;
  autoIndexCaptures: boolean;
  preserveCodeIndent: boolean;
}

export interface AppSettings {
  language: "vi" | "en" | string;
  saveDir: string;
  fileNameTemplate: string;
  imageFormat: "png" | "jpg" | "webp" | string;
  autoCopyScreenshot: boolean;
  openStudioAfterCapture: boolean;
  glassAlpha: number;
  accentTheme: "cyber-cyan" | "quantum-violet" | "titanium-gold" | string;
  themeMode?: "dark" | "light" | "system" | string;
  uiThemeV2Migrated?: boolean;
  launchAtStartup: boolean;
  minimizeToTray: boolean;
  autoCheckUpdates?: boolean;
  skippedUpdateVersion?: string | null;
  delaySeconds: number;
  hotkeys: HotkeyConfig;
  recorder: RecorderSettings;
  ocr: OcrSettings;
}

export interface CaptureRecord {
  id: string;
  kind: "screenshot" | "scroll" | "recording" | "gif" | "ocr_only" | string;
  title: string;
  filePath: string;
  thumbPath: string | null;
  width: number;
  height: number;
  durationMs: number | null;
  fileSizeBytes: number;
  sourceApp: string | null;
  ocrText: string;
  ocrBlocksJson: string | null;
  tags: string;
  isFavorite: boolean;
  createdAt: string;
}

export interface LibraryQuery {
  search?: string;
  kind?: string;
  favoritesOnly?: boolean;
  limit?: number;
  offset?: number;
}

export interface LibraryStats {
  totalItems: number;
  screenshots: number;
  recordings: number;
  ocrIndexed: number;
  totalBytes: number;
}

export interface WindowRectInfo {
  hwnd: number;
  title: string;
  process_name: string;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface MonitorInfo {
  id: number;
  name: string;
  x: number;
  y: number;
  width: number;
  height: number;
  scale_factor: number;
  is_primary: boolean;
}

export interface CaptureSessionPayload {
  sessionId: string;
  mode: "region" | "ocr" | "color" | "record" | "scroll" | string;
  virtualX: number;
  virtualY: number;
  width: number;
  height: number;
  monitors: MonitorInfo[];
  windows: WindowRectInfo[];
}

export interface PinWindowData {
  id: string;
  capture_id: string | null;
  file_path: string;
  width: number;
  height: number;
}

export interface OcrTextBlock {
  text: string;
  confidence: number;
  polygon: [[number, number], [number, number], [number, number], [number, number]];
  bbox: [number, number, number, number];
}

export interface OcrResult {
  fullText: string;
  blocks: OcrTextBlock[];
  elapsedMs: number;
  engine: string;
  language: string;
}

export interface OcrModelStatus {
  modelsDir: string;
  detReady: boolean;
  recReady: boolean;
  dictReady: boolean;
  onnxReady: boolean;
  winrtAvailable: boolean;
  winrtLanguages: string[];
  totalSizeBytes: number;
}

export interface HardwareProbe {
  ffmpegAvailable: boolean;
  ffmpegVersion: string;
  ddagrabAvailable: boolean;
  encoders: string[];
  recommendedEncoder: string;
  audioOutputDevices: string[];
  audioInputDevices: string[];
}

export interface RecordingStatePayload {
  status: "idle" | "recording" | "paused" | "finalizing" | "error";
  elapsedMs: number;
  encoder: string;
  fps: number;
  micMuted: boolean;
  systemMuted: boolean;
  width: number;
  height: number;
}

export interface RecorderHelpersEvent {
  webcamVisible: boolean;
  inputHudVisible: boolean;
}

export interface InputEventPayload {
  kind: "key" | "click";
  label: string;
  accent?: "violet" | "titanium";
  x?: number | null;
  y?: number | null;
  virtualX?: number | null;
  virtualY?: number | null;
  virtualWidth?: number | null;
  virtualHeight?: number | null;
}

export interface ExportProgressEvent {
  captureId: string;
  format: string;
  percent: number;
  stage: string;
}

export interface CaptureCountdownEvent {
  remainingSec: number;
  active: boolean;
}

export interface CaptureOcrUpdatedEvent {
  captureId: string;
  ocrText: string;
  ocrBlocksJson: string | null;
}

export interface GpuCompositorProbe {
  available: boolean;
  adapterName: string;
  backend: string;
  deviceType: string;
  driver: string;
  driverInfo: string;
  error: string | null;
}

export interface SystemComponentsReport {
  gpu: GpuCompositorProbe;
  dx12RuntimeReady: boolean;
  ffmpegAvailable: boolean;
  ffmpegVersion: string;
  ffmpegPath: string;
  ffmpegLocalInstalled: boolean;
  ddagrabAvailable: boolean;
  encoders: string[];
  recommendedEncoder: string;
  ocrReady: boolean;
  ocrDetReady: boolean;
  ocrRecReady: boolean;
  ocrDictReady: boolean;
  monitorsCount: number;
  webcamsCount: number;
  audioOutputsCount: number;
  audioInputsCount: number;
  vcamRegistered: boolean;
  vcamDllAvailable: boolean;
  vcamDllPath: string;
}

export interface ComponentProgressEvent {
  component: string;
  stage: string;
  percent: number;
  message: string;
}

export interface UpdateCheckResult {
  available: boolean;
  currentVersion: string;
  version: string | null;
  date: string | null;
  body: string | null;
}

export interface UpdateProgressEvent {
  stage: "downloading" | "verifying" | "installing" | "error" | string;
  downloadedBytes: number;
  totalBytes: number | null;
  percent: number;
  message: string;
}
