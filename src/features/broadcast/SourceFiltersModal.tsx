import { X, Sparkles, Sliders, Frame } from "lucide-react";
import { useTranslation } from "react-i18next";
import { GlassButton } from "../../components/obsidian/GlassPrimitives";
import { LiquidSlider, LiquidToggle } from "../../components/obsidian/LiquidControls";
import type { SceneSource, SourceFilters, SourceTransform } from "../../lib/broadcast-types";

interface SourceFiltersModalProps {
  source: SceneSource;
  onChange: (filters: SourceFilters) => void;
  onTransformChange?: (transform: SourceTransform) => void;
  onClose: () => void;
}

export function SourceFiltersModal({
  source,
  onChange,
  onTransformChange,
  onClose,
}: SourceFiltersModalProps) {
  const { t } = useTranslation();
  const f = source.filters;

  const patch = (next: Partial<SourceFilters>) => onChange({ ...f, ...next });

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 backdrop-blur-md p-6"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="obsidian-elevated w-full max-w-xl max-h-[85vh] overflow-y-auto rounded-2xl p-5 space-y-4"
      >
        <div className="flex items-center justify-between border-b border-white/[0.08] pb-3">
          <div>
            <h3 className="text-sm font-semibold text-white">
              {t("broadcast.filters")} — {source.name}
            </h3>
            <p className="text-[11px] text-[var(--text-secondary)]">
              Real-time DX12 GPU Shader Filters (0 CPU overhead)
            </p>
          </div>
          <button
            onClick={onClose}
            className="rounded-lg p-1 text-[var(--text-muted)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* 1. Chroma Key (Green / Blue Screen) */}
        <section className="rounded-2xl border border-white/[0.08] bg-black/30 p-4 space-y-3">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-xs font-semibold text-emerald-300">
              <Sparkles className="h-4 w-4" />
              {t("broadcast.chromaKey")}
            </div>
            <LiquidToggle
              size="sm"
              tone="emerald"
              checked={f.chromaKey.enabled}
              onChange={(enabled) => patch({ chromaKey: { ...f.chromaKey, enabled } })}
            />
          </div>

          <div className="grid grid-cols-2 gap-3.5 text-xs">
            <div className="flex items-center gap-2">
              <span className="text-[var(--text-secondary)]">Key Color:</span>
              <input
                type="color"
                value={f.chromaKey.keyColor}
                onChange={(e) =>
                  patch({ chromaKey: { ...f.chromaKey, keyColor: e.target.value } })
                }
                className="h-7 w-10 rounded-lg border border-white/15 bg-transparent cursor-pointer"
              />
              <button
                onClick={() =>
                  patch({ chromaKey: { ...f.chromaKey, enabled: true, keyColor: "#00FF00" } })
                }
                className="rounded-lg bg-emerald-500/20 px-2 py-0.5 text-[10px] font-medium text-emerald-300 cursor-pointer"
              >
                Green
              </button>
              <button
                onClick={() =>
                  patch({ chromaKey: { ...f.chromaKey, enabled: true, keyColor: "#0000FF" } })
                }
                className="rounded-lg bg-sky-500/20 px-2 py-0.5 text-[10px] font-medium text-sky-300 cursor-pointer"
              >
                Blue
              </button>
            </div>

            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Similarity</span>
                <span className="font-mono-tabular text-white">
                  {Math.round(f.chromaKey.similarity * 100)}%
                </span>
              </div>
              <LiquidSlider
                size="sm"
                tone="emerald"
                min={0.05}
                max={0.75}
                step={0.01}
                value={f.chromaKey.similarity}
                onChange={(similarity) => patch({ chromaKey: { ...f.chromaKey, similarity } })}
              />
            </div>

            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Smoothness</span>
                <span className="font-mono-tabular text-white">
                  {Math.round(f.chromaKey.smoothness * 100)}%
                </span>
              </div>
              <LiquidSlider
                size="sm"
                tone="emerald"
                min={0.01}
                max={0.45}
                step={0.01}
                value={f.chromaKey.smoothness}
                onChange={(smoothness) => patch({ chromaKey: { ...f.chromaKey, smoothness } })}
              />
            </div>

            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Spill Reduction</span>
                <span className="font-mono-tabular text-white">
                  {Math.round(f.chromaKey.spillReduction * 100)}%
                </span>
              </div>
              <LiquidSlider
                size="sm"
                tone="emerald"
                min={0}
                max={1}
                step={0.02}
                value={f.chromaKey.spillReduction}
                onChange={(spillReduction) =>
                  patch({ chromaKey: { ...f.chromaKey, spillReduction } })
                }
              />
            </div>
          </div>
        </section>

        {/* 2. Obsidian Rounded Corners, Rim & GPU Rotation */}
        <section className="rounded-2xl border border-white/[0.08] bg-black/30 p-4 space-y-3">
          <div className="flex items-center gap-2 text-xs font-semibold text-[var(--accent-titanium)]">
            <Frame className="h-4 w-4" />
            {t("broadcast.obsidianFrame")}
          </div>
          <div className="grid grid-cols-2 gap-3.5 text-xs">
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Radius</span>
                <span className="font-mono-tabular text-white">{Math.round(f.cornerRadius)}px</span>
              </div>
              <LiquidSlider
                size="sm"
                min={0}
                max={220}
                value={f.cornerRadius}
                onChange={(cornerRadius) => patch({ cornerRadius })}
              />
            </div>
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Rim Width</span>
                <span className="font-mono-tabular text-white">{f.borderWidth.toFixed(1)}px</span>
              </div>
              <LiquidSlider
                size="sm"
                min={0}
                max={12}
                step={0.5}
                value={f.borderWidth}
                onChange={(borderWidth) => patch({ borderWidth })}
              />
            </div>
            <div className="space-y-1">
              <span className="block text-[11px] text-[var(--text-secondary)]">Rim Color</span>
              <input
                type="color"
                value={f.borderColor}
                onChange={(e) => patch({ borderColor: e.target.value })}
                className="h-7 w-full rounded-lg border border-white/15 bg-transparent cursor-pointer"
              />
            </div>
            {onTransformChange && (
              <div className="space-y-1">
                <div className="flex justify-between text-[11px]">
                  <span className="text-[var(--text-secondary)]">Rotation</span>
                  <span className="font-mono-tabular text-white">
                    {Math.round(source.transform.rotationDeg)}°
                  </span>
                </div>
                <LiquidSlider
                  size="sm"
                  min={-180}
                  max={180}
                  step={1}
                  value={source.transform.rotationDeg}
                  onChange={(rotationDeg) =>
                    onTransformChange({ ...source.transform, rotationDeg })
                  }
                />
              </div>
            )}
          </div>
        </section>

        {/* 3. Color Correction (Brightness, Contrast, Saturation, Gamma) & Opacity */}
        <section className="rounded-2xl border border-white/[0.08] bg-black/30 p-4 space-y-3">
          <div className="flex items-center gap-2 text-xs font-semibold text-[var(--accent-primary-soft)]">
            <Sliders className="h-4 w-4" />
            {t("broadcast.colorCorrection")}
          </div>
          <div className="grid grid-cols-2 gap-3.5 text-xs">
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Opacity</span>
                <span className="font-mono-tabular text-white">{Math.round(f.opacity * 100)}%</span>
              </div>
              <LiquidSlider
                size="sm"
                min={0.05}
                max={1}
                step={0.01}
                value={f.opacity}
                onChange={(opacity) => patch({ opacity })}
              />
            </div>
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Brightness</span>
                <span className="font-mono-tabular text-white">
                  {f.colorCorrection.brightness.toFixed(2)}
                </span>
              </div>
              <LiquidSlider
                size="sm"
                min={-0.4}
                max={0.4}
                step={0.02}
                value={f.colorCorrection.brightness}
                onChange={(brightness) =>
                  patch({ colorCorrection: { ...f.colorCorrection, brightness } })
                }
              />
            </div>
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Contrast</span>
                <span className="font-mono-tabular text-white">
                  {f.colorCorrection.contrast.toFixed(2)}
                </span>
              </div>
              <LiquidSlider
                size="sm"
                min={0.5}
                max={1.8}
                step={0.02}
                value={f.colorCorrection.contrast}
                onChange={(contrast) =>
                  patch({ colorCorrection: { ...f.colorCorrection, contrast } })
                }
              />
            </div>
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Saturation</span>
                <span className="font-mono-tabular text-white">
                  {f.colorCorrection.saturation.toFixed(2)}
                </span>
              </div>
              <LiquidSlider
                size="sm"
                min={0}
                max={2}
                step={0.02}
                value={f.colorCorrection.saturation}
                onChange={(saturation) =>
                  patch({ colorCorrection: { ...f.colorCorrection, saturation } })
                }
              />
            </div>
            <div className="space-y-1 col-span-2">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Gamma</span>
                <span className="font-mono-tabular text-white">
                  {(f.colorCorrection.gamma ?? 1).toFixed(2)}
                </span>
              </div>
              <LiquidSlider
                size="sm"
                min={0.4}
                max={2.2}
                step={0.02}
                value={f.colorCorrection.gamma ?? 1}
                onChange={(gamma) =>
                  patch({ colorCorrection: { ...f.colorCorrection, gamma } })
                }
              />
            </div>
          </div>
        </section>

        <div className="flex justify-between pt-1">
          <GlassButton
            size="sm"
            variant="ghost"
            onClick={() => {
              onChange({
                opacity: 1,
                cornerRadius: 0,
                borderWidth: 0,
                borderColor: "#D4455D",
                chromaKey: {
                  enabled: false,
                  keyColor: "#00FF00",
                  similarity: 0.28,
                  smoothness: 0.12,
                  spillReduction: 0.35,
                },
                colorCorrection: { brightness: 0, contrast: 1, saturation: 1, gamma: 1 },
              });
              onTransformChange?.({ ...source.transform, rotationDeg: 0 });
            }}
          >
            Reset Defaults
          </GlassButton>
          <GlassButton variant="primary" size="sm" onClick={onClose}>
            {t("common.done")}
          </GlassButton>
        </div>
      </div>
    </div>
  );
}
