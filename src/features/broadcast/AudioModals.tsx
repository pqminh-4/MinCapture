import { useState } from "react";
import { X, Wand2, ShieldAlert, Gauge, Activity, Trash2, Mic, Volume2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { GlassButton } from "../../components/obsidian/GlassPrimitives";
import {
  LiquidSegmented,
  LiquidSelect,
  LiquidSlider,
  LiquidToggle,
} from "../../components/obsidian/LiquidControls";
import type {
  AudioChannelConfig,
  AudioDspConfig,
  BroadcastDeviceInventory,
} from "../../lib/broadcast-types";

export function AddAudioChannelModal({
  devices,
  existingCount,
  onAdd,
  onClose,
}: {
  devices: BroadcastDeviceInventory | null;
  existingCount: number;
  onAdd: (channel: AudioChannelConfig) => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const [kind, setKind] = useState<"mic_input" | "desktop_loopback">("mic_input");
  const [deviceName, setDeviceName] = useState<string>(
    devices?.audioInputs[0] ?? ""
  );
  const [name, setName] = useState("");
  const [enableAiDsp, setEnableAiDsp] = useState(true);

  const devList =
    kind === "desktop_loopback"
      ? devices?.audioOutputs ?? []
      : devices?.audioInputs ?? [];

  const handleKindSwitch = (nextKind: "mic_input" | "desktop_loopback") => {
    setKind(nextKind);
    const list =
      nextKind === "desktop_loopback"
        ? devices?.audioOutputs ?? []
        : devices?.audioInputs ?? [];
    setDeviceName(list[0] ?? "");
    setEnableAiDsp(nextKind === "mic_input");
  };

  const handleSubmit = () => {
    const defaultName =
      kind === "desktop_loopback"
        ? `Desktop Audio ${existingCount + 1}`
        : deviceName
          ? deviceName.slice(0, 26)
          : `Mic ${existingCount + 1}`;
    onAdd({
      id: crypto.randomUUID(),
      name: name.trim() || defaultName,
      kind,
      deviceName: deviceName || null,
      gainDb: 0,
      muted: false,
      mono: kind === "mic_input",
      syncOffsetMs: 0,
      tracks:
        kind === "desktop_loopback"
          ? [true, true, false, false]
          : [true, false, true, false],
      dsp: {
        rnnoiseEnabled: enableAiDsp && kind === "mic_input",
        noiseGateEnabled: enableAiDsp && kind === "mic_input",
        gateCloseDb: -48,
        gateOpenDb: -40,
        gateAttackMs: 20,
        gateHoldMs: 180,
        gateReleaseMs: 140,
        compressorEnabled: enableAiDsp && kind === "mic_input",
        compThresholdDb: -18,
        compRatio: 4,
        compAttackMs: 6,
        compReleaseMs: 60,
        compMakeupDb: 3,
        limiterEnabled: true,
        limiterCeilingDb: -1,
      },
    });
    onClose();
  };

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 backdrop-blur-md p-6"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="obsidian-elevated w-full max-w-md rounded-2xl p-5 space-y-4"
      >
        <div className="flex items-center justify-between border-b border-white/[0.08] pb-3">
          <h3 className="text-sm font-semibold text-white">
            {t("broadcast.addAudio")}
          </h3>
          <button
            onClick={onClose}
            className="rounded-lg p-1 text-[var(--text-muted)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <LiquidSegmented
          fullWidth
          size="md"
          value={kind}
          onChange={handleKindSwitch}
          options={[
            {
              value: "mic_input",
              label: t("broadcast.micInput"),
              icon: <Mic className="h-3.5 w-3.5 text-[var(--accent-primary-soft)]" />,
            },
            {
              value: "desktop_loopback",
              label: t("broadcast.desktopAudio"),
              icon: <Volume2 className="h-3.5 w-3.5 text-sky-300" />,
            },
          ]}
        />

        <label className="block space-y-1.5 text-xs">
          <span className="text-[var(--text-secondary)]">Channel Name</span>
          <input
            type="text"
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder={kind === "mic_input" ? "Mic / Headset..." : "Desktop Audio..."}
            className="liquid-input w-full rounded-xl px-3 py-2 text-xs"
          />
        </label>

        <div className="space-y-1.5 text-xs">
          <span className="block text-[var(--text-secondary)]">WASAPI Device</span>
          <LiquidSelect
            value={deviceName}
            onChange={setDeviceName}
            options={[
              { value: "", label: "System Default" },
              ...devList.map((d) => ({ value: d, label: d })),
            ]}
            className="w-full"
          />
        </div>

        {kind === "mic_input" && (
          <div className="flex items-center justify-between rounded-xl border border-white/[0.08] bg-black/30 px-3.5 py-2.5 text-xs text-white/90">
            <span>AI Noise Suppression (RNNoise + Gate + Comp)</span>
            <LiquidToggle size="sm" checked={enableAiDsp} onChange={setEnableAiDsp} />
          </div>
        )}

        <div className="flex justify-end gap-2 border-t border-white/[0.08] pt-3">
          <GlassButton variant="ghost" size="sm" onClick={onClose}>
            {t("overlay.cancel")}
          </GlassButton>
          <GlassButton variant="primary" size="sm" onClick={handleSubmit}>
            {t("broadcast.addAudio")}
          </GlassButton>
        </div>
      </div>
    </div>
  );
}

export function AudioFiltersModal({
  channel,
  onChange,
  onClose,
}: {
  channel: AudioChannelConfig;
  onChange: (dsp: AudioDspConfig) => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const d = channel.dsp;
  const patch = (next: Partial<AudioDspConfig>) => onChange({ ...d, ...next });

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
              {t("broadcast.audioFilters")} — {channel.name}
            </h3>
            <p className="text-[11px] text-[var(--text-secondary)]">
              48 kHz Real-Time Rust DSP Chain
            </p>
          </div>
          <button
            onClick={onClose}
            className="rounded-lg p-1 text-[var(--text-muted)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* 1. AI RNNoise */}
        <div className="flex items-center justify-between rounded-2xl border border-white/[0.08] bg-black/30 px-4 py-3">
          <div className="flex items-center gap-2.5">
            <Wand2 className="h-4 w-4 text-[var(--accent-primary-soft)]" />
            <div>
              <div className="text-xs font-semibold text-white">
                AI Noise Suppression (RNNoise / nnnoiseless)
              </div>
              <div className="text-[11px] text-[var(--text-secondary)]">
                {t("broadcast.rnnoiseDesc")}
              </div>
            </div>
          </div>
          <LiquidToggle
            size="sm"
            checked={d.rnnoiseEnabled}
            onChange={(rnnoiseEnabled) => patch({ rnnoiseEnabled })}
          />
        </div>

        {/* 2. Noise Gate */}
        <div className="rounded-2xl border border-white/[0.08] bg-black/30 p-4 space-y-3">
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-2 text-xs font-semibold text-[var(--accent-titanium)]">
              <ShieldAlert className="h-4 w-4" />
              Noise Gate
            </span>
            <LiquidToggle
              size="sm"
              checked={d.noiseGateEnabled}
              onChange={(noiseGateEnabled) => patch({ noiseGateEnabled })}
            />
          </div>
          <div className="grid grid-cols-2 gap-3.5 text-xs">
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Close Threshold</span>
                <span className="font-mono-tabular text-white">{d.gateCloseDb} dB</span>
              </div>
              <LiquidSlider
                size="sm"
                min={-70}
                max={-20}
                value={d.gateCloseDb}
                onChange={(gateCloseDb) => patch({ gateCloseDb })}
              />
            </div>
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Open Threshold</span>
                <span className="font-mono-tabular text-white">{d.gateOpenDb} dB</span>
              </div>
              <LiquidSlider
                size="sm"
                min={-65}
                max={-15}
                value={d.gateOpenDb}
                onChange={(gateOpenDb) => patch({ gateOpenDb })}
              />
            </div>
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Hold Time</span>
                <span className="font-mono-tabular text-white">{d.gateHoldMs} ms</span>
              </div>
              <LiquidSlider
                size="sm"
                min={20}
                max={600}
                step={10}
                value={d.gateHoldMs}
                onChange={(gateHoldMs) => patch({ gateHoldMs })}
              />
            </div>
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Release</span>
                <span className="font-mono-tabular text-white">{d.gateReleaseMs} ms</span>
              </div>
              <LiquidSlider
                size="sm"
                min={20}
                max={500}
                step={10}
                value={d.gateReleaseMs}
                onChange={(gateReleaseMs) => patch({ gateReleaseMs })}
              />
            </div>
          </div>
        </div>

        {/* 3. Compressor */}
        <div className="rounded-2xl border border-white/[0.08] bg-black/30 p-4 space-y-3">
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-2 text-xs font-semibold text-sky-300">
              <Gauge className="h-4 w-4" />
              Compressor
            </span>
            <LiquidToggle
              size="sm"
              checked={d.compressorEnabled}
              onChange={(compressorEnabled) => patch({ compressorEnabled })}
            />
          </div>
          <div className="grid grid-cols-3 gap-3.5 text-xs">
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Threshold</span>
                <span className="font-mono-tabular text-white">{d.compThresholdDb} dB</span>
              </div>
              <LiquidSlider
                size="sm"
                tone="sapphire"
                min={-40}
                max={-4}
                value={d.compThresholdDb}
                onChange={(compThresholdDb) => patch({ compThresholdDb })}
              />
            </div>
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Ratio</span>
                <span className="font-mono-tabular text-white">{d.compRatio}:1</span>
              </div>
              <LiquidSlider
                size="sm"
                tone="sapphire"
                min={1.5}
                max={12}
                step={0.5}
                value={d.compRatio}
                onChange={(compRatio) => patch({ compRatio })}
              />
            </div>
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Makeup</span>
                <span className="font-mono-tabular text-white">+{d.compMakeupDb} dB</span>
              </div>
              <LiquidSlider
                size="sm"
                tone="sapphire"
                min={0}
                max={14}
                step={0.5}
                value={d.compMakeupDb}
                onChange={(compMakeupDb) => patch({ compMakeupDb })}
              />
            </div>
          </div>
          <div className="grid grid-cols-2 gap-3.5 text-xs">
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Attack</span>
                <span className="font-mono-tabular text-white">{d.compAttackMs} ms</span>
              </div>
              <LiquidSlider
                size="sm"
                tone="sapphire"
                min={1}
                max={80}
                step={1}
                value={d.compAttackMs}
                onChange={(compAttackMs) => patch({ compAttackMs })}
              />
            </div>
            <div className="space-y-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-[var(--text-secondary)]">Release</span>
                <span className="font-mono-tabular text-white">{d.compReleaseMs} ms</span>
              </div>
              <LiquidSlider
                size="sm"
                tone="sapphire"
                min={20}
                max={400}
                step={5}
                value={d.compReleaseMs}
                onChange={(compReleaseMs) => patch({ compReleaseMs })}
              />
            </div>
          </div>
        </div>

        {/* 4. Brickwall Envelope Limiter with adjustable ceiling */}
        <div className="rounded-2xl border border-white/[0.08] bg-black/30 p-4 space-y-3">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2.5">
              <Activity className="h-4 w-4 text-rose-300" />
              <div className="text-xs font-semibold text-white">
                Envelope Limiter ({d.limiterCeilingDb.toFixed(1)} dB ceiling)
              </div>
            </div>
            <LiquidToggle
              size="sm"
              tone="rose"
              checked={d.limiterEnabled}
              onChange={(limiterEnabled) => patch({ limiterEnabled })}
            />
          </div>
          <div className="space-y-1">
            <div className="flex justify-between text-[11px]">
              <span className="text-[var(--text-secondary)]">Ceiling</span>
              <span className="font-mono-tabular text-white">
                {d.limiterCeilingDb.toFixed(1)} dB
              </span>
            </div>
            <LiquidSlider
              size="sm"
              tone="rose"
              min={-12}
              max={0}
              step={0.5}
              value={d.limiterCeilingDb}
              onChange={(limiterCeilingDb) => patch({ limiterCeilingDb })}
            />
          </div>
        </div>

        <div className="flex justify-end">
          <GlassButton variant="primary" size="sm" onClick={onClose}>
            {t("common.done")}
          </GlassButton>
        </div>
      </div>
    </div>
  );
}

export function AdvancedAudioModal({
  channels,
  devices,
  onUpdateChannel,
  onDeleteChannel,
  onClose,
}: {
  channels: AudioChannelConfig[];
  devices: BroadcastDeviceInventory | null;
  onUpdateChannel: (id: string, partial: Partial<AudioChannelConfig>) => void;
  onDeleteChannel: (id: string) => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();

  const clampNum = (raw: string, min: number, max: number, fallback: number) => {
    const n = Number(raw);
    if (!Number.isFinite(n)) return fallback;
    return Math.max(min, Math.min(max, n));
  };

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 backdrop-blur-md p-6"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="obsidian-elevated w-full max-w-4xl max-h-[85vh] overflow-auto rounded-2xl p-5 space-y-4"
      >
        <div className="flex items-center justify-between border-b border-white/[0.08] pb-3">
          <div>
            <h3 className="text-sm font-semibold text-white">
              {t("broadcast.advancedAudio")}
            </h3>
            <p className="text-[11px] text-[var(--text-secondary)]">
              Track 1 = Master Mix / Stream • Track 2–4 = Isolated Recording Tracks for DaVinci Resolve / Premiere
            </p>
          </div>
          <button
            onClick={onClose}
            className="rounded-lg p-1 text-[var(--text-muted)] hover:bg-[var(--obsidian-hover)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <table className="w-full text-left text-xs">
          <thead>
            <tr className="border-b border-white/10 text-[11px] text-[var(--text-muted)]">
              <th className="pb-2 pr-3">Channel</th>
              <th className="pb-2 pr-3">WASAPI Device</th>
              <th className="pb-2 pr-3">Gain (dB)</th>
              <th className="pb-2 pr-3 text-center">Mono</th>
              <th className="pb-2 pr-3">Sync (ms)</th>
              <th className="pb-2 pr-3 text-center">Tracks 1–4</th>
              <th className="pb-2 text-right">Action</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-white/[0.06]">
            {channels.map((ch) => {
              const devList =
                ch.kind === "desktop_loopback"
                  ? devices?.audioOutputs ?? []
                  : devices?.audioInputs ?? [];
              return (
                <tr key={ch.id} className="align-middle">
                  <td className="py-2.5 pr-3">
                    <input
                      type="text"
                      value={ch.name}
                      onChange={(e) =>
                        onUpdateChannel(ch.id, { name: e.target.value })
                      }
                      className="liquid-input w-36 rounded-lg px-2 py-1 text-[11px] font-medium"
                    />
                  </td>
                  <td className="py-2.5 pr-3">
                    <LiquidSelect
                      size="sm"
                      value={ch.deviceName ?? ""}
                      onChange={(val) =>
                        onUpdateChannel(ch.id, { deviceName: val || null })
                      }
                      options={[
                        { value: "", label: "System Default" },
                        ...devList.map((d) => ({ value: d, label: d })),
                      ]}
                      className="w-48"
                    />
                  </td>
                  <td className="py-2.5 pr-3">
                    <input
                      type="number"
                      min={-60}
                      max={20}
                      step={1}
                      value={Math.round(ch.gainDb)}
                      onChange={(e) =>
                        onUpdateChannel(ch.id, {
                          gainDb: clampNum(e.target.value, -60, 20, 0),
                        })
                      }
                      className="liquid-input font-mono-tabular w-16 rounded-lg px-2 py-1 text-[11px]"
                    />
                  </td>
                  <td className="py-2.5 pr-3 text-center">
                    <div className="flex justify-center">
                      <LiquidToggle
                        size="sm"
                        checked={ch.mono}
                        onChange={(mono) => onUpdateChannel(ch.id, { mono })}
                      />
                    </div>
                  </td>
                  <td className="py-2.5 pr-3">
                    <input
                      type="number"
                      min={-500}
                      max={500}
                      step={10}
                      value={ch.syncOffsetMs}
                      onChange={(e) =>
                        onUpdateChannel(ch.id, {
                          syncOffsetMs: Math.round(clampNum(e.target.value, -500, 500, 0)),
                        })
                      }
                      className="liquid-input font-mono-tabular w-20 rounded-lg px-2 py-1 text-[11px]"
                    />
                  </td>
                  <td className="py-2.5 pr-3">
                    <div className="flex items-center justify-center gap-1">
                      {[0, 1, 2, 3].map((idx) => {
                        const active = ch.tracks[idx];
                        return (
                          <button
                            key={idx}
                            type="button"
                            onClick={() => {
                              const next: [boolean, boolean, boolean, boolean] = [
                                ...ch.tracks,
                              ];
                              next[idx] = !active;
                              onUpdateChannel(ch.id, { tracks: next });
                            }}
                            className={`font-mono-tabular flex h-6 w-6 items-center justify-center rounded-lg border text-[11px] font-semibold transition cursor-pointer ${
                              active
                                ? "border-[var(--accent-primary)]/50 bg-[var(--accent-primary-bg)] text-[var(--accent-primary-soft)]"
                                : "border-white/10 bg-black/35 text-[var(--text-muted)] hover:text-white"
                            }`}
                          >
                            {idx + 1}
                          </button>
                        );
                      })}
                    </div>
                  </td>
                  <td className="py-2.5 text-right">
                    <button
                      onClick={() => onDeleteChannel(ch.id)}
                      title={t("broadcast.deleteAudio")}
                      className="rounded-lg p-1.5 text-rose-300/80 hover:bg-rose-500/20 hover:text-rose-200 cursor-pointer"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>

        <div className="flex justify-end pt-2">
          <GlassButton variant="primary" size="sm" onClick={onClose}>
            {t("common.done")}
          </GlassButton>
        </div>
      </div>
    </div>
  );
}
