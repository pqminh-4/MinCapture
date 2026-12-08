import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown } from "lucide-react";

/**
 * VisionOS / macOS Liquid Glass Toggle Switch
 */
export function LiquidToggle({
  checked,
  onChange,
  disabled = false,
  size = "md",
  tone = "cyan",
  ariaLabel,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  disabled?: boolean;
  size?: "sm" | "md";
  tone?: "cyan" | "emerald" | "rose";
  ariaLabel?: string;
}) {
  const trackSize = size === "sm" ? "h-5 w-9" : "h-6 w-11";
  const thumbSize = size === "sm" ? "h-3.5 w-3.5" : "h-4.5 w-4.5";
  const thumbTranslate =
    size === "sm"
      ? checked
        ? "translate-x-[18px]"
        : "translate-x-[3px]"
      : checked
        ? "translate-x-[22px]"
        : "translate-x-[3px]";

  const activeTrackStyle: React.CSSProperties =
    tone === "emerald"
      ? {
          background: "linear-gradient(135deg, #059669 0%, #34d399 100%)",
          boxShadow: "0 0 18px -2px rgba(16,185,129,0.55), inset 0 1px 0 rgba(255,255,255,0.35)",
        }
      : tone === "rose"
        ? {
            background: "linear-gradient(135deg, #e11d48 0%, #fb7185 100%)",
            boxShadow: "0 0 18px -2px rgba(244,63,94,0.55), inset 0 1px 0 rgba(255,255,255,0.35)",
          }
        : {
            background:
              "linear-gradient(135deg, var(--accent-secondary) 0%, var(--accent-primary) 100%)",
            boxShadow:
              "0 0 18px -2px var(--accent-primary-glow), inset 0 1px 0 rgba(255,255,255,0.4)",
          };

  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={ariaLabel}
      disabled={disabled}
      onClick={(e) => {
        e.stopPropagation();
        if (!disabled) onChange(!checked);
      }}
      style={checked ? activeTrackStyle : undefined}
      className={`relative inline-flex shrink-0 items-center rounded-full border transition-all duration-200 cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed ${trackSize} ${
        checked
          ? "border-white/30"
          : "border-white/12 bg-black/50 shadow-[inset_0_2px_6px_rgba(0,0,0,0.55)] hover:border-white/20"
      }`}
    >
      <span
        style={{
          background:
            "radial-gradient(circle at 35% 30%, #ffffff 0%, #e2e8f0 68%, #94a3b8 100%)",
        }}
        className={`pointer-events-none inline-block rounded-full shadow-[0_2px_6px_rgba(0,0,0,0.55),inset_0_1px_1px_rgba(255,255,255,0.95)] transition-transform duration-200 ease-out ${thumbSize} ${thumbTranslate}`}
      />
    </button>
  );
}

/**
 * Precision Liquid Glass Range Slider with Glowing Track, Flush Thumb & Global Commit
 */
export function LiquidSlider({
  value,
  min,
  max,
  step = 1,
  onChange,
  onCommit,
  disabled = false,
  tone = "cyan",
  size = "md",
  className = "",
  ariaLabel,
  title,
}: {
  value: number;
  min: number;
  max: number;
  step?: number;
  onChange: (next: number) => void;
  onCommit?: (finalVal: number) => void;
  disabled?: boolean;
  tone?: "cyan" | "sapphire" | "emerald" | "rose";
  size?: "sm" | "md";
  className?: string;
  ariaLabel?: string;
  title?: string;
}) {
  const latestValRef = useRef(value);
  latestValRef.current = value;
  const draggingRef = useRef(false);

  useEffect(() => {
    if (!onCommit) return;
    const onWinUp = () => {
      if (draggingRef.current) {
        draggingRef.current = false;
        onCommit(latestValRef.current);
      }
    };
    window.addEventListener("pointerup", onWinUp);
    return () => window.removeEventListener("pointerup", onWinUp);
  }, [onCommit]);

  const safeSpan = max - min;
  const pct =
    safeSpan > 0 ? Math.max(0, Math.min(100, ((value - min) / safeSpan) * 100)) : 0;

  const fillGradient =
    tone === "emerald"
      ? "linear-gradient(90deg, #059669 0%, #34d399 100%)"
      : tone === "rose"
        ? "linear-gradient(90deg, #e11d48 0%, #fb7185 100%)"
        : tone === "sapphire"
          ? "linear-gradient(90deg, #2563eb 0%, #60a5fa 100%)"
          : "linear-gradient(90deg, var(--accent-secondary) 0%, var(--accent-primary) 100%)";

  const glowColor =
    tone === "emerald"
      ? "rgba(52, 211, 153, 0.45)"
      : tone === "rose"
        ? "rgba(251, 113, 133, 0.45)"
        : tone === "sapphire"
          ? "rgba(96, 165, 250, 0.45)"
          : "var(--accent-primary-glow)";

  const trackH = size === "sm" ? "h-[4px]" : "h-[5px]";
  const thumbPx = size === "sm" ? 14 : 16;
  const thumbDim = size === "sm" ? "h-3.5 w-3.5" : "h-4 w-4";
  const wrapH = size === "sm" ? "h-5" : "h-6";

  // Keep thumb completely inside [0, 100%] without edge clipping at 0% or 100%
  const thumbLeft = `calc(${pct}% - ${((pct / 100) * thumbPx).toFixed(2)}px)`;

  return (
    <div
      title={title}
      className={`group relative flex items-center select-none ${wrapH} ${
        disabled ? "opacity-40 pointer-events-none" : ""
      } ${className}`}
    >
      {/* Recessed Obsidian Track */}
      <div
        className={`relative w-full overflow-hidden rounded-full border border-white/[0.08] bg-black/55 shadow-[inset_0_1px_3px_rgba(0,0,0,0.8)] ${trackH}`}
      >
        <div
          className="h-full rounded-full transition-[width] duration-75"
          style={{
            width: `${pct}%`,
            background: fillGradient,
            boxShadow: `0 0 12px ${glowColor}`,
          }}
        />
      </div>

      {/* Brushed-Platinum Specular Thumb */}
      <span
        style={{
          left: thumbLeft,
          background:
            "radial-gradient(circle at 35% 30%, #ffffff 0%, #d8e2ef 62%, #7c8da6 100%)",
          boxShadow: `0 2px 8px rgba(0,0,0,0.65), 0 0 0 1.5px rgba(255,255,255,0.85), 0 0 14px ${glowColor}`,
        }}
        className={`pointer-events-none absolute rounded-full transition-transform duration-150 group-hover:scale-110 group-active:scale-115 ${thumbDim}`}
      />

      {/* Native Accessible Input Overlay */}
      <input
        type="range"
        aria-label={ariaLabel}
        min={min}
        max={max}
        step={step}
        value={value}
        disabled={disabled}
        onPointerDown={() => {
          draggingRef.current = true;
        }}
        onChange={(e) => {
          const v = Number(e.target.value);
          latestValRef.current = v;
          onChange(v);
        }}
        onKeyUp={(e) => {
          if (
            onCommit &&
            ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"].includes(
              e.key
            )
          ) {
            onCommit(latestValRef.current);
          }
        }}
        className="absolute inset-0 h-full w-full cursor-pointer opacity-0 m-0"
      />
    </div>
  );
}

export interface LiquidSelectOption<T extends string | number> {
  value: T;
  label: string;
  description?: string;
  badge?: string;
}

/**
 * Custom Frosted Liquid Glass Select Dropdown (Portal-rendered with keyboard nav & viewport clamp)
 */
export function LiquidSelect<T extends string | number>({
  value,
  options,
  onChange,
  disabled = false,
  size = "md",
  placeholder = "Select...",
  className = "",
}: {
  value: T;
  options: LiquidSelectOption<T>[];
  onChange: (next: T) => void;
  disabled?: boolean;
  size?: "sm" | "md";
  placeholder?: string;
  className?: string;
}) {
  const [open, setOpen] = useState(false);
  const [focusIdx, setFocusIdx] = useState(0);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const [pos, setPos] = useState<{
    top: number;
    left: number;
    width: number;
    maxWidth: number;
    openUp: boolean;
  }>({ top: 0, left: 0, width: 180, maxWidth: 340, openUp: false });

  const selected = options.find((o) => o.value === value);

  const recomputePosition = () => {
    const el = triggerRef.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const estHeight = Math.min(260, options.length * 36 + 16);
    const spaceBelow = window.innerHeight - r.bottom;
    const openUp = spaceBelow < estHeight + 12 && r.top > estHeight;
    const maxWidth = Math.min(360, window.innerWidth - 16);
    const minW = Math.min(maxWidth, Math.max(r.width, 160));
    setPos({
      top: openUp ? r.top - 6 : r.bottom + 6,
      left: Math.max(8, Math.min(r.left, window.innerWidth - minW - 8)),
      width: minW,
      maxWidth,
      openUp,
    });
  };

  useLayoutEffect(() => {
    if (!open) return;
    const idx = Math.max(
      0,
      options.findIndex((o) => o.value === value)
    );
    setFocusIdx(idx);
    recomputePosition();
    const onResize = () => recomputePosition();
    const onScroll = (e: Event) => {
      // Ignore scrolling inside the menu itself
      if (menuRef.current && e.target instanceof Node && menuRef.current.contains(e.target)) {
        return;
      }
      recomputePosition();
    };
    window.addEventListener("resize", onResize);
    window.addEventListener("scroll", onScroll, true);
    return () => {
      window.removeEventListener("resize", onResize);
      window.removeEventListener("scroll", onScroll, true);
    };
  }, [open, options.length]);

  useEffect(() => {
    if (!open) return;
    const onDocDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (
        triggerRef.current?.contains(target) ||
        menuRef.current?.contains(target)
      ) {
        return;
      }
      setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setOpen(false);
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setFocusIdx((i) => (options.length ? (i + 1) % options.length : 0));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setFocusIdx((i) =>
          options.length ? (i - 1 + options.length) % options.length : 0
        );
      } else if (e.key === "Enter") {
        e.preventDefault();
        if (options[focusIdx]) {
          onChange(options[focusIdx].value);
          setOpen(false);
        }
      }
    };
    window.addEventListener("mousedown", onDocDown);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("mousedown", onDocDown);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [focusIdx, onChange, open, options]);

  const padCls =
    size === "sm"
      ? "h-8 px-2.5 text-xs rounded-lg"
      : "h-9 px-3 text-xs rounded-xl";

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        role="combobox"
        aria-expanded={open}
        aria-haspopup="listbox"
        disabled={disabled}
        onClick={() => !disabled && setOpen((v) => !v)}
        className={`liquid-input inline-flex items-center justify-between gap-2 font-medium text-white cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed hover:border-white/20 ${padCls} ${
          open ? "border-[var(--accent-primary)]/60" : ""
        } ${className}`}
      >
        <span className="truncate text-left">
          {selected ? selected.label : placeholder}
        </span>
        <ChevronDown
          className={`h-3.5 w-3.5 shrink-0 text-[var(--text-secondary)] transition-transform duration-150 ${
            open ? "rotate-180 text-[var(--accent-primary-soft)]" : ""
          }`}
        />
      </button>

      {open &&
        createPortal(
          <div
            ref={menuRef}
            role="listbox"
            style={{
              position: "fixed",
              left: pos.left,
              top: pos.top,
              minWidth: pos.width,
              maxWidth: pos.maxWidth,
              transform: pos.openUp ? "translateY(-100%)" : undefined,
            }}
            className="obsidian-elevated z-[9999] max-h-64 overflow-y-auto rounded-xl p-1.5"
          >
            {options.map((opt, idx) => {
              const isSelected = opt.value === value;
              const isFocused = idx === focusIdx;
              return (
                <button
                  key={String(opt.value)}
                  type="button"
                  role="option"
                  aria-selected={isSelected}
                  onMouseEnter={() => setFocusIdx(idx)}
                  onClick={() => {
                    onChange(opt.value);
                    setOpen(false);
                  }}
                  className={`flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs transition cursor-pointer ${
                    isSelected
                      ? "bg-[var(--accent-primary-bg)] text-white border border-[var(--accent-primary)]/35"
                      : isFocused
                        ? "bg-white/[0.08] text-white border border-transparent"
                        : "text-[var(--text-secondary)] hover:bg-white/[0.08] hover:text-white border border-transparent"
                  }`}
                >
                  <div className="min-w-0 flex-1">
                    <div className="truncate font-medium">{opt.label}</div>
                    {opt.description && (
                      <div className="truncate text-[10px] text-[var(--text-muted)]">
                        {opt.description}
                      </div>
                    )}
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    {opt.badge && (
                      <span className="font-mono-tabular rounded bg-white/[0.07] px-1.5 py-0.5 text-[9px] text-[var(--text-secondary)]">
                        {opt.badge}
                      </span>
                    )}
                    {isSelected && (
                      <Check className="h-3.5 w-3.5 text-[var(--accent-primary-soft)]" />
                    )}
                  </div>
                </button>
              );
            })}
          </div>,
          document.body
        )}
    </>
  );
}

/**
 * Liquid Glass Segmented Pill Control
 */
export function LiquidSegmented<T extends string | number>({
  value,
  options,
  onChange,
  size = "sm",
  fullWidth = false,
  className = "",
}: {
  value: T;
  options: { value: T; label: string; icon?: React.ReactNode }[];
  onChange: (next: T) => void;
  size?: "xs" | "sm" | "md";
  fullWidth?: boolean;
  className?: string;
}) {
  const itemSize =
    size === "xs"
      ? "px-2 py-1 text-[11px] gap-1 rounded-lg"
      : size === "md"
        ? "px-3.5 py-1.5 text-xs gap-1.5 rounded-xl"
        : "px-2.5 py-1 text-xs gap-1.5 rounded-lg";

  return (
    <div
      className={`inline-flex items-center gap-0.5 rounded-xl border border-white/[0.09] bg-black/45 p-1 shadow-[inset_0_2px_6px_rgba(0,0,0,0.45)] ${
        fullWidth ? "w-full" : ""
      } ${className}`}
    >
      {options.map((opt) => {
        const active = opt.value === value;
        return (
          <button
            key={String(opt.value)}
            type="button"
            onClick={() => onChange(opt.value)}
            className={`inline-flex items-center justify-center font-medium transition-all duration-150 cursor-pointer whitespace-nowrap ${
              fullWidth ? "flex-1" : ""
            } ${itemSize} ${
              active
                ? "border border-[var(--accent-primary)]/45 bg-[var(--accent-primary-bg)] text-white shadow-[0_0_16px_-4px_var(--accent-primary-glow),inset_0_1px_0_rgba(255,255,255,0.22)]"
                : "border border-transparent text-[var(--text-secondary)] hover:bg-white/[0.05] hover:text-white"
            }`}
          >
            {opt.icon}
            <span>{opt.label}</span>
          </button>
        );
      })}
    </div>
  );
}

/**
 * Studio Segmented LED Stereo VU Meter with Dual Peak + RMS Metering
 */
export function SegmentedVuMeter({
  leftPct,
  rightPct,
  rmsLeftPct,
  rmsRightPct,
  muted = false,
  segments = 22,
}: {
  leftPct: number;
  rightPct: number;
  rmsLeftPct?: number;
  rmsRightPct?: number;
  muted?: boolean;
  segments?: number;
}) {
  const renderRow = (peakPct: number, rmsPct: number | undefined, keyPrefix: string) => {
    const peakCount = muted
      ? 0
      : Math.round((Math.max(0, Math.min(100, peakPct)) / 100) * segments);
    const rmsCount = muted
      ? 0
      : rmsPct !== undefined
        ? Math.round((Math.max(0, Math.min(100, rmsPct)) / 100) * segments)
        : peakCount;

    return (
      <div className="flex h-[5px] w-full items-center gap-[2px]">
        {Array.from({ length: segments }).map((_, i) => {
          const isRms = i < rmsCount;
          const isPeakCap = i >= rmsCount && i < peakCount;
          const lit = isRms || isPeakCap;
          const ratio = (i + 1) / segments;
          let color = "#10b981";
          let glow = "rgba(16,185,129,0.5)";
          if (ratio > 0.88) {
            color = "#f43f5e";
            glow = "rgba(244,63,94,0.65)";
          } else if (ratio > 0.74) {
            color = "#f59e0b";
            glow = "rgba(245,158,11,0.55)";
          } else if (ratio > 0.5) {
            color = "var(--accent-primary)";
            glow = "var(--accent-primary-glow)";
          }

          return (
            <span
              key={`${keyPrefix}-${i}`}
              style={
                lit
                  ? {
                      background: color,
                      opacity: isRms ? 1 : 0.48,
                      boxShadow: isRms ? `0 0 6px ${glow}` : undefined,
                    }
                  : undefined
              }
              className={`h-full flex-1 rounded-[2px] transition-colors duration-75 ${
                lit ? "" : "bg-white/[0.07]"
              }`}
            />
          );
        })}
      </div>
    );
  };

  return (
    <div className="space-y-[3px]">
      {renderRow(leftPct, rmsLeftPct, "L")}
      {renderRow(rightPct, rmsRightPct, "R")}
    </div>
  );
}

/**
 * Interactive Liquid Glass Card with Cursor-Tracking Specular Spotlight
 */
export function SpotlightCard({
  children,
  className = "",
  hero = false,
  onClick,
}: {
  children: React.ReactNode;
  className?: string;
  hero?: boolean;
  onClick?: () => void;
}) {
  const handleMove = (e: React.MouseEvent<HTMLDivElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    e.currentTarget.style.setProperty("--mx", `${e.clientX - rect.left}px`);
    e.currentTarget.style.setProperty("--my", `${e.clientY - rect.top}px`);
  };

  return (
    <div
      onMouseMove={handleMove}
      onClick={onClick}
      className={`${hero ? "liquid-card-hero" : "liquid-card"} rounded-2xl ${className}`}
    >
      {children}
    </div>
  );
}
