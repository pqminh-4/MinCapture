import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { useTranslation } from "react-i18next";
import {
  Monitor,
  AppWindow,
  Camera,
  Image as ImageIcon,
  Type,
  Palette,
  Film,
  X,
  FolderOpen,
  RefreshCw,
} from "lucide-react";
import { GlassButton } from "../../components/obsidian/GlassPrimitives";
import {
  LiquidSelect,
  LiquidSlider,
  LiquidToggle,
} from "../../components/obsidian/LiquidControls";
import type {
  BroadcastDeviceInventory,
  SceneSource,
  SourceKind,
} from "../../lib/broadcast-types";

interface AddSourceModalProps {
  canvasWidth: number;
  canvasHeight: number;
  devices: BroadcastDeviceInventory | null;
  editingSource?: SceneSource | null;
  onRefreshDevices?: () => void;
  onAdd: (source: SceneSource) => void;
  onSave?: (sourceId: string, partial: Partial<SceneSource>) => void;
  onClose: () => void;
}

type KindTab = "display" | "window" | "webcam" | "image" | "text" | "color" | "media";

export function AddSourceModal({
  canvasWidth,
  canvasHeight,
  devices,
  editingSource = null,
  onRefreshDevices,
  onAdd,
  onSave,
  onClose,
}: AddSourceModalProps) {
  const { t } = useTranslation();
  const isEditing = editingSource !== null;
  const initKind = editingSource?.kind;

  const [tab, setTab] = useState<KindTab>(initKind?.type ?? "display");
  const [name, setName] = useState(editingSource?.name ?? "");

  const [monitorIdx, setMonitorIdx] = useState(
    initKind?.type === "display" ? initKind.monitor_index : 0
  );
  const [captureCursor, setCaptureCursor] = useState(
    initKind?.type === "display" || initKind?.type === "window"
      ? initKind.capture_cursor
      : true
  );
  const [selectedHwnd, setSelectedHwnd] = useState<number>(
    initKind?.type === "window" ? initKind.hwnd : devices?.windows[0]?.hwnd ?? 0
  );
  const [webcamIdx, setWebcamIdx] = useState<number>(
    initKind?.type === "webcam" ? initKind.device_index : devices?.webcams[0]?.index ?? 0
  );
  const [filePath, setFilePath] = useState(
    initKind?.type === "image" || initKind?.type === "media" ? initKind.file_path : ""
  );
  const [textContent, setTextContent] = useState(
    initKind?.type === "text" ? initKind.content : "MinCapture Live • {TIME}"
  );
  const [textSize, setTextSize] = useState(
    initKind?.type === "text" ? Math.round(initKind.font_size) : 44
  );
  const [textColor, setTextColor] = useState(
    initKind?.type === "text" ? initKind.color : "#F4F6FB"
  );
  const [textBgColor, setTextBgColor] = useState(
    initKind?.type === "text" ? initKind.bg_color : "#0A0C14"
  );
  const [textBgOpacity, setTextBgOpacity] = useState(
    initKind?.type === "text" ? initKind.bg_opacity : 0.72
  );
  const [textBold, setTextBold] = useState(
    initKind?.type === "text" ? initKind.bold : true
  );
  const [colorA, setColorA] = useState(
    initKind?.type === "color" ? initKind.color_a : "#0B0D17"
  );
  const [colorB, setColorB] = useState(
    initKind?.type === "color" ? initKind.color_b : "#2E1065"
  );
  const [gradientAngle, setGradientAngle] = useState(
    initKind?.type === "color" ? Math.round(initKind.gradient_angle) : 135
  );
  const [mediaLoop, setMediaLoop] = useState(
    initKind?.type === "media" ? initKind.looping : true
  );

  // Transform fields (editable in Edit mode)
  const [posX, setPosX] = useState(Math.round(editingSource?.transform.x ?? 0));
  const [posY, setPosY] = useState(Math.round(editingSource?.transform.y ?? 0));
  const [widthPx, setWidthPx] = useState(
    Math.round(editingSource?.transform.width ?? canvasWidth)
  );
  const [heightPx, setHeightPx] = useState(
    Math.round(editingSource?.transform.height ?? canvasHeight)
  );
  const [rotationDeg, setRotationDeg] = useState(
    Math.round(editingSource?.transform.rotationDeg ?? 0)
  );
  const [flipH, setFlipH] = useState(editingSource?.transform.flipH ?? false);
  const [flipV, setFlipV] = useState(editingSource?.transform.flipV ?? false);

  // Refresh open windows/webcams when modal opens
  useEffect(() => {
    onRefreshDevices?.();
  }, []);

  const tabs: { id: KindTab; label: string; icon: typeof Monitor }[] = [
    { id: "display", label: "Display Capture", icon: Monitor },
    { id: "window", label: "Window Capture (WGC)", icon: AppWindow },
    { id: "webcam", label: "Webcam / Video", icon: Camera },
    { id: "image", label: "Image / Logo", icon: ImageIcon },
    { id: "text", label: "Text / Clock", icon: Type },
    { id: "color", label: "Obsidian Gradient", icon: Palette },
    { id: "media", label: "Media (MP4/GIF)", icon: Film },
  ];

  const pickFile = async (extensions: string[]) => {
    const res = await open({
      filters: [{ name: "Media", extensions }],
    });
    if (typeof res === "string") setFilePath(res);
  };

  const missingRequiredFile =
    (tab === "image" || tab === "media") && !filePath.trim();

  const handleSubmit = () => {
    if (missingRequiredFile) return;

    let kind: SourceKind;
    let defaultName = "Source";
    let transform = {
      x: 0,
      y: 0,
      width: canvasWidth,
      height: canvasHeight,
      rotationDeg: 0,
      cropLeft: 0,
      cropTop: 0,
      cropRight: 0,
      cropBottom: 0,
      flipH: false,
      flipV: false,
    };
    let cornerRadius = 0;
    let borderWidth = 0;

    if (tab === "display") {
      const mon = devices?.monitors[monitorIdx];
      kind = {
        type: "display",
        monitor_id: mon?.id ?? null,
        monitor_index: monitorIdx,
        capture_cursor: captureCursor,
      };
      defaultName = `Display ${monitorIdx + 1}${mon?.is_primary ? " (Primary)" : ""}`;
    } else if (tab === "window") {
      const win =
        devices?.windows.find((w) => w.hwnd === selectedHwnd) ??
        devices?.windows[0];
      const fallbackTitle =
        initKind?.type === "window" && initKind.hwnd === selectedHwnd
          ? initKind.title
          : "Window";
      const fallbackProc =
        initKind?.type === "window" && initKind.hwnd === selectedHwnd
          ? initKind.process_name
          : "";
      kind = {
        type: "window",
        hwnd: win?.hwnd ?? selectedHwnd ?? 0,
        title: win?.title ?? fallbackTitle,
        process_name: win?.process_name ?? fallbackProc,
        capture_cursor: captureCursor,
      };
      defaultName = win
        ? `${win.process_name || "App"} — ${win.title.slice(0, 22)}`
        : fallbackTitle;
    } else if (tab === "webcam") {
      const cam =
        devices?.webcams.find((c) => c.index === webcamIdx) ?? devices?.webcams[0];
      kind = {
        type: "webcam",
        device_index: cam?.index ?? webcamIdx,
        device_name: cam?.name ?? `Webcam ${webcamIdx}`,
      };
      defaultName = cam?.name ?? "Webcam";
      const w = Math.round(canvasWidth * 0.24);
      const h = Math.round((w * 9) / 16);
      transform = {
        ...transform,
        x: canvasWidth - w - 36,
        y: canvasHeight - h - 36,
        width: w,
        height: h,
        flipH: true,
      };
      cornerRadius = 22;
      borderWidth = 3;
    } else if (tab === "image") {
      kind = { type: "image", file_path: filePath.trim() };
      defaultName = filePath.split(/[\\/]/).pop() || "Image";
      transform = { ...transform, x: 40, y: 40, width: 320, height: 180 };
    } else if (tab === "text") {
      kind = {
        type: "text",
        content: textContent || "MinCapture",
        font_size: textSize,
        color: textColor,
        bg_color: textBgColor,
        bg_opacity: textBgOpacity,
        bold: textBold,
      };
      defaultName = `Text: ${textContent.slice(0, 18)}`;
      transform = { ...transform, x: 48, y: 48, width: 580, height: 84 };
      cornerRadius = 14;
      borderWidth = 1.5;
    } else if (tab === "color") {
      kind = {
        type: "color",
        color_a: colorA,
        color_b: colorB,
        gradient_angle: gradientAngle,
      };
      defaultName = "Obsidian Gradient";
    } else {
      kind = { type: "media", file_path: filePath.trim(), looping: mediaLoop };
      defaultName = filePath.split(/[\\/]/).pop() || "Media";
    }

    if (isEditing && editingSource && onSave) {
      onSave(editingSource.id, {
        name: name.trim() || defaultName,
        kind,
        transform: {
          ...editingSource.transform,
          x: Number.isFinite(posX) ? posX : 0,
          y: Number.isFinite(posY) ? posY : 0,
          width: Math.max(48, Number.isFinite(widthPx) ? widthPx : 480),
          height: Math.max(36, Number.isFinite(heightPx) ? heightPx : 270),
          rotationDeg: Number.isFinite(rotationDeg)
            ? Math.max(-180, Math.min(180, rotationDeg))
            : 0,
          flipH,
          flipV,
        },
      });
      onClose();
      return;
    }

    onAdd({
      id: crypto.randomUUID(),
      name: name.trim() || defaultName,
      kind,
      visible: true,
      locked: false,
      transform,
      filters: {
        opacity: 1,
        cornerRadius,
        borderWidth,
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
    });
    onClose();
  };

  const hasCurrentHwndInList = (devices?.windows ?? []).some(
    (w) => w.hwnd === selectedHwnd
  );

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 backdrop-blur-md p-6"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="obsidian-elevated flex w-full max-w-2xl max-h-[88vh] overflow-hidden rounded-2xl"
      >
        {/* Left Source Type Selector */}
        <div className="w-52 shrink-0 border-r border-white/[0.08] bg-black/35 p-3 space-y-1">
          <div className="px-2 pb-2 text-xs font-semibold uppercase tracking-wider text-[var(--text-muted)]">
            {isEditing ? t("broadcast.sourceProperties") : t("broadcast.addSource")}
          </div>
          {tabs.map((item) => {
            const Icon = item.icon;
            return (
              <button
                key={item.id}
                onClick={() => setTab(item.id)}
                className={`flex w-full items-center gap-2 rounded-xl px-2.5 py-2 text-xs font-medium transition cursor-pointer ${
                  tab === item.id
                    ? "bg-[var(--accent-primary-bg)] text-white border border-[var(--accent-primary)]/40"
                    : "text-[var(--text-secondary)] hover:bg-white/[0.06] hover:text-white border border-transparent"
                }`}
              >
                <Icon className="h-3.5 w-3.5 text-[var(--accent-primary-soft)]" />
                <span className="truncate">{item.label}</span>
              </button>
            );
          })}
        </div>

        {/* Right Configuration Form */}
        <div className="flex flex-1 flex-col justify-between overflow-y-auto p-5 space-y-4">
          <div className="space-y-4">
            <div className="flex items-center justify-between">
              <h3 className="text-sm font-semibold text-white">
                {tabs.find((x) => x.id === tab)?.label}
              </h3>
              <div className="flex items-center gap-1">
                {onRefreshDevices && (
                  <button
                    type="button"
                    onClick={onRefreshDevices}
                    title="Refresh Displays / Windows / Webcams"
                    className="rounded-lg p-1 text-[var(--text-muted)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                  </button>
                )}
                <button
                  onClick={onClose}
                  className="rounded-lg p-1 text-[var(--text-muted)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
                >
                  <X className="h-4 w-4" />
                </button>
              </div>
            </div>

            <label className="block space-y-1 text-xs">
              <span className="text-[var(--text-secondary)]">Source Name</span>
              <input
                type="text"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="Auto-named..."
                className="liquid-input w-full rounded-xl px-3 py-2 text-xs"
              />
            </label>

            {tab === "display" && (
              <div className="space-y-3">
                <div className="space-y-1 text-xs">
                  <span className="block text-[var(--text-secondary)]">Target Display</span>
                  <LiquidSelect
                    value={monitorIdx}
                    onChange={setMonitorIdx}
                    options={(devices?.monitors ?? []).map((m, idx) => ({
                      value: idx,
                      label: `Display ${idx + 1} (${m.width}×${m.height})${m.is_primary ? " ★ Primary" : ""}`,
                    }))}
                    className="w-full"
                  />
                </div>
                <div className="flex items-center justify-between rounded-xl border border-white/[0.08] bg-black/30 px-3 py-2 text-xs text-white/90">
                  <span>Capture Mouse Cursor</span>
                  <LiquidToggle size="sm" checked={captureCursor} onChange={setCaptureCursor} />
                </div>
              </div>
            )}

            {tab === "window" && (
              <div className="space-y-3">
                <div className="space-y-1 text-xs">
                  <span className="block text-[var(--text-secondary)]">
                    Target Application Window (WGC — ignores overlapping windows)
                  </span>
                  <LiquidSelect
                    value={selectedHwnd}
                    onChange={setSelectedHwnd}
                    options={[
                      ...(!hasCurrentHwndInList &&
                      initKind?.type === "window" &&
                      selectedHwnd !== 0
                        ? [{ value: selectedHwnd, label: `[Current] ${initKind.title.slice(0, 60)}` }]
                        : []),
                      ...(devices?.windows ?? []).map((w) => ({
                        value: w.hwnd,
                        label: `[${w.process_name || "App"}] ${w.title.slice(0, 56)} (${w.width}×${w.height})`,
                      })),
                    ]}
                    className="w-full"
                  />
                </div>
                <div className="flex items-center justify-between rounded-xl border border-white/[0.08] bg-black/30 px-3 py-2 text-xs text-white/90">
                  <span>Capture Mouse Cursor</span>
                  <LiquidToggle size="sm" checked={captureCursor} onChange={setCaptureCursor} />
                </div>
              </div>
            )}

            {tab === "webcam" && (
              <div className="space-y-1 text-xs">
                <span className="block text-[var(--text-secondary)]">
                  Video Capture Device (DirectShow / Media Foundation)
                </span>
                <LiquidSelect
                  value={webcamIdx}
                  onChange={setWebcamIdx}
                  options={
                    (devices?.webcams ?? []).length === 0
                      ? [{ value: 0, label: "Default Camera (Index 0)" }]
                      : devices!.webcams.map((c) => ({ value: c.index, label: c.name }))
                  }
                  className="w-full"
                />
              </div>
            )}

            {(tab === "image" || tab === "media") && (
              <div className="space-y-3">
                <div className="flex gap-2">
                  <input
                    readOnly
                    value={filePath}
                    placeholder={
                      tab === "image"
                        ? "Select PNG / WebP / JPG..."
                        : "Select MP4 / WebM / GIF (audio auto-mixed into Track 1)..."
                    }
                    className="liquid-input font-mono-tabular flex-1 rounded-xl px-3 py-2 text-xs text-white/85"
                  />
                  <GlassButton
                    onClick={() =>
                      pickFile(
                        tab === "image"
                          ? ["png", "jpg", "jpeg", "webp", "bmp"]
                          : ["mp4", "webm", "mkv", "gif", "mov"]
                      )
                    }
                  >
                    <FolderOpen className="h-3.5 w-3.5" />
                    {t("settings.browse")}
                  </GlassButton>
                </div>
                {tab === "media" && (
                  <div className="flex items-center justify-between rounded-xl border border-white/[0.08] bg-black/30 px-3 py-2 text-xs text-white/90">
                    <span>Loop Playback (with audio mixing)</span>
                    <LiquidToggle size="sm" checked={mediaLoop} onChange={setMediaLoop} />
                  </div>
                )}
              </div>
            )}

            {tab === "text" && (
              <div className="space-y-3">
                <label className="block space-y-1 text-xs">
                  <span className="text-[var(--text-secondary)]">
                    Text Content (multiline + Vietnamese + live tokens {"{TIME}"} / {"{REC_TIMER}"})
                  </span>
                  <textarea
                    rows={2}
                    value={textContent}
                    onChange={(e) => setTextContent(e.target.value)}
                    className="liquid-input w-full rounded-xl px-3 py-2 text-xs resize-none"
                  />
                </label>
                <div className="grid grid-cols-2 gap-3">
                  <div className="space-y-1 text-xs">
                    <div className="flex justify-between text-[11px]">
                      <span className="text-[var(--text-secondary)]">Font Size</span>
                      <span className="font-mono-tabular text-white">{textSize}px</span>
                    </div>
                    <LiquidSlider
                      size="sm"
                      min={18}
                      max={96}
                      value={textSize}
                      onChange={setTextSize}
                    />
                  </div>
                  <div className="space-y-1 text-xs">
                    <div className="flex justify-between text-[11px]">
                      <span className="text-[var(--text-secondary)]">Bg Opacity</span>
                      <span className="font-mono-tabular text-white">
                        {Math.round(textBgOpacity * 100)}%
                      </span>
                    </div>
                    <LiquidSlider
                      size="sm"
                      min={0}
                      max={1}
                      step={0.05}
                      value={textBgOpacity}
                      onChange={setTextBgOpacity}
                    />
                  </div>
                </div>
                <div className="grid grid-cols-3 items-end gap-3">
                  <label className="space-y-1 text-xs">
                    <span className="text-[var(--text-secondary)]">Text Color</span>
                    <input
                      type="color"
                      value={textColor}
                      onChange={(e) => setTextColor(e.target.value)}
                      className="h-8 w-full rounded-lg border border-white/15 bg-transparent cursor-pointer"
                    />
                  </label>
                  <label className="space-y-1 text-xs">
                    <span className="text-[var(--text-secondary)]">Bg Color</span>
                    <input
                      type="color"
                      value={textBgColor}
                      onChange={(e) => setTextBgColor(e.target.value)}
                      className="h-8 w-full rounded-lg border border-white/15 bg-transparent cursor-pointer"
                    />
                  </label>
                  <div className="flex h-8 items-center justify-between rounded-xl border border-white/[0.08] bg-black/30 px-2.5 text-xs text-white/90">
                    <span>Bold</span>
                    <LiquidToggle size="sm" checked={textBold} onChange={setTextBold} />
                  </div>
                </div>
              </div>
            )}

            {tab === "color" && (
              <div className="space-y-3 text-xs">
                <div className="grid grid-cols-2 gap-3">
                  <label className="space-y-1">
                    <span className="text-[var(--text-secondary)]">Start Color</span>
                    <input
                      type="color"
                      value={colorA}
                      onChange={(e) => setColorA(e.target.value)}
                      className="h-9 w-full rounded-lg border border-white/15 bg-transparent cursor-pointer"
                    />
                  </label>
                  <label className="space-y-1">
                    <span className="text-[var(--text-secondary)]">End Color</span>
                    <input
                      type="color"
                      value={colorB}
                      onChange={(e) => setColorB(e.target.value)}
                      className="h-9 w-full rounded-lg border border-white/15 bg-transparent cursor-pointer"
                    />
                  </label>
                </div>
                <div className="space-y-1">
                  <div className="flex justify-between">
                    <span className="text-[var(--text-secondary)]">Gradient Angle</span>
                    <span className="font-mono-tabular text-white">{gradientAngle}°</span>
                  </div>
                  <LiquidSlider
                    size="sm"
                    min={0}
                    max={360}
                    value={gradientAngle}
                    onChange={setGradientAngle}
                  />
                </div>
              </div>
            )}

            {/* Quick Transform Position/Size/Rotation/Flip Controls when Editing */}
            {isEditing && (
              <div className="rounded-xl border border-white/[0.08] bg-black/25 p-3 space-y-2.5">
                <div className="text-[11px] font-semibold text-[var(--accent-primary-soft)]">
                  Transform, Rotation & Flip
                </div>
                <div className="grid grid-cols-5 gap-2 text-[11px]">
                  <label className="space-y-0.5">
                    <span className="text-[var(--text-muted)]">X</span>
                    <input
                      type="number"
                      value={posX}
                      onChange={(e) => setPosX(Number(e.target.value))}
                      className="liquid-input font-mono-tabular w-full rounded-lg px-2 py-1"
                    />
                  </label>
                  <label className="space-y-0.5">
                    <span className="text-[var(--text-muted)]">Y</span>
                    <input
                      type="number"
                      value={posY}
                      onChange={(e) => setPosY(Number(e.target.value))}
                      className="liquid-input font-mono-tabular w-full rounded-lg px-2 py-1"
                    />
                  </label>
                  <label className="space-y-0.5">
                    <span className="text-[var(--text-muted)]">Width</span>
                    <input
                      type="number"
                      min={48}
                      value={widthPx}
                      onChange={(e) => setWidthPx(Number(e.target.value))}
                      className="liquid-input font-mono-tabular w-full rounded-lg px-2 py-1"
                    />
                  </label>
                  <label className="space-y-0.5">
                    <span className="text-[var(--text-muted)]">Height</span>
                    <input
                      type="number"
                      min={36}
                      value={heightPx}
                      onChange={(e) => setHeightPx(Number(e.target.value))}
                      className="liquid-input font-mono-tabular w-full rounded-lg px-2 py-1"
                    />
                  </label>
                  <label className="space-y-0.5">
                    <span className="text-[var(--text-muted)]">Rot (°)</span>
                    <input
                      type="number"
                      min={-180}
                      max={180}
                      value={rotationDeg}
                      onChange={(e) => setRotationDeg(Number(e.target.value))}
                      className="liquid-input font-mono-tabular w-full rounded-lg px-2 py-1"
                    />
                  </label>
                </div>
                <div className="flex items-center gap-4 text-xs text-white/85">
                  <div className="flex items-center gap-2">
                    <LiquidToggle size="sm" checked={flipH} onChange={setFlipH} />
                    <span>Flip Horizontal</span>
                  </div>
                  <div className="flex items-center gap-2">
                    <LiquidToggle size="sm" checked={flipV} onChange={setFlipV} />
                    <span>Flip Vertical</span>
                  </div>
                </div>
              </div>
            )}
          </div>

          <div className="flex items-center justify-end gap-2 border-t border-white/[0.08] pt-3">
            <GlassButton variant="ghost" onClick={onClose}>
              {t("overlay.cancel")}
            </GlassButton>
            <GlassButton
              variant="primary"
              disabled={missingRequiredFile}
              onClick={handleSubmit}
            >
              {isEditing ? t("broadcast.saveChanges") : t("broadcast.addSource")}
            </GlassButton>
          </div>
        </div>
      </div>
    </div>
  );
}
