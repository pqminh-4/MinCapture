using System.Text.Json;
using MinCapture.App.Models;
using MinCapture.App.Services;
using Xunit;

namespace MinCapture.App.Tests;

public sealed class CoreModelsContractTests
{
    [Fact]
    public void Deserializes_Rust_CaptureSessionPayload_WithSnakeCaseMonitorAnd64BitHwnd()
    {
        // Exact JSON contract emitted by mincapture-ffi `start_capture_session`
        const string rustJson = """
        {
          "sessionId": "sess-123",
          "mode": "region",
          "virtualX": -1920,
          "virtualY": 0,
          "width": 3840,
          "height": 1080,
          "monitors": [
            {
              "id": 1,
              "name": "DISPLAY1",
              "x": 0,
              "y": 0,
              "width": 1920,
              "height": 1080,
              "scale_factor": 1.25,
              "is_primary": true
            }
          ],
          "windows": [
            {
              "hwnd": 4294967399,
              "title": "Visual Studio Code",
              "process_name": "Code.exe",
              "x": 100,
              "y": 100,
              "width": 1400,
              "height": 900
            }
          ]
        }
        """;

        var payload = JsonSerializer.Deserialize<CaptureSessionPayload>(rustJson, NativeCoreBridge.JsonOpts);
        Assert.NotNull(payload);
        Assert.Equal("sess-123", payload!.SessionId);
        Assert.Single(payload.Monitors);
        Assert.Equal(1.25f, payload.Monitors[0].ScaleFactor);
        Assert.True(payload.Monitors[0].IsPrimary);

        Assert.Single(payload.Windows);
        Assert.Equal(4294967399L, payload.Windows[0].Hwnd);
        Assert.Equal("Code.exe", payload.Windows[0].ProcessName);
    }

    [Fact]
    public void Deserializes_Rust_AudioMeter_PixelColor_UpdateCheck_And_InputHud()
    {
        const string meterJson = """{"channelId":"mic-1","peakLeftDb":-12.5,"peakRightDb":-14.0,"rmsLeftDb":-18.0,"rmsRightDb":-19.5,"clipping":false,"muted":true}""";
        var meter = JsonSerializer.Deserialize<AudioMeterReading>(meterJson, NativeCoreBridge.JsonOpts);
        Assert.NotNull(meter);
        Assert.True(meter!.Muted);
        Assert.Equal(-12.5f, meter.PeakLeftDb);

        const string pixelJson = """{"r":139,"g":92,"b":246,"hex":"#8B5CF6","rgb":"rgb(139, 92, 246)","hsl":"hsl(258, 90%, 66%)","oklch":"oklch(60.6% 0.219 292.7)"}""";
        var pixel = JsonSerializer.Deserialize<PixelColor>(pixelJson, NativeCoreBridge.JsonOpts);
        Assert.NotNull(pixel);
        Assert.StartsWith("oklch(", pixel!.Oklch);

        const string updateJson = """{"available":true,"currentVersion":"0.1.0","latestVersion":"0.2.0","releaseNotes":"Fixes","pubDate":"2026-12-14","skipped":false}""";
        var upd = JsonSerializer.Deserialize<UpdateCheckResult>(updateJson, NativeCoreBridge.JsonOpts);
        Assert.NotNull(upd);
        Assert.True(upd!.Available);
        Assert.Equal("0.2.0", upd.LatestVersion);

        const string inputJson = """{"kind":"click","label":"Left Click","accent":"#38BDF8","x":500,"y":300,"virtualX":-1920,"virtualY":0,"virtualWidth":3840,"virtualHeight":1080}""";
        var input = JsonSerializer.Deserialize<InputHudEvent>(inputJson, NativeCoreBridge.JsonOpts);
        Assert.NotNull(input);
        Assert.Equal(-1920, input!.VirtualX);
        Assert.Equal(3840, input.VirtualWidth);
    }

    [Fact]
    public void CaptureRecord_NeverReturnsVideoFileAsPreviewImagePath()
    {
        var rec = new CaptureRecord
        {
            Id = "v1",
            Kind = "recording",
            FilePath = @"C:\Captures\demo.mp4",
            ThumbPath = null
        };
        Assert.True(rec.IsVideo);
        Assert.Equal("", rec.PreviewImagePath);
    }
}
