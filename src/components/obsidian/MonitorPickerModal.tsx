import { useEffect, useMemo } from "react";
import { Monitor, Layers, Star, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { GlassButton } from "./GlassPrimitives";
import type { MonitorInfo } from "../../lib/types";

interface MonitorPickerModalProps {
  monitors: MonitorInfo[];
  onSelectMonitor: (monitorId: number) => void;
  onSelectAll: () => void;
  onClose: () => void;
}

export function MonitorPickerModal({
  monitors,
  onSelectMonitor,
  onSelectAll,
  onClose,
}: MonitorPickerModalProps) {
  const { t } = useTranslation();

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
        return;
      }
      if (e.key.toLowerCase() === "a") {
        e.preventDefault();
        onSelectAll();
        return;
      }
      const num = Number(e.key);
      if (num >= 1 && num <= monitors.length) {
        e.preventDefault();
        onSelectMonitor(monitors[num - 1].id);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [monitors, onClose, onSelectAll, onSelectMonitor]);

  const layout = useMemo(() => {
    if (monitors.length === 0) {
      return {
        totalW: 1920,
        totalH: 1080,
        boxW: 480,
        boxH: 250,
        items: [] as {
          mon: MonitorInfo;
          leftPct: number;
          topPct: number;
          wPct: number;
          hPct: number;
        }[],
      };
    }
    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;
    for (const m of monitors) {
      minX = Math.min(minX, m.x);
      minY = Math.min(minY, m.y);
      maxX = Math.max(maxX, m.x + m.width);
      maxY = Math.max(maxY, m.y + m.height);
    }
    const spanW = Math.max(1, maxX - minX);
    const spanH = Math.max(1, maxY - minY);

    // Exact uniform scale fit preserving aspect ratio even for vertical/stacked monitor layouts
    const scale = Math.min(540 / spanW, 250 / spanH);
    const boxW = Math.max(140, Math.round(spanW * scale));
    const boxH = Math.max(110, Math.round(spanH * scale));

    return {
      totalW: Math.round(spanW),
      totalH: Math.round(spanH),
      boxW,
      boxH,
      items: monitors.map((mon) => ({
        mon,
        leftPct: ((mon.x - minX) / spanW) * 100,
        topPct: ((mon.y - minY) / spanH) * 100,
        wPct: (mon.width / spanW) * 100,
        hPct: (mon.height / spanH) * 100,
      })),
    };
  }, [monitors]);

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 backdrop-blur-md p-6"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="obsidian-elevated liquid-view-enter w-full max-w-2xl rounded-2xl p-6 space-y-5"
      >
        {/* Header */}
        <div className="flex items-start justify-between gap-4">
          <div>
            <div className="inline-flex items-center gap-1.5 rounded-full border border-[var(--accent-titanium)]/35 bg-[var(--accent-titanium-bg)] px-2.5 py-0.5 text-[11px] font-medium text-[var(--accent-titanium)]">
              <Monitor className="h-3 w-3" />
              {t("monitors.detected", { count: monitors.length })}
            </div>
            <h2 className="mt-2 text-base font-semibold text-white">
              {t("monitors.title")}
            </h2>
            <p className="mt-0.5 text-xs text-[var(--text-secondary)]">
              {t("monitors.subtitle")}
            </p>
          </div>
          <button
            onClick={onClose}
            className="rounded-lg p-1.5 text-[var(--text-muted)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Proportional Physical Multi-Monitor Spatial Map */}
        <div className="liquid-stage relative flex items-center justify-center rounded-2xl p-5">
          <div
            className="relative shrink-0"
            style={{
              width: `${layout.boxW}px`,
              height: `${layout.boxH}px`,
            }}
          >
            {layout.items.map(({ mon, leftPct, topPct, wPct, hPct }, idx) => (
              <button
                key={mon.id}
                onClick={() => onSelectMonitor(mon.id)}
                style={{
                  left: `${leftPct}%`,
                  top: `${topPct}%`,
                  width: `${wPct}%`,
                  height: `${hPct}%`,
                }}
                className="group absolute p-1.5 cursor-pointer focus:outline-none"
              >
                <div className="dark-surface flex h-full w-full flex-col items-center justify-center rounded-xl border border-white/14 bg-gradient-to-br from-[#101c30]/90 to-[#060912]/95 p-2 text-center shadow-lg transition-all duration-150 group-hover:scale-[1.02] group-hover:border-[var(--accent-primary-soft)] group-hover:shadow-[0_0_26px_-4px_var(--accent-primary-glow)]">
                  <div className="flex flex-wrap items-center justify-center gap-1.5">
                    <span className="font-mono-tabular flex h-6 w-6 items-center justify-center rounded-lg bg-[var(--accent-primary-bg)] text-xs font-bold text-[var(--accent-primary-soft)] border border-[var(--accent-primary)]/40">
                      {idx + 1}
                    </span>
                    <span className="text-xs font-semibold text-white">
                      {t("monitors.displayNum", { index: idx + 1 })}
                    </span>
                    {mon.is_primary && (
                      <span className="inline-flex items-center gap-0.5 rounded-full border border-[var(--accent-titanium)]/40 bg-[var(--accent-titanium-bg)] px-1.5 py-0.5 text-[9px] font-medium text-[var(--accent-titanium)]">
                        <Star className="h-2.5 w-2.5 fill-current" />
                        {t("monitors.primary")}
                      </span>
                    )}
                  </div>
                  <div className="font-mono-tabular mt-1.5 text-[11px] text-[var(--text-secondary)] group-hover:text-white">
                    {mon.width} × {mon.height}
                  </div>
                  <div className="font-mono-tabular text-[10px] text-[var(--text-muted)]">
                    {Math.round(mon.scale_factor * 100)}% DPI
                  </div>
                </div>
              </button>
            ))}
          </div>
        </div>

        {/* Footer: Capture All Monitors + Keyboard Shortcuts */}
        <div className="flex flex-wrap items-center justify-between gap-3">
          <span className="font-mono-tabular text-[11px] text-[var(--text-muted)]">
            {t("monitors.hotkeyHint", { count: monitors.length })}
          </span>
          <div className="flex items-center gap-2">
            <GlassButton variant="ghost" size="sm" onClick={onClose}>
              {t("overlay.cancel")}
            </GlassButton>
            <GlassButton variant="primary" onClick={onSelectAll}>
              <Layers className="h-4 w-4" />
              {t("monitors.captureAllBtn", { count: monitors.length })}
              <span className="font-mono-tabular ml-1 rounded bg-white/15 px-1.5 py-0.5 text-[10px]">
                {layout.totalW}×{layout.totalH}
              </span>
            </GlassButton>
          </div>
        </div>
      </div>
    </div>
  );
}
