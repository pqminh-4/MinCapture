import { useCallback, useEffect, useRef, useState } from "react";
import { safeListen } from "../../lib/tauri-runtime";
import {
  Search,
  Star,
  Pin,
  Copy,
  FolderOpen,
  Trash2,
  ScanText,
  Film,
  Sparkles,
  Image as ImageIcon,
  Pencil,
  X,
  Check,
  Loader2,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "../../lib/tauri-api";
import { captureThumbUrl } from "../../lib/media-url";
import { useAppStore } from "../../stores/useAppStore";
import { GlassButton } from "../../components/obsidian/GlassPrimitives";
import { ModalShell } from "../../components/obsidian/ModalShell";
import { LiquidSegmented, SpotlightCard } from "../../components/obsidian/LiquidControls";
import type { CaptureRecord } from "../../lib/types";

const PAGE_SIZE = 60;

function LibraryThumb({
  rec,
  rev,
  kindLabel,
}: {
  rec: CaptureRecord;
  rev: number;
  kindLabel: string;
}) {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [rec.id, rev]);

  if (failed || (rec.kind === "recording" && !rec.thumbPath)) {
    const isVideo = rec.kind === "recording";
    return (
      <div className="dark-surface flex h-full w-full flex-col items-center justify-center gap-2 bg-gradient-to-br from-slate-900/90 via-[#0a1426] to-black text-sky-300">
        {isVideo ? (
          <Film className="h-8 w-8 text-[var(--accent-primary-soft)]" />
        ) : (
          <ImageIcon className="h-8 w-8 text-white/30" />
        )}
        <span className="liquid-pill font-mono-tabular rounded-full px-2.5 py-0.5 text-[11px] text-white/85">
          {isVideo
            ? rec.durationMs
              ? `${(rec.durationMs / 1000).toFixed(1)}s`
              : kindLabel
            : kindLabel}
        </span>
      </div>
    );
  }

  return (
    <img
      src={`${captureThumbUrl(rec.id)}?v=${rev}`}
      alt={rec.title}
      loading="lazy"
      decoding="async"
      crossOrigin="anonymous"
      onError={() => setFailed(true)}
      className="h-full w-full object-cover transition-transform duration-300 group-hover:scale-105"
    />
  );
}

export function LibraryView() {
  const { t } = useTranslation();
  const activeCapture = useAppStore((s) => s.activeCapture);
  const setActiveCapture = useAppStore((s) => s.setActiveCapture);
  const refreshGlobal = useAppStore((s) => s.refreshLibrary);
  const pushToast = useAppStore((s) => s.pushToast);

  const [search, setSearch] = useState("");
  const [kindFilter, setKindFilter] = useState<string>("all");
  const [favoritesOnly, setFavoritesOnly] = useState(false);
  const [items, setItems] = useState<CaptureRecord[]>([]);
  const [hasMore, setHasMore] = useState(false);
  const [loading, setLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [thumbRev, setThumbRev] = useState(0);

  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [editing, setEditing] = useState<{
    id: string;
    title: string;
    tags: string;
  } | null>(null);

  const reqSeqRef = useRef(0);

  const loadPage = useCallback(
    async (offset: number, append: boolean) => {
      const seq = ++reqSeqRef.current;
      if (append) setLoadingMore(true);
      else setLoading(true);

      try {
        const res = await api.listCaptures({
          search: search.trim() || undefined,
          kind: kindFilter === "all" ? undefined : kindFilter,
          favoritesOnly: favoritesOnly || undefined,
          limit: PAGE_SIZE,
          offset,
        });
        if (reqSeqRef.current !== seq) return;
        setHasMore(res.length === PAGE_SIZE);
        setItems((prev) => (append ? [...prev, ...res] : res));
      } catch (err) {
        if (reqSeqRef.current === seq) {
          pushToast(String(err), "error");
        }
      } finally {
        if (reqSeqRef.current === seq) {
          setLoading(false);
          setLoadingMore(false);
        }
      }
    },
    [favoritesOnly, kindFilter, pushToast, search]
  );

  useEffect(() => {
    const timer = window.setTimeout(() => void loadPage(0, false), 150);
    return () => window.clearTimeout(timer);
  }, [loadPage]);

  // Live refresh whenever new captures commit, overwrite, or finish background OCR
  useEffect(() => {
    let cancelled = false;
    const refreshNow = () => {
      if (cancelled) return;
      setThumbRev((r) => r + 1);
      void loadPage(0, false);
    };
    const u1 = safeListen("mincapture://library-updated", refreshNow);
    const u2 = safeListen("mincapture://capture-committed", refreshNow);
    const u3 = safeListen("mincapture://capture-ocr-updated", refreshNow);
    return () => {
      cancelled = true;
      u1.then((u) => u()).catch(() => {});
      u2.then((u) => u()).catch(() => {});
      u3.then((u) => u()).catch(() => {});
    };
  }, [loadPage]);

  const toggleFavorite = async (rec: CaptureRecord, e: React.MouseEvent) => {
    e.stopPropagation();
    try {
      await api.updateCaptureMeta({ id: rec.id, isFavorite: !rec.isFavorite });
      await loadPage(0, false);
      await refreshGlobal();
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  const handleCopy = async (rec: CaptureRecord, e: React.MouseEvent) => {
    e.stopPropagation();
    try {
      if (rec.kind === "recording") {
        await api.copyText(rec.filePath);
        pushToast(t("toast.copiedText"), "success");
      } else {
        await api.copyImageFile(rec.filePath);
        pushToast(t("toast.copiedImage"), "success");
      }
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  const handlePin = async (rec: CaptureRecord, e: React.MouseEvent) => {
    e.stopPropagation();
    try {
      await api.openPinWindow({
        filePath: rec.filePath,
        captureId: rec.id,
        width: rec.width,
        height: rec.height,
      });
      pushToast(t("toast.pinned"), "success");
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  const handleDeleteConfirmed = async (rec: CaptureRecord, e: React.MouseEvent) => {
    e.stopPropagation();
    try {
      await api.deleteCapture(rec.id, true);
      if (activeCapture?.id === rec.id) {
        setActiveCapture(null, false);
      }
      setConfirmDeleteId(null);
      await loadPage(0, false);
      await refreshGlobal();
      pushToast(t("library.deleted"), "info");
    } catch (err) {
      pushToast(String(err), "error");
      setConfirmDeleteId(null);
    }
  };

  const handleSaveMeta = async () => {
    if (!editing) return;
    try {
      await api.updateCaptureMeta({
        id: editing.id,
        title: editing.title.trim() || undefined,
        tags: editing.tags.trim(),
      });
      setEditing(null);
      await loadPage(0, false);
      await refreshGlobal();
      pushToast(t("settings.saveSuccess"), "success");
    } catch (err) {
      pushToast(String(err), "error");
    }
  };

  const isFiltered =
    search.trim().length > 0 || kindFilter !== "all" || favoritesOnly;

  return (
    <div className="flex h-full flex-col gap-4 overflow-hidden px-6 py-5">
      {/* Floating Header + FTS5 OCR Search & Liquid Filter Bar */}
      <div className="flex flex-col gap-3">
        <div className="flex items-center justify-between">
          <h1 className="text-lg font-semibold tracking-tight text-white">
            {t("library.title")}
          </h1>
          <span className="liquid-pill rounded-full px-3 py-0.5 font-mono-tabular text-[11px] text-[var(--accent-primary-soft)]">
            {items.length}
            {hasMore ? "+" : ""} {t("library.itemsLabel")}
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-2.5">
          <div className="relative flex-1 min-w-[260px]">
            <Search className="pointer-events-none absolute left-3.5 top-1/2 h-4 w-4 -translate-y-1/2 text-[var(--accent-primary-soft)]" />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t("library.searchPlaceholder")}
              className="liquid-input w-full rounded-xl py-2.5 pl-10 pr-4 text-xs placeholder:text-[var(--text-muted)]"
            />
          </div>

          <LiquidSegmented
            size="sm"
            value={kindFilter}
            onChange={setKindFilter}
            options={[
              { value: "all", label: t("library.all") },
              { value: "screenshot", label: t("library.screenshots") },
              { value: "scroll", label: t("library.scrolls") },
              { value: "recording", label: t("library.recordings") },
              { value: "gif", label: t("library.gifs") },
            ]}
          />

          <button
            type="button"
            onClick={() => setFavoritesOnly((v) => !v)}
            className={`inline-flex h-9 items-center gap-1.5 rounded-xl border px-3 text-xs font-medium transition cursor-pointer ${
              favoritesOnly
                ? "border-amber-400/45 bg-amber-500/15 text-amber-300 shadow-[0_0_16px_-6px_rgba(245,158,11,0.5)]"
                : "border-white/[0.09] bg-black/40 text-[var(--text-secondary)] hover:border-white/20 hover:text-white"
            }`}
          >
            <Star className="h-3.5 w-3.5" fill={favoritesOnly ? "currentColor" : "none"} />
            {t("library.favorites")}
          </button>
        </div>
      </div>

      {/* Gallery Grid */}
      <div className="flex-1 overflow-y-auto pr-1 pb-4">
        {loading && items.length === 0 ? (
          <div className="grid grid-cols-2 gap-4 md:grid-cols-3 xl:grid-cols-4">
            {Array.from({ length: 8 }).map((_, i) => (
              <div
                key={i}
                className="h-52 animate-pulse rounded-2xl border border-white/[0.06] bg-white/[0.03]"
              />
            ))}
          </div>
        ) : items.length === 0 ? (
          <div className="obsidian-panel flex h-64 flex-col items-center justify-center rounded-2xl text-center">
            <ImageIcon className="h-9 w-9 text-white/20" />
            <p className="mt-3 text-xs text-[var(--text-secondary)]">
              {isFiltered ? t("library.emptySearch") : t("hub.emptyRecent")}
            </p>
          </div>
        ) : (
          <div className="space-y-4">
            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
              {items.map((rec) => {
                const hasOcr = rec.ocrText.trim().length > 0;
                const confirming = confirmDeleteId === rec.id;
                const kindLabel =
                  rec.kind === "recording"
                    ? t("library.recordings")
                    : rec.kind === "scroll"
                      ? t("library.scrolls")
                      : rec.kind === "gif"
                        ? t("library.gifs")
                        : t("library.screenshots");
                return (
                  <SpotlightCard
                    key={rec.id}
                    onClick={() => setActiveCapture(rec, true)}
                    className="group flex flex-col cursor-pointer [content-visibility:auto] [contain-intrinsic-size:240px_220px]"
                  >
                    <div className="dark-surface relative aspect-[16/10] w-full overflow-hidden bg-black/55">
                      <LibraryThumb rec={rec} rev={thumbRev} kindLabel={kindLabel} />

                      {/* Top Badges */}
                      <div className="absolute left-2.5 top-2.5 flex items-center gap-1.5">
                        <span className="liquid-pill rounded-full px-2 py-0.5 font-mono-tabular text-[9.5px] uppercase tracking-wider text-white/90">
                          {rec.kind === "recording" && rec.durationMs
                            ? `${(rec.durationMs / 1000).toFixed(1)}s`
                            : kindLabel}
                        </span>
                        {hasOcr && (
                          <span className="liquid-pill inline-flex items-center gap-1 rounded-full border-[var(--accent-primary)]/40 px-2 py-0.5 text-[9.5px] font-medium text-[var(--accent-primary-soft)]">
                            <ScanText className="h-2.5 w-2.5" />
                            {t("library.ocrBadge")}
                          </span>
                        )}
                      </div>

                      <button
                        onClick={(e) => toggleFavorite(rec, e)}
                        className={`absolute right-2.5 top-2.5 rounded-xl p-1.5 backdrop-blur-md transition cursor-pointer ${
                          rec.isFavorite
                            ? "bg-amber-500/25 text-amber-300 border border-amber-400/45"
                            : "bg-black/55 text-white/75 opacity-0 group-hover:opacity-100 hover:text-white border border-white/15"
                        }`}
                      >
                        <Star
                          className="h-3.5 w-3.5"
                          fill={rec.isFavorite ? "currentColor" : "none"}
                        />
                      </button>
                    </div>

                    <div className="flex flex-1 flex-col justify-between p-3">
                      <div>
                        <div className="truncate text-xs font-semibold text-white">
                          {rec.title}
                        </div>
                        <div className="mt-0.5 flex items-center justify-between font-mono-tabular text-[10px] text-[var(--text-muted)]">
                          <span>
                            {rec.width}×{rec.height}
                          </span>
                          <span>{(rec.fileSizeBytes / 1024).toFixed(0)} KB</span>
                        </div>
                        {rec.tags.trim() && (
                          <div className="mt-1.5 flex flex-wrap gap-1">
                            {rec.tags
                              .split(",")
                              .map((tg) => tg.trim())
                              .filter(Boolean)
                              .slice(0, 4)
                              .map((tg) => (
                                <span
                                  key={tg}
                                  className="rounded-md border border-white/10 bg-white/[0.05] px-1.5 py-0.5 text-[9.5px] text-[var(--text-secondary)]"
                                >
                                  #{tg}
                                </span>
                              ))}
                          </div>
                        )}
                        {hasOcr && (
                          <p className="mt-2 line-clamp-2 rounded-xl border border-white/[0.06] bg-black/30 px-2.5 py-1.5 text-[11px] leading-relaxed text-[var(--text-secondary)]">
                            <Sparkles className="mr-1 inline h-2.5 w-2.5 text-[var(--accent-primary-soft)]" />
                            {rec.ocrText}
                          </p>
                        )}
                      </div>

                      <div className="mt-3 flex items-center justify-between border-t border-white/[0.06] pt-2">
                        <span className="font-mono-tabular text-[10px] text-[var(--text-muted)]">
                          {new Date(rec.createdAt).toLocaleString()}
                        </span>
                        <div className="flex items-center gap-0.5">
                          {confirming ? (
                            <div
                              onClick={(e) => e.stopPropagation()}
                              className="flex items-center gap-1 rounded-lg border border-rose-400/40 bg-rose-500/15 px-1.5 py-0.5"
                            >
                              <button
                                onClick={(e) => void handleDeleteConfirmed(rec, e)}
                                title={t("library.confirmDelete")}
                                className="rounded p-1 text-rose-200 hover:bg-rose-500/40 cursor-pointer"
                              >
                                <Check className="h-3 w-3" />
                              </button>
                              <button
                                onClick={() => setConfirmDeleteId(null)}
                                title={t("overlay.cancel")}
                                className="rounded p-1 text-white/70 hover:bg-white/10 cursor-pointer"
                              >
                                <X className="h-3 w-3" />
                              </button>
                            </div>
                          ) : (
                            <>
                              <button
                                onClick={(e) => {
                                  e.stopPropagation();
                                  setEditing({
                                    id: rec.id,
                                    title: rec.title,
                                    tags: rec.tags,
                                  });
                                }}
                                title={t("library.editMeta")}
                                className="rounded-lg p-1.5 text-white/60 hover:bg-white/10 hover:text-white cursor-pointer"
                              >
                                <Pencil className="h-3.5 w-3.5" />
                              </button>
                              <button
                                onClick={(e) => void handleCopy(rec, e)}
                                title={t("library.copy")}
                                className="rounded-lg p-1.5 text-white/60 hover:bg-white/10 hover:text-white cursor-pointer"
                              >
                                <Copy className="h-3.5 w-3.5" />
                              </button>
                              {rec.kind !== "recording" && (
                                <button
                                  onClick={(e) => void handlePin(rec, e)}
                                  title={t("library.pin")}
                                  className="rounded-lg p-1.5 text-white/60 hover:bg-white/10 hover:text-[var(--accent-primary-soft)] cursor-pointer"
                                >
                                  <Pin className="h-3.5 w-3.5" />
                                </button>
                              )}
                              <button
                                onClick={(e) => {
                                  e.stopPropagation();
                                  api.revealInExplorer(rec.filePath).catch((err) => {
                                    pushToast(String(err), "error");
                                  });
                                }}
                                title={t("library.reveal")}
                                className="rounded-lg p-1.5 text-white/60 hover:bg-white/10 hover:text-white cursor-pointer"
                              >
                                <FolderOpen className="h-3.5 w-3.5" />
                              </button>
                              <button
                                onClick={(e) => {
                                  e.stopPropagation();
                                  setConfirmDeleteId(rec.id);
                                }}
                                title={t("library.delete")}
                                className="rounded-lg p-1.5 text-white/60 hover:bg-rose-500/20 hover:text-rose-300 cursor-pointer"
                              >
                                <Trash2 className="h-3.5 w-3.5" />
                              </button>
                            </>
                          )}
                        </div>
                      </div>
                    </div>
                  </SpotlightCard>
                );
              })}
            </div>

            {hasMore && (
              <div className="flex justify-center pt-2">
                <GlassButton
                  size="sm"
                  disabled={loadingMore}
                  onClick={() => void loadPage(items.length, true)}
                >
                  {loadingMore && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                  {t("library.loadMore")}
                </GlassButton>
              </div>
            )}
          </div>
        )}
      </div>

      {/* Inline Edit Title & Tags Modal */}
      {editing && (
        <ModalShell
          onClose={() => setEditing(null)}
          panelClassName="obsidian-elevated w-full max-w-md rounded-2xl p-5 space-y-4"
        >
          <div className="flex items-center justify-between border-b border-white/[0.08] pb-3">
            <h3 className="text-sm font-semibold text-white">
              {t("library.editMeta")}
            </h3>
            <button
              onClick={() => setEditing(null)}
              className="rounded-lg p-1 text-[var(--text-muted)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
          <label className="block space-y-1.5 text-xs">
            <span className="text-[var(--text-secondary)]">{t("library.titleLabel")}</span>
            <input
              type="text"
              value={editing.title}
              onChange={(e) => setEditing({ ...editing, title: e.target.value })}
              className="liquid-input w-full rounded-xl px-3 py-2 text-xs"
            />
          </label>
          <label className="block space-y-1.5 text-xs">
            <span className="text-[var(--text-secondary)]">{t("library.tagsLabel")}</span>
            <input
              type="text"
              value={editing.tags}
              onChange={(e) => setEditing({ ...editing, tags: e.target.value })}
              placeholder="invoice, code, design"
              className="liquid-input w-full rounded-xl px-3 py-2 text-xs"
            />
          </label>
          <div className="flex justify-end gap-2 pt-1">
            <GlassButton size="sm" variant="ghost" onClick={() => setEditing(null)}>
              {t("overlay.cancel")}
            </GlassButton>
            <GlassButton size="sm" variant="primary" onClick={() => void handleSaveMeta()}>
              {t("broadcast.saveChanges")}
            </GlassButton>
          </div>
        </ModalShell>
      )}
    </div>
  );
}
