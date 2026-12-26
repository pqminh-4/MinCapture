import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Copy,
  Download,
  PenTool,
  ScanText,
  Pin,
  QrCode,
  Video,
  ScrollText,
  X,
  Maximize2,
  Check,
  Loader2,
  AlertTriangle,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "../../lib/tauri-api";
import { sessionFrameUrl } from "../../lib/media-url";
import { safeListen } from "../../lib/tauri-runtime";
import { useSyncWindowSettings } from "../../lib/window-sync";
import {
  nextColorFormat,
  rgbToHex,
  rgbToHsl,
  rgbToOklch,
  type ColorFormat,
} from "../../lib/color-utils";
import type { CaptureSessionPayload, OcrResult, WindowRectInfo } from "../../lib/types";

export { rgbToHex, rgbToHsl, rgbToOklch };

interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

type DragMode = "none" | "create" | "move" | "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w";

export function OverlayWindow() {
  const { t } = useTranslation();
  const settings = useSyncWindowSettings();
  const [session, setSession] = useState<CaptureSessionPayload | null>(null);
  const [frameLoaded, setFrameLoaded] = useState(false);
  const [frameError, setFrameError] = useState<string | null>(null);

  const [viewport, setViewport] = useState(() => ({
    w: Math.max(window.innerWidth, 1),
    h: Math.max(window.innerHeight, 1),
  }));

  const [cursor, setCursor] = useState({ x: 0, y: 0 });
  const [selection, setSelection] = useState<Rect | null>(null);
  const [hoveredWindow, setHoveredWindow] = useState<WindowRectInfo | null>(null);
  const [dragMode, setDragMode] = useState<DragMode>("none");
  const dragOriginRef = useRef<{ mx: number; my: number; rect: Rect }>({
    mx: 0,
    my: 0,
    rect: { x: 0, y: 0, w: 0, h: 0 },
  });

  const [pixelInfo, setPixelInfo] = useState({ r: 10, g: 12, b: 18, hex: "#0A0C12" });
  const [colorFormat, setColorFormat] = useState<ColorFormat>("HEX");
  const [ocrRunning, setOcrRunning] = useState(false);
  const [ocrResult, setOcrResult] = useState<OcrResult | null>(null);
  const [qrResult, setQrResult] = useState<string | null>(null);
  const [statusMessage, setStatusMessage] = useState<string | null>(null);

  const frameCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const loupeCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const loadSeqRef = useRef(0);

  // Track real WebView viewport size whenever SetWindowPos resizes the overlay across monitors
  useEffect(() => {
    const syncViewport = () => {
      setViewport({
        w: Math.max(window.innerWidth, 1),
        h: Math.max(window.innerHeight, 1),
      });
    };
    window.addEventListener("resize", syncViewport);
    return () => window.removeEventListener("resize", syncViewport);
  }, []);

  const resetOverlayState = useCallback(() => {
    setSelection(null);
    setHoveredWindow(null);
    setDragMode("none");
    setOcrRunning(false);
    setOcrResult(null);
    setQrResult(null);
    setStatusMessage(null);
    setFrameError(null);
  }, []);

  const loadSession = useCallback(
    (payload: CaptureSessionPayload) => {
      resetOverlayState();
      setFrameLoaded(false);
      setSession(payload);
      setViewport({
        w: Math.max(window.innerWidth, 1),
        h: Math.max(window.innerHeight, 1),
      });

      const seq = ++loadSeqRef.current;
      const img = new Image();
      img.crossOrigin = "anonymous";
      img.onload = () => {
        if (loadSeqRef.current !== seq) return;
        const canvas = frameCanvasRef.current;
        if (canvas) {
          canvas.width = payload.width;
          canvas.height = payload.height;
          const ctx = canvas.getContext("2d", { willReadFrequently: true });
          if (ctx) {
            ctx.drawImage(img, 0, 0, payload.width, payload.height);
          }
        }
        setFrameLoaded(true);
      };
      img.onerror = () => {
        if (loadSeqRef.current !== seq) return;
        setFrameError("Failed loading frozen capture frame. Press Esc to retry.");
      };
      img.src = sessionFrameUrl(payload.sessionId);
    },
    [resetOverlayState]
  );

  useEffect(() => {
    let cancelled = false;
    api
      .getActiveSession()
      .then((s) => {
        if (!cancelled && s) loadSession(s);
      })
      .catch(() => {});
    const unlisten = safeListen<CaptureSessionPayload>(
      "mincapture://session-ready",
      (ev) => {
        if (!cancelled) loadSession(ev.payload);
      }
    );
    return () => {
      cancelled = true;
      unlisten.then((u) => u()).catch(() => {});
    };
  }, [loadSession]);

  const toPhysical = useCallback(
    (cssX: number, cssY: number) => {
      if (!session) return { px: 0, py: 0 };
      const sx = session.width / viewport.w;
      const sy = session.height / viewport.h;
      return {
        px: Math.max(0, Math.min(session.width - 1, Math.round(cssX * sx))),
        py: Math.max(0, Math.min(session.height - 1, Math.round(cssY * sy))),
      };
    },
    [session, viewport.h, viewport.w]
  );

  const physicalRectToCss = useCallback(
    (r: { x: number; y: number; width: number; height: number }): Rect => {
      if (!session) return { x: 0, y: 0, w: 0, h: 0 };
      const sx = viewport.w / Math.max(session.width, 1);
      const sy = viewport.h / Math.max(session.height, 1);
      return {
        x: Math.round((r.x - session.virtualX) * sx),
        y: Math.round((r.y - session.virtualY) * sy),
        w: Math.round(r.width * sx),
        h: Math.round(r.height * sy),
      };
    },
    [session, viewport.h, viewport.w]
  );

  const cssRectToPhysical = useCallback(
    (r: Rect) => {
      if (!session) return { x: 0, y: 0, width: 1, height: 1 };
      const sx = session.width / viewport.w;
      const sy = session.height / viewport.h;
      const x = Math.max(0, Math.min(session.width - 1, Math.round(r.x * sx)));
      const y = Math.max(0, Math.min(session.height - 1, Math.round(r.y * sy)));
      const width = Math.max(1, Math.min(session.width - x, Math.round(r.w * sx)));
      const height = Math.max(1, Math.min(session.height - y, Math.round(r.h * sy)));
      return { x, y, width, height };
    },
    [session, viewport.h, viewport.w]
  );

  // Update 8x Pixel Loupe canvas directly from frozen frame canvas (edge-accurate pixel targeting)
  const updateLoupe = useCallback(
    (cssX: number, cssY: number) => {
      const src = frameCanvasRef.current;
      const loupe = loupeCanvasRef.current;
      if (!src || !loupe || !session || !frameLoaded) return;

      const { px, py } = toPhysical(cssX, cssY);
      const srcCtx = src.getContext("2d", { willReadFrequently: true });
      const lCtx = loupe.getContext("2d");
      if (!srcCtx || !lCtx) return;

      const grid = 15;
      const half = 7;
      const cell = 9;
      loupe.width = grid * cell;
      loupe.height = grid * cell;

      const sx = Math.max(0, Math.min(Math.max(0, session.width - grid), px - half));
      const sy = Math.max(0, Math.min(Math.max(0, session.height - grid), py - half));
      const readW = Math.min(grid, session.width - sx);
      const readH = Math.min(grid, session.height - sy);
      if (readW <= 0 || readH <= 0) return;

      const data = srcCtx.getImageData(sx, sy, readW, readH).data;

      lCtx.clearRect(0, 0, loupe.width, loupe.height);
      for (let gy = 0; gy < readH; gy++) {
        for (let gx = 0; gx < readW; gx++) {
          const i = (gy * readW + gx) * 4;
          lCtx.fillStyle = `rgb(${data[i]},${data[i + 1]},${data[i + 2]})`;
          lCtx.fillRect(gx * cell, gy * cell, cell, cell);
        }
      }

      // Subtle pixel grid lines
      lCtx.strokeStyle = "rgba(255,255,255,0.09)";
      lCtx.lineWidth = 1;
      for (let k = 0; k <= grid; k++) {
        lCtx.beginPath();
        lCtx.moveTo(k * cell + 0.5, 0);
        lCtx.lineTo(k * cell + 0.5, grid * cell);
        lCtx.stroke();
        lCtx.beginPath();
        lCtx.moveTo(0, k * cell + 0.5);
        lCtx.lineTo(grid * cell, k * cell + 0.5);
        lCtx.stroke();
      }

      // Exact cursor pixel inside clamped loupe grid (accurate even at screen corners/edges!)
      const targetGx = Math.max(0, Math.min(readW - 1, px - sx));
      const targetGy = Math.max(0, Math.min(readH - 1, py - sy));
      lCtx.strokeStyle = "#d4455d";
      lCtx.lineWidth = 2;
      lCtx.strokeRect(targetGx * cell + 1, targetGy * cell + 1, cell - 2, cell - 2);

      const ci = (targetGy * readW + targetGx) * 4;
      const r = data[ci] ?? 0;
      const g = data[ci + 1] ?? 0;
      const b = data[ci + 2] ?? 0;
      setPixelInfo({ r, g, b, hex: rgbToHex(r, g, b) });
    },
    [frameLoaded, session, toPhysical]
  );

  const closeOverlay = useCallback(
    async (restoreMain = true) => {
      resetOverlayState();
      await api.hideOverlayWindow(restoreMain);
    },
    [resetOverlayState]
  );

  const commitAction = useCallback(
    async (action: "save" | "copy" | "studio" | "pin") => {
      if (!session || !selection || selection.w < 4 || selection.h < 4) return;
      const phys = cssRectToPhysical(selection);
      try {
        await api.commitRegionCapture({
          sessionId: session.sessionId,
          x: phys.x,
          y: phys.y,
          width: phys.width,
          height: phys.height,
          action,
          sourceApp: hoveredWindow?.process_name ?? null,
        });
        resetOverlayState();
      } catch (err) {
        setStatusMessage(String(err));
      }
    },
    [cssRectToPhysical, hoveredWindow, resetOverlayState, selection, session]
  );

  const runOcrOnSelection = useCallback(
    async (targetRect?: Rect) => {
      const r = targetRect ?? selection;
      if (!session || !r || r.w < 6 || r.h < 6) return;
      const phys = cssRectToPhysical(r);
      setOcrRunning(true);
      setOcrResult(null);
      try {
        const res = await api.ocrSessionRegion({
          sessionId: session.sessionId,
          x: phys.x,
          y: phys.y,
          width: phys.width,
          height: phys.height,
          preserveCodeIndent: settings?.ocr.preserveCodeIndent ?? true,
        });
        setOcrResult(res);
        if (res.fullText.trim()) {
          // Backend auto-copies when settings.ocr.autoCopy is enabled; avoid duplicate clipboard lock
          if (settings && !settings.ocr.autoCopy) {
            await api.copyText(res.fullText);
          }
          setStatusMessage(t("toast.ocrSuccess", { ms: res.elapsedMs }));
        } else {
          setStatusMessage(t("overlay.noTextFound"));
        }
      } catch (err) {
        setStatusMessage(String(err));
      } finally {
        setOcrRunning(false);
      }
    },
    [cssRectToPhysical, selection, session, settings, t]
  );

  const runQrOnSelection = useCallback(async () => {
    if (!session || !selection || selection.w < 10 || selection.h < 10) return;
    const phys = cssRectToPhysical(selection);
    try {
      const decoded = await api.scanQrInSession({
        sessionId: session.sessionId,
        x: phys.x,
        y: phys.y,
        width: phys.width,
        height: phys.height,
      });
      if (decoded) {
        setQrResult(decoded);
        await api.copyText(decoded);
        setStatusMessage(t("toast.qrDetected", { text: decoded }));
      } else {
        setStatusMessage(t("toast.noQrFound"));
      }
    } catch (err) {
      setStatusMessage(String(err));
    }
  }, [cssRectToPhysical, selection, session, t]);

  // Compute CSS bounds of each monitor so loupe, toolbar, guidance pill & result card stay within activeMonitor
  const monitorCssRects = useMemo(() => {
    if (!session || session.monitors.length === 0) {
      return [
        {
          left: 0,
          top: 0,
          right: viewport.w,
          bottom: viewport.h,
          isPrimary: true,
          physX: session?.virtualX ?? 0,
          physY: session?.virtualY ?? 0,
          physW: session?.width ?? viewport.w,
          physH: session?.height ?? viewport.h,
        },
      ];
    }
    return session.monitors.map((m) => {
      const r = physicalRectToCss(m);
      return {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
        isPrimary: m.is_primary,
        physX: m.x,
        physY: m.y,
        physW: m.width,
        physH: m.height,
      };
    });
  }, [physicalRectToCss, session, viewport.h, viewport.w]);

  const activeMonitor = useMemo(() => {
    const refX = selection ? selection.x + selection.w / 2 : cursor.x;
    const refY = selection ? selection.y + selection.h / 2 : cursor.y;
    const hit = monitorCssRects.find(
      (m) => refX >= m.left && refX <= m.right && refY >= m.top && refY <= m.bottom
    );
    return hit ?? monitorCssRects.find((m) => m.isPrimary) ?? monitorCssRects[0];
  }, [cursor.x, cursor.y, monitorCssRects, selection]);

  const startRecordingForRect = useCallback(
    async (target?: Rect, useActiveMonitorFullscreen = false) => {
      if (!session) return;
      let recX: number;
      let recY: number;
      let recW: number;
      let recH: number;
      if (useActiveMonitorFullscreen) {
        recX = activeMonitor.physX;
        recY = activeMonitor.physY;
        recW = activeMonitor.physW;
        recH = activeMonitor.physH;
      } else {
        const r = target ?? selection;
        if (!r || r.w < 16 || r.h < 16) return;
        const phys = cssRectToPhysical(r);
        recX = phys.x + session.virtualX;
        recY = phys.y + session.virtualY;
        recW = phys.width;
        recH = phys.height;
      }

      try {
        await api.hideOverlayWindow(false);
        resetOverlayState();
        await api.startRecording({ x: recX, y: recY, width: recW, height: recH });
      } catch (err) {
        console.error("Failed starting recording:", err);
        setStatusMessage(String(err));
        await api.showMainWindow();
      }
    },
    [activeMonitor, cssRectToPhysical, resetOverlayState, selection, session]
  );

  const startScrollingForRect = useCallback(async () => {
    if (!session || !selection) return;
    if (selection.w < 48 || selection.h < 48) {
      setStatusMessage(t("overlay.scrollMinSize"));
      return;
    }
    const phys = cssRectToPhysical(selection);
    await closeOverlay(false);
    try {
      await api.runScrollingCapture({
        x: phys.x + session.virtualX,
        y: phys.y + session.virtualY,
        width: phys.width,
        height: phys.height,
      });
    } catch (err) {
      console.error("Scroll capture error:", err);
      await api.showMainWindow();
    }
  }, [closeOverlay, cssRectToPhysical, selection, session, t]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        void closeOverlay();
      } else if (e.key === "Enter" && selection && selection.w > 4) {
        e.preventDefault();
        if (session?.mode === "ocr") void runOcrOnSelection();
        else if (session?.mode === "record") void startRecordingForRect();
        else if (session?.mode === "scroll") void startScrollingForRect();
        else void commitAction("studio");
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "c") {
        e.preventDefault();
        if (ocrResult?.fullText) {
          void api.copyText(ocrResult.fullText);
        } else if (selection) {
          void commitAction("copy");
        }
      } else if (e.key.toLowerCase() === "c" && session?.mode === "color") {
        setColorFormat((f) => nextColorFormat(f));
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    closeOverlay,
    commitAction,
    ocrResult,
    runOcrOnSelection,
    selection,
    session,
    startRecordingForRect,
    startScrollingForRect,
  ]);

  const handleMouseMove = (e: React.MouseEvent) => {
    const mx = Math.max(0, Math.min(viewport.w, e.clientX));
    const my = Math.max(0, Math.min(viewport.h, e.clientY));
    setCursor({ x: mx, y: my });
    updateLoupe(mx, my);

    if (dragMode === "none") {
      if (!selection && session && session.mode !== "color") {
        const { px, py } = toPhysical(mx, my);
        const absX = px + session.virtualX;
        const absY = py + session.virtualY;
        const hit =
          session.windows.find(
            (w) =>
              absX >= w.x &&
              absX <= w.x + w.width &&
              absY >= w.y &&
              absY <= w.y + w.height
          ) || null;
        setHoveredWindow(hit);
      }
      return;
    }

    const { mx: ox, my: oy, rect: orig } = dragOriginRef.current;
    const dx = mx - ox;
    const dy = my - oy;

    if (dragMode === "create") {
      const x = Math.min(ox, mx);
      const y = Math.min(oy, my);
      const w = Math.abs(mx - ox);
      const h = Math.abs(my - oy);
      setSelection({ x, y, w, h });
    } else if (dragMode === "move") {
      setSelection({
        x: Math.max(0, Math.min(viewport.w - orig.w, orig.x + dx)),
        y: Math.max(0, Math.min(viewport.h - orig.h, orig.y + dy)),
        w: orig.w,
        h: orig.h,
      });
    } else {
      let { x, y, w, h } = orig;
      if (dragMode.includes("e")) {
        w = Math.max(12, Math.min(viewport.w - orig.x, orig.w + dx));
      }
      if (dragMode.includes("s")) {
        h = Math.max(12, Math.min(viewport.h - orig.y, orig.h + dy));
      }
      if (dragMode.includes("w")) {
        const nx = Math.max(0, Math.min(orig.x + orig.w - 12, orig.x + dx));
        w = orig.x + orig.w - nx;
        x = nx;
      }
      if (dragMode.includes("n")) {
        const ny = Math.max(0, Math.min(orig.y + orig.h - 12, orig.y + dy));
        h = orig.y + orig.h - ny;
        y = ny;
      }
      setSelection({ x, y, w, h });
    }
  };

  const formattedColor = useMemo(() => {
    if (colorFormat === "HEX") return pixelInfo.hex;
    if (colorFormat === "RGB") return `rgb(${pixelInfo.r}, ${pixelInfo.g}, ${pixelInfo.b})`;
    if (colorFormat === "HSL") return rgbToHsl(pixelInfo.r, pixelInfo.g, pixelInfo.b);
    return rgbToOklch(pixelInfo.r, pixelInfo.g, pixelInfo.b);
  }, [colorFormat, pixelInfo]);

  const handleMouseDown = async (e: React.MouseEvent) => {
    if (e.button === 2) {
      if (session?.mode === "color") {
        setColorFormat((f) => nextColorFormat(f));
      } else {
        await closeOverlay();
      }
      return;
    }
    if (e.button !== 0) return;

    // Color picker instant copy on click (HEX / RGB / HSL / OKLCH)
    if (session?.mode === "color") {
      try {
        await api.copyText(formattedColor);
        setStatusMessage(t("toast.copiedColor", { color: formattedColor }));
        window.setTimeout(() => {
          void closeOverlay();
        }, 220);
      } catch (err) {
        setStatusMessage(String(err));
      }
      return;
    }

    const mx = e.clientX;
    const my = e.clientY;
    setOcrResult(null);
    setQrResult(null);
    setStatusMessage(null);

    dragOriginRef.current = { mx, my, rect: { x: mx, y: my, w: 0, h: 0 } };
    setSelection({ x: mx, y: my, w: 0, h: 0 });
    setDragMode("create");
  };

  const finishDrag = useCallback(() => {
    if (dragMode === "none") return;
    if (dragMode === "create") {
      // Single click without drag -> Snap to hovered smart window!
      if ((!selection || (selection.w < 8 && selection.h < 8)) && hoveredWindow) {
        const snapped = physicalRectToCss(hoveredWindow);
        setSelection(snapped);
        setDragMode("none");
        if (session?.mode === "ocr") {
          void runOcrOnSelection(snapped);
        }
        return;
      }
      if (selection && selection.w >= 8 && selection.h >= 8 && session?.mode === "ocr") {
        setDragMode("none");
        void runOcrOnSelection(selection);
        return;
      }
    }
    setDragMode("none");
  }, [dragMode, hoveredWindow, physicalRectToCss, runOcrOnSelection, selection, session]);

  useEffect(() => {
    if (dragMode === "none") return;
    const onWinUp = () => finishDrag();
    window.addEventListener("mouseup", onWinUp);
    return () => window.removeEventListener("mouseup", onWinUp);
  }, [dragMode, finishDrag]);

  const startHandleDrag = (mode: DragMode, e: React.MouseEvent) => {
    e.stopPropagation();
    if (!selection) return;
    dragOriginRef.current = { mx: e.clientX, my: e.clientY, rect: { ...selection } };
    setDragMode(mode);
  };

  const activeBox = useMemo<Rect | null>(() => {
    if (selection && selection.w >= 4 && selection.h >= 4) return selection;
    if (hoveredWindow && dragMode === "none" && session?.mode !== "color") {
      return physicalRectToCss(hoveredWindow);
    }
    return null;
  }, [dragMode, hoveredWindow, physicalRectToCss, selection, session]);

  const physDims = useMemo(() => {
    if (!activeBox) return null;
    return cssRectToPhysical(activeBox);
  }, [activeBox, cssRectToPhysical]);

  const hintText =
    session?.mode === "ocr"
      ? t("overlay.hintOcr")
      : session?.mode === "color"
        ? t("overlay.hintColor")
        : session?.mode === "record"
          ? t("overlay.hintRecord")
          : session?.mode === "scroll"
            ? t("overlay.hintScroll")
            : t("overlay.hintRegion");

  const showLoupe =
    frameLoaded &&
    (session?.mode === "color" || dragMode === "create" || (!selection && dragMode === "none"));

  // Smart per-monitor loupe positioning: flips cleanly above Windows 11 taskbar & clamps inside active monitor
  const LOUPE_W = 176;
  const LOUPE_H = 212;
  const LOUPE_GAP = 20;
  const EDGE_PAD = 12;
  const BOTTOM_SAFE_PAD = 60;

  const rawLoupeLeft =
    cursor.x + LOUPE_GAP + LOUPE_W + EDGE_PAD > activeMonitor.right
      ? cursor.x - LOUPE_GAP - LOUPE_W
      : cursor.x + LOUPE_GAP;
  const rawLoupeTop =
    cursor.y + LOUPE_GAP + LOUPE_H + BOTTOM_SAFE_PAD > activeMonitor.bottom
      ? cursor.y - LOUPE_GAP - LOUPE_H
      : cursor.y + LOUPE_GAP;

  const loupeLeft = Math.max(
    activeMonitor.left + EDGE_PAD,
    Math.min(activeMonitor.right - LOUPE_W - EDGE_PAD, rawLoupeLeft)
  );
  const loupeTop = Math.max(
    activeMonitor.top + EDGE_PAD,
    Math.min(activeMonitor.bottom - LOUPE_H - BOTTOM_SAFE_PAD, rawLoupeTop)
  );

  const activeMonitorCenterX = Math.round((activeMonitor.left + activeMonitor.right) / 2);

  // Clamp Action Toolbar strictly inside activeMonitor bounds
  const TOOLBAR_EST_W = session?.mode === "record" || session?.mode === "scroll" ? 210 : 470;
  const toolbarLeft = selection
    ? Math.max(
        activeMonitor.left + EDGE_PAD,
        Math.min(
          activeMonitor.right - TOOLBAR_EST_W - EDGE_PAD,
          selection.x + selection.w - TOOLBAR_EST_W
        )
      )
    : activeMonitor.left + EDGE_PAD;
  const toolbarTop = selection
    ? selection.y + selection.h + 58 < activeMonitor.bottom - 40
      ? selection.y + selection.h + 12
      : Math.max(activeMonitor.top + 56, selection.y - 52)
    : activeMonitor.top + 56;

  return (
    <div
      onMouseMove={handleMouseMove}
      onMouseDown={handleMouseDown}
      onMouseUp={finishDrag}
      onContextMenu={(e) => e.preventDefault()}
      className="dark-surface relative h-screen w-screen overflow-hidden select-none cursor-crosshair bg-black"
    >
      {/* Frozen Multi-Monitor Frame */}
      <canvas
        ref={frameCanvasRef}
        className="pointer-events-none fixed inset-0 h-full w-full"
      />

      {/* Obsidian Smoked Dimming Veil with Transparent Cutout */}
      {activeBox ? (
        <>
          <div
            className="pointer-events-none fixed left-0 right-0 top-0 bg-[#05060b]/55"
            style={{ height: Math.max(0, activeBox.y) }}
          />
          <div
            className="pointer-events-none fixed bottom-0 left-0 right-0 bg-[#05060b]/55"
            style={{ top: activeBox.y + activeBox.h }}
          />
          <div
            className="pointer-events-none fixed left-0 bg-[#05060b]/55"
            style={{ top: activeBox.y, height: activeBox.h, width: Math.max(0, activeBox.x) }}
          />
          <div
            className="pointer-events-none fixed right-0 bg-[#05060b]/55"
            style={{ top: activeBox.y, height: activeBox.h, left: activeBox.x + activeBox.w }}
          />
        </>
      ) : (
        <div className="pointer-events-none fixed inset-0 bg-[#05060b]/42" />
      )}

      {/* Frame Load Error Banner */}
      {frameError && (
        <div
          style={{ left: activeMonitorCenterX, top: activeMonitor.top + 72 }}
          className="obsidian-elevated fixed z-50 flex -translate-x-1/2 items-center gap-2 rounded-2xl border border-rose-400/40 px-4 py-2 text-xs text-rose-200"
        >
          <AlertTriangle className="h-4 w-4 text-rose-400" />
          <span>{frameError}</span>
        </div>
      )}

      {/* Top Floating Obsidian Guidance Pill (centered on active monitor, never split across dual-monitor bezel) */}
      <div
        style={{ left: activeMonitorCenterX, top: activeMonitor.top + 16 }}
        className="pointer-events-none fixed z-30 -translate-x-1/2"
      >
        <div className="obsidian-elevated flex items-center gap-3 rounded-full px-4 py-1.5 text-xs text-white/90 whitespace-nowrap">
          <span className="h-2 w-2 rounded-full bg-[var(--accent-primary)] shadow-[0_0_10px_var(--accent-primary)]" />
          <span>{hintText}</span>
          {session?.mode === "color" && frameLoaded && (
            <div className="ml-1 flex items-center gap-2 rounded-full border border-white/15 bg-black/50 px-2.5 py-0.5 font-mono-tabular text-[11px]">
              <span
                className="h-3 w-3 rounded-sm border border-white/30"
                style={{ backgroundColor: pixelInfo.hex }}
              />
              <span className="font-semibold text-white">{formattedColor}</span>
              <span className="text-[var(--accent-titanium)]">[C / R-Click] {colorFormat}</span>
            </div>
          )}
          {session?.mode === "record" && (
            <button
              onMouseDown={(e) => e.stopPropagation()}
              onClick={() => void startRecordingForRect(undefined, true)}
              className="pointer-events-auto ml-1 inline-flex items-center gap-1 rounded-full bg-rose-500/85 px-2.5 py-0.5 text-[11px] font-medium text-white hover:bg-rose-500 cursor-pointer"
            >
              <Maximize2 className="h-3 w-3" />
              {t("overlay.fullscreenBtn")}
            </button>
          )}
        </div>
      </div>

      {/* Active Selection / Smart Window Snap Frame */}
      {activeBox && (
        <div
          onMouseDown={(e) => selection && startHandleDrag("move", e)}
          style={{
            left: activeBox.x,
            top: activeBox.y,
            width: activeBox.w,
            height: activeBox.h,
          }}
          className={`fixed z-20 transition-[border-color] duration-100 ${
            selection ? "cursor-move" : "pointer-events-none"
          } border-[1.5px] border-[var(--accent-primary-soft)] shadow-[0_0_0_1px_rgba(0,0,0,0.6),0_0_28px_-4px_var(--accent-primary-glow)]`}
        >
          {/* Dimensions & Window Name Pill */}
          {physDims && (
            <div className="pointer-events-none absolute -top-8 left-0 flex items-center gap-2 rounded-lg border border-white/15 bg-[#0a0c13]/90 px-2.5 py-1 font-mono-tabular text-[11px] text-white backdrop-blur-md shadow-lg whitespace-nowrap">
              <span className="text-[var(--accent-titanium)]">
                {physDims.width} × {physDims.height}
              </span>
              {hoveredWindow && !selection && (
                <span className="max-w-[220px] truncate text-white/70">
                  • {hoveredWindow.process_name || hoveredWindow.title}
                </span>
              )}
            </div>
          )}

          {/* Studio Crimson OCR Laser Sweep */}
          {ocrRunning && (
            <div className="pointer-events-none absolute inset-0 overflow-hidden bg-[#d4455d]/12">
              <div className="animate-ocr-laser h-10 w-full bg-gradient-to-b from-transparent via-[#d4455d]/75 to-[#6882a4]/85 blur-[1px]" />
              <div className="absolute inset-0 flex items-center justify-center">
                <div className="obsidian-elevated flex items-center gap-2 rounded-full px-3.5 py-1.5 text-xs text-white">
                  <Loader2 className="h-3.5 w-3.5 animate-spin text-[var(--accent-primary-soft)]" />
                  {t("overlay.scanningOcr")}
                </div>
              </div>
            </div>
          )}

          {/* 8 Resize Handles when region is finalized */}
          {selection && dragMode === "none" && (
            <>
              {(
                [
                  ["nw", "-left-1.5 -top-1.5 cursor-nwse-resize"],
                  ["n", "left-1/2 -top-1.5 -translate-x-1/2 cursor-ns-resize"],
                  ["ne", "-right-1.5 -top-1.5 cursor-nesw-resize"],
                  ["e", "-right-1.5 top-1/2 -translate-y-1/2 cursor-ew-resize"],
                  ["se", "-right-1.5 -bottom-1.5 cursor-nwse-resize"],
                  ["s", "left-1/2 -bottom-1.5 -translate-x-1/2 cursor-ns-resize"],
                  ["sw", "-left-1.5 -bottom-1.5 cursor-nesw-resize"],
                  ["w", "-left-1.5 top-1/2 -translate-y-1/2 cursor-ew-resize"],
                ] as const
              ).map(([dir, pos]) => (
                <div
                  key={dir}
                  onMouseDown={(e) => startHandleDrag(dir, e)}
                  className={`absolute h-3 w-3 rounded-full border border-white/80 bg-[#0d1019] shadow-[0_0_8px_var(--accent-primary)] ${pos}`}
                />
              ))}
            </>
          )}
        </div>
      )}

      {/* Floating Obsidian Action Toolbar under Selection (clamped inside activeMonitor) */}
      {selection && selection.w >= 8 && selection.h >= 8 && dragMode === "none" && (
        <div
          onMouseDown={(e) => e.stopPropagation()}
          style={{ left: toolbarLeft, top: toolbarTop }}
          className="obsidian-elevated fixed z-40 flex items-center gap-1 rounded-2xl p-1.5"
        >
          {session?.mode === "record" ? (
            <button
              onClick={() => void startRecordingForRect()}
              className="inline-flex items-center gap-1.5 rounded-xl bg-rose-500 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-rose-400 cursor-pointer"
            >
              <Video className="h-3.5 w-3.5" />
              {t("overlay.startRecord")}
            </button>
          ) : session?.mode === "scroll" ? (
            <button
              onClick={() => void startScrollingForRect()}
              className="inline-flex items-center gap-1.5 rounded-xl bg-[var(--accent-primary)] px-3.5 py-1.5 text-xs font-semibold text-[var(--accent-on-primary)] hover:opacity-90 cursor-pointer"
            >
              <ScrollText className="h-3.5 w-3.5" />
              {t("overlay.startScroll")}
            </button>
          ) : (
            <>
              <button
                onClick={() => void commitAction("studio")}
                className="inline-flex items-center gap-1.5 rounded-xl bg-gradient-to-r from-[var(--accent-primary)] to-[var(--accent-secondary)] px-3 py-1.5 text-xs font-semibold text-[var(--accent-on-primary)] shadow-[0_0_18px_-4px_var(--accent-primary-glow)] hover:brightness-110 cursor-pointer"
              >
                <PenTool className="h-3.5 w-3.5" />
                {t("overlay.studio")}
              </button>
              <button
                onClick={() => void runOcrOnSelection()}
                className="inline-flex items-center gap-1.5 rounded-xl bg-[var(--accent-titanium-bg)] px-2.5 py-1.5 text-xs font-medium text-[var(--accent-titanium)] border border-[var(--accent-titanium)]/30 hover:bg-[var(--accent-titanium)]/25 cursor-pointer"
              >
                <ScanText className="h-3.5 w-3.5" />
                {t("overlay.ocr")}
              </button>
              <button
                onClick={() => void commitAction("pin")}
                className="inline-flex items-center gap-1.5 rounded-xl px-2.5 py-1.5 text-xs text-white/85 hover:bg-white/10 cursor-pointer"
              >
                <Pin className="h-3.5 w-3.5" />
                {t("overlay.pin")}
              </button>
              <button
                onClick={() => void runQrOnSelection()}
                className="inline-flex items-center gap-1.5 rounded-xl px-2.5 py-1.5 text-xs text-white/85 hover:bg-white/10 cursor-pointer"
              >
                <QrCode className="h-3.5 w-3.5" />
                {t("overlay.qr")}
              </button>
              <button
                onClick={() => void commitAction("copy")}
                className="inline-flex items-center gap-1.5 rounded-xl px-2.5 py-1.5 text-xs text-white/85 hover:bg-white/10 cursor-pointer"
              >
                <Copy className="h-3.5 w-3.5" />
                {t("overlay.copy")}
              </button>
              <button
                onClick={() => void commitAction("save")}
                className="inline-flex items-center gap-1.5 rounded-xl px-2.5 py-1.5 text-xs text-white/85 hover:bg-white/10 cursor-pointer"
              >
                <Download className="h-3.5 w-3.5" />
                {t("overlay.save")}
              </button>
            </>
          )}
          <div className="mx-0.5 h-5 w-px bg-white/10" />
          <button
            onClick={() => void closeOverlay()}
            title={t("overlay.cancel")}
            className="rounded-xl p-1.5 text-white/60 hover:bg-rose-500/20 hover:text-rose-300 cursor-pointer"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      {/* Floating Instant OCR / QR Result Glass Card (centered inside activeMonitor) */}
      {(ocrResult || qrResult || statusMessage) && (
        <div
          onMouseDown={(e) => e.stopPropagation()}
          style={{
            left: activeMonitorCenterX,
            bottom: Math.max(24, viewport.h - activeMonitor.bottom + 24),
            width: Math.min(640, Math.max(300, activeMonitor.right - activeMonitor.left - 32)),
          }}
          className="obsidian-elevated fixed z-50 -translate-x-1/2 rounded-2xl p-4"
        >
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-2 text-xs font-semibold text-[var(--accent-titanium)]">
              <Check className="h-4 w-4 text-emerald-400" />
              <span>{statusMessage || t("overlay.result")}</span>
            </div>
            <div className="flex items-center gap-1.5">
              {(ocrResult?.fullText || qrResult) && (
                <button
                  onClick={async () => {
                    await api.copyText(ocrResult?.fullText || qrResult || "");
                    await closeOverlay();
                  }}
                  className="inline-flex items-center gap-1 rounded-lg bg-gradient-to-r from-[var(--accent-primary)] to-[var(--accent-secondary)] px-2.5 py-1 text-xs font-semibold text-[var(--accent-on-primary)] cursor-pointer"
                >
                  <Copy className="h-3 w-3" />
                  {t("overlay.copyAndClose")}
                </button>
              )}
              <button
                onClick={() => void closeOverlay()}
                className="rounded-lg p-1 text-white/50 hover:bg-white/10 hover:text-white cursor-pointer"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
          </div>

          {ocrResult?.fullText && (
            <pre className="font-mono-tabular mt-3 max-h-48 overflow-auto rounded-xl border border-white/10 bg-black/55 p-3 text-xs leading-relaxed text-white/95 whitespace-pre-wrap select-text">
              {ocrResult.fullText}
            </pre>
          )}
          {qrResult && !ocrResult && (
            <div className="font-mono-tabular mt-2.5 rounded-xl border border-white/10 bg-black/55 p-3 text-xs text-emerald-300 break-all select-text">
              {qrResult}
            </div>
          )}
        </div>
      )}

      {/* 8x Pixel Loupe Magnifier + Color Readout */}
      {showLoupe && (
        <div
          style={{ left: loupeLeft, top: loupeTop }}
          className="obsidian-elevated pointer-events-none fixed z-50 w-[176px] overflow-hidden rounded-2xl p-2"
        >
          <div className="overflow-hidden rounded-xl border border-white/15 bg-black">
            <canvas
              ref={loupeCanvasRef}
              className="block h-[135px] w-[135px] mx-auto"
              style={{ imageRendering: "pixelated" }}
            />
          </div>
          <div className="mt-2 space-y-1 px-0.5">
            <div className="flex items-center gap-2">
              <span
                className="h-3.5 w-3.5 shrink-0 rounded-md border border-white/25"
                style={{ backgroundColor: pixelInfo.hex }}
              />
              <span className="font-mono-tabular truncate text-[10.5px] font-semibold text-white">
                {formattedColor}
              </span>
            </div>
            <div className="flex items-center justify-between font-mono-tabular text-[10px] text-[var(--text-secondary)]">
              <span>
                {toPhysical(cursor.x, cursor.y).px}, {toPhysical(cursor.x, cursor.y).py}
              </span>
              {session?.mode === "color" && (
                <span className="text-[var(--accent-titanium)]">[C] {colorFormat}</span>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
