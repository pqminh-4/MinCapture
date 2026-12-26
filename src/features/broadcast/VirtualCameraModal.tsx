import { useState } from "react";
import {
  X,
  Video,
  CheckCircle2,
  AlertTriangle,
  ShieldCheck,
  Trash2,
  RefreshCw,
  FlipHorizontal2,
  Users,
  Sparkles,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { GlassButton } from "../../components/obsidian/GlassPrimitives";
import {
  LiquidSegmented,
  LiquidSelect,
  LiquidToggle,
} from "../../components/obsidian/LiquidControls";
import type {
  BroadcastProject,
  BroadcastRuntimeStatus,
  VirtualCamConfig,
  VirtualCamDriverStatus,
} from "../../lib/broadcast-types";

const DEFAULT_VCAM_CFG: VirtualCamConfig = {
  target: "program",
  sceneId: null,
  fps: 30,
  mirrorHorizontal: false,
};

export function VirtualCameraModal({
  project,
  status,
  driver,
  onUpdateConfig,
  onRegisterDriver,
  onUnregisterDriver,
  onToggleVirtualCam,
  onClose,
}: {
  project: BroadcastProject;
  status: BroadcastRuntimeStatus;
  driver: VirtualCamDriverStatus | null;
  onUpdateConfig: (next: VirtualCamConfig) => void;
  onRegisterDriver: () => Promise<void>;
  onUnregisterDriver: () => Promise<void>;
  onToggleVirtualCam: () => Promise<void>;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const [busyDriver, setBusyDriver] = useState(false);
  const [busyToggle, setBusyToggle] = useState(false);

  const cfg: VirtualCamConfig = {
    ...DEFAULT_VCAM_CFG,
    ...(project.output.virtualCam ?? {}),
  };

  const patch = (partial: Partial<VirtualCamConfig>) => {
    onUpdateConfig({ ...cfg, ...partial });
  };

  const handleRegister = async () => {
    setBusyDriver(true);
    try {
      await onRegisterDriver();
    } finally {
      setBusyDriver(false);
    }
  };

  const handleUnregister = async () => {
    setBusyDriver(true);
    try {
      await onUnregisterDriver();
    } finally {
      setBusyDriver(false);
    }
  };

  const handleToggle = async () => {
    setBusyToggle(true);
    try {
      await onToggleVirtualCam();
    } finally {
      setBusyToggle(false);
    }
  };

  const registered = Boolean(driver?.registered);

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 backdrop-blur-md p-6"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="obsidian-elevated w-full max-w-lg rounded-2xl p-5 space-y-4"
      >
        {/* Header */}
        <div className="flex items-start justify-between border-b border-white/[0.08] pb-3">
          <div className="flex items-center gap-2.5">
            <div className="flex h-9 w-9 items-center justify-center rounded-xl border border-[var(--accent-primary)]/40 bg-[var(--accent-primary-bg)] text-[var(--accent-primary-soft)]">
              <Video className="h-4.5 w-4.5" />
            </div>
            <div>
              <h3 className="text-sm font-semibold text-white">
                {t("broadcast.virtualCamTitle")}
              </h3>
              <p className="text-[11px] text-[var(--text-secondary)]">
                {t("broadcast.virtualCamDesc")}
              </p>
            </div>
          </div>
          <button
            onClick={onClose}
            className="rounded-lg p-1 text-[var(--text-muted)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Driver Registration Status Banner */}
        <div
          className={`rounded-2xl border p-3.5 space-y-2.5 ${
            registered
              ? "border-emerald-400/30 bg-emerald-500/10"
              : "border-amber-400/35 bg-amber-500/10"
          }`}
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-xs font-semibold text-white">
              {registered ? (
                <CheckCircle2 className="h-4 w-4 text-emerald-400" />
              ) : (
                <AlertTriangle className="h-4 w-4 text-amber-300" />
              )}
              <span>
                {registered
                  ? t("broadcast.virtualCamRegistered")
                  : t("broadcast.virtualCamNotRegistered")}
              </span>
            </div>
            {status.virtualCamActive && (
              <span className="inline-flex items-center gap-1 rounded-full border border-[var(--accent-primary)]/45 bg-[var(--accent-primary-bg)] px-2.5 py-0.5 font-mono-tabular text-[10px] font-semibold text-[var(--accent-primary-soft)]">
                <Users className="h-3 w-3" />
                {status.virtualCamClients} {t("broadcast.virtualCamClients")}
              </span>
            )}
          </div>

          <div className="font-mono-tabular text-[10.5px] text-white/70 truncate">
            Device: <span className="text-white">{driver?.friendlyName || "MinCapture Virtual Camera"}</span> • NV12 / YUY2 / RGB32
          </div>

          <div className="flex flex-wrap items-center gap-1.5 text-[10px] text-[var(--text-secondary)]">
            {["Zoom", "Google Meet", "Chrome / Edge", "MS Teams", "Discord", "OBS"].map(
              (appName) => (
                <span
                  key={appName}
                  className="rounded-full border border-white/10 bg-black/35 px-2 py-0.5 text-white/80"
                >
                  {appName}
                </span>
              )
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2 pt-1">
            <GlassButton
              size="sm"
              variant={registered ? "default" : "primary"}
              disabled={busyDriver || !driver?.dllAvailable}
              onClick={handleRegister}
              className="rounded-full"
            >
              {busyDriver ? (
                <RefreshCw className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <ShieldCheck className="h-3.5 w-3.5" />
              )}
              {registered
                ? t("broadcast.virtualCamReregister")
                : t("broadcast.virtualCamRegister")}
            </GlassButton>

            {registered && (
              <GlassButton
                size="sm"
                variant="danger"
                disabled={busyDriver || status.virtualCamActive}
                onClick={handleUnregister}
                className="rounded-full"
              >
                <Trash2 className="h-3.5 w-3.5" />
                {t("broadcast.virtualCamUnregister")}
              </GlassButton>
            )}
          </div>
        </div>

        {/* Output Configuration */}
        <div className="space-y-3.5 text-xs">
          <div className="space-y-1.5">
            <span className="block text-[var(--text-secondary)]">
              {t("broadcast.virtualCamTarget")}
            </span>
            <LiquidSegmented
              fullWidth
              size="sm"
              value={cfg.target}
              onChange={(target) =>
                patch({
                  target,
                  sceneId:
                    target === "scene"
                      ? cfg.sceneId ?? project.scenes[0]?.id ?? null
                      : cfg.sceneId,
                })
              }
              options={[
                { value: "program", label: t("broadcast.virtualCamTargetProgram") },
                { value: "preview", label: t("broadcast.virtualCamTargetPreview") },
                { value: "scene", label: t("broadcast.virtualCamTargetScene") },
              ]}
            />
          </div>

          {cfg.target === "scene" && (
            <div className="space-y-1.5">
              <span className="block text-[var(--text-secondary)]">
                {t("broadcast.scenes")}
              </span>
              <LiquidSelect
                value={cfg.sceneId ?? project.scenes[0]?.id ?? ""}
                onChange={(sceneId) => patch({ sceneId })}
                options={project.scenes.map((sc) => ({
                  value: sc.id,
                  label: sc.name,
                }))}
                className="w-full"
              />
            </div>
          )}

          <div className="grid grid-cols-2 gap-3">
            <div className="space-y-1.5">
              <span className="block text-[var(--text-secondary)]">
                {t("broadcast.virtualCamFps")}
              </span>
              <LiquidSegmented
                fullWidth
                size="sm"
                value={cfg.fps}
                onChange={(fps) => patch({ fps })}
                options={[
                  { value: 30, label: "30 FPS" },
                  { value: 60, label: "60 FPS" },
                ]}
              />
            </div>

            <div className="flex items-center justify-between rounded-xl border border-white/[0.08] bg-black/30 px-3 py-2 self-end h-9">
              <span className="flex items-center gap-1.5 text-white/90">
                <FlipHorizontal2 className="h-3.5 w-3.5 text-[var(--accent-primary-soft)]" />
                {t("broadcast.virtualCamMirror")}
              </span>
              <LiquidToggle
                size="sm"
                checked={cfg.mirrorHorizontal}
                onChange={(mirrorHorizontal) => patch({ mirrorHorizontal })}
              />
            </div>
          </div>

          <div className="flex items-start gap-2 rounded-xl border border-white/[0.06] bg-black/25 px-3 py-2 text-[11px] text-[var(--text-secondary)]">
            <Sparkles className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--accent-primary-soft)]" />
            <span>{t("broadcast.virtualCamTip")}</span>
          </div>
        </div>

        {/* Footer Controls */}
        <div className="flex items-center justify-between gap-2 border-t border-white/[0.08] pt-3">
          <GlassButton variant="ghost" size="sm" onClick={onClose}>
            {t("overlay.cancel")}
          </GlassButton>
          <GlassButton
            variant={status.virtualCamActive ? "danger" : "primary"}
            size="sm"
            disabled={busyToggle || !registered}
            onClick={handleToggle}
            className="rounded-full px-4"
          >
            <Video className="h-3.5 w-3.5" />
            {status.virtualCamActive
              ? t("broadcast.stopVirtualCam")
              : t("broadcast.startVirtualCam")}
          </GlassButton>
        </div>
      </div>
    </div>
  );
}
