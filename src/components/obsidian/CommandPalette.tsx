import { useEffect, useMemo, useRef, useState } from "react";
import {
  Search,
  Crop,
  Monitor,
  ScanText,
  ScrollText,
  Pipette,
  Video,
  Radio,
  PenTool,
  FolderKanban,
  Settings,
  LayoutGrid,
  Image as ImageIcon,
  Film,
  CornerDownLeft,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useAppStore, type NavTab } from "../../stores/useAppStore";
import { api } from "../../lib/tauri-api";
import type { CaptureRecord } from "../../lib/types";
import { KbdShortcut } from "./GlassPrimitives";

interface PaletteItem {
  id: string;
  section: "action" | "nav" | "capture";
  title: string;
  subtitle?: string;
  shortcut?: string;
  icon: React.ComponentType<{ className?: string }>;
  accent?: string;
  run: () => void | Promise<void>;
}

export function CommandPalette({
  open,
  onClose,
  onTriggerCapture,
}: {
  open: boolean;
  onClose: () => void;
  onTriggerCapture: (
    mode: "region" | "fullscreen" | "ocr" | "scroll" | "color" | "record"
  ) => Promise<void>;
}) {
  const { t } = useTranslation();
  const settings = useAppStore((s) => s.settings);
  const recentCaptures = useAppStore((s) => s.recentCaptures);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const setActiveCapture = useAppStore((s) => s.setActiveCapture);

  const [query, setQuery] = useState("");
  const [cursor, setCursor] = useState(0);
  const [remoteMatches, setRemoteMatches] = useState<CaptureRecord[] | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const itemRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const searchSeqRef = useRef(0);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setCursor(0);
    setRemoteMatches(null);
    window.setTimeout(() => inputRef.current?.focus(), 20);
  }, [open]);

  // Query full SQLite FTS5 index when user types a search term (not limited to 14 in-RAM captures)
  useEffect(() => {
    if (!open) return;
    const q = query.trim();
    if (!q) {
      setRemoteMatches(null);
      return;
    }
    const seq = ++searchSeqRef.current;
    const timer = window.setTimeout(() => {
      api
        .listCaptures({ search: q, limit: 15, offset: 0 })
        .then((rows) => {
          if (searchSeqRef.current === seq) {
            setRemoteMatches(rows);
          }
        })
        .catch(() => {});
    }, 130);
    return () => window.clearTimeout(timer);
  }, [open, query]);

  const staticItems = useMemo<PaletteItem[]>(() => {
    const startCapture = async (
      mode: "region" | "fullscreen" | "ocr" | "scroll" | "color" | "record"
    ) => {
      onClose();
      await onTriggerCapture(mode);
    };

    const navTo = (tab: NavTab) => {
      setActiveTab(tab);
      onClose();
    };

    const actions: PaletteItem[] = [
      {
        id: "act-region",
        section: "action",
        title: t("hub.actions.region"),
        subtitle: t("hub.actions.regionDesc"),
        shortcut: settings?.hotkeys.captureRegion || "Ctrl+Shift+A",
        icon: Crop,
        accent: "text-[var(--accent-primary-soft)]",
        run: () => startCapture("region"),
      },
      {
        id: "act-fullscreen",
        section: "action",
        title: t("hub.actions.fullscreen"),
        subtitle: t("hub.actions.fullscreenDesc"),
        shortcut: settings?.hotkeys.captureFullscreen || "Ctrl+Shift+F",
        icon: Monitor,
        accent: "text-sky-300",
        run: () => startCapture("fullscreen"),
      },
      {
        id: "act-ocr",
        section: "action",
        title: t("hub.actions.ocr"),
        subtitle: t("hub.actions.ocrDesc"),
        shortcut: settings?.hotkeys.captureOcr || "Ctrl+Shift+O",
        icon: ScanText,
        accent: "text-[var(--accent-primary-soft)]",
        run: () => startCapture("ocr"),
      },
      {
        id: "act-scroll",
        section: "action",
        title: t("hub.actions.scroll"),
        subtitle: t("hub.actions.scrollDesc"),
        shortcut: settings?.hotkeys.captureScroll || "Ctrl+Shift+S",
        icon: ScrollText,
        accent: "text-blue-300",
        run: () => startCapture("scroll"),
      },
      {
        id: "act-color",
        section: "action",
        title: t("hub.actions.color"),
        subtitle: t("hub.actions.colorDesc"),
        shortcut: settings?.hotkeys.captureColor || "Ctrl+Shift+C",
        icon: Pipette,
        accent: "text-emerald-300",
        run: () => startCapture("color"),
      },
      {
        id: "act-repeat-region",
        section: "action",
        title: t("hub.actions.repeatRegion"),
        subtitle: t("hub.actions.repeatRegionDesc"),
        icon: Crop,
        accent: "text-[var(--accent-primary-soft)]",
        run: () => {
          onClose();
          void api
            .repeatLastRegionCapture()
            .then(async (rec) => {
              await useAppStore.getState().refreshLibrary();
              const openStudio =
                useAppStore.getState().settings?.openStudioAfterCapture ?? true;
              useAppStore.getState().setActiveCapture(rec, openStudio);
              useAppStore.getState().pushToast(t("toast.savedCapture"), "success");
            })
            .catch((err) => useAppStore.getState().pushToast(String(err), "warning"));
        },
      },
      {
        id: "act-record",
        section: "action",
        title: t("hub.actions.record"),
        subtitle: t("hub.actions.recordDesc"),
        shortcut: settings?.hotkeys.recordToggle || "Ctrl+Shift+R",
        icon: Video,
        accent: "text-rose-300",
        run: () => startCapture("record"),
      },
    ];

    const navs: PaletteItem[] = [
      { id: "nav-hub", section: "nav", title: t("nav.hub"), icon: LayoutGrid, run: () => navTo("hub") },
      { id: "nav-broadcast", section: "nav", title: t("nav.broadcast"), subtitle: t("hub.broadcastTitle"), icon: Radio, accent: "text-rose-300", run: () => navTo("broadcast") },
      { id: "nav-studio", section: "nav", title: t("nav.studio"), icon: PenTool, run: () => navTo("studio") },
      { id: "nav-library", section: "nav", title: t("nav.library"), icon: FolderKanban, run: () => navTo("library") },
      { id: "nav-settings", section: "nav", title: t("nav.settings"), icon: Settings, run: () => navTo("settings") },
    ];

    return [...actions, ...navs];
  }, [onClose, onTriggerCapture, setActiveTab, settings, t]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    const mapCapture = (c: CaptureRecord): PaletteItem => ({
      id: `cap-${c.id}`,
      section: "capture",
      title: c.title,
      subtitle: c.ocrText
        ? c.ocrText.replace(/\s+/g, " ").slice(0, 96)
        : `${c.width}×${c.height} • ${c.kind}`,
      icon: c.kind === "recording" ? Film : ImageIcon,
      accent:
        c.kind === "recording" ? "text-rose-300" : "text-[var(--accent-primary-soft)]",
      run: () => {
        setActiveCapture(c, true);
        onClose();
      },
    });

    if (!q) {
      return [...staticItems, ...recentCaptures.slice(0, 6).map(mapCapture)].slice(0, 14);
    }

    const matchedStatic = staticItems.filter(
      (item) =>
        item.title.toLowerCase().includes(q) ||
        (item.subtitle && item.subtitle.toLowerCase().includes(q))
    );
    const captureSource =
      remoteMatches ??
      recentCaptures.filter(
        (c) =>
          c.title.toLowerCase().includes(q) ||
          c.ocrText.toLowerCase().includes(q) ||
          c.tags.toLowerCase().includes(q)
      );
    return [...matchedStatic, ...captureSource.map(mapCapture)].slice(0, 18);
  }, [onClose, query, recentCaptures, remoteMatches, setActiveCapture, staticItems]);

  useEffect(() => {
    setCursor(0);
  }, [query]);

  useEffect(() => {
    itemRefs.current[cursor]?.scrollIntoView({ block: "nearest" });
  }, [cursor]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setCursor((c) => (filtered.length ? (c + 1) % filtered.length : 0));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setCursor((c) =>
          filtered.length ? (c - 1 + filtered.length) % filtered.length : 0
        );
      } else if (e.key === "Enter" && filtered[cursor]) {
        e.preventDefault();
        void filtered[cursor].run();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [cursor, filtered, onClose, open]);

  if (!open) return null;

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-[100] flex items-start justify-center bg-black/60 backdrop-blur-md px-4 pt-[11vh]"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="obsidian-elevated w-full max-w-xl overflow-hidden rounded-2xl border border-white/15"
      >
        {/* Search Header */}
        <div className="flex items-center gap-3 border-b border-[var(--border-hairline)] px-4 py-3">
          <Search className="h-4 w-4 shrink-0 text-[var(--accent-primary-soft)]" />
          <input
            ref={inputRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t("command.placeholder")}
            className="flex-1 bg-transparent text-sm text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none"
          />
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1 text-[var(--text-muted)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Results */}
        <div className="max-h-[380px] overflow-y-auto p-2 space-y-1">
          {filtered.length === 0 ? (
            <div className="py-10 text-center text-xs text-[var(--text-muted)]">
              {t("library.emptySearch")}
            </div>
          ) : (
            filtered.map((item, idx) => {
              const Icon = item.icon;
              const active = idx === cursor;
              return (
                <button
                  key={item.id}
                  ref={(el) => {
                    itemRefs.current[idx] = el;
                  }}
                  type="button"
                  onMouseEnter={() => setCursor(idx)}
                  onClick={() => void item.run()}
                  className={`flex w-full items-center justify-between gap-3 rounded-xl px-3 py-2 text-left cursor-pointer ${
                    active
                      ? "bg-[var(--accent-primary-bg)] border border-[var(--accent-primary)]/40 text-[var(--text-primary)]"
                      : "border border-transparent text-[var(--text-secondary)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  <div className="flex min-w-0 items-center gap-2.5">
                    <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-xl border border-[var(--border-hairline)] bg-[var(--surface-subtle)]">
                      <Icon className={`h-4 w-4 ${item.accent || "text-[var(--text-secondary)]"}`} />
                    </div>
                    <div className="min-w-0">
                      <div className="truncate text-xs font-semibold text-[var(--text-primary)]">
                        {item.title}
                      </div>
                      {item.subtitle && (
                        <div className="truncate text-[11px] text-[var(--text-muted)]">
                          {item.subtitle}
                        </div>
                      )}
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    {item.shortcut && <KbdShortcut keys={item.shortcut} />}
                    {active && <CornerDownLeft className="h-3.5 w-3.5 text-[var(--accent-primary-soft)]" />}
                  </div>
                </button>
              );
            })
          )}
        </div>

        {/* Footer Hint */}
        <div className="flex items-center justify-between border-t border-[var(--border-hairline)] bg-[var(--surface-subtle)] px-4 py-2 text-[10px] text-[var(--text-muted)]">
          <span>{t("command.hint")}</span>
          <div className="flex items-center gap-1.5">
            <KbdShortcut keys="↑↓" />
            <KbdShortcut keys="Enter" />
            <KbdShortcut keys="Esc" />
          </div>
        </div>
      </div>
    </div>
  );
}
