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
      ? "btn-satin-primary bg-gradient-to-b from-[#d84a62] to-[#be364e] text-white font-semibold border border-white/20 shadow-[inset_0_1px_0_rgba(255,255,255,0.22),0_1px_2px_rgba(0,0,0,0.25)] hover:brightness-105"
      : variant === "sapphire"
        ? "btn-satin-primary bg-gradient-to-b from-[#3b7ad8] to-[#2b64ba] text-white font-semibold border border-white/20 shadow-[inset_0_1px_0_rgba(255,255,255,0.20),0_1px_2px_rgba(0,0,0,0.25)] hover:brightness-105"
        : variant === "crimson"
          ? "btn-satin-primary bg-gradient-to-b from-[#cf3c55] to-[#b22d44] text-white font-semibold border border-white/20 shadow-[inset_0_1px_0_rgba(255,255,255,0.20),0_1px_2px_rgba(0,0,0,0.25)] hover:brightness-105"
          : variant === "titanium"
            ? "bg-[var(--accent-titanium-bg)] hover:brightness-110 text-[var(--accent-titanium)] border border-[var(--border-strong)]"
            : variant === "danger"
              ? "bg-rose-500/14 hover:bg-rose-500/22 text-rose-400 border border-rose-400/30"
              : variant === "ghost"
                ? "bg-transparent hover:bg-white/[0.06] text-[var(--text-secondary)] hover:text-[var(--text-primary)] border border-transparent"
                : "bg-[var(--obsidian-panel)] hover:bg-[var(--obsidian-hover)] text-[var(--text-primary)] border border-[var(--border-hairline)] hover:border-[var(--border-strong)] shadow-[inset_0_1px_0_var(--border-specular-top)]";

  return (
    <button
      type={type}
      title={title}
      disabled={disabled}
      onClick={onClick}
      className={`inline-flex items-center justify-center font-medium transition-all duration-150 cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed active:scale-[0.985] ${sizeClass} ${variantClass} ${className}`}
    >
      {children}
    </button>
  );
}

export function KbdShortcut({ keys }: { keys: string }) {
  return (
    <span className="font-mono-tabular inline-flex items-center rounded-md border border-[var(--border-hairline)] bg-[var(--obsidian-input)] px-1.5 py-0.5 text-[10px] tracking-wide text-[var(--text-secondary)]">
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
      className="relative inline-flex shrink-0 items-center justify-center rounded-[22%] overflow-hidden"
      style={{ width: size, height: size }}
    >
      <img
        src={mincaptureLogoUrl}
        alt="MinCapture"
        width={size}
        height={size}
        draggable={false}
        className="h-full w-full object-contain"
      />
      {recording && (
        <span className="absolute bottom-0 right-0 h-2.5 w-2.5 rounded-full border-2 border-[var(--obsidian-base)] bg-rose-500 animate-pulse" />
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
              ? "text-amber-400"
              : t.tone === "error"
                ? "text-rose-400"
                : "text-[var(--accent-primary-soft)]";
        const bar =
          t.tone === "success"
            ? "bg-emerald-500"
            : t.tone === "warning"
              ? "bg-amber-500"
              : t.tone === "error"
                ? "bg-rose-500"
                : "bg-[var(--accent-primary)]";

        return (
          <div
            key={t.id}
            className="obsidian-elevated pointer-events-auto relative flex items-center gap-2.5 overflow-hidden rounded-2xl px-3.5 py-2.5 pl-4 text-xs text-[var(--text-primary)]"
          >
            <span className={`absolute bottom-2 left-1.5 top-2 w-[3px] rounded-full ${bar}`} />
            <Icon className={`h-4 w-4 shrink-0 ${color}`} />
            <span className="flex-1 leading-snug">{t.message}</span>
            <button
              onClick={() => dismiss(t.id)}
              className="rounded-lg p-1 text-[var(--text-muted)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
