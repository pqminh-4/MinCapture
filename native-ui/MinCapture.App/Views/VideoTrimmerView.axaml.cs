using System.Diagnostics;
using System.Text.Json;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Interactivity;
using Avalonia.Media.Imaging;
using Avalonia.Threading;
using MinCapture.App.Models;
using MinCapture.App.Services;

namespace MinCapture.App.Views;

public partial class VideoTrimmerView : UserControl
{
    private NativeCoreBridge? _bridge;
    private CaptureRecord? _record;
    private Bitmap? _posterBmp;
    private double _totalDurationSec = 10.0;
    private bool _exporting;

    public event Action? BackToLibraryRequested;
    public event Action<string>? StatusMessage;

    public VideoTrimmerView()
    {
        InitializeComponent();
    }

    public void AttachBridge(NativeCoreBridge bridge) => _bridge = bridge;

    public void LoadVideo(CaptureRecord record)
    {
        _record = record;
        _posterBmp?.Dispose();
        _posterBmp = null;

        VideoTitleText.Text = record.Title;
        VideoMetaText.Text = record.DisplayMeta;
        VideoPathText.Text = record.FilePath;

        if (!string.IsNullOrWhiteSpace(record.ThumbPath) && File.Exists(record.ThumbPath))
        {
            try
            {
                using var fs = File.OpenRead(record.ThumbPath);
                _posterBmp = new Bitmap(fs);
                PosterImage.Source = _posterBmp;
                PosterPlaceholder.IsVisible = false;
            }
            catch
            {
                PosterImage.Source = null;
                PosterPlaceholder.IsVisible = true;
            }
        }
        else
        {
            PosterImage.Source = null;
            PosterPlaceholder.IsVisible = true;
        }

        _totalDurationSec = Math.Max(1.0, (record.DurationMs ?? 10000) / 1000.0);
        StartSlider.Maximum = Math.Max(0.5, _totalDurationSec - 0.2);
        EndSlider.Maximum = _totalDurationSec;
        StartSlider.Value = 0;
        EndSlider.Value = _totalDurationSec;
        UpdateTimeLabels();
    }

    public void HandleExportProgress(string json)
    {
        try
        {
            var ev = JsonSerializer.Deserialize<ExportProgressEvent>(json, NativeCoreBridge.JsonOpts);
            if (ev is null) return;
            if (!string.IsNullOrEmpty(ev.CaptureId) && _record is not null && ev.CaptureId != _record.Id) return;

            Dispatcher.UIThread.Post(() =>
            {
                ExportProgressBar.IsVisible = ev.Stage is "encoding" or "palette" or "exporting";
                ExportProgressBar.Value = ev.Percent;
                ExportStatusText.IsVisible = true;
                ExportStatusText.Text = $"{ev.Message} ({ev.Percent:F0}%)";
            });
        }
        catch { }
    }

    private void UpdateTimeLabels()
    {
        if (StartSlider is null || EndSlider is null) return;
        if (StartSlider.Value >= EndSlider.Value - 0.2)
            EndSlider.Value = Math.Min(_totalDurationSec, StartSlider.Value + 0.2);

        StartTimeText.Text = FormatSec(StartSlider.Value);
        EndTimeText.Text = FormatSec(EndSlider.Value);
        ClipDurationText.Text = $"Độ dài đoạn xuất: {Math.Max(0.2, EndSlider.Value - StartSlider.Value):F1} giây";
    }

    private static string FormatSec(double sec)
    {
        var ts = TimeSpan.FromSeconds(Math.Max(0, sec));
        return $"{(int)ts.TotalMinutes:D2}:{ts.Seconds:D2}.{ts.Milliseconds / 100}";
    }

    private void OnRangeChanged(object? sender, RangeBaseValueChangedEventArgs e) => UpdateTimeLabels();

    private void OnFormatChanged(object? sender, SelectionChangedEventArgs e)
    {
        if (FormatCombo is null || GifFpsPanel is null || GifWidthPanel is null) return;
        var fmt = (FormatCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "mp4";
        bool isAnim = fmt is "gif" or "webp";
        GifFpsPanel.IsVisible = isAnim;
        GifWidthPanel.IsVisible = isAnim;
    }

    private async void OnExportClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null || _record is null || _exporting) return;
        _exporting = true;
        ExportBtn.IsEnabled = false;
        CancelExportBtn.IsVisible = true;
        ExportProgressBar.IsVisible = true;
        ExportProgressBar.Value = 5;
        ExportStatusText.IsVisible = true;
        ExportStatusText.Text = "Đang khởi chạy FFmpeg xuất tệp...";

        var fmt = (FormatCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "mp4";
        uint gifFps = uint.TryParse((GifFpsCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString(), out var f) ? f : 15;
        uint gifWidth = uint.TryParse((GifWidthCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString(), out var w) ? w : 720;

        try
        {
            var created = await _bridge.InvokeAsync<CaptureRecord>("export_trimmed_video", new
            {
                captureId = _record.Id,
                startSec = StartSlider.Value,
                endSec = EndSlider.Value,
                format = fmt,
                gifFps,
                gifWidth
            });
            ExportProgressBar.Value = 100;
            ExportStatusText.Text = $"✓ Xuất thành công: {created.Title} ({CaptureRecord.FormatBytes(created.FileSizeBytes)})";
            StatusMessage?.Invoke($"Đã xuất {fmt.ToUpperInvariant()}: {created.Title}");
        }
        catch (Exception ex)
        {
            ExportStatusText.Text = $"Lỗi xuất video: {ex.Message}";
            StatusMessage?.Invoke($"Lỗi xuất video: {ex.Message}");
        }
        finally
        {
            _exporting = false;
            ExportBtn.IsEnabled = true;
            CancelExportBtn.IsVisible = false;
            ExportProgressBar.IsVisible = false;
        }
    }

    private async void OnCancelExportClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        try { await _bridge.InvokeVoidAsync("cancel_video_export"); }
        catch { }
    }

    private void OnOpenExternalClick(object? sender, RoutedEventArgs e)
    {
        if (_record is null || !File.Exists(_record.FilePath)) return;
        try
        {
            Process.Start(new ProcessStartInfo { FileName = _record.FilePath, UseShellExecute = true });
        }
        catch (Exception ex) { StatusMessage?.Invoke(ex.Message); }
    }

    private async void OnRevealFolderClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null || _record is null) return;
        try { await _bridge.InvokeVoidAsync("reveal_in_explorer", new { path = _record.FilePath }); }
        catch (Exception ex) { StatusMessage?.Invoke(ex.Message); }
    }

    private void OnBackClick(object? sender, RoutedEventArgs e) => BackToLibraryRequested?.Invoke();

    protected override void OnDetachedFromVisualTree(Avalonia.VisualTreeAttachmentEventArgs e)
    {
        base.OnDetachedFromVisualTree(e);
        _posterBmp?.Dispose();
        _posterBmp = null;
    }
}
