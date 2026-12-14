using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.Media.Imaging;
using Avalonia.Threading;
using MinCapture.App.Models;
using MinCapture.App.Services;

namespace MinCapture.App.Windows;

/// <summary>
/// Frameless always-on-top native Pin window (&lt; 4 MB RAM).
/// Drag anywhere to move, Scroll to resize preserving aspect ratio, Ctrl+Scroll to adjust opacity,
/// and 1-click Local OCR extraction directly from the pinned screenshot.
/// </summary>
public partial class PinWindow : Window
{
    private readonly NativeCoreBridge _bridge;
    private readonly CaptureRecord _record;
    private readonly DispatcherTimer _badgeTimer;
    private Bitmap? _bmp;
    private double _aspect = 16.0 / 9.0;

    public PinWindow(NativeCoreBridge bridge, CaptureRecord record)
    {
        _bridge = bridge;
        _record = record;
        InitializeComponent();

        _badgeTimer = new DispatcherTimer(TimeSpan.FromSeconds(1.8), DispatcherPriority.Normal, (s, _) =>
        {
            StatusBadge.IsVisible = false;
            (s as DispatcherTimer)?.Stop();
        });

        LoadImageSafely(record.FilePath);

        Opened += (_, _) =>
        {
            if (_bmp is not null)
            {
                var scale = RenderScaling > 0 ? RenderScaling : 1.0;
                double logicalW = _bmp.PixelSize.Width / scale;
                double logicalH = _bmp.PixelSize.Height / scale;
                double w = Math.Clamp(logicalW, 180, 760);
                double h = w / _aspect;
                if (h > 580)
                {
                    h = 580;
                    w = h * _aspect;
                }
                Width = Math.Max(140, w);
                Height = Math.Max(100, h);
            }
        };

        PointerPressed += (_, e) =>
        {
            if (e.GetCurrentPoint(this).Properties.IsLeftButtonPressed)
                BeginMoveDrag(e);
        };

        PointerWheelChanged += (_, e) =>
        {
            var delta = e.Delta.Y;
            if (e.KeyModifiers.HasFlag(KeyModifiers.Control))
            {
                Opacity = Math.Clamp(Opacity + (delta > 0 ? 0.08 : -0.08), 0.25, 1.0);
                ShowBadge($"Độ mờ: {Opacity * 100:F0}%");
            }
            else
            {
                var factor = delta > 0 ? 1.08 : 0.92;
                var newW = Math.Clamp(Width * factor, 140, 1400);
                var newH = newW / _aspect;
                if (newH < 90) { newH = 90; newW = newH * _aspect; }
                if (newH > 960) { newH = 960; newW = newH * _aspect; }
                Width = newW;
                Height = newH;
            }
        };

        KeyDown += (_, e) =>
        {
            if (e.Key == Key.Escape) Close();
        };
    }

    private void LoadImageSafely(string filePath)
    {
        Width = 360;
        Height = 240;
        if (string.IsNullOrWhiteSpace(filePath) || !File.Exists(filePath) || _record.IsVideo)
        {
            ShowBadge("Không thể ghim tệp video");
            return;
        }
        try
        {
            using var fs = File.OpenRead(filePath);
            _bmp = new Bitmap(fs);
            PinImage.Source = _bmp;
            _aspect = Math.Max(0.2, (double)_bmp.PixelSize.Width / Math.Max(1, _bmp.PixelSize.Height));
            Width = Math.Clamp(_bmp.PixelSize.Width, 180, 760);
            Height = Math.Clamp(Width / _aspect, 120, 560);
        }
        catch
        {
            ShowBadge("Không thể tải ảnh ghim");
        }
    }

    private void ShowBadge(string text)
    {
        Dispatcher.UIThread.Post(() =>
        {
            StatusBadgeText.Text = text;
            StatusBadge.IsVisible = true;
            _badgeTimer.Stop();
            _badgeTimer.Start();
        });
    }

    private async void OnOcrClick(object? sender, RoutedEventArgs e)
    {
        if (_record.IsVideo) return;
        OcrBtn.IsEnabled = false;
        ShowBadge("Đang quét OCR...");
        try
        {
            var res = await _bridge.InvokeAsync<OcrResult>("ocr_image_path", new { path = _record.FilePath });
            if (string.IsNullOrWhiteSpace(res.FullText))
            {
                ShowBadge("Không nhận diện được chữ");
            }
            else
            {
                await _bridge.InvokeVoidAsync("copy_text", new { text = res.FullText });
                ShowBadge($"OCR: Đã copy {res.FullText.Length} ký tự");
            }
        }
        catch (Exception ex)
        {
            ShowBadge($"Lỗi OCR: {ex.Message}");
        }
        finally
        {
            Dispatcher.UIThread.Post(() => OcrBtn.IsEnabled = true);
        }
    }

    private async void OnCopyClick(object? sender, RoutedEventArgs e)
    {
        try
        {
            await _bridge.InvokeVoidAsync("copy_image_file", new { path = _record.FilePath });
            ShowBadge("Đã copy ảnh");
        }
        catch { }
    }

    private void OnCloseClick(object? sender, RoutedEventArgs e) => Close();

    protected override void OnClosed(EventArgs e)
    {
        base.OnClosed(e);
        _badgeTimer.Stop();
        _bmp?.Dispose();
        _bmp = null;
    }
}
