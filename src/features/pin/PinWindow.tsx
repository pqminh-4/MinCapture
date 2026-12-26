import { useEffect, useMemo, useRef, useState } from "react";
import { LogicalSize } from "@tauri-apps/api/window";
import { Copy, ScanText, X, Eye, Check, Loader2, AlertTriangle } from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "../../lib/tauri-api";
import { pinImageUrl } from "../../lib/media-url";
import { safeGetCurrentWindow } from "../../lib/tauri-runtime";
import { useSyncWindowSettings } from "../../lib/window-sync";
import type { PinWindowData } from "../../lib/types";

export function PinWindow({ pinId }: { pinId: string }) {
  const { t } = useTranslation();
  const settings = useSyncWindowSettings();
  const [data, setData] = useState<PinWindowData | null>(null);
  const [opacity, setOpacity] = useState(1);
  const [scale, setScale] = useState(1);
  const [copied, setCopied] = useState(false);
  const [ocrText, setOcrText] = useState<string | null>(null);
  const [ocrCopied, setOcrCopied] = useState(false);
  const [ocrLoading, setOcrLoading] = useState(false);
  const [imgError, setImgError] = useState(false);

  const rootRef = useRef<HTMLDivElement | null>(null);
  const ocrDrawerRef = useRef<HTMLDivElement | null>(null);
  const resizeBusyRef = useRef(false);
  const pendingScaleRef = useRef<number | null>(null);
  const scaleRef = useRef(scale);
  const opacityRef = useRef(opacity);
  const dataRef = useRef<PinWindowData | null>(null);

  scaleRef.current = scale;
  opacityRef.current = opacity;
  dataRef.current = data;

  const win = useMemo(() => safeGetCurrentWindow(), []);

  useEffect(() => {
    api.getPinData(pinId).then(setData).catch(() => {});
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        void api.closePinWindow(pinId);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [pinId]);

  const applyOpacity = (nextOpacity: number) => {
    const clamped = Math.max(0.25, Math.min(1, Number(nextOpacity.toFixed(2))));
    setOpacity(clamped);
    void api.setPinOpacity(pinId, clamped).catch(() => {});
  };

  // Non-passive native wheel listener so e.preventDefault() works cleanly without warnings,
  // skips wheel inside scrollable OCR drawer, and serializes Tauri setSize calls.
  useEffect(() => {
    const el = rootRef.current;
    if (!el) return;

    const flushResize = async () => {
      if (resizeBusyRef.current) return;
      resizeBusyRef.current = true;
      try {
        while (pendingScaleRef.current !== null) {
          const targetScale = pendingScaleRef.current;
          pendingScaleRef.current = null;
          const d = dataRef.current;
          if (!d) break;

          const dpr = window.devicePixelRatio || 1;
          const baseMax = 560;
          let bw = Math.max(140, d.width / dpr);
          let bh = Math.max(100, d.height / dpr);
          if (bw > baseMax || bh > baseMax) {
            const s = Math.min(baseMax / bw, baseMax / bh);
            bw *= s;
            bh *= s;
          }
          // Keep toolbar unclipped even at lowest zoom
          const nextW = Math.max(196, Math.round(bw * targetScale));
          const nextH = Math.max(120, Math.round(bh * targetScale));
          await win?.setSize(new LogicalSize(nextW, nextH)).catch(() => {});
        }
      } finally {
        resizeBusyRef.current = false;
      }
    };

    const onWheel = (e: WheelEvent) => {
      if (ocrDrawerRef.current?.contains(e.target as Node)) {
        return;
      }
      e.preventDefault();
      if (e.ctrlKey) {
        const nextOpacity = opacityRef.current + (e.deltaY < 0 ? 0.08 : -0.08);
        applyOpacity(nextOpacity);
        return;
      }
      if (!dataRef.current) return;
      const factor = e.deltaY < 0 ? 1.1 : 0.91;
      const nextScale = Math.max(0.25, Math.min(4, scaleRef.current * factor));
      setScale(nextScale);
      pendingScaleRef.current = nextScale;
      void flushResize();
    };

    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [pinId, win]);

  const handleCopy = async () => {
    if (!data) return;
    try {
      await api.copyImageFile(data.file_path);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1200);
    } catch (err) {
      setOcrText(String(err));
      setOcrCopied(false);
    }
  };

  const handleOcr = async () => {
    if (!data) return;
    setOcrLoading(true);
    setOcrCopied(false);
    try {
      const keepIndent = settings?.ocr.preserveCodeIndent ?? true;
      const res = data.capture_id
        ? await api.ocrCaptureFile({
            captureId: data.capture_id,
            preserveCodeIndent: keepIndent,
          })
        : await api.ocrImagePath({
            filePath: data.file_path,
            preserveCodeIndent: keepIndent,
          });
      if (res.fullText.trim()) {
        setOcrText(res.fullText);
        await api.copyText(res.fullText);
        setOcrCopied(true);
      } else {
        setOcrText(t("overlay.noTextFound"));
        setOcrCopied(false);
      }
    } catch (err) {
      setOcrText(String(err));
      setOcrCopied(false);
    } finally {
      setOcrLoading(false);
    }
  };

  return (
    <div
      ref={rootRef}
      style={{ opacity }}
      className="dark-surface group relative h-screen w-screen overflow-hidden rounded-2xl border border-[var(--accent-primary)]/35 bg-[#121419] shadow-[0_22px_56px_rgba(0,0,0,0.72),inset_0_1px_0_rgba(255,255,255,0.16)] select-none"
    >
      {/* Full draggable pinned image */}
      {imgError ? (
        <div
          data-tauri-drag-region
          className="flex h-full w-full flex-col items-center justify-center gap-2 p-4 text-center text-xs text-white/70 cursor-grab"
        >
          <AlertTriangle className="h-6 w-6 text-amber-400 pointer-events-none" />
          <span className="pointer-events-none">{t("studio.loadError")}</span>
        </div>
      ) : (
        data && (
          <img
            data-tauri-drag-region
            src={pinImageUrl(pinId)}
            alt="Pinned Capture"
            draggable={false}
            onError={() => setImgError(true)}
            className="h-full w-full object-contain cursor-grab active:cursor-grabbing"
          />
        )
      )}

      {/* Hover Obsidian Mini Action Bar */}
      <div className="obsidian-elevated absolute right-2 top-2 flex items-center gap-1 rounded-xl p-1 opacity-0 transition-opacity duration-150 group-hover:opacity-100">
        <span className="font-mono-tabular px-1.5 text-[10px] text-[var(--accent-titanium)]">
          {Math.round(scale * 100)}%
        </span>
        <button
          onClick={handleCopy}
          title={t("studio.actions.copyImage")}
          className="rounded-lg p-1 text-white/80 hover:bg-white/10 hover:text-white cursor-pointer"
        >
          {copied ? (
            <Check className="h-3.5 w-3.5 text-emerald-400" />
          ) : (
            <Copy className="h-3.5 w-3.5" />
          )}
        </button>
        <button
          onClick={handleOcr}
          title={t("overlay.ocr")}
          className="rounded-lg p-1 text-[var(--accent-titanium)] hover:bg-white/10 cursor-pointer"
        >
          {ocrLoading ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <ScanText className="h-3.5 w-3.5" />
          )}
        </button>
        <button
          onClick={() => applyOpacity(opacity > 0.6 ? 0.45 : 1)}
          title={t("pin.toggleOpacity")}
          className="rounded-lg p-1 text-white/80 hover:bg-white/10 hover:text-white cursor-pointer"
        >
          <Eye className="h-3.5 w-3.5" />
        </button>
        <button
          onClick={() => void api.closePinWindow(pinId)}
          title={t("pin.close")}
          className="rounded-lg p-1 text-white/70 hover:bg-rose-500/25 hover:text-rose-300 cursor-pointer"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>

      {/* OCR Drawer Popover on Pinned Image */}
      {ocrText && (
        <div
          ref={ocrDrawerRef}
          className="obsidian-elevated absolute inset-x-2 bottom-2 max-h-[55%] overflow-auto rounded-xl p-2.5 text-[11px] text-white/95"
        >
          <div className="mb-1 flex items-center justify-between text-[10px] text-[var(--accent-titanium)]">
            <span>{ocrCopied ? t("pin.ocrCopied") : "OCR"}</span>
            <button
              onClick={() => setOcrText(null)}
              className="rounded p-0.5 text-white/60 hover:text-white cursor-pointer"
            >
              <X className="h-3 w-3" />
            </button>
          </div>
          <pre className="font-mono-tabular whitespace-pre-wrap select-text">
            {ocrText}
          </pre>
        </div>
      )}
    </div>
  );
}
