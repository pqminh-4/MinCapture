using System.Text.Json;
using System.Text.Json.Serialization;

namespace MinCapture.App.Models;

public sealed class FfiEnvelope<T>
{
    [JsonPropertyName("ok")]
    public bool Ok { get; set; }

    [JsonPropertyName("data")]
    public T? Data { get; set; }

    [JsonPropertyName("error")]
    public string? Error { get; set; }
}

public sealed class HotkeyConfig
{
    public string CaptureRegion { get; set; } = "Ctrl+Shift+A";
    public string CaptureFullscreen { get; set; } = "Ctrl+Shift+F";
    public string CaptureOcr { get; set; } = "Ctrl+Shift+O";
    public string CaptureScroll { get; set; } = "Ctrl+Shift+S";
    public string CaptureColor { get; set; } = "Ctrl+Shift+C";
    public string RecordToggle { get; set; } = "Ctrl+Shift+R";
    public string PinLast { get; set; } = "Ctrl+Shift+P";
}

public sealed class RecorderSettings
{
    public uint Fps { get; set; } = 60;
    public string Encoder { get; set; } = "auto";
    public uint QualityCq { get; set; } = 20;
    public string Format { get; set; } = "mp4";
    public bool CaptureSystemAudio { get; set; } = true;
    public bool CaptureMicrophone { get; set; } = true;
    public string? MicDevice { get; set; }
    public bool ShowWebcam { get; set; }
    public string WebcamShape { get; set; } = "circle";
    public bool ShowClickEffects { get; set; } = true;
    public bool ShowKeystrokes { get; set; }
    public bool HideHudFromCapture { get; set; } = true;
}

public sealed class OcrSettings
{
    public string Engine { get; set; } = "ppocr-onnx";
    public string Language { get; set; } = "vi-en";
    public bool AutoCopy { get; set; } = true;
    public bool AutoIndexCaptures { get; set; } = true;
    public bool PreserveCodeIndent { get; set; } = true;
}

public sealed class AppSettings
{
    public string Language { get; set; } = "vi";
    public string SaveDir { get; set; } = "";
    public string FileNameTemplate { get; set; } = "MinCapture_{YYYY}-{MM}-{DD}_{HH}-{mm}-{ss}";
    public string ImageFormat { get; set; } = "png";
    public bool AutoCopyScreenshot { get; set; } = true;
    public bool OpenStudioAfterCapture { get; set; } = true;
    public byte GlassAlpha { get; set; } = 214;
    /// <summary>Reused to store native Mica theme mode: "system" | "dark" | "light" (falls back safely from legacy accent names)</summary>
    public string AccentTheme { get; set; } = "dark";
    public bool UiThemeV2Migrated { get; set; } = true;
    public bool LaunchAtStartup { get; set; }
    public bool MinimizeToTray { get; set; } = true;
    public bool AutoCheckUpdates { get; set; } = true;
    public string? SkippedUpdateVersion { get; set; }
    public uint DelaySeconds { get; set; }
    public HotkeyConfig Hotkeys { get; set; } = new();
    public RecorderSettings Recorder { get; set; } = new();
    public OcrSettings Ocr { get; set; } = new();
}

public sealed class CaptureRecord
{
    public string Id { get; set; } = "";
    public string Kind { get; set; } = "screenshot";
    public string Title { get; set; } = "";
    public string FilePath { get; set; } = "";
    public string? ThumbPath { get; set; }
    public uint Width { get; set; }
    public uint Height { get; set; }
    public ulong? DurationMs { get; set; }
    public ulong FileSizeBytes { get; set; }
    public string? SourceApp { get; set; }
    public string OcrText { get; set; } = "";
    public string? OcrBlocksJson { get; set; }
    public string Tags { get; set; } = "";
    public bool IsFavorite { get; set; }
    public string CreatedAt { get; set; } = "";

    [JsonIgnore]
    public string DisplayMeta =>
        $"{Width}×{Height} · {FormatKind} · {FormatBytes(FileSizeBytes)}";

    [JsonIgnore]
    public string FormatKind => Kind switch
    {
        "recording" => "MP4",
        "gif" => "GIF",
        "scroll" => "SCROLL",
        _ => System.IO.Path.GetExtension(FilePath).TrimStart('.').ToUpperInvariant() is { Length: > 0 } ext ? ext : "PNG"
    };

    [JsonIgnore]
    public bool HasOcr => !string.IsNullOrWhiteSpace(OcrText);

    [JsonIgnore]
    public bool IsVideo =>
        Kind is "recording" or "video" ||
        System.IO.Path.GetExtension(FilePath).ToLowerInvariant() is ".mp4" or ".mkv" or ".webm" or ".mov";

    [JsonIgnore]
    public string PreviewImagePath =>
        !string.IsNullOrWhiteSpace(ThumbPath) && System.IO.File.Exists(ThumbPath)
            ? ThumbPath!
            : (IsVideo ? "" : FilePath);

    public static string FormatBytes(ulong bytes)
    {
        if (bytes < 1024) return $"{bytes} B";
        if (bytes < 1024 * 1024) return $"{bytes / 1024.0:F1} KB";
        return $"{bytes / (1024.0 * 1024.0):F1} MB";
    }
}

public sealed class LibraryStats
{
    public ulong TotalItems { get; set; }
    public ulong Screenshots { get; set; }
    public ulong Recordings { get; set; }
    public ulong OcrIndexed { get; set; }
    public ulong TotalBytes { get; set; }
}

public sealed class MonitorInfo
{
    public uint Id { get; set; }
    public string Name { get; set; } = "";
    public int X { get; set; }
    public int Y { get; set; }
    public uint Width { get; set; }
    public uint Height { get; set; }

    [JsonPropertyName("scale_factor")]
    public float ScaleFactor { get; set; } = 1f;

    [JsonPropertyName("is_primary")]
    public bool IsPrimary { get; set; }
}

public sealed class WindowRectInfo
{
    public long Hwnd { get; set; }
    public string Title { get; set; } = "";

    [JsonPropertyName("process_name")]
    public string ProcessName { get; set; } = "";

    public int X { get; set; }
    public int Y { get; set; }
    public int Width { get; set; }
    public int Height { get; set; }
}

public sealed class CaptureSessionPayload
{
    public string SessionId { get; set; } = "";
    public string Mode { get; set; } = "region";
    public int VirtualX { get; set; }
    public int VirtualY { get; set; }
    public uint Width { get; set; }
    public uint Height { get; set; }
    public List<MonitorInfo> Monitors { get; set; } = new();
    public List<WindowRectInfo> Windows { get; set; } = new();
}

public sealed class PixelColor
{
    public byte R { get; set; }
    public byte G { get; set; }
    public byte B { get; set; }
    public string Hex { get; set; } = "#000000";
    public string Rgb { get; set; } = "rgb(0, 0, 0)";
    public string Hsl { get; set; } = "hsl(0, 0%, 0%)";
    public string Oklch { get; set; } = "oklch(0% 0 0)";
}

public sealed class OcrBox
{
    public string Text { get; set; } = "";
    public float Confidence { get; set; }
    public float[] Bbox { get; set; } = [0, 0, 0, 0];

    [JsonIgnore]
    public float X => Bbox.Length > 0 ? Bbox[0] : 0;
    [JsonIgnore]
    public float Y => Bbox.Length > 1 ? Bbox[1] : 0;
    [JsonIgnore]
    public float Width => Bbox.Length > 2 ? Bbox[2] : 0;
    [JsonIgnore]
    public float Height => Bbox.Length > 3 ? Bbox[3] : 0;
}

public sealed class OcrResult
{
    public string Engine { get; set; } = "";
    public string Language { get; set; } = "";
    public string FullText { get; set; } = "";
    public List<OcrBox> Blocks { get; set; } = new();
    public ulong ElapsedMs { get; set; }
}

public sealed class OcrModelStatus
{
    public string ModelsDir { get; set; } = "";
    public bool DetReady { get; set; }
    public bool RecReady { get; set; }
    public bool DictReady { get; set; }
    public bool OnnxReady { get; set; }
    public bool WinrtAvailable { get; set; }
    public List<string> WinrtLanguages { get; set; } = new();
    public ulong TotalSizeBytes { get; set; }
}

public sealed class GpuCompositorProbe
{
    public bool Available { get; set; }
    public string AdapterName { get; set; } = "";
    public string Backend { get; set; } = "";
    public string DeviceType { get; set; } = "";
    public string Driver { get; set; } = "";
    public string DriverInfo { get; set; } = "";
    public string? Error { get; set; }
}

public sealed class SystemComponentsReport
{
    public GpuCompositorProbe Gpu { get; set; } = new();
    public bool Dx12RuntimeReady { get; set; }
    public bool FfmpegAvailable { get; set; }
    public string FfmpegVersion { get; set; } = "";
    public string FfmpegPath { get; set; } = "";
    public bool FfmpegLocalInstalled { get; set; }
    public bool DdagrabAvailable { get; set; }
    public List<string> Encoders { get; set; } = new();
    public string RecommendedEncoder { get; set; } = "libx264";
    public bool OcrReady { get; set; }
    public bool OcrDetReady { get; set; }
    public bool OcrRecReady { get; set; }
    public bool OcrDictReady { get; set; }
    public int MonitorsCount { get; set; }
    public int WebcamsCount { get; set; }
    public int AudioOutputsCount { get; set; }
    public int AudioInputsCount { get; set; }
    public bool VcamRegistered { get; set; }
    public bool VcamDllAvailable { get; set; }
    public string? VcamDllPath { get; set; }
}

public sealed class HardwareProbeResult
{
    public bool FfmpegAvailable { get; set; }
    public string FfmpegVersion { get; set; } = "";
    public bool DdagrabAvailable { get; set; }
    public List<string> Encoders { get; set; } = new();
    public string RecommendedEncoder { get; set; } = "libx264";
    public List<string> AudioOutputDevices { get; set; } = new();
    public List<string> AudioInputDevices { get; set; } = new();
}

public sealed class UpdateCheckResult
{
    public bool Available { get; set; }
    public string CurrentVersion { get; set; } = "";
    public string? LatestVersion { get; set; }
    public string? ReleaseNotes { get; set; }
    public string? PubDate { get; set; }
    public bool Skipped { get; set; }
}

public sealed class UpdateProgressEvent
{
    public string Stage { get; set; } = "";
    public ulong DownloadedBytes { get; set; }
    public ulong? TotalBytes { get; set; }
    public float Percent { get; set; }
    public string Message { get; set; } = "";
}

public sealed class ExportProgressEvent
{
    public string? CaptureId { get; set; }
    public string Stage { get; set; } = "";
    public float Percent { get; set; }
    public string Message { get; set; } = "";
}

public sealed class ScrollProgressEvent
{
    public int Frame { get; set; }
    public int MaxFrames { get; set; }
    public int TotalHeight { get; set; }
    public string Status { get; set; } = "";
}

public sealed class CaptureOcrUpdatedEvent
{
    public string CaptureId { get; set; } = "";
    public string OcrText { get; set; } = "";
    public string? OcrBlocksJson { get; set; }
}

public sealed class ComponentProgressEvent
{
    public string Component { get; set; } = "";
    public string Stage { get; set; } = "";
    public float Percent { get; set; }
    public string Message { get; set; } = "";
}

public sealed class RecordingStatePayload
{
    public string Status { get; set; } = "idle";
    public ulong ElapsedMs { get; set; }
    public uint Fps { get; set; }
    public string Encoder { get; set; } = "";
    public bool MicMuted { get; set; }
    public bool SystemMuted { get; set; }
    public int Width { get; set; }
    public int Height { get; set; }
}

public sealed class AudioLevelsEvent
{
    public float System { get; set; }
    public float Mic { get; set; }
}

public sealed class InputHudEvent
{
    public string Kind { get; set; } = ""; // "key" | "click"
    public string Label { get; set; } = "";
    public string Accent { get; set; } = "";
    public int? X { get; set; }
    public int? Y { get; set; }
    public int? VirtualX { get; set; }
    public int? VirtualY { get; set; }
    public int? VirtualWidth { get; set; }
    public int? VirtualHeight { get; set; }
}

// ── Broadcast Studio & Virtual Camera Models ────────────────────────────────

public sealed class SourceTransform
{
    public float X { get; set; }
    public float Y { get; set; }
    public float Width { get; set; } = 1920;
    public float Height { get; set; } = 1080;
    public float RotationDeg { get; set; }
    public float CropLeft { get; set; }
    public float CropTop { get; set; }
    public float CropRight { get; set; }
    public float CropBottom { get; set; }
    public bool FlipH { get; set; }
    public bool FlipV { get; set; }
}

public sealed class ChromaKeyFilter
{
    public bool Enabled { get; set; }
    public string KeyColor { get; set; } = "#00FF00";
    public float Similarity { get; set; } = 0.28f;
    public float Smoothness { get; set; } = 0.12f;
    public float SpillReduction { get; set; } = 0.35f;
}

public sealed class ColorCorrectionFilter
{
    public float Brightness { get; set; }
    public float Contrast { get; set; } = 1f;
    public float Saturation { get; set; } = 1f;
    public float Gamma { get; set; } = 1f;
}

public sealed class SourceFilters
{
    public float Opacity { get; set; } = 1f;
    public float CornerRadius { get; set; }
    public float BorderWidth { get; set; }
    public string BorderColor { get; set; } = "#60CDFF";
    public ChromaKeyFilter ChromaKey { get; set; } = new();
    public ColorCorrectionFilter ColorCorrection { get; set; } = new();
}

public sealed class SceneSource
{
    public string Id { get; set; } = "";
    public string Name { get; set; } = "";
    /// <summary>Polymorphic tagged JSON object matching Rust `SourceKind`</summary>
    public JsonElement Kind { get; set; }
    public bool Visible { get; set; } = true;
    public bool Locked { get; set; }
    public SourceTransform Transform { get; set; } = new();
    public SourceFilters Filters { get; set; } = new();

    [JsonIgnore]
    public string KindType =>
        Kind.ValueKind == JsonValueKind.Object && Kind.TryGetProperty("type", out var t)
            ? t.GetString() ?? "unknown"
            : "unknown";
}

public sealed class Scene
{
    public string Id { get; set; } = "";
    public string Name { get; set; } = "";
    public string? Hotkey { get; set; }
    public List<SceneSource> Sources { get; set; } = new();
}

public sealed class TransitionConfig
{
    public string Kind { get; set; } = "fade";
    public uint DurationMs { get; set; } = 300;
}

public sealed class AudioDspConfig
{
    public bool RnnoiseEnabled { get; set; }
    public bool NoiseGateEnabled { get; set; }
    public float GateCloseDb { get; set; } = -48f;
    public float GateOpenDb { get; set; } = -40f;
    public float GateAttackMs { get; set; } = 20f;
    public float GateHoldMs { get; set; } = 180f;
    public float GateReleaseMs { get; set; } = 140f;
    public bool CompressorEnabled { get; set; }
    public float CompThresholdDb { get; set; } = -18f;
    public float CompRatio { get; set; } = 4f;
    public float CompAttackMs { get; set; } = 6f;
    public float CompReleaseMs { get; set; } = 60f;
    public float CompMakeupDb { get; set; } = 3f;
    public bool LimiterEnabled { get; set; } = true;
    public float LimiterCeilingDb { get; set; } = -1f;
}

public sealed class AudioChannelConfig
{
    public string Id { get; set; } = "";
    public string Name { get; set; } = "";
    public string Kind { get; set; } = "desktop_loopback";
    public string? DeviceName { get; set; }
    public float GainDb { get; set; }
    public bool Muted { get; set; }
    public bool Mono { get; set; }
    public int SyncOffsetMs { get; set; }
    public bool[] Tracks { get; set; } = [true, true, false, false];
    public AudioDspConfig Dsp { get; set; } = new();
}

public sealed class RtmpConfig
{
    public string Service { get; set; } = "youtube";
    public string ServerUrl { get; set; } = "rtmp://a.rtmp.youtube.com/live2";
    public string StreamKey { get; set; } = "";
}

public sealed class VirtualCamConfig
{
    public string Target { get; set; } = "program";
    public string? SceneId { get; set; }
    public uint Fps { get; set; } = 30;
    public bool MirrorHorizontal { get; set; }
}

public sealed class BroadcastOutputProfile
{
    public string Encoder { get; set; } = "auto";
    public string RateControl { get; set; } = "vbr";
    public uint BitrateKbps { get; set; } = 12000;
    public uint CqpLevel { get; set; } = 19;
    public uint KeyintSec { get; set; } = 2;
    public string NvencPreset { get; set; } = "p4";
    public string Profile { get; set; } = "high";
    public string Container { get; set; } = "mkv";
    public bool AutoRemuxMp4 { get; set; } = true;
    public uint AudioBitrateKbps { get; set; } = 192;
    public bool[] EnabledTracks { get; set; } = [true, true, true, false];
    public uint ReplayDurationSec { get; set; } = 30;
    public string ReplayHotkey { get; set; } = "Ctrl+Shift+B";
    public RtmpConfig Rtmp { get; set; } = new();
    public VirtualCamConfig VirtualCam { get; set; } = new();
}

public sealed class BroadcastProject
{
    public string ActiveCollection { get; set; } = "Default";
    public uint CanvasWidth { get; set; } = 1920;
    public uint CanvasHeight { get; set; } = 1080;
    public uint Fps { get; set; } = 60;
    public bool StudioMode { get; set; }
    public string ProgramSceneId { get; set; } = "";
    public string PreviewSceneId { get; set; } = "";
    public TransitionConfig Transition { get; set; } = new();
    public List<Scene> Scenes { get; set; } = new();
    public List<AudioChannelConfig> AudioChannels { get; set; } = new();
    public BroadcastOutputProfile Output { get; set; } = new();
}

public sealed class BroadcastRuntimeStatus
{
    public bool PreviewActive { get; set; }
    public bool Recording { get; set; }
    public bool Paused { get; set; }
    public bool ReplayBufferActive { get; set; }
    public bool Streaming { get; set; }
    public bool VirtualCamActive { get; set; }
    public uint VirtualCamClients { get; set; }
    public float FpsActual { get; set; }
    public uint FpsTarget { get; set; } = 60;
    public float RenderTimeMs { get; set; }
    public ulong DroppedFrames { get; set; }
    public ulong TotalFrames { get; set; }
    public ulong RecordElapsedMs { get; set; }
    public ulong StreamElapsedMs { get; set; }
    public ulong OutputBytes { get; set; }
    public uint BitrateKbps { get; set; }
    public float DiskFreeGb { get; set; }
    public string ActiveEncoder { get; set; } = "";
}

public sealed class AudioMeterReading
{
    public string ChannelId { get; set; } = "";
    public float PeakLeftDb { get; set; } = -60f;
    public float PeakRightDb { get; set; } = -60f;
    public float RmsLeftDb { get; set; } = -60f;
    public float RmsRightDb { get; set; } = -60f;
    public bool Clipping { get; set; }
    public bool Muted { get; set; }
}

public sealed class WebcamInfo
{
    public uint Index { get; set; }
    public string Name { get; set; } = "";
}

public sealed class BroadcastDeviceInventory
{
    public List<MonitorInfo> Monitors { get; set; } = new();
    public List<WindowRectInfo> Windows { get; set; } = new();
    public List<WebcamInfo> Webcams { get; set; } = new();
    public List<string> AudioInputs { get; set; } = new();
    public List<string> AudioOutputs { get; set; } = new();
    public List<string> Encoders { get; set; } = new();
    public string RecommendedEncoder { get; set; } = "libx264";
}

public sealed class VirtualCamDriverStatus
{
    public bool Registered { get; set; }
    public bool DllAvailable { get; set; }
    public string? BundledDllPath { get; set; }
    public string? RegisteredDllPath { get; set; }
    public string FriendlyName { get; set; } = "MinCapture Virtual Camera";
    public string Clsid { get; set; } = "";
}
