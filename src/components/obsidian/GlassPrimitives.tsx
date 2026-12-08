import React from "react";
import { CheckCircle2, AlertTriangle, Info, XCircle, X } from "lucide-react";
import { useAppStore } from "../../stores/useAppStore";
import mincaptureLogoUrl from "../../assets/mincapture-logo.png";

export function GlassPanel({
  children,
  className = "",
  elevated = false,
  hero = false,
}: {
  children: React.ReactNode;
  className?: string;
  elevated?: boolean;
  hero?: boolean;
}) {
  const surface = hero
    ? "liquid-card-hero"
    : elevated
      ? "obsidian-elevated"
      : "obsidian-panel";
  return <div className={`${surface} rounded-2xl ${className}`}>{children}</div>;
}

export function GlassButton({
  children,
  onClick,
  variant = "default",
  size = "md",
  disabled = false,
  className = "",
  title,
  type = "button",
}: {
  children: React.ReactNode;
  onClick?: (e: React.MouseEvent<HTMLButtonElement>) => void;
  variant?:
    | "default"
    | "primary"
    | "sapphire"
    | "crimson"
    | "titanium"
    | "danger"
    | "ghost";
  size?: "sm" | "md" | "lg";
  disabled?: boolean;
  className?: string;
  title?: string;
  type?: "button" | "submit";
}) {
  const sizeClass =
    size === "sm"
      ? "px-2.5 py-1.5 text-xs gap-1.5 rounded-xl"
      : size === "lg"
        ? "px-4.5 py-2.5 text-sm gap-2 rounded-xl"
        : "px-3.5 py-2 text-[13px] gap-2 rounded-xl";

  const variantClass =
    variant === "primary"
      ? "bg-gradient-to-r from-[var(--accent-primary)] to-[var(--accent-secondary)] text-[var(--accent-on-primary)] font-semibold border border-white/30 shadow-[0_0_26px_-4px_var(--accent-primary-glow),inset_0_1px_0_rgba(255,255,255,0.45)] hover:brightness-110"
      : variant === "sapphire"
        ? "bg-gradient-to-r from-blue-600/90 to-sky-500/85 hover:from-blue-500 hover:to-sky-400 text-white font-semibold border border-sky-300/30 shadow-[0_0_24px_-5px_rgba(59,130,246,0.55),inset_0_1px_0_rgba(255,255,255,0.3)]"
        : variant === "crimson"
          ? "bg-gradient-to-r from-rose-600/90 to-rose-500/85 hover:from-rose-500 hover:to-rose-400 text-white font-semibold border border-rose-300/35 shadow-[0_0_24px_-4px_rgba(244,63,94,0.55),inset_0_1px_0_rgba(255,255,255,0.28)]"
          : variant === "titanium"
            ? "bg-[var(--accent-titanium-bg)] hover:bg-[var(--accent-titanium)]/22 text-[var(--accent-titanium)] border border-[var(--accent-titanium)]/35 shadow-[inset_0_1px_0_rgba(255,255,255,0.14)]"
            : variant === "danger"
              ? "bg-rose-500/14 hover:bg-rose-500/24 text-rose-300 border border-rose-400/35"
              : variant === "ghost"
                ? "bg-transparent hover:bg-white/[0.07] text-[var(--text-secondary)] hover:text-white border border-transparent"
                : "bg-white/[0.055] hover:bg-white/[0.11] text-[var(--text-primary)] border border-white/[0.11] hover:border-white/[0.22] shadow-[inset_0_1px_0_rgba(255,255,255,0.12)]";

  return (
    <button
      type={type}
      title={title}
      disabled={disabled}
      onClick={onClick}
      className={`inline-flex items-center justify-center font-medium transition-all duration-150 cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed active:scale-[0.98] ${sizeClass} ${variantClass} ${className}`}
    >
      {children}
    </button>
  );
}

export function KbdShortcut({ keys }: { keys: string }) {
  return (
    <span className="font-mono-tabular inline-flex items-center rounded-md border border-white/[0.12] bg-black/45 px-1.5 py-0.5 text-[10px] tracking-wide text-[var(--text-secondary)] shadow-[inset_0_1px_0_rgba(255,255,255,0.08)]">
      {keys}
    </span>
  );
}

export function ObsidianApertureLogo({
  size = 24,
  recording = false,
}: {
  size?: number;
  recording?: boolean;
}) {
  return (
    <span
      className="relative inline-flex shrink-0 items-center justify-center"
      style={{ width: size, height: size }}
    >
      <img
        src={mincaptureLogoUrl}
        alt="MinCapture"
        width={size}
        height={size}
        draggable={false}
        style={{ filter: "drop-shadow(0 2px 10px var(--accent-primary-glow))" }}
        className="h-full w-full object-contain"
      />
      {recording && (
        <span className="absolute -bottom-0.5 -right-0.5 h-2.5 w-2.5 rounded-full border-2 border-[#060912] bg-rose-500 shadow-[0_0_8px_rgba(244,63,94,0.95)] animate-pulse" />
      )}
    </span>
  );
}

export function ToastHost() {
  const toasts = useAppStore((s) => s.toasts);
  const dismiss = useAppStore((s) => s.dismissToast);

  if (toasts.length === 0) return null;

  return (
    <div className="pointer-events-none fixed bottom-5 right-5 z-[999] flex flex-col gap-2 max-w-sm">
      {toasts.map((t) => {
        const Icon =
          t.tone === "success"
            ? CheckCircle2
            : t.tone === "warning"
              ? AlertTriangle
              : t.tone === "error"
                ? XCircle
                : Info;
        const color =
          t.tone === "success"
            ? "text-emerald-400"
            : t.tone === "warning"
              ? "text-amber-300"
              : t.tone === "error"
                ? "text-rose-400"
                : "text-[var(--accent-primary-soft)]";
        const bar =
          t.tone === "success"
            ? "bg-emerald-400 shadow-[0_0_10px_rgba(52,211,153,0.7)]"
            : t.tone === "warning"
              ? "bg-amber-400 shadow-[0_0_10px_rgba(251,191,36,0.7)]"
              : t.tone === "error"
                ? "bg-rose-500 shadow-[0_0_10px_rgba(244,63,94,0.7)]"
                : "bg-[var(--accent-primary)] shadow-[0_0_10px_var(--accent-primary-glow)]";

        return (
          <div
            key={t.id}
            className="obsidian-elevated pointer-events-auto relative flex items-center gap-2.5 overflow-hidden rounded-2xl px-3.5 py-2.5 pl-4 text-xs text-white"
          >
            <span className={`absolute bottom-2 left-1.5 top-2 w-[3px] rounded-full ${bar}`} />
            <Icon className={`h-4 w-4 shrink-0 ${color}`} />
            <span className="flex-1 leading-snug">{t.message}</span>
            <button
              onClick={() => dismiss(t.id)}
              className="rounded-lg p-1 text-white/45 hover:bg-white/10 hover:text-white cursor-pointer"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
