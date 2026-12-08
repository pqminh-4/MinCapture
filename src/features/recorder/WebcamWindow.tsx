import { useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Circle, Square, FlipHorizontal2, X, CameraOff } from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "../../lib/tauri-api";
import { useSyncWindowSettings } from "../../lib/window-sync";

export function WebcamWindow() {
  const { t } = useTranslation();
  const settings = useSyncWindowSettings();
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const win = useMemo(() => getCurrentWindow(), []);

  const [active, setActive] = useState(false);
  const [shape, setShape] = useState<"circle" | "squircle" | "rounded">("circle");
  const [mirrored, setMirrored] = useState(true);
  const [error, setError] = useState<string | null>(null);

  // Sync shape preference from AppSettings (and live updates)
  useEffect(() => {
    const pref = settings?.recorder.webcamShape;
    if (pref === "circle" || pref === "squircle" || pref === "rounded") {
      setShape(pref);
    }
  }, [settings?.recorder.webcamShape]);

  // Only acquire the hardware camera when this floating window is actually visible!
  // Event-driven updates always win over the initial async isVisible() probe.
  useEffect(() => {
    let mounted = true;
    let eventReceived = false;

    win
      .isVisible()
      .then((vis) => {
        if (mounted && !eventReceived) setActive(vis);
      })
      .catch(() => {});

    const unlisten = listen<boolean>("mincapture://webcam-active", (ev) => {
      eventReceived = true;
      if (mounted) setActive(Boolean(ev.payload));
    });
    return () => {
      mounted = false;
      unlisten.then((u) => u()).catch(() => {});
    };
  }, [win]);

  useEffect(() => {
    if (!active) {
      if (videoRef.current) {
        videoRef.current.srcObject = null;
      }
      setError(null);
      return;
    }

    let cancelled = false;
    let stream: MediaStream | null = null;
    navigator.mediaDevices
      .getUserMedia({ video: { width: 640, height: 640, frameRate: 30 }, audio: false })
      .then((s) => {
        if (cancelled) {
          s.getTracks().forEach((tr) => tr.stop());
          return;
        }
        stream = s;
        setError(null);
        if (videoRef.current) {
          videoRef.current.srcObject = s;
        }
      })
      .catch((err) => {
        if (!cancelled) setError(err?.message || t("recorder.cameraUnavailable"));
      });

    return () => {
      cancelled = true;
      stream?.getTracks().forEach((tr) => tr.stop());
      if (videoRef.current) {
        videoRef.current.srcObject = null;
      }
    };
  }, [active, t]);

  const radiusClass =
    shape === "circle"
      ? "rounded-full"
      : shape === "squircle"
        ? "rounded-[28%]"
        : "rounded-2xl";

  return (
    <div className="group relative flex h-screen w-screen items-center justify-center p-2 select-none">
      <div
        data-tauri-drag-region
        className={`relative h-full w-full overflow-hidden border-2 border-white/25 bg-[#080a10] shadow-[0_18px_48px_rgba(0,0,0,0.75),0_0_24px_-4px_var(--accent-primary-glow)] cursor-grab active:cursor-grabbing ${radiusClass}`}
      >
        {error ? (
          <div className="flex h-full w-full flex-col items-center justify-center gap-2 p-4 text-center text-xs text-white/60 pointer-events-none">
            <CameraOff className="h-6 w-6 text-rose-400" />
            <span>{error}</span>
          </div>
        ) : (
          <video
            ref={videoRef}
            autoPlay
            playsInline
            muted
            className={`h-full w-full object-cover pointer-events-none ${
              mirrored ? "-scale-x-100" : ""
            }`}
          />
        )}
      </div>

      {/* Hover Mini Controls */}
      <div className="obsidian-elevated absolute bottom-3 left-1/2 flex -translate-x-1/2 items-center gap-1 rounded-full px-2 py-1 opacity-0 transition-opacity group-hover:opacity-100">
        <button
          onClick={() =>
            setShape((s) =>
              s === "circle" ? "squircle" : s === "squircle" ? "rounded" : "circle"
            )
          }
          title={t("settings.recorderConfig.webcamShape")}
          className="rounded-full p-1 text-white/80 hover:bg-white/10 cursor-pointer"
        >
          {shape === "circle" ? (
            <Circle className="h-3.5 w-3.5" />
          ) : (
            <Square className="h-3.5 w-3.5" />
          )}
        </button>
        <button
          onClick={() => setMirrored((m) => !m)}
          title={t("broadcast.virtualCamMirror")}
          className="rounded-full p-1 text-white/80 hover:bg-white/10 cursor-pointer"
        >
          <FlipHorizontal2 className="h-3.5 w-3.5" />
        </button>
        <button
          onClick={() => void api.toggleWebcamWindow(false)}
          title={t("window.close")}
          className="rounded-full p-1 text-rose-300 hover:bg-rose-500/20 cursor-pointer"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>
    </div>
  );
}
