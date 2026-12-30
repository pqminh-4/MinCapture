import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  Sliders,
  Keyboard,
  ScanText,
  Video,
  CheckCircle2,
  AlertTriangle,
  Download,
  Cpu,
  FolderOpen,
  RefreshCw,
  ShieldCheck,
  ExternalLink,
  HardDrive,
  Sparkles,
  Moon,
  Sun,
  Monitor,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useAppStore, type SettingsSection } from "../../stores/useAppStore";
import { GlassButton, GlassPanel } from "../../components/obsidian/GlassPrimitives";
import {
  LiquidSegmented,
  LiquidSelect,
  LiquidSlider,
  LiquidToggle,
} from "../../components/obsidian/LiquidControls";
import { api } from "../../lib/tauri-api";
import { safeListen } from "../../lib/tauri-runtime";
import { normalizeThemeMode } from "../../lib/window-sync";
import type {
  AppSettings,
  ComponentProgressEvent,
  HardwareProbe,
  OcrModelStatus,
  SystemComponentsReport,
} from "../../lib/types";

const DEFAULT_HOTKEYS = {
  captureRegion: "Ctrl+Shift+A",
  captureFullscreen: "Ctrl+Shift+F",
  captureOcr: "Ctrl+Shift+O",
  captureScroll: "Ctrl+Shift+S",
  captureColor: "Ctrl+Shift+C",
  recordToggle: "Ctrl+Shift+R",
  pinLast: "Ctrl+Shift+P",
};

function formatRecordedCombo(e: React.KeyboardEvent): string | null {
  const modKeys = ["Control", "Shift", "Alt", "Meta"];
  if (modKeys.includes(e.key)) return null;
  const parts: string[] = [];
  if (e.ctrlKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");
  if (e.metaKey) parts.push("Super");
  let key = e.key;
  if (key === " ") key = "Space";
  else if (key.length === 1) key = key.toUpperCase();
  else if (key.startsWith("Arrow")) key = key.slice(5);
  parts.push(key);
  return parts.join("+");
}

function HotkeyRecorderInput({
  value,
  placeholder,
  onSave,
}: {
  value: string;
  placeholder: string;
  onSave: (combo: string) => void;
}) {
  const [recording, setRecording] = useState(false);

  return (
    <button
      type="button"
      onClick={() => setRecording(true)}
      onBlur={() => setRecording(false)}
      onKeyDown={(e) => {
        if (!recording) return;
        e.preventDefault();
        e.stopPropagation();
        if (e.key === "Escape") {
          setRecording(false);
          return;
        }
        if (e.key === "Backspace" || e.key === "Delete") {
          setRecording(false);
          onSave("");
          return;
        }
        const combo = formatRecordedCombo(e);
        if (combo) {
          setRecording(false);
          onSave(combo);
        }
      }}
      className={`liquid-input font-mono-tabular w-48 rounded-lg px-3 py-1.5 text-center text-xs transition cursor-pointer ${
        recording
          ? "border-[var(--accent-primary)] ring-2 ring-[var(--accent-primary)]/40 text-[var(--text-primary)] animate-pulse"
          : "text-[var(--accent-primary-soft)] hover:border-[var(--border-strong)]"
      }`}
    >
      {recording ? placeholder : value || "—"}
    </button>
  );
}

export function SettingsView() {
  const { t } = useTranslation();
  const settings = useAppStore((s) => s.settings);
  const section = useAppStore((s) => s.settingsSection);
  const setSection = useAppStore((s) => s.setSettingsSection);
  const setGlobalSystemReport = useAppStore((s) => s.setSystemReport);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const pushToast = useAppStore((s) => s.pushToast);
  const appVersion = useAppStore((s) => s.appVersion);
  const availableUpdate = useAppStore((s) => s.availableUpdate);
  const checkingUpdate = useAppStore((s) => s.checkingUpdate);
  const checkForUpdates = useAppStore((s) => s.checkForUpdates);
  const setUpdateModalOpen = useAppStore((s) => s.setUpdateModalOpen);

  const [draft, setDraft] = useState<AppSettings | null>(settings);
  const [ocrStatus, setOcrStatus] = useState<OcrModelStatus | null>(null);
  const [downloadingOcr, setDownloadingOcr] = useState(false);
  const [ocrProgress, setOcrProgress] = useState<ComponentProgressEvent | null>(null);
  const [hwProbe, setHwProbe] = useState<HardwareProbe | null>(null);
  const [sysReport, setSysReport] = useState<SystemComponentsReport | null>(null);
  const [checkingSys, setCheckingSys] = useState(false);
  const [downloadingFfmpeg, setDownloadingFfmpeg] = useState(false);
  const [ffmpegProgress, setFfmpegProgress] = useState<ComponentProgressEvent | null>(null);
  const [busyVcam, setBusyVcam] = useState(false);

  useEffect(() => {
    setDraft(settings);
  }, [settings]);

  const runSystemCheck = async () => {
    setCheckingSys(true);
    try {
      const report = await api.inspectSystemComponents();
      setSysReport(report);
      setGlobalSystemReport(report);
    } catch (err) {
      pushToast(String(err), "error");
    } finally {
      setCheckingSys(false);
    }
  };

  useEffect(() => {
    if (section === "ocr") {
      api.getOcrModelStatus().then(setOcrStatus).catch(() => {});
    } else if (section === "recorder") {
      api.probeHardware().then(setHwProbe).catch(() => {});
    } else if (section === "components") {
      void runSystemCheck();
    }
  }, [section]);

  useEffect(() => {
    let cancelled = false;
    const unlisten = safeListen<ComponentProgressEvent>(
      "mincapture://component-progress",
      (ev) => {
        if (cancelled) return;
        if (ev.payload.component === "ffmpeg") {
          setFfmpegProgress(ev.payload);
          if (ev.payload.stage === "error" || ev.payload.stage === "done") {
            setDownloadingFfmpeg(false);
          }
        } else if (ev.payload.component === "ocr") {
          setOcrProgress(ev.payload);
          if (ev.payload.stage === "error" || ev.payload.stage === "done") {
            setDownloadingOcr(false);
          }
        }
      }
    );
    return () => {
      cancelled = true;
      unlisten.then((u) => u()).catch(() => {});
    };
  }, []);

  if (!draft) return null;

  const commit = async (next: AppSettings) => {
    setDraft(next);
    try {
      await updateSettings(next);
      pushToast(t("settings.saveSuccess"), "success");
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  const browseSaveDir = async () => {
    const selected = await open({ directory: true, defaultPath: draft.saveDir });
    if (typeof selected === "string" && selected) {
      await commit({ ...draft, saveDir: selected });
    }
  };

  const handleDownloadModels = async () => {
    setDownloadingOcr(true);
    setOcrProgress({
      component: "ocr",
      stage: "downloading",
      percent: 2,
      message: t("settings.ocrModels.downloading"),
    });
    try {
      const status = await api.downloadOcrModels();
      setOcrStatus(status);
      void runSystemCheck();
      pushToast(t("settings.ocrModels.readyToast"), "success");
    } catch (err) {
      pushToast(String(err), "error");
    } finally {
      setDownloadingOcr(false);
    }
  };

  const handleDownloadFfmpeg = async () => {
    setDownloadingFfmpeg(true);
    setFfmpegProgress({
      component: "ffmpeg",
      stage: "downloading",
      percent: 2,
      message: "Connecting to FFmpeg mirror...",
    });
    try {
      const report = await api.downloadFfmpegComponent();
      setSysReport(report);
      setGlobalSystemReport(report);
      pushToast(t("settings.components.ffmpegInstalled"), "success");
    } catch (err) {
      pushToast(String(err), "error");
    } finally {
      setDownloadingFfmpeg(false);
    }
  };

  const handleImportFfmpeg = async () => {
    try {
      const selected = await open({
        title: "Select ffmpeg.exe",
        filters: [{ name: "FFmpeg Executable", extensions: ["exe"] }],
      });
      if (typeof selected !== "string") return;
      const report = await api.importLocalFfmpeg(selected);
      setSysReport(report);
      setGlobalSystemReport(report);
      pushToast(t("settings.components.ffmpegInstalled"), "success");
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  const handleRegisterVcam = async () => {
    setBusyVcam(true);
    try {
      await api.broadcastRegisterVcam();
      await runSystemCheck();
      pushToast(t("broadcast.virtualCamRegistered"), "success");
    } catch (err) {
      pushToast(String(err), "error");
    } finally {
      setBusyVcam(false);
    }
  };

  const handleUnregisterVcam = async () => {
    setBusyVcam(true);
    try {
      await api.broadcastUnregisterVcam();
      await runSystemCheck();
      pushToast(t("broadcast.virtualCamUnregister"), "info");
    } catch (err) {
      pushToast(String(err), "error");
    } finally {
      setBusyVcam(false);
    }
  };

  const handleImportLocalModels = async () => {
    try {
      const detPath = await open({
        title: "Select Detection ONNX (det.onnx)",
        filters: [{ name: "ONNX Model", extensions: ["onnx"] }],
      });
      if (typeof detPath !== "string") return;
      const recPath = await open({
        title: "Select Recognition ONNX (rec.onnx)",
        filters: [{ name: "ONNX Model", extensions: ["onnx"] }],
      });
      if (typeof recPath !== "string") return;
      const dictPath = await open({
        title: "Select Character Dictionary (dict.txt / inference.yml)",
        filters: [{ name: "Dictionary", extensions: ["txt", "yml", "yaml"] }],
      });
      if (typeof dictPath !== "string") return;

      const status = await api.importLocalOcrModels({
        detPath,
        recPath,
        dictPath,
      });
      setOcrStatus(status);
      void runSystemCheck();
      pushToast("Imported local ONNX models successfully!", "success");
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  const navItems: { id: SettingsSection; label: string; icon: typeof Sliders }[] = [
    { id: "general", label: t("settings.tabs.general"), icon: Sliders },
    { id: "hotkeys", label: t("settings.tabs.hotkeys"), icon: Keyboard },
    { id: "ocr", label: t("settings.tabs.ocr"), icon: ScanText },
    { id: "recorder", label: t("settings.tabs.recorder"), icon: Video },
    { id: "components", label: t("settings.tabs.components"), icon: ShieldCheck },
  ];

  return (
    <div className="flex h-full overflow-hidden px-6 py-5 gap-5">
      {/* Left Floating Liquid Glass Settings Sub-nav */}
      <aside className="obsidian-panel w-56 shrink-0 self-start rounded-2xl p-3 space-y-1">
        <h1 className="mb-3 px-2.5 pt-1 text-base font-semibold tracking-tight text-[var(--text-primary)]">
          {t("settings.title")}
        </h1>
        {navItems.map((item) => {
          const Icon = item.icon;
          const active = section === item.id;
          return (
            <button
              key={item.id}
              onClick={() => setSection(item.id)}
              className={`flex w-full items-center gap-2.5 rounded-xl px-3 py-2.5 text-xs font-medium cursor-pointer ${
                active
                  ? "bg-[var(--accent-primary-bg)] text-[var(--text-primary)] border border-[var(--accent-primary)]/45"
                  : "text-[var(--text-secondary)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] border border-transparent"
              }`}
            >
              <Icon className="h-4 w-4 text-[var(--accent-primary-soft)]" />
              {item.label}
            </button>
          );
        })}
      </aside>

      {/* Right Settings Content */}
      <div className="flex-1 overflow-y-auto pr-2 pb-6 space-y-4">
        {section === "general" && (
          <GlassPanel className="p-5 space-y-5">
            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div className="space-y-1.5">
                <span className="block text-xs font-medium text-[var(--text-secondary)]">
                  {t("settings.language")}
                </span>
                <LiquidSegmented
                  fullWidth
                  size="md"
                  value={draft.language}
                  onChange={(language) => void commit({ ...draft, language })}
                  options={[
                    { value: "vi", label: "Tiếng Việt" },
                    { value: "en", label: "English" },
                  ]}
                />
              </div>

              <div className="space-y-1.5">
                <span className="block text-xs font-medium text-[var(--text-secondary)]">
                  {t("settings.imageFormat")}
                </span>
                <LiquidSelect
                  value={draft.imageFormat}
                  onChange={(imageFormat) => void commit({ ...draft, imageFormat })}
                  options={[
                    { value: "png", label: "PNG (Lossless)" },
                    { value: "webp", label: "WebP (High Compression)" },
                    { value: "jpg", label: "JPEG" },
                  ]}
                  className="w-full"
                />
              </div>
            </div>

            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div className="space-y-1.5">
                <span className="text-xs font-medium text-[var(--text-secondary)]">
                  {t("settings.saveDir")}
                </span>
                <div className="flex gap-2">
                  <input
                    readOnly
                    value={draft.saveDir}
                    className="liquid-input font-mono-tabular flex-1 rounded-xl px-3 py-2 text-xs text-white/85"
                  />
                  <GlassButton onClick={browseSaveDir}>
                    <FolderOpen className="h-3.5 w-3.5" />
                    {t("settings.browse")}
                  </GlassButton>
                </div>
              </div>

              <label className="block space-y-1.5">
                <span className="text-xs font-medium text-[var(--text-secondary)]">
                  {t("settings.fileNameTemplate")}
                </span>
                <input
                  type="text"
                  value={draft.fileNameTemplate}
                  onChange={(e) =>
                    setDraft({ ...draft, fileNameTemplate: e.target.value })
                  }
                  onBlur={() => void commit(draft)}
                  placeholder="MinCapture_{YYYY}-{MM}-{DD}_{HH}-{mm}-{ss}"
                  className="liquid-input font-mono-tabular w-full rounded-xl px-3 py-2 text-xs text-white"
                />
              </label>
            </div>

            {/* Appearance Mode (Dark / Light / System) — synced across all 7 windows */}
            <div className="space-y-1.5">
              <span className="block text-xs font-medium text-[var(--text-secondary)]">
                {t("settings.themeMode")}
              </span>
              <LiquidSegmented
                fullWidth
                size="md"
                value={normalizeThemeMode(draft.themeMode)}
                onChange={(themeMode) => void commit({ ...draft, themeMode })}
                options={[
                  {
                    value: "dark",
                    label: t("settings.themeDark"),
                    icon: <Moon className="h-3.5 w-3.5" />,
                  },
                  {
                    value: "light",
                    label: t("settings.themeLight"),
                    icon: <Sun className="h-3.5 w-3.5 text-amber-400" />,
                  },
                  {
                    value: "system",
                    label: t("settings.themeSystem"),
                    icon: <Monitor className="h-3.5 w-3.5" />,
                  },
                ]}
              />
            </div>

            {/* Studio Visual Accent Cards */}
            <div className="space-y-2">
              <span className="text-xs font-medium text-[var(--text-secondary)]">
                {t("settings.accentTheme")}
              </span>
              <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
                {[
                  {
                    id: "cyber-cyan",
                    name: "Studio Crimson",
                    tag: "Flagship",
                    grad: "linear-gradient(135deg, #181317 0%, #d4455d 56%, #6882a4 100%)",
                  },
                  {
                    id: "quantum-violet",
                    name: "Obsidian Violet",
                    tag: "Classic",
                    grad: "linear-gradient(135deg, #16141f 0%, #7d68d8 56%, #6882a4 100%)",
                  },
                  {
                    id: "titanium-gold",
                    name: "Titanium Gold",
                    tag: "Luxury",
                    grad: "linear-gradient(135deg, #1a1612 0%, #c99440 56%, #76889e 100%)",
                  },
                ].map((th) => {
                  const normalizedAccent =
                    draft.accentTheme === "aurora-glass" ? "cyber-cyan" : draft.accentTheme;
                  const active = normalizedAccent === th.id;
                  return (
                    <button
                      key={th.id}
                      type="button"
                      onClick={() => void commit({ ...draft, accentTheme: th.id })}
                      className={`group flex flex-col gap-2 rounded-2xl border p-2.5 text-left transition-[border-color] cursor-pointer ${
                        active
                          ? "border-[var(--accent-primary)]/60 bg-[var(--accent-primary-bg)]"
                          : "border-[var(--border-hairline)] bg-[var(--surface-subtle)] hover:border-[var(--border-strong)]"
                      }`}
                    >
                      <div
                        style={{ background: th.grad }}
                        className="h-10 w-full rounded-xl border border-white/20 shadow-inner"
                      />
                      <div className="flex items-center justify-between px-0.5">
                        <span className="text-xs font-semibold text-[var(--text-primary)]">
                          {th.name}
                        </span>
                        <span className="font-mono-tabular rounded-full bg-[var(--surface-control)] px-1.5 py-0.5 text-[9px] text-[var(--text-secondary)]">
                          {th.tag}
                        </span>
                      </div>
                    </button>
                  );
                })}
              </div>
            </div>

            {/* Live Acrylic Opacity Liquid Slider (window-safe onCommit) */}
            <div className="space-y-2">
              <div className="flex items-center justify-between text-xs">
                <span className="text-[var(--text-secondary)]">{t("settings.glassAlpha")}</span>
                <span className="font-mono-tabular text-[var(--accent-primary-soft)]">
                  {Math.round((draft.glassAlpha / 255) * 100)}%
                </span>
              </div>
              <LiquidSlider
                min={140}
                max={240}
                value={draft.glassAlpha}
                onChange={(glassAlpha) => {
                  document.documentElement.style.setProperty(
                    "--shell-alpha",
                    (glassAlpha / 255).toFixed(3)
                  );
                  setDraft({ ...draft, glassAlpha });
                }}
                onCommit={(glassAlpha) => void commit({ ...draft, glassAlpha })}
              />
            </div>

            {/* Liquid Toggles (including Windows Autostart) */}
            <div className="space-y-2.5 border-t border-white/[0.07] pt-4">
              {(
                [
                  ["autoCopyScreenshot", t("settings.autoCopy")],
                  ["openStudioAfterCapture", t("settings.openStudioAfter")],
                  ["minimizeToTray", t("settings.minimizeToTray")],
                  ["launchAtStartup", t("settings.launchAtStartup")],
                ] as const
              ).map(([key, label]) => (
                <div
                  key={key}
                  className="flex items-center justify-between gap-3 rounded-xl border border-white/[0.06] bg-black/25 px-3.5 py-2.5 text-xs text-white/90"
                >
                  <span>{label}</span>
                  <LiquidToggle
                    size="sm"
                    checked={Boolean(draft[key])}
                    onChange={(val) => void commit({ ...draft, [key]: val })}
                  />
                </div>
              ))}
            </div>
          </GlassPanel>
        )}

        {section === "hotkeys" && (
          <GlassPanel className="p-5 space-y-3">
            <div className="flex items-center justify-between gap-3 pb-1">
              <span className="text-xs text-[var(--text-secondary)]">
                {t("settings.hotkeyRecordDesc")}
              </span>
              <GlassButton
                size="sm"
                onClick={() => void commit({ ...draft, hotkeys: { ...DEFAULT_HOTKEYS } })}
              >
                <RefreshCw className="h-3.5 w-3.5" />
                {t("settings.resetHotkeys")}
              </GlassButton>
            </div>
            {(
              [
                ["captureRegion", t("hub.actions.region")],
                ["captureFullscreen", t("hub.actions.fullscreen")],
                ["captureOcr", t("hub.actions.ocr")],
                ["captureScroll", t("hub.actions.scroll")],
                ["captureColor", t("hub.actions.color")],
                ["recordToggle", t("hub.actions.record")],
                ["pinLast", t("settings.pinLast")],
              ] as const
            ).map(([key, label]) => (
              <div
                key={key}
                className="flex items-center justify-between gap-4 rounded-xl border border-white/[0.06] bg-black/25 px-3.5 py-2.5"
              >
                <span className="text-xs font-medium text-white">{label}</span>
                <HotkeyRecorderInput
                  value={draft.hotkeys[key]}
                  placeholder={t("settings.hotkeyRecordHint")}
                  onSave={(combo) =>
                    void commit({
                      ...draft,
                      hotkeys: { ...draft.hotkeys, [key]: combo },
                    })
                  }
                />
              </div>
            ))}
          </GlassPanel>
        )}

        {section === "ocr" && (
          <GlassPanel className="p-5 space-y-5">
            <div className="flex items-start justify-between gap-4">
              <div>
                <h2 className="text-sm font-semibold text-white">
                  {t("settings.ocrModels.title")}
                </h2>
                <p className="mt-1 text-xs leading-relaxed text-[var(--text-secondary)]">
                  {t("settings.ocrModels.desc")}
                </p>
              </div>
              <div className="flex shrink-0 items-center gap-2">
                <GlassButton onClick={handleImportLocalModels} size="sm">
                  <FolderOpen className="h-3.5 w-3.5" />
                  Import .onnx
                </GlassButton>
                <GlassButton
                  variant="primary"
                  size="sm"
                  disabled={downloadingOcr}
                  onClick={handleDownloadModels}
                >
                  {downloadingOcr ? (
                    <RefreshCw className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <Download className="h-3.5 w-3.5" />
                  )}
                  {downloadingOcr
                    ? t("settings.ocrModels.downloading")
                    : t("settings.ocrModels.downloadBtn")}
                </GlassButton>
              </div>
            </div>

            {ocrProgress && (downloadingOcr || ocrProgress.stage === "error") && (
              <div className="space-y-1.5 rounded-xl border border-[var(--border-hairline)] bg-[var(--surface-subtle)] p-3 text-xs">
                <div className="flex items-center justify-between gap-2">
                  <span className="truncate text-[var(--text-secondary)]">
                    {ocrProgress.message}
                  </span>
                  <span className="font-mono-tabular text-[var(--accent-primary-soft)]">
                    {Math.round(ocrProgress.percent)}%
                  </span>
                </div>
                <div className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--surface-sunken)]">
                  <div
                    className="h-full rounded-full bg-[var(--accent-primary)] transition-[width] duration-150"
                    style={{ width: `${Math.min(100, Math.max(0, ocrProgress.percent))}%` }}
                  />
                </div>
              </div>
            )}

            {ocrStatus && (
              <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
                {[
                  { name: "Detector (PP-OCRv5 Det)", ok: ocrStatus.detReady },
                  { name: "Recognizer (Latin / VI)", ok: ocrStatus.recReady },
                  { name: "Dictionary (VI + EN)", ok: ocrStatus.dictReady },
                ].map((m) => (
                  <div
                    key={m.name}
                    className="flex items-center justify-between rounded-xl border border-white/[0.08] bg-black/30 px-3 py-2.5 text-xs"
                  >
                    <span className="text-white/85">{m.name}</span>
                    <span
                      className={`inline-flex items-center gap-1 font-medium ${
                        m.ok ? "text-emerald-400" : "text-amber-300"
                      }`}
                    >
                      {m.ok ? (
                        <CheckCircle2 className="h-3.5 w-3.5" />
                      ) : (
                        <AlertTriangle className="h-3.5 w-3.5" />
                      )}
                      {m.ok
                        ? t("settings.ocrModels.statusReady")
                        : t("settings.ocrModels.statusMissing")}
                    </span>
                  </div>
                ))}
              </div>
            )}

            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 border-t border-white/[0.07] pt-4">
              <div className="space-y-1.5">
                <span className="block text-xs text-[var(--text-secondary)]">
                  {t("settings.ocrModels.engineLabel")}
                </span>
                <LiquidSelect
                  value={draft.ocr.engine}
                  onChange={(engine) =>
                    void commit({ ...draft, ocr: { ...draft.ocr, engine } })
                  }
                  options={[
                    { value: "ppocr-onnx", label: "PP-OCRv5 ONNX (VI + EN Offline)" },
                    { value: "winrt", label: t("settings.ocrModels.winrtFallback") },
                  ]}
                  className="w-full"
                />
              </div>
              <div className="space-y-1.5">
                <span className="block text-xs text-[var(--text-secondary)]">
                  {t("settings.ocrModels.langLabel")}
                </span>
                <LiquidSelect
                  value={draft.ocr.language}
                  onChange={(language) =>
                    void commit({ ...draft, ocr: { ...draft.ocr, language } })
                  }
                  options={[
                    { value: "vi-en", label: "Tiếng Việt + English" },
                    { value: "en", label: "English" },
                  ]}
                  className="w-full"
                />
              </div>
            </div>

            <div className="space-y-2.5 border-t border-white/[0.07] pt-4">
              <div className="flex items-center justify-between rounded-xl border border-white/[0.06] bg-black/25 px-3.5 py-2.5 text-xs text-white/90">
                <span>{t("settings.ocrModels.autoCopyOcr")}</span>
                <LiquidToggle
                  size="sm"
                  checked={draft.ocr.autoCopy}
                  onChange={(autoCopy) =>
                    void commit({ ...draft, ocr: { ...draft.ocr, autoCopy } })
                  }
                />
              </div>
              <div className="flex items-center justify-between rounded-xl border border-white/[0.06] bg-black/25 px-3.5 py-2.5 text-xs text-white/90">
                <span>{t("settings.ocrModels.autoIndexOcr")}</span>
                <LiquidToggle
                  size="sm"
                  checked={draft.ocr.autoIndexCaptures}
                  onChange={(autoIndexCaptures) =>
                    void commit({ ...draft, ocr: { ...draft.ocr, autoIndexCaptures } })
                  }
                />
              </div>
              <div className="flex items-center justify-between rounded-xl border border-white/[0.06] bg-black/25 px-3.5 py-2.5 text-xs text-white/90">
                <span>{t("studio.ocrPanel.codeMode")}</span>
                <LiquidToggle
                  size="sm"
                  checked={draft.ocr.preserveCodeIndent}
                  onChange={(preserveCodeIndent) =>
                    void commit({ ...draft, ocr: { ...draft.ocr, preserveCodeIndent } })
                  }
                />
              </div>
            </div>
          </GlassPanel>
        )}

        {section === "recorder" && (
          <GlassPanel className="p-5 space-y-5">
            {/* Hardware Telemetry Card */}
            <div className="rounded-2xl border border-[var(--accent-primary)]/25 bg-[var(--accent-primary-bg)] p-4">
              <div className="flex items-center gap-2 text-xs font-semibold text-[var(--accent-primary-soft)]">
                <Cpu className="h-4 w-4" />
                {t("settings.recorderConfig.hardwareProbe")}
              </div>
              {hwProbe ? (
                <div className="mt-2 grid grid-cols-1 gap-1.5 font-mono-tabular text-[11px] text-white/85 sm:grid-cols-2">
                  <div>
                    {t("settings.recorderConfig.ffmpegStatus")}:{" "}
                    {hwProbe.ffmpegAvailable ? hwProbe.ffmpegVersion : "Not Found"}
                  </div>
                  <div>
                    DXGI ddagrab:{" "}
                    {hwProbe.ddagrabAvailable ? "Enabled (GPU)" : "Fallback GDI"}
                  </div>
                  <div className="sm:col-span-2">
                    {t("settings.recorderConfig.gpuEncoders")}:{" "}
                    {hwProbe.encoders.join(", ") || "libx264"} (Best: {hwProbe.recommendedEncoder})
                  </div>
                </div>
              ) : (
                <div className="mt-2 text-xs text-[var(--text-secondary)]">
                  {t("settings.components.checking")}
                </div>
              )}
            </div>

            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div className="space-y-1.5">
                <span className="block text-xs text-[var(--text-secondary)]">
                  {t("settings.recorderConfig.fps")}
                </span>
                <LiquidSelect
                  value={draft.recorder.fps}
                  onChange={(fps) =>
                    void commit({ ...draft, recorder: { ...draft.recorder, fps } })
                  }
                  options={[
                    { value: 30, label: "30 FPS" },
                    { value: 60, label: "60 FPS (Recommended)" },
                    { value: 120, label: "120 FPS (High-Refresh)" },
                  ]}
                  className="w-full"
                />
              </div>

              <div className="space-y-1.5">
                <span className="block text-xs text-[var(--text-secondary)]">
                  {t("settings.recorderConfig.encoder")}
                </span>
                <LiquidSelect
                  value={draft.recorder.encoder}
                  onChange={(encoder) =>
                    void commit({ ...draft, recorder: { ...draft.recorder, encoder } })
                  }
                  options={[
                    { value: "auto", label: `Auto (${hwProbe?.recommendedEncoder ?? "GPU"})` },
                    { value: "h264_nvenc", label: "NVIDIA H.264 NVENC" },
                    { value: "hevc_nvenc", label: "NVIDIA HEVC (H.265) NVENC" },
                    { value: "av1_nvenc", label: "NVIDIA AV1 NVENC" },
                    { value: "h264_qsv", label: "Intel QuickSync H.264" },
                    { value: "h264_amf", label: "AMD AMF H.264" },
                    { value: "libx264", label: "CPU x264 (Universal)" },
                  ]}
                  className="w-full"
                />
              </div>

              <div className="space-y-1.5">
                <span className="block text-xs text-[var(--text-secondary)]">
                  {t("settings.recorderConfig.format")}
                </span>
                <LiquidSelect
                  value={draft.recorder.format}
                  onChange={(format) =>
                    void commit({ ...draft, recorder: { ...draft.recorder, format } })
                  }
                  options={[
                    { value: "mp4", label: "MP4 (H.264 / AAC — Universal)" },
                    { value: "mkv", label: "MKV (Crash-Safe)" },
                    { value: "webm", label: "WebM (VP9 / Opus)" },
                  ]}
                  className="w-full"
                />
              </div>

              <div className="space-y-1.5">
                <span className="block text-xs text-[var(--text-secondary)]">
                  {t("settings.recorderConfig.micDevice")}
                </span>
                <LiquidSelect
                  value={draft.recorder.micDevice ?? ""}
                  onChange={(val) =>
                    void commit({
                      ...draft,
                      recorder: { ...draft.recorder, micDevice: val || null },
                    })
                  }
                  options={[
                    { value: "", label: "System Default Microphone" },
                    ...(hwProbe?.audioInputDevices ?? []).map((d) => ({
                      value: d,
                      label: d,
                    })),
                  ]}
                  className="w-full"
                />
              </div>

              <div className="space-y-1.5">
                <span className="block text-xs text-[var(--text-secondary)]">
                  {t("settings.recorderConfig.webcamShape")}
                </span>
                <LiquidSegmented
                  fullWidth
                  size="sm"
                  value={draft.recorder.webcamShape}
                  onChange={(webcamShape) =>
                    void commit({ ...draft, recorder: { ...draft.recorder, webcamShape } })
                  }
                  options={[
                    { value: "circle", label: "Circle" },
                    { value: "squircle", label: "Squircle" },
                    { value: "rounded", label: "16:9" },
                  ]}
                />
              </div>

              <div className="space-y-1.5">
                <div className="flex justify-between text-xs">
                  <span className="text-[var(--text-secondary)]">
                    {t("settings.recorderConfig.quality")}
                  </span>
                  <span className="font-mono-tabular text-[var(--accent-primary-soft)]">
                    CQ {draft.recorder.qualityCq}
                  </span>
                </div>
                <div className="pt-1">
                  <LiquidSlider
                    min={14}
                    max={30}
                    value={draft.recorder.qualityCq}
                    onChange={(qualityCq) =>
                      setDraft({
                        ...draft,
                        recorder: { ...draft.recorder, qualityCq },
                      })
                    }
                    onCommit={(qualityCq) =>
                      void commit({
                        ...draft,
                        recorder: { ...draft.recorder, qualityCq },
                      })
                    }
                  />
                </div>
              </div>
            </div>

            <div className="space-y-2.5 border-t border-white/[0.07] pt-4">
              {(
                [
                  ["captureSystemAudio", t("settings.recorderConfig.captureSystem")],
                  ["captureMicrophone", t("settings.recorderConfig.captureMic")],
                  ["showWebcam", t("settings.recorderConfig.showWebcam")],
                  ["hideHudFromCapture", t("settings.recorderConfig.hideHud")],
                  ["showClickEffects", t("settings.recorderConfig.showClick")],
                  ["showKeystrokes", t("settings.recorderConfig.showKeys")],
                ] as const
              ).map(([key, label]) => (
                <div
                  key={key}
                  className="flex items-center justify-between rounded-xl border border-white/[0.06] bg-black/25 px-3.5 py-2.5 text-xs text-white/90"
                >
                  <span>{label}</span>
                  <LiquidToggle
                    size="sm"
                    checked={Boolean(draft.recorder[key])}
                    onChange={(val) =>
                      void commit({
                        ...draft,
                        recorder: { ...draft.recorder, [key]: val },
                      })
                    }
                  />
                </div>
              ))}
            </div>
          </GlassPanel>
        )}

        {section === "components" && (
          <GlassPanel className="p-5 space-y-4">
            <div className="flex flex-wrap items-start justify-between gap-3 border-b border-white/[0.08] pb-4">
              <div>
                <h2 className="text-sm font-semibold text-white">
                  {t("settings.components.title")}
                </h2>
                <p className="mt-1 text-xs leading-relaxed text-[var(--text-secondary)]">
                  {t("settings.components.desc")}
                </p>
              </div>
              <GlassButton
                size="sm"
                variant="titanium"
                disabled={checkingSys}
                onClick={runSystemCheck}
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 ${checkingSys ? "animate-spin" : ""}`}
                />
                {checkingSys
                  ? t("settings.components.checking")
                  : t("settings.components.recheckBtn")}
              </GlassButton>
            </div>

            {/* 0. Application Auto-Updater Card */}
            <div className="rounded-xl border border-white/[0.08] bg-black/30 p-4 space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <Sparkles className="h-4 w-4 text-[var(--accent-primary-soft)]" />
                  <span className="text-xs font-semibold text-white">
                    {t("updater.cardTitle")}
                  </span>
                </div>
                <span
                  className={`inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 font-mono-tabular text-[11px] font-medium ${
                    availableUpdate?.available
                      ? "border border-[var(--accent-primary)]/40 bg-[var(--accent-primary-bg)] text-[var(--accent-primary-soft)]"
                      : "border border-emerald-400/30 bg-emerald-500/15 text-emerald-300"
                  }`}
                >
                  {availableUpdate?.available && availableUpdate.version
                    ? t("updater.newBadge", { version: availableUpdate.version })
                    : `v${appVersion}`}
                </span>
              </div>
              <p className="text-[11px] text-[var(--text-secondary)]">
                {t("updater.cardDesc")}
              </p>
              <div className="flex items-center justify-between rounded-lg border border-white/[0.06] bg-black/35 px-3 py-2 text-xs text-white/90">
                <span>{t("updater.autoCheckLabel")}</span>
                <LiquidToggle
                  size="sm"
                  checked={draft.autoCheckUpdates ?? true}
                  onChange={(val) =>
                    void commit({
                      ...draft,
                      autoCheckUpdates: val,
                    })
                  }
                />
              </div>
              <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
                <span className="font-mono-tabular text-[11px] text-white/55">
                  {t("updater.channelLabel")} • v{appVersion}
                </span>
                <div className="flex items-center gap-2">
                  {availableUpdate?.available && (
                    <GlassButton
                      size="sm"
                      variant="primary"
                      onClick={() => setUpdateModalOpen(true)}
                    >
                      <Download className="h-3.5 w-3.5" />
                      {t("updater.viewInstallBtn")}
                    </GlassButton>
                  )}
                  <GlassButton
                    size="sm"
                    variant={availableUpdate?.available ? "ghost" : "titanium"}
                    disabled={checkingUpdate}
                    onClick={() => void checkForUpdates(true)}
                  >
                    <RefreshCw
                      className={`h-3.5 w-3.5 ${checkingUpdate ? "animate-spin" : ""}`}
                    />
                    {checkingUpdate
                      ? t("updater.checkingBtn")
                      : t("updater.checkNowBtn")}
                  </GlassButton>
                </div>
              </div>
            </div>

            {!sysReport ? (
              <div className="flex items-center gap-2 py-8 text-xs text-[var(--text-secondary)]">
                <RefreshCw className="h-4 w-4 animate-spin text-[var(--accent-primary-soft)]" />
                {t("settings.components.checking")}
              </div>
            ) : (
              <div className="space-y-3">
                {/* 1. DX12 / Vulkan GPU Compositor Card */}
                <div className="rounded-xl border border-white/[0.08] bg-black/30 p-4 space-y-2.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-2">
                      <Cpu className="h-4 w-4 text-[var(--accent-primary-soft)]" />
                      <span className="text-xs font-semibold text-white">
                        {t("settings.components.gpuTitle")}
                      </span>
                    </div>
                    <span
                      className={`inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-[11px] font-medium ${
                        sysReport.dx12RuntimeReady
                          ? "bg-emerald-500/15 text-emerald-300 border border-emerald-400/30"
                          : "bg-amber-500/15 text-amber-300 border border-amber-400/30"
                      }`}
                    >
                      {sysReport.dx12RuntimeReady ? (
                        <CheckCircle2 className="h-3.5 w-3.5" />
                      ) : (
                        <AlertTriangle className="h-3.5 w-3.5" />
                      )}
                      {sysReport.dx12RuntimeReady
                        ? t("settings.components.ready")
                        : t("settings.components.missing")}
                    </span>
                  </div>
                  <p className="text-[11px] text-[var(--text-secondary)]">
                    {t("settings.components.gpuDesc")}
                  </p>
                  <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-black/35 px-3 py-2 font-mono-tabular text-[11px] text-white/85">
                    <div>
                      GPU: <span className="text-white">{sysReport.gpu.adapterName}</span>{" "}
                      • Backend:{" "}
                      <span className="text-[var(--accent-titanium)]">
                        {sysReport.gpu.backend} ({sysReport.gpu.deviceType})
                      </span>
                      {sysReport.gpu.driverInfo && (
                        <span className="text-white/50"> • {sysReport.gpu.driverInfo}</span>
                      )}
                    </div>
                    {!sysReport.dx12RuntimeReady && (
                      <GlassButton
                        size="sm"
                        onClick={() =>
                          openUrl(
                            "https://www.microsoft.com/en-us/download/details.aspx?id=35"
                          ).catch(() => {})
                        }
                      >
                        <ExternalLink className="h-3 w-3" />
                        {t("settings.components.gpuDriverBtn")}
                      </GlassButton>
                    )}
                  </div>
                </div>

                {/* 2. FFmpeg Video Engine Card */}
                <div className="rounded-xl border border-white/[0.08] bg-black/30 p-4 space-y-2.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-2">
                      <Video className="h-4 w-4 text-[var(--accent-titanium)]" />
                      <span className="text-xs font-semibold text-white">
                        {t("settings.components.ffmpegTitle")}
                      </span>
                    </div>
                    <span
                      className={`inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-[11px] font-medium ${
                        sysReport.ffmpegAvailable
                          ? "bg-emerald-500/15 text-emerald-300 border border-emerald-400/30"
                          : "bg-rose-500/15 text-rose-300 border border-rose-400/30"
                      }`}
                    >
                      {sysReport.ffmpegAvailable ? (
                        <CheckCircle2 className="h-3.5 w-3.5" />
                      ) : (
                        <AlertTriangle className="h-3.5 w-3.5" />
                      )}
                      {sysReport.ffmpegAvailable
                        ? t("settings.components.ready")
                        : t("settings.components.missing")}
                    </span>
                  </div>
                  <p className="text-[11px] text-[var(--text-secondary)]">
                    {t("settings.components.ffmpegDesc")}
                  </p>
                  <div className="rounded-lg bg-black/35 px-3 py-2 font-mono-tabular text-[11px] text-white/85 space-y-1">
                    <div>
                      Version:{" "}
                      <span className="text-white">
                        {sysReport.ffmpegAvailable ? sysReport.ffmpegVersion : "Not installed"}
                      </span>
                      {sysReport.ffmpegPath && (
                        <span className="text-white/50"> ({sysReport.ffmpegPath})</span>
                      )}
                    </div>
                    <div>
                      Encoders:{" "}
                      <span className="text-[var(--accent-titanium)]">
                        {sysReport.encoders.join(", ") || "—"}
                      </span>
                    </div>
                  </div>

                  {downloadingFfmpeg && ffmpegProgress && (
                    <div className="space-y-1">
                      <div className="flex justify-between text-[11px] text-[var(--accent-titanium)]">
                        <span>{ffmpegProgress.message}</span>
                        <span className="font-mono-tabular">
                          {Math.round(ffmpegProgress.percent)}%
                        </span>
                      </div>
                      <div className="h-2 w-full overflow-hidden rounded-full border border-white/10 bg-black/50">
                        <div
                          className="h-full rounded-full bg-gradient-to-r from-[var(--accent-secondary)] to-[var(--accent-primary)] shadow-[0_0_12px_var(--accent-primary-glow)] transition-[width] duration-150"
                          style={{ width: `${Math.max(4, ffmpegProgress.percent)}%` }}
                        />
                      </div>
                    </div>
                  )}

                  <div className="flex flex-wrap items-center gap-2 pt-1">
                    <GlassButton
                      size="sm"
                      variant={sysReport.ffmpegAvailable ? "ghost" : "primary"}
                      disabled={downloadingFfmpeg}
                      onClick={handleDownloadFfmpeg}
                    >
                      {downloadingFfmpeg ? (
                        <RefreshCw className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Download className="h-3.5 w-3.5" />
                      )}
                      {sysReport.ffmpegAvailable
                        ? t("settings.components.ffmpegRedownloadBtn")
                        : t("settings.components.ffmpegDownloadBtn")}
                    </GlassButton>
                    <GlassButton
                      size="sm"
                      disabled={downloadingFfmpeg}
                      onClick={handleImportFfmpeg}
                    >
                      <FolderOpen className="h-3.5 w-3.5" />
                      {t("settings.components.ffmpegImportBtn")}
                    </GlassButton>
                  </div>
                </div>

                {/* 3. MinCapture Virtual Camera DirectShow x64 Driver Card */}
                <div className="rounded-xl border border-white/[0.08] bg-black/30 p-4 space-y-2.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-2">
                      <ShieldCheck className="h-4 w-4 text-[var(--accent-primary-soft)]" />
                      <span className="text-xs font-semibold text-white">
                        {t("settings.components.vcamTitle")}
                      </span>
                    </div>
                    <span
                      className={`inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-[11px] font-medium ${
                        sysReport.vcamRegistered
                          ? "bg-emerald-500/15 text-emerald-300 border border-emerald-400/30"
                          : "bg-amber-500/15 text-amber-300 border border-amber-400/30"
                      }`}
                    >
                      {sysReport.vcamRegistered ? (
                        <CheckCircle2 className="h-3.5 w-3.5" />
                      ) : (
                        <AlertTriangle className="h-3.5 w-3.5" />
                      )}
                      {sysReport.vcamRegistered
                        ? t("settings.components.ready")
                        : t("settings.components.missing")}
                    </span>
                  </div>
                  <p className="text-[11px] text-[var(--text-secondary)]">
                    {t("settings.components.vcamDesc")}
                  </p>
                  <div className="rounded-lg bg-black/35 px-3 py-2 font-mono-tabular text-[11px] text-white/85 space-y-1">
                    <div>
                      Device: <span className="text-white">MinCapture Virtual Camera</span> • NV12 / YUY2 / RGB32
                    </div>
                    <div className="truncate">
                      DLL:{" "}
                      <span className="text-[var(--accent-primary-soft)]">
                        {sysReport.vcamDllPath || "mincapture-vcam64.dll (Not Found)"}
                      </span>
                    </div>
                  </div>
                  <div className="flex flex-wrap items-center gap-2 pt-1">
                    <GlassButton
                      size="sm"
                      variant={sysReport.vcamRegistered ? "ghost" : "primary"}
                      disabled={busyVcam || !sysReport.vcamDllAvailable}
                      onClick={handleRegisterVcam}
                    >
                      {busyVcam ? (
                        <RefreshCw className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <ShieldCheck className="h-3.5 w-3.5" />
                      )}
                      {sysReport.vcamRegistered
                        ? t("settings.components.vcamReregisterBtn")
                        : t("settings.components.vcamRegisterBtn")}
                    </GlassButton>
                    {sysReport.vcamRegistered && (
                      <GlassButton
                        size="sm"
                        variant="danger"
                        disabled={busyVcam}
                        onClick={handleUnregisterVcam}
                      >
                        {t("settings.components.vcamUnregisterBtn")}
                      </GlassButton>
                    )}
                  </div>
                </div>

                {/* 4. Offline OCR Models Card */}
                <div className="rounded-xl border border-white/[0.08] bg-black/30 p-4 space-y-2.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-2">
                      <ScanText className="h-4 w-4 text-sky-300" />
                      <span className="text-xs font-semibold text-white">
                        {t("settings.components.ocrTitle")}
                      </span>
                    </div>
                    <span
                      className={`inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-[11px] font-medium ${
                        sysReport.ocrReady
                          ? "bg-emerald-500/15 text-emerald-300 border border-emerald-400/30"
                          : "bg-amber-500/15 text-amber-300 border border-amber-400/30"
                      }`}
                    >
                      {sysReport.ocrReady ? (
                        <CheckCircle2 className="h-3.5 w-3.5" />
                      ) : (
                        <AlertTriangle className="h-3.5 w-3.5" />
                      )}
                      {sysReport.ocrReady
                        ? t("settings.components.ready")
                        : t("settings.components.missing")}
                    </span>
                  </div>
                  <p className="text-[11px] text-[var(--text-secondary)]">
                    {t("settings.components.ocrDesc")}
                  </p>
                  <div className="flex flex-wrap items-center gap-2 pt-1">
                    <GlassButton
                      size="sm"
                      variant={sysReport.ocrReady ? "ghost" : "titanium"}
                      disabled={downloadingOcr}
                      onClick={handleDownloadModels}
                    >
                      {downloadingOcr ? (
                        <RefreshCw className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Download className="h-3.5 w-3.5" />
                      )}
                      {downloadingOcr
                        ? t("settings.ocrModels.downloading")
                        : t("settings.ocrModels.downloadBtn")}
                    </GlassButton>
                    <GlassButton size="sm" onClick={handleImportLocalModels}>
                      <FolderOpen className="h-3.5 w-3.5" />
                      Import .onnx
                    </GlassButton>
                  </div>
                </div>

                {/* 5. WGC / WASAPI / Webcam Devices Summary */}
                <div className="rounded-xl border border-white/[0.08] bg-black/30 p-4 space-y-2">
                  <div className="flex items-center gap-2">
                    <HardDrive className="h-4 w-4 text-emerald-300" />
                    <span className="text-xs font-semibold text-white">
                      {t("settings.components.devicesTitle")}
                    </span>
                  </div>
                  <p className="text-[11px] text-[var(--text-secondary)]">
                    {t("settings.components.devicesDesc")}
                  </p>
                  <div className="grid grid-cols-2 gap-2 pt-1 font-mono-tabular text-[11px] sm:grid-cols-4">
                    <div className="rounded-lg bg-black/35 px-3 py-2 text-white">
                      Displays: <span className="text-emerald-300">{sysReport.monitorsCount}</span>
                    </div>
                    <div className="rounded-lg bg-black/35 px-3 py-2 text-white">
                      Webcams: <span className="text-sky-300">{sysReport.webcamsCount}</span>
                    </div>
                    <div className="rounded-xl border border-white/[0.06] bg-black/35 px-3 py-2 text-white">
                      Audio Out:{" "}
                      <span className="text-[var(--accent-primary-soft)]">{sysReport.audioOutputsCount}</span>
                    </div>
                    <div className="rounded-lg bg-black/35 px-3 py-2 text-white">
                      Mics:{" "}
                      <span className="text-[var(--accent-titanium)]">
                        {sysReport.audioInputsCount}
                      </span>
                    </div>
                  </div>
                </div>
              </div>
            )}
          </GlassPanel>
        )}
      </div>
    </div>
  );
}
