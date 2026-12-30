import { useCallback, useEffect, useRef, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import { safeGetCurrentWindow, safeListen } from "../../lib/tauri-runtime";
import {
  MousePointer2,
  ArrowUpRight,
  Square,
  Circle,
  Minus,
  Pencil,
  Highlighter,
  Type,
  Hash,
  Droplets,
  Grid2x2,
  EyeOff,
  Crop,
  Undo2,
  Redo2,
  Copy,
  Save,
  SaveAll,
  Pin,
  Trash2,
  Sparkles,
  ScanText,
  FolderKanban,
  FolderOpen,
  Loader2,
  Check,
  ZoomIn,
  ZoomOut,
  Maximize,
  AlertTriangle,
  Film,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "../../stores/useAppStore";
import {
  useStudioStore,
  type AnnotationItem,
  type StudioTool,
} from "../../stores/useStudioStore";
import {
  BEAUTIFY_PRESETS,
  hitTestAnnotation,
  hitTestHandle,
  renderStudioCanvas,
  type AnnotationHandle,
  type RenderLayout,
} from "./canvasRenderer";
import { VideoTrimmer } from "./VideoTrimmer";
import { GlassButton } from "../../components/obsidian/GlassPrimitives";
import {
  LiquidSegmented,
  LiquidSlider,
  LiquidToggle,
} from "../../components/obsidian/LiquidControls";
import { captureMediaUrl } from "../../lib/media-url";
import { api } from "../../lib/tauri-api";
import type { CaptureOcrUpdatedEvent, OcrTextBlock } from "../../lib/types";

const SWATCHES = [
  "#d4455d",
  "#6882a4",
  "#ffffff",
  "#f43f5e",
  "#f59e0b",
  "#10b981",
  "#7d68d8",
  "#121419",
];

interface InlineTextDraft {
  editingId: string | null;
  imgX: number;
  imgY: number;
  screenX: number;
  screenY: number;
  value: string;
}

export function StudioView() {
  const { t } = useTranslation();
  const activeCapture = useAppStore((s) => s.activeCapture);
  const setActiveCapture = useAppStore((s) => s.setActiveCapture);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const refreshLibrary = useAppStore((s) => s.refreshLibrary);
  const pushToast = useAppStore((s) => s.pushToast);

  const {
    loadedCaptureId,
    tool,
    color,
    strokeWidth,
    annotations,
    selectedId,
    cropRect,
    past,
    future,
    nextStep,
    beautify,
    setTool,
    setColor,
    setStrokeWidth,
    setSelectedId,
    setCropRect,
    updateBeautify,
    commitHistorySnapshot,
    pushAnnotation,
    updateAnnotation,
    moveAnnotation,
    deleteAnnotation,
    undo,
    redo,
    clearAll,
    resetForNewCapture,
  } = useStudioStore();

  const viewportRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const imgRef = useRef<HTMLImageElement | null>(null);
  const layoutRef = useRef<RenderLayout | null>(null);
  const imgLoadSeqRef = useRef(0);

  const [imgLoaded, setImgLoaded] = useState(false);
  const [imgError, setImgError] = useState<string | null>(null);
  const [mediaRev, setMediaRev] = useState(0);
  const [editGifStill, setEditGifStill] = useState(false);

  const [zoom, setZoom] = useState<number>(1);
  const [fitMode, setFitMode] = useState(true);
  const [spaceDown, setSpaceDown] = useState(false);

  const [draftItem, setDraftItem] = useState<AnnotationItem | null>(null);
  const [pendingCrop, setPendingCrop] = useState<{
    x: number;
    y: number;
    x2: number;
    y2: number;
  } | null>(null);
  const [inlineText, setInlineText] = useState<InlineTextDraft | null>(null);
  const textAreaRef = useRef<HTMLTextAreaElement | null>(null);

  const [rightTab, setRightTab] = useState<"beautify" | "ocr">("beautify");
  const [ocrText, setOcrText] = useState("");
  const [ocrBlocks, setOcrBlocks] = useState<OcrTextBlock[]>([]);
  const [ocrElapsed, setOcrElapsed] = useState<number | null>(null);
  const [ocrLoading, setOcrLoading] = useState(false);
  const [showOcrBoxes, setShowOcrBoxes] = useState(true);
  const [codeMode, setCodeMode] = useState(
    () => useAppStore.getState().settings?.ocr.preserveCodeIndent ?? true
  );
  const [saving, setSaving] = useState(false);

  const dragStateRef = useRef<{
    mode: "none" | "draw" | "move" | "resize" | "crop" | "pan";
    handle: AnnotationHandle | null;
    lastX: number;
    lastY: number;
    panStartX: number;
    panStartY: number;
    scrollLeft: number;
    scrollTop: number;
    origItem: AnnotationItem | null;
  }>({
    mode: "none",
    handle: null,
    lastX: 0,
    lastY: 0,
    panStartX: 0,
    panStartY: 0,
    scrollLeft: 0,
    scrollTop: 0,
    origItem: null,
  });

  const [isDragOver, setIsDragOver] = useState(false);

  // Load image whenever activeCapture changes or gets overwritten; preserve annotations across tab switches!
  useEffect(() => {
    const cid = activeCapture?.id ?? null;
    if (cid !== loadedCaptureId) {
      resetForNewCapture(cid);
    }
    setImgLoaded(false);
    setImgError(null);
    setDraftItem(null);
    setPendingCrop(null);
    setInlineText(null);
    setOcrElapsed(null);
    setEditGifStill(false);
    setZoom(1);
    setFitMode(true);

    if (!activeCapture || activeCapture.kind === "recording") return;

    setOcrText(activeCapture.ocrText || "");
    if (activeCapture.ocrBlocksJson) {
      try {
        setOcrBlocks(JSON.parse(activeCapture.ocrBlocksJson));
      } catch {
        setOcrBlocks([]);
      }
    } else {
      setOcrBlocks([]);
    }

    const seq = ++imgLoadSeqRef.current;
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => {
      if (imgLoadSeqRef.current !== seq) return;
      imgRef.current = img;
      setImgLoaded(true);
    };
    img.onerror = () => {
      if (imgLoadSeqRef.current !== seq) return;
      setImgError(t("studio.loadError"));
    };
    img.src = `${captureMediaUrl(activeCapture.id)}?v=${mediaRev}_${Date.now()}`;
  }, [activeCapture?.id, activeCapture?.kind, loadedCaptureId, mediaRev, resetForNewCapture, t]);

  // Support dragging external image files directly onto Studio window
  useEffect(() => {
    const win = safeGetCurrentWindow();
    if (!win) return;
    let cancelled = false;
    const unlistenPromise = win.onDragDropEvent((ev) => {
      if (cancelled) return;
      if (ev.payload.type === "over" || ev.payload.type === "enter") {
        setIsDragOver(true);
      } else if (ev.payload.type === "leave") {
        setIsDragOver(false);
      } else if (ev.payload.type === "drop") {
        setIsDragOver(false);
        const first = ev.payload.paths?.[0];
        if (first) {
          void api
            .importImageFile(first)
            .then(async (rec) => {
              await refreshLibrary();
              setActiveCapture(rec, true);
              pushToast(t("toast.savedCapture"), "success");
            })
            .catch((err) => pushToast(String(err), "error"));
        }
      }
    });
    return () => {
      cancelled = true;
      unlistenPromise.then((u) => u()).catch(() => {});
    };
  }, [pushToast, refreshLibrary, setActiveCapture, t]);

  // Listen for live background OCR updates for the currently open capture
  useEffect(() => {
    if (!activeCapture) return;
    const cid = activeCapture.id;
    let cancelled = false;
    const unlisten = safeListen<CaptureOcrUpdatedEvent>(
      "mincapture://capture-ocr-updated",
      (ev) => {
        if (cancelled || ev.payload.captureId !== cid) return;
        setOcrText(ev.payload.ocrText);
        if (ev.payload.ocrBlocksJson) {
          try {
            setOcrBlocks(JSON.parse(ev.payload.ocrBlocksJson));
          } catch {
            // ignore
          }
        }
      }
    );
    return () => {
      cancelled = true;
      unlisten.then((u) => u()).catch(() => {});
    };
  }, [activeCapture?.id]);

  // Redraw Studio canvas whenever scene state updates
  useEffect(() => {
    if (!imgLoaded || !imgRef.current || !canvasRef.current) return;
    layoutRef.current = renderStudioCanvas(
      canvasRef.current,
      imgRef.current,
      annotations,
      draftItem,
      beautify,
      cropRect,
      selectedId,
      pendingCrop
    );
  }, [imgLoaded, annotations, draftItem, beautify, cropRect, selectedId, pendingCrop]);

  // Auto-focus inline text input when opened
  useEffect(() => {
    if (inlineText) {
      window.setTimeout(() => textAreaRef.current?.focus(), 10);
    }
  }, [inlineText?.imgX, inlineText?.imgY, inlineText?.editingId]);

  const exportActionsRef = useRef<{
    copy: () => void;
    saveOverwrite: () => void;
    saveAs: () => void;
    paste: () => void;
  }>({ copy: () => {}, saveOverwrite: () => {}, saveAs: () => {}, paste: () => {} });

  // Keyboard shortcuts inside Studio (Ctrl+Z/Y/C/S/Shift+S/V, tool hotkeys, Delete, Escape, Space pan)
  useEffect(() => {
    const toolMap: Record<string, StudioTool> = {
      v: "select",
      a: "arrow",
      r: "rect",
      e: "ellipse",
      l: "line",
      p: "pen",
      h: "highlighter",
      t: "text",
      n: "step",
      b: "blur",
      x: "pixelate",
      d: "redact",
      c: "crop",
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (
        document.activeElement?.tagName === "INPUT" ||
        document.activeElement?.tagName === "TEXTAREA"
      ) {
        return;
      }
      if (e.code === "Space" && !e.repeat) {
        e.preventDefault();
        setSpaceDown(true);
        return;
      }
      if (e.key === "Escape") {
        setSelectedId(null);
        setPendingCrop(null);
        setDraftItem(null);
        setInlineText(null);
        return;
      }
      const keyLower = e.key.toLowerCase();
      if ((e.ctrlKey || e.metaKey) && keyLower === "z") {
        e.preventDefault();
        if (e.shiftKey) redo();
        else undo();
      } else if ((e.ctrlKey || e.metaKey) && keyLower === "y") {
        e.preventDefault();
        redo();
      } else if ((e.ctrlKey || e.metaKey) && keyLower === "c") {
        e.preventDefault();
        exportActionsRef.current.copy();
      } else if ((e.ctrlKey || e.metaKey) && keyLower === "s") {
        e.preventDefault();
        if (e.shiftKey) exportActionsRef.current.saveAs();
        else exportActionsRef.current.saveOverwrite();
      } else if ((e.ctrlKey || e.metaKey) && keyLower === "v") {
        e.preventDefault();
        exportActionsRef.current.paste();
      } else if ((e.key === "Delete" || e.key === "Backspace") && selectedId) {
        e.preventDefault();
        deleteAnnotation(selectedId);
      } else if (!e.ctrlKey && !e.metaKey && !e.altKey && toolMap[keyLower]) {
        e.preventDefault();
        setTool(toolMap[keyLower]);
      }
    };
    const onKeyUp = (e: KeyboardEvent) => {
      if (e.code === "Space") setSpaceDown(false);
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
    };
  }, [deleteAnnotation, redo, selectedId, setSelectedId, setTool, undo]);

  // Map mouse client coordinates to original uncropped image coordinates (handles zoom & fit aspect accurately)
  const clientToImageCoords = useCallback((clientX: number, clientY: number) => {
    const canvas = canvasRef.current;
    const layout = layoutRef.current;
    if (!canvas || !layout) return { x: 0, y: 0 };
    const rect = canvas.getBoundingClientRect();
    const cx = ((clientX - rect.left) / Math.max(rect.width, 1)) * canvas.width;
    const cy = ((clientY - rect.top) / Math.max(rect.height, 1)) * canvas.height;
    return {
      x: cx - layout.imgX + layout.srcX,
      y: cy - layout.imgY + layout.srcY,
    };
  }, []);

  const commitInlineText = useCallback(() => {
    if (!inlineText) return;
    const trimmed = inlineText.value.trim();
    if (trimmed) {
      if (inlineText.editingId) {
        updateAnnotation(inlineText.editingId, { text: trimmed }, true);
      } else {
        pushAnnotation({
          id: crypto.randomUUID(),
          type: "text",
          color,
          strokeWidth,
          x: inlineText.imgX,
          y: inlineText.imgY,
          x2: inlineText.imgX + Math.max(80, trimmed.length * 10),
          y2: inlineText.imgY + 36,
          text: trimmed,
        });
      }
    }
    setInlineText(null);
  }, [color, inlineText, pushAnnotation, strokeWidth, updateAnnotation]);

  const handleCanvasMouseDown = (e: React.MouseEvent<HTMLCanvasElement>) => {
    if (!imgLoaded) return;
    if (inlineText) {
      commitInlineText();
    }

    // Pan with Space + Left-Click or Middle-Click
    if (spaceDown || e.button === 1) {
      e.preventDefault();
      const vp = viewportRef.current;
      dragStateRef.current = {
        mode: "pan",
        handle: null,
        lastX: 0,
        lastY: 0,
        panStartX: e.clientX,
        panStartY: e.clientY,
        scrollLeft: vp?.scrollLeft ?? 0,
        scrollTop: vp?.scrollTop ?? 0,
        origItem: null,
      };
      return;
    }
    if (e.button !== 0) return;

    const { x, y } = clientToImageCoords(e.clientX, e.clientY);
    const ctx = canvasRef.current?.getContext("2d") ?? null;

    if (tool === "select") {
      // First check if clicking an active resize handle on the currently selected annotation
      if (selectedId) {
        const cur = annotations.find((a) => a.id === selectedId);
        if (cur) {
          const handle = hitTestHandle(cur, x, y, 12);
          if (handle) {
            commitHistorySnapshot();
            dragStateRef.current = {
              mode: "resize",
              handle,
              lastX: x,
              lastY: y,
              panStartX: 0,
              panStartY: 0,
              scrollLeft: 0,
              scrollTop: 0,
              origItem: { ...cur },
            };
            return;
          }
        }
      }

      const hit = hitTestAnnotation(annotations, x, y, ctx);
      setSelectedId(hit?.id ?? null);
      if (hit) {
        commitHistorySnapshot();
        dragStateRef.current = {
          mode: "move",
          handle: null,
          lastX: x,
          lastY: y,
          panStartX: 0,
          panStartY: 0,
          scrollLeft: 0,
          scrollTop: 0,
          origItem: { ...hit },
        };
      }
      return;
    }

    if (tool === "crop") {
      setPendingCrop({ x, y, x2: x, y2: y });
      dragStateRef.current = {
        mode: "crop",
        handle: null,
        lastX: x,
        lastY: y,
        panStartX: 0,
        panStartY: 0,
        scrollLeft: 0,
        scrollTop: 0,
        origItem: null,
      };
      return;
    }

    if (tool === "step") {
      pushAnnotation({
        id: crypto.randomUUID(),
        type: "step",
        color,
        strokeWidth,
        x,
        y,
        x2: x,
        y2: y,
        stepNumber: nextStep,
      });
      return;
    }

    if (tool === "text") {
      const vpRect = viewportRef.current?.getBoundingClientRect();
      setInlineText({
        editingId: null,
        imgX: x,
        imgY: y,
        screenX: vpRect ? e.clientX - vpRect.left + (viewportRef.current?.scrollLeft ?? 0) : 40,
        screenY: vpRect ? e.clientY - vpRect.top + (viewportRef.current?.scrollTop ?? 0) : 40,
        value: "",
      });
      return;
    }

    const item: AnnotationItem = {
      id: crypto.randomUUID(),
      type: tool,
      color,
      strokeWidth,
      x,
      y,
      x2: x,
      y2: y,
      points: tool === "pen" || tool === "highlighter" ? [{ x, y }] : undefined,
    };
    setDraftItem(item);
    dragStateRef.current = {
      mode: "draw",
      handle: null,
      lastX: x,
      lastY: y,
      panStartX: 0,
      panStartY: 0,
      scrollLeft: 0,
      scrollTop: 0,
      origItem: null,
    };
  };

  const handleCanvasDoubleClick = (e: React.MouseEvent<HTMLCanvasElement>) => {
    if (!imgLoaded || tool !== "select") return;
    const { x, y } = clientToImageCoords(e.clientX, e.clientY);
    const ctx = canvasRef.current?.getContext("2d") ?? null;
    const hit = hitTestAnnotation(annotations, x, y, ctx);
    if (hit && hit.type === "text") {
      const vpRect = viewportRef.current?.getBoundingClientRect();
      setInlineText({
        editingId: hit.id,
        imgX: hit.x,
        imgY: hit.y,
        screenX: vpRect ? e.clientX - vpRect.left + (viewportRef.current?.scrollLeft ?? 0) : 40,
        screenY: vpRect ? e.clientY - vpRect.top + (viewportRef.current?.scrollTop ?? 0) : 40,
        value: hit.text || "",
      });
    }
  };

  // Attach global mousemove / mouseup during active drag so leaving the canvas never aborts a stroke
  useEffect(() => {
    const onWinMove = (e: MouseEvent) => {
      const st = dragStateRef.current;
      if (st.mode === "none") return;

      if (st.mode === "pan") {
        const vp = viewportRef.current;
        if (vp) {
          vp.scrollLeft = st.scrollLeft - (e.clientX - st.panStartX);
          vp.scrollTop = st.scrollTop - (e.clientY - st.panStartY);
        }
        return;
      }

      const { x, y } = clientToImageCoords(e.clientX, e.clientY);

      if (st.mode === "move" && selectedId) {
        const dx = x - st.lastX;
        const dy = y - st.lastY;
        moveAnnotation(selectedId, dx, dy);
        st.lastX = x;
        st.lastY = y;
        return;
      }

      if (st.mode === "resize" && selectedId && st.origItem && st.handle) {
        const o = st.origItem;
        if (st.handle === "start") {
          updateAnnotation(selectedId, { x, y });
        } else if (st.handle === "end") {
          updateAnnotation(selectedId, { x2: x, y2: y });
        } else {
          const left = Math.min(o.x, o.x2);
          const right = Math.max(o.x, o.x2);
          const top = Math.min(o.y, o.y2);
          const bottom = Math.max(o.y, o.y2);
          let nx = left;
          let ny = top;
          let nx2 = right;
          let ny2 = bottom;
          if (st.handle === "nw") {
            nx = x;
            ny = y;
          } else if (st.handle === "ne") {
            nx2 = x;
            ny = y;
          } else if (st.handle === "se") {
            nx2 = x;
            ny2 = y;
          } else if (st.handle === "sw") {
            nx = x;
            ny2 = y;
          }
          updateAnnotation(selectedId, { x: nx, y: ny, x2: nx2, y2: ny2 });
        }
        return;
      }

      if (st.mode === "crop") {
        setPendingCrop((prev) => (prev ? { ...prev, x2: x, y2: y } : null));
        return;
      }

      if (st.mode === "draw") {
        setDraftItem((prev) => {
          if (!prev) return null;
          if (prev.type === "pen" || prev.type === "highlighter") {
            return {
              ...prev,
              x2: x,
              y2: y,
              points: [...(prev.points ?? []), { x, y }],
            };
          }
          return { ...prev, x2: x, y2: y };
        });
      }
    };

    const onWinUp = () => {
      const st = dragStateRef.current;
      if (st.mode === "none") return;
      const prevMode = st.mode;
      st.mode = "none";
      st.handle = null;
      st.origItem = null;

      if (prevMode === "crop") {
        setPendingCrop((cur) => {
          if (cur) {
            const rx = Math.min(cur.x, cur.x2);
            const ry = Math.min(cur.y, cur.y2);
            const rw = Math.abs(cur.x2 - cur.x);
            const rh = Math.abs(cur.y2 - cur.y);
            if (rw > 20 && rh > 20) {
              setCropRect({ x: rx, y: ry, w: rw, h: rh });
            }
          }
          return null;
        });
        setTool("select");
        return;
      }

      if (prevMode === "draw") {
        setDraftItem((cur) => {
          if (cur) {
            const dist = Math.hypot(cur.x2 - cur.x, cur.y2 - cur.y);
            if (dist > 3 || (cur.points && cur.points.length > 2)) {
              pushAnnotation(cur);
            }
          }
          return null;
        });
      }
    };

    window.addEventListener("mousemove", onWinMove);
    window.addEventListener("mouseup", onWinUp);
    return () => {
      window.removeEventListener("mousemove", onWinMove);
      window.removeEventListener("mouseup", onWinUp);
    };
  }, [
    clientToImageCoords,
    moveAnnotation,
    pushAnnotation,
    selectedId,
    setCropRect,
    setTool,
    updateAnnotation,
  ]);

  const handleViewportWheel = (e: React.WheelEvent<HTMLDivElement>) => {
    if (!e.ctrlKey) return;
    e.preventDefault();
    const factor = e.deltaY < 0 ? 1.15 : 0.87;
    setFitMode(false);
    setZoom((z) => Math.max(0.25, Math.min(4, Number((z * factor).toFixed(2)))));
  };

  const exportCanvas = async (opts: {
    copyToClipboard: boolean;
    saveAsNew: boolean;
    clipboardOnly?: boolean;
    pinAfter?: boolean;
  }) => {
    if (!canvasRef.current || !imgRef.current || !activeCapture) return;
    setSaving(true);
    try {
      // Re-render without selection dashes or handles for clean export
      renderStudioCanvas(
        canvasRef.current,
        imgRef.current,
        annotations,
        null,
        beautify,
        cropRect,
        null,
        null
      );
      const dataUrl = canvasRef.current.toDataURL("image/png");
      const saved = await api.saveAnnotatedImage({
        base64Png: dataUrl,
        captureId: activeCapture.id,
        title: opts.saveAsNew ? `${activeCapture.title}_edited` : activeCapture.title,
        copyToClipboard: opts.copyToClipboard,
        saveAsNew: opts.saveAsNew,
        clipboardOnly: opts.clipboardOnly ?? false,
      });

      if (opts.clipboardOnly) {
        pushToast(t("toast.copiedImage"), "success");
        return;
      }

      await refreshLibrary();
      if (saved && !opts.saveAsNew) {
        resetForNewCapture(saved.id);
        setActiveCapture(saved, false);
        setMediaRev((r) => r + 1);
      }

      if (opts.pinAfter && saved) {
        await api.openPinWindow({
          filePath: saved.filePath,
          captureId: saved.id,
          width: saved.width,
          height: saved.height,
        });
        pushToast(t("toast.pinned"), "success");
      } else if (opts.copyToClipboard) {
        pushToast(t("toast.copiedImage"), "success");
      } else {
        pushToast(t("toast.savedCapture"), "success");
      }
    } catch (err) {
      pushToast(String(err), "error");
    } finally {
      setSaving(false);
      // Restore selection outline on canvas if still selected
      if (imgRef.current && canvasRef.current) {
        renderStudioCanvas(
          canvasRef.current,
          imgRef.current,
          annotations,
          null,
          beautify,
          cropRect,
          selectedId,
          null
        );
      }
    }
  };

  const handleSaveAs = async () => {
    if (!canvasRef.current || !imgRef.current || !activeCapture) return;
    setSaving(true);
    try {
      renderStudioCanvas(
        canvasRef.current,
        imgRef.current,
        annotations,
        null,
        beautify,
        cropRect,
        null,
        null
      );
      const dataUrl = canvasRef.current.toDataURL("image/png");
      const dest = await save({
        defaultPath: `${activeCapture.title || "MinCapture"}.png`,
        filters: [
          { name: "PNG Image", extensions: ["png"] },
          { name: "JPEG Image", extensions: ["jpg", "jpeg"] },
          { name: "WebP Image", extensions: ["webp"] },
        ],
      });
      if (typeof dest === "string" && dest.trim()) {
        await api.saveImageToPath({ base64Png: dataUrl, destPath: dest });
        pushToast(t("toast.savedCapture"), "success");
      }
    } catch (err) {
      pushToast(String(err), "error");
    } finally {
      setSaving(false);
      if (imgRef.current && canvasRef.current) {
        renderStudioCanvas(
          canvasRef.current,
          imgRef.current,
          annotations,
          null,
          beautify,
          cropRect,
          selectedId,
          null
        );
      }
    }
  };

  const handlePasteFromClipboard = async () => {
    try {
      const rec = await api.importClipboardImage();
      await refreshLibrary();
      setActiveCapture(rec, true);
      pushToast(t("toast.savedCapture"), "success");
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  exportActionsRef.current = {
    copy: () =>
      void exportCanvas({
        copyToClipboard: true,
        saveAsNew: false,
        clipboardOnly: true,
      }),
    saveOverwrite: () =>
      void exportCanvas({ copyToClipboard: false, saveAsNew: false }),
    saveAs: () => void handleSaveAs(),
    paste: () => void handlePasteFromClipboard(),
  };

  const runStudioOcr = async () => {
    if (!activeCapture) return;
    setRightTab("ocr");
    setOcrLoading(true);
    try {
      const res = await api.ocrCaptureFile({
        captureId: activeCapture.id,
        preserveCodeIndent: codeMode,
      });
      setOcrText(res.fullText);
      setOcrBlocks(res.blocks);
      setOcrElapsed(res.elapsedMs);
      await refreshLibrary();
      pushToast(t("toast.ocrSuccess", { ms: res.elapsedMs }), "success");
    } catch (err) {
      pushToast(String(err), "error");
    } finally {
      setOcrLoading(false);
    }
  };

  // Empty Studio State
  if (!activeCapture) {
    return (
      <div className="flex h-full flex-col items-center justify-center p-8 text-center">
        <div className="obsidian-panel max-w-md rounded-2xl p-8 space-y-4">
          <div className="mx-auto flex h-12 w-12 items-center justify-center rounded-2xl bg-[var(--accent-primary-bg)] text-[var(--accent-primary-soft)] border border-[var(--accent-primary)]/30">
            <Sparkles className="h-6 w-6" />
          </div>
          <h2 className="text-base font-semibold text-white">
            {t("studio.emptyTitle")}
          </h2>
          <p className="text-xs leading-relaxed text-[var(--text-secondary)]">
            {t("studio.emptyDesc")}
          </p>
          <GlassButton variant="primary" onClick={() => setActiveTab("library")}>
            <FolderKanban className="h-4 w-4" />
            {t("studio.openLibrary")}
          </GlassButton>
        </div>
      </div>
    );
  }

  // Video Capture -> Route to Obsidian Video Trimmer & GIF Exporter
  if (activeCapture.kind === "recording") {
    return <VideoTrimmer capture={activeCapture} />;
  }

  // Animated GIF / WebP Playback Mode (with optional switch to still-frame annotation)
  if (activeCapture.kind === "gif" && !editGifStill) {
    return (
      <div className="flex h-full flex-col gap-4 p-5 overflow-hidden">
        <div className="liquid-stage relative flex min-h-0 flex-1 items-center justify-center rounded-2xl p-6 overflow-auto">
          <img
            src={`${captureMediaUrl(activeCapture.id)}?v=${mediaRev}`}
            alt={activeCapture.title}
            className="max-h-full max-w-full rounded-xl shadow-2xl object-contain"
          />
          <span className="liquid-pill absolute left-4 top-4 inline-flex items-center gap-1.5 rounded-full px-3 py-1 font-mono-tabular text-[11px] text-[var(--accent-primary-soft)]">
            <Film className="h-3.5 w-3.5" />
            ANIMATED • {activeCapture.width}×{activeCapture.height}
          </span>
        </div>

        <div className="obsidian-panel flex flex-wrap items-center justify-between gap-3 rounded-2xl px-4 py-3">
          <div className="min-w-0">
            <div className="truncate text-sm font-semibold text-white">
              {activeCapture.title}
            </div>
            <div className="font-mono-tabular text-[11px] text-[var(--text-muted)]">
              {(activeCapture.fileSizeBytes / 1024).toFixed(0)} KB •{" "}
              {activeCapture.filePath}
            </div>
          </div>
          <div className="flex items-center gap-2">
            <GlassButton
              size="sm"
              onClick={async () => {
                await api.copyText(activeCapture.filePath);
                pushToast(t("toast.copiedText"), "success");
              }}
            >
              <Copy className="h-3.5 w-3.5" />
              {t("library.copy")}
            </GlassButton>
            <GlassButton
              size="sm"
              onClick={() => api.revealInExplorer(activeCapture.filePath)}
            >
              <FolderOpen className="h-3.5 w-3.5" />
              {t("library.reveal")}
            </GlassButton>
            <GlassButton
              size="sm"
              variant="primary"
              onClick={() => setEditGifStill(true)}
            >
              <Pencil className="h-3.5 w-3.5" />
              {t("studio.editFrame")}
            </GlassButton>
          </div>
        </div>
      </div>
    );
  }

  const tools: { id: StudioTool; label: string; icon: typeof ArrowUpRight }[] = [
    { id: "select", label: t("studio.tools.select"), icon: MousePointer2 },
    { id: "arrow", label: t("studio.tools.arrow"), icon: ArrowUpRight },
    { id: "rect", label: t("studio.tools.rect"), icon: Square },
    { id: "ellipse", label: t("studio.tools.ellipse"), icon: Circle },
    { id: "line", label: t("studio.tools.line"), icon: Minus },
    { id: "pen", label: t("studio.tools.pen"), icon: Pencil },
    { id: "highlighter", label: t("studio.tools.highlighter"), icon: Highlighter },
    { id: "text", label: t("studio.tools.text"), icon: Type },
    { id: "step", label: t("studio.tools.step"), icon: Hash },
    { id: "blur", label: t("studio.tools.blur"), icon: Droplets },
    { id: "pixelate", label: t("studio.tools.pixelate"), icon: Grid2x2 },
    { id: "redact", label: t("studio.tools.redact"), icon: EyeOff },
    { id: "crop", label: t("studio.tools.crop"), icon: Crop },
  ];

  const canvasW = layoutRef.current?.canvasW ?? activeCapture.width;
  const canvasH = layoutRef.current?.canvasH ?? activeCapture.height;

  return (
    <div className="flex h-full flex-col overflow-hidden">
      {/* Top Floating Liquid Glass Annotation Tool Pill */}
      <div className="flex shrink-0 items-center justify-center px-4 pt-3 pb-1">
        <div className="liquid-pill flex w-full flex-wrap items-center justify-between gap-2.5 rounded-2xl px-3 py-1.5">
          {/* Vector Tool Icons */}
          <div className="flex items-center gap-0.5 rounded-xl border border-white/[0.07] bg-black/35 p-1">
            {tools.map((tl) => {
              const Icon = tl.icon;
              const active = tool === tl.id;
              return (
                <button
                  key={tl.id}
                  title={tl.label}
                  onClick={() => setTool(tl.id)}
                  className={`flex h-8 w-8 items-center justify-center rounded-lg transition cursor-pointer ${
                    active
                      ? "liquid-rail-active"
                      : "text-[var(--text-secondary)] hover:bg-white/[0.08] hover:text-white"
                  }`}
                >
                  <Icon className="h-3.5 w-3.5" />
                </button>
              );
            })}
          </div>

          {/* Swatches, Liquid Stroke Slider, History & Zoom */}
          <div className="flex items-center gap-3">
            <div className="flex items-center gap-1.5 rounded-full border border-white/[0.08] bg-black/35 px-2.5 py-1.5">
              {SWATCHES.map((sw) => (
                <button
                  key={sw}
                  onClick={() => setColor(sw)}
                  style={{ backgroundColor: sw }}
                  className={`h-4 w-4 rounded-full border transition-transform cursor-pointer ${
                    color === sw
                      ? "scale-125 border-[var(--text-primary)] ring-2 ring-[var(--accent-primary)]/60"
                      : "border-white/25 hover:scale-110"
                  }`}
                />
              ))}
            </div>

            <div className="w-24">
              <LiquidSlider
                size="sm"
                min={2}
                max={12}
                value={strokeWidth}
                onStart={() => {
                  if (selectedId) commitHistorySnapshot();
                }}
                onChange={setStrokeWidth}
                title={`Stroke Size: ${strokeWidth}px`}
                ariaLabel="Stroke Width"
              />
            </div>

            <div className="flex items-center gap-0.5 border-l border-white/[0.08] pl-2">
              <GlassButton
                size="sm"
                variant="ghost"
                disabled={past.length === 0}
                onClick={undo}
                title={`${t("studio.actions.undo")} (Ctrl+Z)`}
              >
                <Undo2 className="h-3.5 w-3.5" />
              </GlassButton>
              <GlassButton
                size="sm"
                variant="ghost"
                disabled={future.length === 0}
                onClick={redo}
                title={`${t("studio.actions.redo")} (Ctrl+Y)`}
              >
                <Redo2 className="h-3.5 w-3.5" />
              </GlassButton>
              <GlassButton
                size="sm"
                variant="ghost"
                disabled={annotations.length === 0 && !cropRect}
                onClick={clearAll}
                title={t("studio.actions.clearAnnotations")}
              >
                <Trash2 className="h-3.5 w-3.5" />
              </GlassButton>
            </div>
          </div>

          {/* Right Export / OCR / Pin Pill Controls */}
          <div className="flex items-center gap-1.5">
            <GlassButton
              size="sm"
              variant="titanium"
              onClick={runStudioOcr}
              disabled={ocrLoading}
              className="rounded-full"
            >
              {ocrLoading ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <ScanText className="h-3.5 w-3.5" />
              )}
              OCR
            </GlassButton>
            <GlassButton
              size="sm"
              disabled={saving}
              onClick={() =>
                exportCanvas({ copyToClipboard: false, saveAsNew: true, pinAfter: true })
              }
              className="rounded-full"
            >
              <Pin className="h-3.5 w-3.5" />
              {t("overlay.pin")}
            </GlassButton>
            <GlassButton
              size="sm"
              disabled={saving}
              onClick={() =>
                exportCanvas({
                  copyToClipboard: true,
                  saveAsNew: false,
                  clipboardOnly: true,
                })
              }
              className="rounded-full"
            >
              <Copy className="h-3.5 w-3.5" />
              {t("studio.actions.copyImage")}
            </GlassButton>
            <GlassButton
              size="sm"
              disabled={saving}
              onClick={() => exportCanvas({ copyToClipboard: false, saveAsNew: false })}
              title={`${t("studio.actions.overwriteSave")} (Ctrl+S)`}
              className="rounded-full"
            >
              <Save className="h-3.5 w-3.5" />
              {t("overlay.save")}
            </GlassButton>
            <GlassButton
              size="sm"
              disabled={saving}
              onClick={() => void handleSaveAs()}
              title={`${t("studio.actions.saveAs")} (Ctrl+Shift+S)`}
              className="rounded-full"
            >
              <FolderOpen className="h-3.5 w-3.5" />
              {t("studio.actions.saveAs")}
            </GlassButton>
            <GlassButton
              size="sm"
              variant="primary"
              disabled={saving}
              onClick={() => exportCanvas({ copyToClipboard: true, saveAsNew: true })}
              className="rounded-full px-3.5"
            >
              <SaveAll className="h-3.5 w-3.5" />
              {t("studio.actions.exportImage")}
            </GlassButton>
          </div>
        </div>
      </div>

      {/* Center Canvas Stage + Detached Floating Right Liquid Inspector */}
      <div className="relative flex min-h-0 flex-1 overflow-hidden">
        {isDragOver && (
          <div className="pointer-events-none absolute inset-3 z-50 flex items-center justify-center rounded-2xl border-2 border-dashed border-[var(--accent-primary)] bg-[var(--accent-primary-bg)] backdrop-blur-sm">
            <span className="obsidian-elevated rounded-full px-4 py-2 text-xs font-semibold text-[var(--text-primary)]">
              {t("studio.dropHint")}
            </span>
          </div>
        )}
        {/* Interactive Canvas Viewport with Zoom & Pan */}
        <div
          ref={viewportRef}
          onWheel={handleViewportWheel}
          className={`liquid-dot-grid relative flex min-w-0 min-h-0 flex-1 items-center justify-center overflow-auto p-6 ${
            spaceDown ? "cursor-grab active:cursor-grabbing" : ""
          }`}
        >
          {imgError ? (
            <div className="obsidian-panel flex max-w-md flex-col items-center gap-3 rounded-2xl p-6 text-center">
              <AlertTriangle className="h-8 w-8 text-amber-400" />
              <p className="text-xs text-white/85">{imgError}</p>
              <GlassButton size="sm" onClick={() => setActiveTab("library")}>
                {t("studio.openLibrary")}
              </GlassButton>
            </div>
          ) : (
            <div className={`relative inline-flex shrink-0 ${fitMode ? "max-h-full max-w-full" : ""}`}>
              <canvas
                ref={canvasRef}
                onMouseDown={handleCanvasMouseDown}
                onDoubleClick={handleCanvasDoubleClick}
                style={
                  fitMode
                    ? undefined
                    : {
                        width: Math.round(canvasW * zoom),
                        height: Math.round(canvasH * zoom),
                      }
                }
                className={`${
                  fitMode ? "max-h-full max-w-full object-contain" : ""
                } rounded-xl shadow-[0_26px_76px_rgba(0,0,0,0.72)] ${
                  spaceDown
                    ? "cursor-grab"
                    : tool === "select"
                      ? "cursor-default"
                      : "cursor-crosshair"
                }`}
              />

              {/* Interactive OCR Bounding Boxes: clickable ONLY in Select tool so drawing/redacting over text is never blocked! */}
              {showOcrBoxes &&
                ocrBlocks.length > 0 &&
                !beautify.enabled &&
                !cropRect &&
                imgRef.current && (
                  <div className="pointer-events-none absolute inset-0">
                    {ocrBlocks.map((b, idx) => {
                      const iw = imgRef.current!.naturalWidth || 1;
                      const ih = imgRef.current!.naturalHeight || 1;
                      const interactive = tool === "select" && !spaceDown;
                      return (
                        <button
                          key={idx}
                          type="button"
                          title={interactive ? `${t("studio.clickToCopy")}: ${b.text}` : undefined}
                          onClick={async (e) => {
                            if (!interactive) return;
                            e.stopPropagation();
                            await api.copyText(b.text);
                            pushToast(t("toast.copiedText"), "success");
                          }}
                          style={{
                            left: `${(b.bbox[0] / iw) * 100}%`,
                            top: `${(b.bbox[1] / ih) * 100}%`,
                            width: `${(b.bbox[2] / iw) * 100}%`,
                            height: `${(b.bbox[3] / ih) * 100}%`,
                          }}
                          className={`${
                            interactive ? "pointer-events-auto cursor-pointer" : "pointer-events-none"
                          } absolute rounded border border-[var(--accent-primary-soft)]/70 bg-[var(--accent-primary)]/12 hover:bg-[var(--accent-primary)]/30 transition`}
                        />
                      );
                    })}
                  </div>
                )}
            </div>
          )}

          {/* Inline Multiline Text Callout Editor (replaces window.prompt) */}
          {inlineText && (
            <div
              style={{ left: inlineText.screenX, top: inlineText.screenY }}
              className="obsidian-elevated absolute z-40 w-64 rounded-xl border border-[var(--accent-primary)]/60 p-2 shadow-2xl"
              onMouseDown={(e) => e.stopPropagation()}
            >
              <textarea
                ref={textAreaRef}
                rows={2}
                value={inlineText.value}
                onChange={(e) =>
                  setInlineText({ ...inlineText, value: e.target.value })
                }
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    e.preventDefault();
                    setInlineText(null);
                  } else if (e.key === "Enter" && !e.shiftKey) {
                    e.preventDefault();
                    commitInlineText();
                  }
                }}
                placeholder={t("studio.textPlaceholder")}
                className="liquid-input w-full resize-none rounded-lg px-2.5 py-1.5 text-xs text-white"
              />
              <div className="mt-1.5 flex items-center justify-between text-[10px] text-[var(--text-muted)]">
                <span>Enter = OK • Shift+Enter = ↵</span>
                <div className="flex gap-1">
                  <button
                    type="button"
                    onClick={() => setInlineText(null)}
                    className="rounded px-2 py-0.5 text-white/60 hover:bg-white/10 cursor-pointer"
                  >
                    {t("overlay.cancel")}
                  </button>
                  <button
                    type="button"
                    onClick={commitInlineText}
                    className="rounded bg-[var(--accent-primary)] px-2 py-0.5 font-semibold text-[var(--accent-on-primary)] cursor-pointer"
                  >
                    OK
                  </button>
                </div>
              </div>
            </div>
          )}

          {/* Floating Bottom-Left Zoom Controls Pill */}
          {imgLoaded && (
            <div className="liquid-pill fixed bottom-5 left-20 z-30 flex items-center gap-1 rounded-full px-2 py-1 text-[11px]">
              <button
                type="button"
                onClick={() => {
                  setFitMode(false);
                  setZoom((z) => Math.max(0.25, Number((z - 0.25).toFixed(2))));
                }}
                title="Zoom Out"
                className="rounded-full p-1 text-white/75 hover:bg-white/10 hover:text-white cursor-pointer"
              >
                <ZoomOut className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                onClick={() => {
                  setFitMode((f) => !f);
                  setZoom(1);
                }}
                title="Toggle Fit / 100%"
                className="font-mono-tabular px-1.5 text-white/90 hover:text-[var(--accent-primary-soft)] cursor-pointer"
              >
                {fitMode ? "FIT" : `${Math.round(zoom * 100)}%`}
              </button>
              <button
                type="button"
                onClick={() => {
                  setFitMode(false);
                  setZoom((z) => Math.min(4, Number((z + 0.25).toFixed(2))));
                }}
                title="Zoom In"
                className="rounded-full p-1 text-white/75 hover:bg-white/10 hover:text-white cursor-pointer"
              >
                <ZoomIn className="h-3.5 w-3.5" />
              </button>
              {!fitMode && (
                <button
                  type="button"
                  onClick={() => {
                    setFitMode(true);
                    setZoom(1);
                  }}
                  title="Fit to Viewport"
                  className="rounded-full p-1 text-[var(--accent-primary-soft)] hover:bg-white/10 cursor-pointer"
                >
                  <Maximize className="h-3 w-3" />
                </button>
              )}
            </div>
          )}
        </div>

        {/* Floating Right Liquid Glass Inspector Drawer (Beautify & Local OCR) */}
        <aside className="obsidian-panel m-3 ml-0 flex w-72 shrink-0 flex-col overflow-hidden rounded-2xl">
          <div className="border-b border-white/[0.07] p-2">
            <LiquidSegmented
              fullWidth
              size="sm"
              value={rightTab}
              onChange={setRightTab}
              options={[
                {
                  value: "beautify",
                  label: t("studio.beautify.title").split(" ")[0],
                  icon: <Sparkles className="h-3.5 w-3.5 text-[var(--accent-primary-soft)]" />,
                },
                {
                  value: "ocr",
                  label: t("studio.ocrPanel.title"),
                  icon: <ScanText className="h-3.5 w-3.5 text-[var(--accent-titanium)]" />,
                },
              ]}
            />
          </div>

          <div className="flex-1 overflow-y-auto p-4 space-y-4">
            {rightTab === "beautify" ? (
              <>
                <div className="flex items-center justify-between rounded-xl border border-white/[0.08] bg-black/30 px-3 py-2.5 text-xs font-medium text-white">
                  <span>{t("studio.beautify.enable")}</span>
                  <LiquidToggle
                    size="sm"
                    checked={beautify.enabled}
                    onChange={(enabled) => updateBeautify({ enabled })}
                  />
                </div>

                <div className="space-y-2">
                  <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                    {t("studio.beautify.preset")}
                  </span>
                  <div className="grid grid-cols-3 gap-2">
                    {BEAUTIFY_PRESETS.map((p) => (
                      <button
                        key={p.id}
                        onClick={() => updateBeautify({ enabled: true, preset: p.id })}
                        title={p.label}
                        className={`h-12 rounded-xl border transition cursor-pointer ${
                          beautify.preset === p.id && beautify.enabled
                            ? "border-[var(--accent-primary-soft)] ring-2 ring-[var(--accent-primary-glow)] scale-[1.03]"
                            : "border-white/15 hover:border-white/35"
                        }`}
                        style={{ background: p.swatch }}
                      />
                    ))}
                  </div>
                </div>

                <div className="space-y-3.5">
                  <div className="space-y-1 text-xs">
                    <div className="flex justify-between text-[var(--text-secondary)]">
                      <span>{t("studio.beautify.padding")}</span>
                      <span className="font-mono-tabular text-white">
                        {beautify.padding}px
                      </span>
                    </div>
                    <LiquidSlider
                      size="sm"
                      min={0}
                      max={120}
                      value={beautify.padding}
                      onChange={(padding) => updateBeautify({ enabled: true, padding })}
                    />
                  </div>

                  <div className="space-y-1 text-xs">
                    <div className="flex justify-between text-[var(--text-secondary)]">
                      <span>{t("studio.beautify.radius")}</span>
                      <span className="font-mono-tabular text-white">
                        {beautify.borderRadius}px
                      </span>
                    </div>
                    <LiquidSlider
                      size="sm"
                      min={0}
                      max={32}
                      value={beautify.borderRadius}
                      onChange={(borderRadius) =>
                        updateBeautify({ enabled: true, borderRadius })
                      }
                    />
                  </div>

                  <div className="space-y-1 text-xs">
                    <div className="flex justify-between text-[var(--text-secondary)]">
                      <span>{t("studio.beautify.shadow")}</span>
                      <span className="font-mono-tabular text-white">
                        {beautify.shadow}%
                      </span>
                    </div>
                    <LiquidSlider
                      size="sm"
                      min={0}
                      max={100}
                      value={beautify.shadow}
                      onChange={(shadow) => updateBeautify({ enabled: true, shadow })}
                    />
                  </div>

                  <div className="flex items-center justify-between rounded-xl border border-white/[0.08] bg-black/25 px-3 py-2 text-xs text-white/90">
                    <span>{t("studio.beautify.frame")}</span>
                    <LiquidToggle
                      size="sm"
                      checked={beautify.windowFrame}
                      onChange={(windowFrame) =>
                        updateBeautify({ enabled: true, windowFrame })
                      }
                    />
                  </div>

                  <div className="space-y-1.5">
                    <span className="text-[11px] text-[var(--text-secondary)]">
                      {t("studio.beautify.ratio")}
                    </span>
                    <LiquidSegmented
                      fullWidth
                      size="xs"
                      value={beautify.aspectRatio}
                      onChange={(aspectRatio) =>
                        updateBeautify({ enabled: true, aspectRatio })
                      }
                      options={[
                        { value: "auto", label: "Auto" },
                        { value: "16:9", label: "16:9" },
                        { value: "4:3", label: "4:3" },
                        { value: "1:1", label: "1:1" },
                      ]}
                    />
                  </div>
                </div>
              </>
            ) : (
              <>
                <GlassButton
                  variant="primary"
                  size="sm"
                  className="w-full"
                  disabled={ocrLoading}
                  onClick={runStudioOcr}
                >
                  {ocrLoading ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <ScanText className="h-3.5 w-3.5" />
                  )}
                  {ocrLoading
                    ? t("studio.ocrPanel.scanning")
                    : t("studio.ocrPanel.scan")}
                </GlassButton>

                <div className="space-y-2">
                  <div className="flex items-center justify-between rounded-xl border border-white/[0.07] bg-black/25 px-3 py-2 text-xs text-white/90">
                    <span>{t("studio.ocrPanel.showBoxes")}</span>
                    <LiquidToggle
                      size="sm"
                      checked={showOcrBoxes}
                      onChange={setShowOcrBoxes}
                    />
                  </div>
                  <div className="flex items-center justify-between rounded-xl border border-white/[0.07] bg-black/25 px-3 py-2 text-xs text-white/90">
                    <span>{t("studio.ocrPanel.codeMode")}</span>
                    <LiquidToggle size="sm" checked={codeMode} onChange={setCodeMode} />
                  </div>
                </div>

                {ocrElapsed !== null && (
                  <div className="flex items-center gap-1.5 rounded-xl border border-emerald-400/30 bg-emerald-500/12 px-3 py-2 text-[11px] text-emerald-300">
                    <Check className="h-3.5 w-3.5" />
                    {t("studio.ocrPanel.blocksFound", {
                      count: ocrBlocks.length,
                      ms: ocrElapsed,
                    })}
                  </div>
                )}

                {ocrText ? (
                  <div className="space-y-2">
                    <textarea
                      value={ocrText}
                      onChange={(e) => setOcrText(e.target.value)}
                      rows={12}
                      className="liquid-input font-mono-tabular w-full rounded-xl p-3 text-xs leading-relaxed select-text"
                    />
                    <GlassButton
                      variant="primary"
                      size="sm"
                      className="w-full"
                      onClick={async () => {
                        await api.copyText(ocrText);
                        pushToast(t("toast.copiedText"), "success");
                      }}
                    >
                      <Copy className="h-3.5 w-3.5" />
                      {t("studio.ocrPanel.copyAll")}
                    </GlassButton>
                  </div>
                ) : (
                  <p className="rounded-xl border border-white/[0.06] bg-black/25 p-3 text-xs leading-relaxed text-[var(--text-secondary)]">
                    {t("studio.ocrPanel.noText")}
                  </p>
                )}
              </>
            )}
          </div>
        </aside>
      </div>
    </div>
  );
}
