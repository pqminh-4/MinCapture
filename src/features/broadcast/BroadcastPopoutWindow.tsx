import { useEffect, useMemo, useState } from "react";
import { Minus, Square, X, Radio } from "lucide-react";
import { useTranslation } from "react-i18next";
import { ObsidianApertureLogo, ToastHost } from "../../components/obsidian/GlassPrimitives";
import { BroadcastStudioView } from "./BroadcastStudioView";
import { useAppStore } from "../../stores/useAppStore";
import { useBroadcastStore } from "../../stores/useBroadcastStore";
import { useSyncWindowSettings } from "../../lib/window-sync";
import { api } from "../../lib/tauri-api";
import { safeGetCurrentWindow, safeListen } from "../../lib/tauri-runtime";

export function BroadcastPopoutWindow() {
  const { t } = useTranslation();
  useSyncWindowSettings();
  const bootstrap = useAppStore((s) => s.bootstrap);
  const broadcastStatus = useBroadcastStore((s) => s.status);
  // Memoize window handle safely (zero console errors outside Tauri runtime)
  const win = useMemo(() => safeGetCurrentWindow(), []);
  const [visible, setVisible] = useState(false);

  useEffect(() => {
    void bootstrap();
    let mounted = true;
    let eventDriven = false;
    win
      ?.isVisible()
      .then((v) => {
        if (mounted && !eventDriven) setVisible(v);
      })
      .catch(() => {});

    const unlisten = safeListen<boolean>("mincapture://broadcast-popout-visible", (ev) => {
      eventDriven = true;
      if (mounted) setVisible(Boolean(ev.payload));
    });
    return () => {
      mounted = false;
      unlisten.then((u) => u()).catch(() => {});
    };
  }, [bootstrap, win]);

  if (!visible) {
    return null;
  }

  const isLive = broadcastStatus.recording || broadcastStatus.streaming;

  return (
    <div className="obsidian-shell flex h-screen w-screen flex-col overflow-hidden rounded-[16px]">
      <header
        data-tauri-drag-region
        className="flex h-11 shrink-0 items-center justify-between border-b border-[var(--border-hairline)] bg-[var(--obsidian-rail)] px-3.5 select-none"
      >
        <div data-tauri-drag-region className="flex items-center gap-2.5 pointer-events-none">
          <ObsidianApertureLogo size={24} recording={isLive} />
          <span className="text-xs font-semibold tracking-tight text-[var(--text-primary)]">
            MinCapture {t("broadcast.title")}
          </span>
          <span
            className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 font-mono-tabular text-[10px] font-medium ${
              isLive
                ? "border-rose-400/40 bg-rose-500/15 text-rose-300"
                : "border-[var(--accent-primary)]/35 bg-[var(--accent-primary-bg)] text-[var(--accent-primary-soft)]"
            }`}
          >
            <Radio className="h-2.5 w-2.5" />
            DX12 • {t("broadcast.popOut")}
          </span>
        </div>
        <div className="flex items-center gap-1">
          <button
            onClick={() => win?.minimize()}
            title={t("window.minimize")}
            className="flex h-7 w-8 items-center justify-center rounded-lg text-[var(--text-secondary)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            <Minus className="h-3.5 w-3.5" />
          </button>
          <button
            onClick={() => win?.toggleMaximize()}
            title={t("window.maximize")}
            className="flex h-7 w-8 items-center justify-center rounded-lg text-[var(--text-secondary)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            <Square className="h-3 w-3" />
          </button>
          <button
            onClick={() => {
              setVisible(false);
              void api.closeBroadcastPopout().catch(() => win?.hide().catch(() => {}));
            }}
            title={t("window.close")}
            className="flex h-7 w-8 items-center justify-center rounded-lg text-[var(--text-secondary)] hover:bg-rose-500/85 hover:text-white cursor-pointer"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      </header>
      <div className="min-h-0 flex-1 overflow-hidden">
        <BroadcastStudioView isPopout={true} />
      </div>
      <ToastHost />
    </div>
  );
}
