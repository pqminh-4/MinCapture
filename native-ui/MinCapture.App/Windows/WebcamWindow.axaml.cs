using Avalonia;
using Avalonia.Controls;
using Avalonia.Interactivity;
using Avalonia.Media;
using Avalonia.Media.Imaging;
using Avalonia.Platform;
using Avalonia.Threading;
using MinCapture.App.Services;

namespace MinCapture.App.Windows;

/// <summary>
/// Draggable Picture-in-Picture webcam bubble for Quick Screen Recorder.
/// Supports Circle / Squircle / Rounded shapes, horizontal mirror, scroll-to-resize,
/// and zero-JPEG raw RGBA frame transfer from `mincapture-core`.
/// </summary>
public partial class WebcamWindow : Window
{
    private readonly NativeCoreBridge _bridge;
    private readonly DispatcherTimer _timer;
    private WriteableBitmap? _bmp;
    private uint _bmpW;
    private uint _bmpH;
    private ulong _lastSeq;
    private string _shape;
    private bool _mirror = true;

    public WebcamWindow(NativeCoreBridge bridge, string shape = "circle")
    {
        _bridge = bridge;
        _shape = shape;
        InitializeComponent();
        ApplyShapeAndMirror();

        _timer = new DispatcherTimer(TimeSpan.FromMilliseconds(33), DispatcherPriority.Render, OnTick);

        Opened += async (_, _) =>
        {
            PositionBottomRight();
            try
            {
                await _bridge.InvokeVoidAsync("start_webcam_pip");
                _timer.Start();
            }
            catch (Exception ex)
            {
                Dispatcher.UIThread.Post(() => StatusText.Text = ex.Message);
            }
        };

        PointerPressed += (_, e) =>
        {
            if (e.GetCurrentPoint(this).Properties.IsLeftButtonPressed)
                BeginMoveDrag(e);
        };

        PointerWheelChanged += (_, e) =>
        {
            var factor = e.Delta.Y > 0 ? 1.08 : 0.92;
            var size = Math.Clamp(Width * factor, 140, 420);
            Width = size;
            Height = _shape == "rounded" ? Math.Round(size * 9.0 / 16.0) : size;
            ApplyShapeAndMirror();
        };
    }

    private void PositionBottomRight()
    {
        var scale = RenderScaling > 0 ? RenderScaling : 1.0;
        int sw = Win32Native.GetSystemMetrics(Win32Native.SM_CXSCREEN);
        int sh = Win32Native.GetSystemMetrics(Win32Native.SM_CYSCREEN);
        int pw = (int)Math.Round(Width * scale);
        int ph = (int)Math.Round(Height * scale);
        Position = new PixelPoint(Math.Max(16, sw - pw - (int)(32 * scale)), Math.Max(16, sh - ph - (int)(120 * scale)));
    }

    private void ApplyShapeAndMirror()
    {
        if (_shape == "rounded")
        {
            Height = Math.Round(Width * 9.0 / 16.0);
            FrameBorder.CornerRadius = new CornerRadius(18);
        }
        else if (_shape == "squircle")
        {
            Height = Width;
            FrameBorder.CornerRadius = new CornerRadius(Math.Round(Width * 0.28));
        }
        else
        {
            Height = Width;
            FrameBorder.CornerRadius = new CornerRadius(Math.Round(Width * 0.5));
        }
        WebcamImage.RenderTransform = _mirror ? new ScaleTransform(-1, 1) : null;
        WebcamImage.RenderTransformOrigin = RelativePoint.Center;
    }

    private void OnTick(object? sender, EventArgs e)
    {
        if (_bmp is null)
        {
            var probe = _bridge.CopyWebcamFrame(_lastSeq, nint.Zero, 0, out _, out var w, out var h);
            if (probe == -2 || w == 0 || h == 0) return;
            AllocateBitmap(w, h);
        }
        if (_bmp is null) return;

        int res;
        ulong newSeq;
        uint rw, rh;
        using (var fb = _bmp.Lock())
        {
            res = _bridge.CopyWebcamFrame(_lastSeq, fb.Address, (nuint)(_bmpW * _bmpH * 4), out newSeq, out rw, out rh);
        }
        if (res == -1 && rw > 0 && rh > 0)
        {
            AllocateBitmap(rw, rh);
            using var fb2 = _bmp!.Lock();
            res = _bridge.CopyWebcamFrame(_lastSeq, fb2.Address, (nuint)(_bmpW * _bmpH * 4), out newSeq, out _, out _);
        }

        if (res == 1)
        {
            _lastSeq = newSeq;
            StatusText.IsVisible = false;
            WebcamImage.Source = _bmp;
            WebcamImage.InvalidateVisual();
        }
    }

    private void AllocateBitmap(uint w, uint h)
    {
        _bmp?.Dispose();
        _bmpW = w;
        _bmpH = h;
        _bmp = new WriteableBitmap(
            new PixelSize((int)w, (int)h),
            new Vector(96, 96),
            PixelFormat.Rgba8888,
            AlphaFormat.Opaque);
        WebcamImage.Source = _bmp;
    }

    private void OnCycleShapeClick(object? sender, RoutedEventArgs e)
    {
        _shape = _shape switch
        {
            "circle" => "squircle",
            "squircle" => "rounded",
            _ => "circle"
        };
        ApplyShapeAndMirror();
    }

    private void OnToggleMirrorClick(object? sender, RoutedEventArgs e)
    {
        _mirror = !_mirror;
        ApplyShapeAndMirror();
    }

    private void OnCloseClick(object? sender, RoutedEventArgs e) => Close();

    protected override void OnClosed(EventArgs e)
    {
        base.OnClosed(e);
        _timer.Stop();
        _ = _bridge.InvokeVoidAsync("stop_webcam_pip");
        _bmp?.Dispose();
        _bmp = null;
    }
}
