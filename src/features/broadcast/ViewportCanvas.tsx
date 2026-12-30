import { useCallback, useEffect, useRef, useState } from "react";
import { isTauriRuntime, safeListen } from "../../lib/tauri-runtime";
import {
  ArrowRightLeft,
  Maximize2,
  Crosshair,
  RotateCcw,
  Sliders,
  Trash2,
  Pencil,
  AlertTriangle,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "../../lib/tauri-api";
import { getEditableScene, useBroadcastStore } from "../../stores/useBroadcastStore";
import { GlassButton } from "../../components/obsidian/GlassPrimitives";
import { LiquidSlider } from "../../components/obsidian/LiquidControls";
import type { BroadcastProject, SceneSource, SourceTransform } from "../../lib/broadcast-types";

interface FrameTickPayload {
  seq: number;
  hasPreview: boolean;
}

interface ViewportCanvasProps {
  project: BroadcastProject;
  gpuError?: string | null;
  onOpenEdit: (sourceId: string) => void;
  onOpenFilters: (sourceId: string) => void;
}

type DragKind =
  | "none"
  | "move"
  | "nw"
  | "ne"
  | "se"
  | "sw"
  | "crop-l"
  | "crop-r"
  | "crop-t"
  | "crop-b";

function LiveFeedPane({
  target,
  canvasWidth,
  canvasHeight,
  badge,
  badgeTone,
  editable,
  gpuError,
  sources,
  selectedSourceId,
  onSelectSource,
  onTransformChange,
  onContextAction,
}: {
  target: "program" | "preview";
  canvasWidth: number;
  canvasHeight: number;
  badge: string;
  badgeTone: "crimson" | "violet";
  editable: boolean;
  gpuError?: string | null;
  sources: SceneSource[];
  selectedSourceId: string | null;
  onSelectSource: (id: string | null) => void;
  onTransformChange: (sourceId: string, next: SourceTransform) => void;
  onContextAction: (
    sourceId: string,
    action: "edit" | "fit" | "center" | "reset" | "filters" | "delete"
  ) => void;
}) {
  const { t } = useTranslation();
  const stageRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const hasFrameRef = useRef(false);
  const [hasFrame, setHasFrame] = useState(false);
  const [snapGuides, setSnapGuides] = useState<{ x: number | null; y: number | null }>({
    x: null,
    y: null,
  });
  const [contextMenu, setContextMenu] = useState<{
    x: number;
    y: number;
    sourceId: string;
  } | null>(null);

  const dragRef = useRef<{
    kind: DragKind;
    sourceId: string;
    startX: number;
    startY: number;
    orig: SourceTransform;
  } | null>(null);

  // Zero-JPEG VSync-paced binary IPC frame pull:
  // Fetches `[w: u32, h: u32, seq: u32][RGBA8]` directly via Tauri v2 IPC Response and paints
  // straight into <canvas> via ImageData without HTTP image churn or CPU JPEG encode/decode.
  useEffect(() => {
    if (!isTauriRuntime()) return;

    let disposed = false;
    let inFlight = false;
    let latestSeq = 0;
    let lastFetchedSeq = 0;
    let lastDrawnSeq = 0;
    let rafId: number | null = null;
    let pendingPacket: ArrayBuffer | null = null;

    const paintBuffer = (buf: ArrayBuffer) => {
      if (disposed || buf.byteLength < 12) return;
      const view = new DataView(buf);
      const w = view.getUint32(0, true);
      const h = view.getUint32(4, true);
      const seq = view.getUint32(8, true);
      const expected = 12 + w * h * 4;
      if (w === 0 || h === 0 || buf.byteLength < expected) return;

      const canvas = canvasRef.current;
      if (!canvas) return;
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      const ctx = canvas.getContext("2d", { alpha: false });
      if (!ctx) return;

      const pixels = new Uint8ClampedArray(buf, 12, w * h * 4);
      ctx.putImageData(new ImageData(pixels, w, h), 0, 0);
      if (seq > lastDrawnSeq) {
        lastDrawnSeq = seq;
      }
      if (!hasFrameRef.current) {
        hasFrameRef.current = true;
        setHasFrame(true);
      }
    };

    const schedulePaint = (buf: ArrayBuffer) => {
      pendingPacket = buf;
      if (rafId !== null) return;
      rafId = window.requestAnimationFrame(() => {
        rafId = null;
        const nextBuf = pendingPacket;
        pendingPacket = null;
        if (nextBuf) paintBuffer(nextBuf);
      });
    };

    const pullNext = async () => {
      if (disposed || inFlight || document.hidden) return;
      inFlight = true;
      try {
        // Track `lastFetchedSeq` immediately on receipt (instead of waiting ~16ms for rAF `lastDrawnSeq`)
        // to prevent a tight IPC loop re-cloning the same ~2 MB RGBA frame dozens of times per tick.
        const buf = await api.broadcastFetchPreviewFrame(target, lastFetchedSeq);
        if (!disposed && buf && buf.byteLength >= 12) {
          const seq = new DataView(buf).getUint32(8, true);
          if (seq > lastFetchedSeq) {
            lastFetchedSeq = seq;
          }
          schedulePaint(buf);
        }
      } catch {
        // Ignore transient IPC race on shutdown
      } finally {
        inFlight = false;
        if (!disposed && !document.hidden && latestSeq > lastFetchedSeq) {
          void pullNext();
        }
      }
    };

    // Initial pull in case frames are already cached in backend
    void pullNext();

    const onVisibility = () => {
      if (!document.hidden && !disposed) {
        void pullNext();
      }
    };
    document.addEventListener("visibilitychange", onVisibility);

    const unlistenPromise = safeListen<FrameTickPayload>("mincapture://broadcast-frame", (ev) => {
      if (target === "preview" && !ev.payload.hasPreview) return;
      if (ev.payload.seq > latestSeq) {
        latestSeq = ev.payload.seq;
        void pullNext();
      }
    });

    return () => {
      disposed = true;
      if (rafId !== null) window.cancelAnimationFrame(rafId);
      document.removeEventListener("visibilitychange", onVisibility);
      unlistenPromise.then((u) => u()).catch(() => {});
    };
  }, [target]);

  const stageToCanvas = useCallback(
    (clientX: number, clientY: number) => {
      const el = stageRef.current;
      if (!el) return { cx: 0, cy: 0 };
      const rect = el.getBoundingClientRect();
      return {
        cx: ((clientX - rect.left) / Math.max(rect.width, 1)) * canvasWidth,
        cy: ((clientY - rect.top) / Math.max(rect.height, 1)) * canvasHeight,
      };
    },
    [canvasHeight, canvasWidth]
  );

  // Global window mousemove / mouseup during drag so leaving stage bounds never drops the source
  useEffect(() => {
    const onWinMove = (e: MouseEvent) => {
      const d = dragRef.current;
      if (!d) return;
      const { cx, cy } = stageToCanvas(e.clientX, e.clientY);
      const dx = cx - d.startX;
      const dy = cy - d.startY;
      const next = { ...d.orig };
      let guideX: number | null = null;
      let guideY: number | null = null;
      const aspect = d.orig.height / Math.max(1, d.orig.width);
      const SNAP = 18;

      if (d.kind === "move") {
        next.x = Math.round(d.orig.x + dx);
        next.y = Math.round(d.orig.y + dy);

        if (Math.abs(next.x) < SNAP) {
          next.x = 0;
          guideX = 0;
        } else if (Math.abs(next.x + next.width - canvasWidth) < SNAP) {
          next.x = canvasWidth - next.width;
          guideX = canvasWidth;
        } else if (Math.abs(next.x + next.width / 2 - canvasWidth / 2) < SNAP) {
          next.x = Math.round(canvasWidth / 2 - next.width / 2);
          guideX = canvasWidth / 2;
        }

        if (Math.abs(next.y) < SNAP) {
          next.y = 0;
          guideY = 0;
        } else if (Math.abs(next.y + next.height - canvasHeight) < SNAP) {
          next.y = canvasHeight - next.height;
          guideY = canvasHeight;
        } else if (Math.abs(next.y + next.height / 2 - canvasHeight / 2) < SNAP) {
          next.y = Math.round(canvasHeight / 2 - next.height / 2);
          guideY = canvasHeight / 2;
        }
      } else if (d.kind === "se" || d.kind === "nw" || d.kind === "ne" || d.kind === "sw") {
        const rawW = d.kind === "nw" || d.kind === "sw" ? d.orig.width - dx : d.orig.width + dx;
        const rawH = d.kind === "nw" || d.kind === "ne" ? d.orig.height - dy : d.orig.height + dy;
        let nw = Math.max(48, Math.round(rawW));
        let nh = e.shiftKey
          ? Math.max(36, Math.round(rawH))
          : Math.max(36, Math.round(nw * aspect));
        if (!e.shiftKey && nh === 36) {
          nw = Math.max(48, Math.round(nh / Math.max(0.05, aspect)));
        }

        if (d.kind === "nw" || d.kind === "sw") {
          next.x = d.orig.x + (d.orig.width - nw);
        }
        if (d.kind === "nw" || d.kind === "ne") {
          next.y = d.orig.y + (d.orig.height - nh);
        }
        next.width = nw;
        next.height = nh;
      } else if (d.kind === "crop-l") {
        const maxCrop = Math.max(0, 0.9 - d.orig.cropRight);
        next.cropLeft = Math.max(0, Math.min(maxCrop, d.orig.cropLeft + dx / Math.max(1, d.orig.width)));
      } else if (d.kind === "crop-r") {
        const maxCrop = Math.max(0, 0.9 - d.orig.cropLeft);
        next.cropRight = Math.max(0, Math.min(maxCrop, d.orig.cropRight - dx / Math.max(1, d.orig.width)));
      } else if (d.kind === "crop-t") {
        const maxCrop = Math.max(0, 0.9 - d.orig.cropBottom);
        next.cropTop = Math.max(0, Math.min(maxCrop, d.orig.cropTop + dy / Math.max(1, d.orig.height)));
      } else if (d.kind === "crop-b") {
        const maxCrop = Math.max(0, 0.9 - d.orig.cropTop);
        next.cropBottom = Math.max(0, Math.min(maxCrop, d.orig.cropBottom - dy / Math.max(1, d.orig.height)));
      }

      setSnapGuides({ x: guideX, y: guideY });
      onTransformChange(d.sourceId, next);
    };

    const onWinUp = () => {
      if (!dragRef.current) return;
      dragRef.current = null;
      setSnapGuides({ x: null, y: null });
    };

    window.addEventListener("mousemove", onWinMove);
    window.addEventListener("mouseup", onWinUp);
    return () => {
      window.removeEventListener("mousemove", onWinMove);
      window.removeEventListener("mouseup", onWinUp);
    };
  }, [canvasHeight, canvasWidth, onTransformChange, stageToCanvas]);

  const beginDrag = (kind: DragKind, src: SceneSource, e: React.MouseEvent) => {
    if (!editable || src.locked) return;
    e.stopPropagation();
    setContextMenu(null);
    onSelectSource(src.id);
    const { cx, cy } = stageToCanvas(e.clientX, e.clientY);
    dragRef.current = {
      kind,
      sourceId: src.id,
      startX: cx,
      startY: cy,
      orig: { ...src.transform },
    };
  };

  const selectedSource = sources.find((s) => s.id === selectedSourceId && s.visible);

  return (
    <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-1.5 overflow-hidden">
      <div className="flex items-center gap-2">
        <span
          className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 font-mono-tabular text-[10px] font-semibold tracking-wider ${
            badgeTone === "crimson"
              ? "border-rose-500/35 bg-rose-500/15 text-rose-300"
              : "border-[var(--accent-primary)]/40 bg-[var(--accent-primary-bg)] text-[var(--accent-primary-soft)]"
          }`}
        >
          <span
            className={`h-1.5 w-1.5 rounded-full ${
              badgeTone === "crimson" ? "bg-rose-400" : "bg-[var(--accent-primary-soft)]"
            }`}
          />
          {badge}
        </span>
        <span className="font-mono-tabular text-[10px] text-[var(--text-muted)]">
          {canvasWidth}×{canvasHeight}
        </span>
      </div>

      <div className="relative flex min-h-0 w-full flex-1 items-center justify-center overflow-hidden p-2.5">
        <div
          ref={stageRef}
          onClick={() => {
            if (editable) {
              onSelectSource(null);
              setContextMenu(null);
            }
          }}
          style={{ aspectRatio: `${canvasWidth} / ${canvasHeight}` }}
          className="liquid-stage relative h-full max-h-full max-w-full rounded-2xl select-none"
        >
          {/* Live GPU Compositor Canvas clipped cleanly to rounded border */}
          <div className="pointer-events-none h-full w-full overflow-hidden rounded-2xl">
            <canvas
              ref={canvasRef}
              className={`h-full w-full object-contain ${
                hasFrame ? "opacity-100" : "opacity-0"
              }`}
            />
          </div>

          {!hasFrame && (
            <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center gap-2 px-6 text-center text-xs text-[var(--text-muted)]">
              {gpuError ? (
                <>
                  <AlertTriangle className="h-7 w-7 text-rose-400" />
                  <span className="max-w-sm text-rose-200">{gpuError}</span>
                </>
              ) : (
                <>
                  <div className="h-8 w-8 rounded-full border-2 border-[var(--accent-primary)]/40 border-t-[var(--accent-primary)] animate-spin" />
                  <span>{t("broadcast.initializingGpu")}</span>
                </>
              )}
            </div>
          )}

          {/* Magnetic Snap Guides */}
          {snapGuides.x !== null && (
            <div
              style={{ left: `${(snapGuides.x / canvasWidth) * 100}%` }}
              className="pointer-events-none absolute bottom-0 top-0 z-20 w-px bg-[var(--accent-titanium)] shadow-[0_0_8px_var(--accent-titanium)]"
            />
          )}
          {snapGuides.y !== null && (
            <div
              style={{ top: `${(snapGuides.y / canvasHeight) * 100}%` }}
              className="pointer-events-none absolute left-0 right-0 z-20 h-px bg-[var(--accent-titanium)] shadow-[0_0_8px_var(--accent-titanium)]"
            />
          )}

          {/* Clickable Interactive Source Hitboxes (handles stay visible at edges!) */}
          {editable &&
            sources
              .filter((s) => s.visible)
              .map((src) => {
                const isSel = src.id === selectedSourceId;
                const hasCrop =
                  src.transform.cropLeft > 0 ||
                  src.transform.cropRight > 0 ||
                  src.transform.cropTop > 0 ||
                  src.transform.cropBottom > 0;
                return (
                  <div
                    key={src.id}
                    onMouseDown={(e) => {
                      if (e.button === 0) beginDrag("move", src, e);
                    }}
                    onClick={(e) => e.stopPropagation()}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      onSelectSource(src.id);
                      const rect = stageRef.current?.getBoundingClientRect();
                      if (rect) {
                        setContextMenu({
                          x: e.clientX - rect.left,
                          y: e.clientY - rect.top,
                          sourceId: src.id,
                        });
                      }
                    }}
                    style={{
                      left: `${(src.transform.x / canvasWidth) * 100}%`,
                      top: `${(src.transform.y / canvasHeight) * 100}%`,
                      width: `${(src.transform.width / canvasWidth) * 100}%`,
                      height: `${(src.transform.height / canvasHeight) * 100}%`,
                    }}
                    className={`absolute ${src.locked ? "cursor-default" : "cursor-move"} ${
                      isSel
                        ? hasCrop
                          ? "border-2 border-emerald-400 shadow-[0_0_18px_rgba(16,185,129,0.4)]"
                          : "border-2 border-[var(--accent-primary-soft)] shadow-[0_0_18px_var(--accent-primary-glow)]"
                        : "border border-transparent hover:border-white/25"
                    }`}
                  >
                    {isSel && !src.locked && (
                      <>
                        {/* 4 Corner Resize Handles */}
                        {(
                          [
                            ["nw", "-left-1.5 -top-1.5 cursor-nwse-resize"],
                            ["ne", "-right-1.5 -top-1.5 cursor-nesw-resize"],
                            ["se", "-right-1.5 -bottom-1.5 cursor-nwse-resize"],
                            ["sw", "-left-1.5 -bottom-1.5 cursor-nesw-resize"],
                          ] as const
                        ).map(([dir, cls]) => (
                          <div
                            key={dir}
                            onMouseDown={(e) => beginDrag(dir, src, e)}
                            className={`absolute z-30 h-3 w-3 rounded-full border border-white bg-[var(--accent-primary)] shadow-md ${cls}`}
                          />
                        ))}

                        {/* 4 Edge Green Crop Handles */}
                        {(
                          [
                            ["crop-t", "left-1/2 -top-1 -translate-x-1/2 h-2 w-6 cursor-ns-resize"],
                            ["crop-b", "left-1/2 -bottom-1 -translate-x-1/2 h-2 w-6 cursor-ns-resize"],
                            ["crop-l", "-left-1 top-1/2 -translate-y-1/2 h-6 w-2 cursor-ew-resize"],
                            ["crop-r", "-right-1 top-1/2 -translate-y-1/2 h-6 w-2 cursor-ew-resize"],
                          ] as const
                        ).map(([dir, cls]) => (
                          <div
                            key={dir}
                            title="Drag edge to crop"
                            onMouseDown={(e) => beginDrag(dir, src, e)}
                            className={`absolute z-30 rounded-full border border-white/80 bg-emerald-400/90 ${cls}`}
                          />
                        ))}
                      </>
                    )}
                  </div>
                );
              })}

          {/* Selected source live coordinates badge */}
          {editable && selectedSource && (
            <div className="liquid-pill pointer-events-none absolute bottom-2.5 left-2.5 z-20 rounded-xl px-2.5 py-1 font-mono-tabular text-[10.5px] text-white/95">
              <span className="text-[var(--accent-primary-soft)] font-medium">
                {selectedSource.name}
              </span>{" "}
              • {Math.round(selectedSource.transform.x)},
              {Math.round(selectedSource.transform.y)} ({Math.round(selectedSource.transform.width)}×
              {Math.round(selectedSource.transform.height)})
              {selectedSource.transform.rotationDeg !== 0 &&
                ` • ${Math.round(selectedSource.transform.rotationDeg)}°`}
            </div>
          )}

          {/* Right-click Obsidian Transform Context Menu (safely clamped >= 4px) */}
          {contextMenu && (
            <div
              style={{
                left: Math.max(
                  4,
                  Math.min(contextMenu.x, Math.max(4, (stageRef.current?.clientWidth ?? 300) - 184))
                ),
                top: Math.max(
                  4,
                  Math.min(contextMenu.y, Math.max(4, (stageRef.current?.clientHeight ?? 220) - 210))
                ),
              }}
              onClick={(e) => e.stopPropagation()}
              className="obsidian-elevated absolute z-40 w-44 rounded-xl p-1 text-xs"
            >
              {(
                [
                  ["edit", t("broadcast.editSource"), Pencil],
                  ["fit", t("broadcast.fitToScreen"), Maximize2],
                  ["center", t("broadcast.centerSource"), Crosshair],
                  ["reset", t("broadcast.resetTransform"), RotateCcw],
                  ["filters", t("broadcast.filters"), Sliders],
                  ["delete", t("library.delete"), Trash2],
                ] as const
              ).map(([act, label, Icon]) => (
                <button
                  key={act}
                  onClick={() => {
                    onContextAction(contextMenu.sourceId, act);
                    setContextMenu(null);
                  }}
                  className={`flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left transition cursor-pointer ${
                    act === "delete"
                      ? "text-rose-300 hover:bg-rose-500/20"
                      : "text-white/90 hover:bg-white/10"
                  }`}
                >
                  <Icon className="h-3.5 w-3.5" />
                  <span>{label}</span>
                </button>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

export function ViewportCanvas({
  project,
  gpuError,
  onOpenEdit,
  onOpenFilters,
}: ViewportCanvasProps) {
  const { t } = useTranslation();
  const selectedSourceId = useBroadcastStore((s) => s.selectedSourceId);
  const setSelectedSourceId = useBroadcastStore((s) => s.setSelectedSourceId);
  const updateSourceTransform = useBroadcastStore((s) => s.updateSourceTransform);
  const deleteSource = useBroadcastStore((s) => s.deleteSource);
  const tBarProgress = useBroadcastStore((s) => s.tBarProgress);
  const setTBarProgress = useBroadcastStore((s) => s.setTBarProgress);

  // Sync window visibility to Rust BroadcastEngine so hidden/minimized windows incur 0% preview CPU
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const syncVisibility = () => {
      void api.broadcastSetPreviewVisible(!document.hidden).catch(() => {});
    };
    syncVisibility();
    document.addEventListener("visibilitychange", syncVisibility);
    return () => {
      document.removeEventListener("visibilitychange", syncVisibility);
    };
  }, []);

  const editableScene = getEditableScene(project);
  const programScene =
    project.scenes.find((s) => s.id === project.programSceneId) ?? project.scenes[0];

  const handleContextAction = async (
    sourceId: string,
    action: "edit" | "fit" | "center" | "reset" | "filters" | "delete"
  ) => {
    const src = editableScene?.sources.find((s) => s.id === sourceId);
    if (!src) return;
    if (action === "edit") {
      onOpenEdit(sourceId);
      return;
    }
    if (action === "filters") {
      onOpenFilters(sourceId);
      return;
    }
    if (action === "delete") {
      await deleteSource(sourceId);
      return;
    }
    if (action === "fit" || action === "reset") {
      await updateSourceTransform(sourceId, {
        ...src.transform,
        x: 0,
        y: 0,
        width: project.canvasWidth,
        height: project.canvasHeight,
        cropLeft: 0,
        cropTop: 0,
        cropRight: 0,
        cropBottom: 0,
        rotationDeg: 0,
      });
    } else if (action === "center") {
      await updateSourceTransform(sourceId, {
        ...src.transform,
        x: Math.round((project.canvasWidth - src.transform.width) / 2),
        y: Math.round((project.canvasHeight - src.transform.height) / 2),
      });
    }
  };

  const triggerStudioTransition = async (instant = false) => {
    await api.broadcastTriggerTransition(project.previewSceneId, instant).catch(console.error);
    setTBarProgress(0);
  };

  return (
    <div className="flex min-h-0 flex-1 items-stretch gap-3 overflow-hidden px-4 py-2">
      {project.studioMode ? (
        <>
          <LiveFeedPane
            target="preview"
            canvasWidth={project.canvasWidth}
            canvasHeight={project.canvasHeight}
            badge={`${t("broadcast.preview")} • ${editableScene?.name ?? ""}`}
            badgeTone="violet"
            editable={true}
            gpuError={gpuError}
            sources={editableScene?.sources ?? []}
            selectedSourceId={selectedSourceId}
            onSelectSource={setSelectedSourceId}
            onTransformChange={updateSourceTransform}
            onContextAction={handleContextAction}
          />

          {/* Center Studio Mode Transition Column + Window-Aware T-Bar */}
          <div className="obsidian-panel flex w-28 xl:w-40 shrink-0 flex-col items-center justify-center gap-2.5 rounded-2xl p-2.5 xl:p-3">
            <GlassButton
              size="sm"
              variant="primary"
              onClick={() => void triggerStudioTransition(false)}
              className="w-full"
            >
              <ArrowRightLeft className="h-3.5 w-3.5" />
              {t("broadcast.transitionBtn")}
            </GlassButton>
            <div className="w-full space-y-1.5 text-center">
              <div className="font-mono-tabular text-[10px] uppercase text-[var(--accent-primary-soft)]">
                T-Bar ({Math.round(tBarProgress * 100)}%)
              </div>
              <LiquidSlider
                min={0}
                max={1}
                step={0.01}
                value={tBarProgress}
                onChange={(v) => setTBarProgress(v)}
                onCommit={(finalVal) => {
                  if (finalVal >= 0.92) {
                    // Instant commit (no replay from 0%!)
                    void triggerStudioTransition(true);
                  } else {
                    setTBarProgress(0);
                  }
                }}
                ariaLabel="Studio Mode T-Bar"
              />
            </div>
            <div className="font-mono-tabular text-[10px] text-[var(--text-muted)]">
              {project.transition.kind} • {project.transition.durationMs}ms
            </div>
          </div>

          <LiveFeedPane
            target="program"
            canvasWidth={project.canvasWidth}
            canvasHeight={project.canvasHeight}
            badge={`${t("broadcast.program")} • ${programScene?.name ?? ""}`}
            badgeTone="crimson"
            editable={false}
            gpuError={gpuError}
            sources={programScene?.sources ?? []}
            selectedSourceId={null}
            onSelectSource={() => {}}
            onTransformChange={() => {}}
            onContextAction={() => {}}
          />
        </>
      ) : (
        <LiveFeedPane
          target="program"
          canvasWidth={project.canvasWidth}
          canvasHeight={project.canvasHeight}
          badge={`${t("broadcast.program")} • ${programScene?.name ?? ""}`}
          badgeTone="crimson"
          editable={true}
          gpuError={gpuError}
          sources={editableScene?.sources ?? []}
          selectedSourceId={selectedSourceId}
          onSelectSource={setSelectedSourceId}
          onTransformChange={updateSourceTransform}
          onContextAction={handleContextAction}
        />
      )}
    </div>
  );
}
