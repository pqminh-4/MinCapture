import { useEffect, useRef, useState } from "react";
import {
  Pause,
  Play,
  Square,
  Mic,
  MicOff,
  Volume2,
  VolumeX,
  Camera,
  MousePointerClick,
  GripVertical,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "../../lib/tauri-api";
import { safeListen } from "../../lib/tauri-runtime";
import { useSyncWindowSettings } from "../../lib/window-sync";
import type { RecorderHelpersEvent, RecordingStatePayload } from "../../lib/types";

interface AudioLevelsPayload {
  system: number; // 0..1
  mic: number; // 0..1
}

function formatTimer(ms: number): string {
  const safe = Math.max(0, ms);
  const totalSec = Math.floor(safe / 1000);
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  const tenths = Math.floor((safe % 1000) / 100);
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}.${tenths}`;
}

export function RecorderHudWindow() {
  const { t } = useTranslation();
  const settings = useSyncWindowSettings();
  const [state, setState] = useState<RecordingStatePayload>({
    status: "idle",
    elapsedMs: 0,
    encoder: "h264_nvenc",
    fps: 60,
    micMuted: false,
    systemMuted: false,
    width: 1920,
    height: 1080,
  });
  const [displayMs, setDisplayMs] = useState(0);
  const [levels, setLevels] = useState<AudioLevelsPayload>({ system: 0, mic: 0 });
  const [webcamOn, setWebcamOn] = useState(false);
  const [inputHudOn, setInputHudOn] = useState(false);
  const [stopping, setStopping] = useState(false);

  // Drift-free anchor for timer rendering
  const anchorRef = useRef<{ baseMs: number; perfNow: number; running: boolean }>({
    baseMs: 0,
    perfNow: performance.now(),
    running: false,
  });

  const syncState = (next: RecordingStatePayload) => {
    setState(next);
    setDisplayMs(next.elapsedMs);
    anchorRef.current = {
      baseMs: next.elapsedMs,
      perfNow: performance.now(),
      running: next.status === "recording",
    };
    if (next.status === "idle" || next.status === "error") {
      setStopping(false);
      setLevels({ system: 0, mic: 0 });
    } else if (next.status === "finalizing") {
      setStopping(true);
    }
  };

  useEffect(() => {
    let cancelled = false;
    api
      .getRecordingState()
      .then((s) => {
        if (!cancelled) syncState(s);
      })
      .catch(() => {});

    const unState = safeListen<RecordingStatePayload>(
      "mincapture://recorder-state",
      (ev) => {
        if (!cancelled) syncState(ev.payload);
      }
    );
    const unLevels = safeListen<AudioLevelsPayload>(
      "mincapture://audio-levels",
      (ev) => {
        if (!cancelled) setLevels(ev.payload);
      }
    );
    const unHelpers = safeListen<RecorderHelpersEvent>(
      "mincapture://recorder-helpers",
      (ev) => {
        if (!cancelled) {
          setWebcamOn(Boolean(ev.payload.webcamVisible));
          setInputHudOn(Boolean(ev.payload.inputHudVisible));
        }
      }
    );

    return () => {
      cancelled = true;
      unState.then((u) => u()).catch(() => {});
      unLevels.then((u) => u()).catch(() => {});
      unHelpers.then((u) => u()).catch(() => {});
    };
  }, []);

  // Only tick timer while actively recording (0% CPU when hidden/idle/paused/error)
  useEffect(() => {
    if (state.status !== "recording") return;
    const tick = window.setInterval(() => {
      const a = anchorRef.current;
      if (a.running) {
        setDisplayMs(a.baseMs + Math.round(performance.now() - a.perfNow));
      }
    }, 100);
    return () => window.clearInterval(tick);
  }, [state.status]);

  const togglePause = async () => {
    try {
      if (state.status === "recording") {
        syncState(await api.pauseRecording());
      } else if (state.status === "paused") {
        syncState(await api.resumeRecording());
      }
    } catch (err) {
      console.error("Pause/resume error:", err);
    }
  };

  const handleStop = async () => {
    setStopping(true);
    try {
      await api.stopRecording();
    } catch (err) {
      console.error("Stop recording error:", err);
      setStopping(false);
    }
  };

  const toggleMic = async () => {
    try {
      syncState(await api.setRecorderMute({ micMuted: !state.micMuted }));
    } catch (err) {
      console.error("Toggle mic error:", err);
    }
  };

  const toggleSystem = async () => {
    try {
      syncState(await api.setRecorderMute({ systemMuted: !state.systemMuted }));
    } catch (err) {
      console.error("Toggle system audio error:", err);
    }
  };

  const toggleWebcam = async () => {
    try {
      const next = await api.toggleWebcamWindow(!webcamOn);
      setWebcamOn(next);
    } catch (err) {
      console.error("Toggle webcam error:", err);
    }
  };

  const toggleInputHud = async () => {
    try {
      const next = await api.toggleInputHud(!inputHudOn);
      setInputHudOn(next);
    } catch (err) {
      console.error("Toggle input HUD error:", err);
    }
  };

  const sysAudioDisabled = settings ? !settings.recorder.captureSystemAudio : false;
  const micAudioDisabled = settings ? !settings.recorder.captureMicrophone : false;

  return (
    <div className="obsidian-elevated flex h-screen w-screen items-center justify-between gap-2.5 rounded-2xl px-3 select-none">
      {/* Left Drag Grip + Live Pulse + Timer */}
      <div
        data-tauri-drag-region
        className="flex items-center gap-2 cursor-grab active:cursor-grabbing"
      >
        <GripVertical className="h-4 w-4 text-white/35 pointer-events-none" />
        <span
          className={`h-2.5 w-2.5 rounded-full pointer-events-none ${
            state.status === "error"
              ? "bg-amber-500"
              : state.status === "paused"
                ? "bg-amber-400"
                : state.status === "finalizing"
                  ? "bg-sky-400 animate-pulse"
                  : "bg-rose-500 animate-rec-pulse"
          }`}
        />
        <div className="pointer-events-none">
          <div className="font-mono-tabular text-sm font-semibold text-white leading-none">
            {formatTimer(displayMs)}
          </div>
          <div className="mt-0.5 font-mono-tabular text-[9px] uppercase tracking-wider text-[var(--accent-titanium)]">
            {state.status === "error"
              ? t("recorder.error")
              : state.status === "paused"
                ? t("recorder.paused")
                : state.status === "finalizing"
                  ? t("recorder.finalizing")
                  : state.encoder}{" "}
            • {state.fps}fps
          </div>
        </div>
      </div>

      {/* Live Dual Studio Slate / Emerald VU Meters */}
      <div className="flex flex-col gap-1 w-16">
        <div className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--surface-sunken)]">
          <div
            className="h-full rounded-full bg-gradient-to-r from-[#4c688a] to-[#6882a4] transition-[width] duration-75"
            style={{
              width: `${
                state.systemMuted || sysAudioDisabled
                  ? 0
                  : Math.min(100, Math.round(levels.system * 100))
              }%`,
            }}
          />
        </div>
        <div className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--surface-sunken)]">
          <div
            className="h-full rounded-full bg-gradient-to-r from-emerald-500 to-emerald-400 transition-[width] duration-75"
            style={{
              width: `${
                state.micMuted || micAudioDisabled
                  ? 0
                  : Math.min(100, Math.round(levels.mic * 100))
              }%`,
            }}
          />
        </div>
      </div>

      {/* Interactive Controls */}
      <div className="flex items-center gap-1">
        <button
          disabled={sysAudioDisabled}
          onClick={toggleSystem}
          title={t("recorder.systemAudio")}
          className={`flex h-8 w-8 items-center justify-center rounded-xl transition cursor-pointer disabled:opacity-30 disabled:cursor-not-allowed ${
            state.systemMuted || sysAudioDisabled
              ? "bg-white/5 text-white/35"
              : "bg-sky-500/20 text-sky-300 border border-sky-400/35"
          }`}
        >
          {state.systemMuted || sysAudioDisabled ? (
            <VolumeX className="h-3.5 w-3.5" />
          ) : (
            <Volume2 className="h-3.5 w-3.5" />
          )}
        </button>

        <button
          disabled={micAudioDisabled}
          onClick={toggleMic}
          title={t("recorder.microphone")}
          className={`flex h-8 w-8 items-center justify-center rounded-xl transition cursor-pointer disabled:opacity-30 disabled:cursor-not-allowed ${
            state.micMuted || micAudioDisabled
              ? "bg-white/5 text-white/35"
              : "bg-[var(--accent-primary-bg)] text-[var(--accent-primary-soft)] border border-[var(--accent-primary)]/35"
          }`}
        >
          {state.micMuted || micAudioDisabled ? (
            <MicOff className="h-3.5 w-3.5" />
          ) : (
            <Mic className="h-3.5 w-3.5" />
          )}
        </button>

        <button
          onClick={toggleWebcam}
          title={t("recorder.webcam")}
          className={`flex h-8 w-8 items-center justify-center rounded-xl transition cursor-pointer ${
            webcamOn
              ? "bg-sky-500/25 text-sky-300 border border-sky-400/35"
              : "bg-white/5 text-white/55 hover:text-white"
          }`}
        >
          <Camera className="h-3.5 w-3.5" />
        </button>

        <button
          onClick={toggleInputHud}
          title={t("recorder.inputHud")}
          className={`flex h-8 w-8 items-center justify-center rounded-xl transition cursor-pointer ${
            inputHudOn
              ? "bg-emerald-500/25 text-emerald-300 border border-emerald-400/35"
              : "bg-white/5 text-white/55 hover:text-white"
          }`}
        >
          <MousePointerClick className="h-3.5 w-3.5" />
        </button>

        <div className="mx-1 h-5 w-px bg-white/10" />

        <button
          disabled={stopping || state.status === "idle"}
          onClick={togglePause}
          title={state.status === "paused" ? t("recorder.resume") : t("recorder.pause")}
          className="flex h-8 w-8 items-center justify-center rounded-xl border border-white/10 bg-white/[0.08] text-white hover:bg-white/15 disabled:opacity-40 transition cursor-pointer"
        >
          {state.status === "paused" ? (
            <Play className="h-3.5 w-3.5" />
          ) : (
            <Pause className="h-3.5 w-3.5" />
          )}
        </button>

        <button
          disabled={stopping || state.status === "idle"}
          onClick={handleStop}
          title={t("recorder.stop")}
          className="inline-flex h-8 items-center gap-1.5 rounded-xl bg-rose-500 px-3 text-xs font-semibold text-white shadow-[0_0_20px_rgba(244,63,94,0.45)] hover:bg-rose-400 disabled:opacity-50 transition cursor-pointer"
        >
          <Square className="h-3 w-3 fill-current" />
          <span>{stopping ? "..." : t("recorder.stopShort")}</span>
        </button>
      </div>
    </div>
  );
}
