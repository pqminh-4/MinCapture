import { useEffect, useRef, useState } from "react";
import { safeListen } from "../../lib/tauri-runtime";
import { useSyncWindowSettings } from "../../lib/window-sync";
import type { InputEventPayload } from "../../lib/types";

interface KeyPillItem {
  id: number;
  label: string;
  accent: "violet" | "titanium";
}

interface ClickRippleItem {
  id: number;
  leftPct: number;
  topPct: number;
  button: "left" | "right" | "middle";
}

export function InputHudWindow() {
  useSyncWindowSettings();
  const [pills, setPills] = useState<KeyPillItem[]>([]);
  const [ripples, setRipples] = useState<ClickRippleItem[]>([]);
  const timersRef = useRef<Set<number>>(new Set());

  useEffect(() => {
    let counter = 1;
    let cancelled = false;

    const scheduleRemoval = (fn: () => void, ms: number) => {
      const tid = window.setTimeout(() => {
        timersRef.current.delete(tid);
        if (!cancelled) fn();
      }, ms);
      timersRef.current.add(tid);
    };

    const unlisten = safeListen<InputEventPayload>(
      "mincapture://input-event",
      (ev) => {
        if (cancelled) return;
        const p = ev.payload;
        const id = counter++;

        // Render true cursor-coordinate Click Ripple across the full-desktop transparent overlay
        if (
          p.kind === "click" &&
          typeof p.x === "number" &&
          typeof p.y === "number" &&
          typeof p.virtualX === "number" &&
          typeof p.virtualY === "number" &&
          typeof p.virtualWidth === "number" &&
          typeof p.virtualHeight === "number" &&
          p.virtualWidth > 0 &&
          p.virtualHeight > 0
        ) {
          const leftPct = Math.max(
            0,
            Math.min(100, ((p.x - p.virtualX) / p.virtualWidth) * 100)
          );
          const topPct = Math.max(
            0,
            Math.min(100, ((p.y - p.virtualY) / p.virtualHeight) * 100)
          );
          const button: ClickRippleItem["button"] = p.label.startsWith("R-")
            ? "right"
            : p.label.startsWith("M-")
              ? "middle"
              : "left";

          setRipples((prev) => [...prev.slice(-8), { id, leftPct, topPct, button }]);
          scheduleRemoval(() => {
            setRipples((prev) => prev.filter((r) => r.id !== id));
          }, 560);
          return;
        }

        // Keystroke pill at bottom-center of desktop
        const item: KeyPillItem = {
          id,
          label: p.label,
          accent: p.accent ?? "violet",
        };
        setPills((prev) => [...prev.slice(-4), item]);
        scheduleRemoval(() => {
          setPills((prev) => prev.filter((x) => x.id !== id));
        }, 1450);
      }
    );

    return () => {
      cancelled = true;
      unlisten.then((u) => u()).catch(() => {});
      for (const tid of timersRef.current) {
        window.clearTimeout(tid);
      }
      timersRef.current.clear();
    };
  }, []);

  if (pills.length === 0 && ripples.length === 0) return null;

  return (
    <div className="pointer-events-none fixed inset-0 overflow-hidden select-none">
      {/* Real Cursor-Position Click Ripples */}
      {ripples.map((r) => {
        const ringColor =
          r.button === "right"
            ? "border-sky-400 shadow-[0_0_24px_rgba(56,189,248,0.75)]"
            : r.button === "middle"
              ? "border-amber-300 shadow-[0_0_24px_rgba(251,191,36,0.7)]"
              : "border-[var(--accent-primary)] shadow-[0_0_26px_var(--accent-primary-glow)]";
        const coreColor =
          r.button === "right"
            ? "bg-sky-400/50"
            : r.button === "middle"
              ? "bg-amber-300/50"
              : "bg-[var(--accent-primary)]/45";
        return (
          <div
            key={r.id}
            style={{ left: `${r.leftPct}%`, top: `${r.topPct}%` }}
            className="pointer-events-none fixed -translate-x-1/2 -translate-y-1/2"
          >
            <span
              className={`animate-click-ripple block h-14 w-14 rounded-full border-2 ${ringColor}`}
            />
            <span
              className={`animate-click-ripple-core absolute left-1/2 top-1/2 h-3.5 w-3.5 -translate-x-1/2 -translate-y-1/2 rounded-full ${coreColor}`}
            />
          </div>
        );
      })}

      {/* Floating Bottom-Center Keystroke Pills */}
      {pills.length > 0 && (
        <div className="fixed inset-x-0 bottom-12 flex items-end justify-center gap-2">
          {pills.map((p) => (
            <div
              key={p.id}
              className={`obsidian-elevated font-mono-tabular rounded-xl px-3.5 py-2 text-sm font-semibold tracking-wide transition-all ${
                p.accent === "titanium"
                  ? "border-sky-300/50 text-sky-200 shadow-[0_0_24px_rgba(56,189,248,0.38)]"
                  : "border-[var(--accent-primary)]/55 text-white shadow-[0_0_24px_var(--accent-primary-glow)]"
              }`}
            >
              {p.label}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
