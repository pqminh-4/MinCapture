using System.Text.Json;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Media;
using Avalonia.Threading;
using MinCapture.App.Models;
using MinCapture.App.Services;

namespace MinCapture.App.Windows;

/// <summary>
/// Full-virtual-desktop click-through overlay rendering animated cursor click ripples
/// and a bottom-center queue of up to 4 fading keystroke badges during screen recording.
/// </summary>
public partial class InputHudWindow : Window
{
    private sealed class ClickRipple
    {
        public double X;
        public double Y;
        public Color Color;
        public DateTime CreatedUtc;
    }

    private sealed class KeyBadge
    {
        public string Label = "";
        public DateTime CreatedUtc;
    }

    private readonly List<ClickRipple> _ripples = new();
    private readonly List<KeyBadge> _keys = new();
    private readonly DispatcherTimer _animTimer;
    private (int X, int Y, int Width, int Height) _vbounds;

    public InputHudWindow()
    {
        InitializeComponent();
        _vbounds = Win32Native.GetVirtualScreenBounds();

        Opened += (_, _) =>
        {
            var hwnd = TryGetPlatformHandle()?.Handle ?? nint.Zero;
            if (hwnd != nint.Zero)
            {
                Win32Native.SetClickThrough(hwnd, true);
                Win32Native.SetPhysicalBoundsTopmost(hwnd, _vbounds.X, _vbounds.Y, _vbounds.Width, _vbounds.Height);
            }
        };

        _animTimer = new DispatcherTimer(TimeSpan.FromMilliseconds(16), DispatcherPriority.Render, (_, _) =>
        {
            var now = DateTime.UtcNow;
            bool changed = _ripples.Count > 0 || _keys.Count > 0;
            _ripples.RemoveAll(r => (now - r.CreatedUtc).TotalMilliseconds > 520);
            _keys.RemoveAll(k => (now - k.CreatedUtc).TotalMilliseconds > 1700);
            if (changed) InvalidateVisual();
            if (_ripples.Count == 0 && _keys.Count == 0) _animTimer?.Stop();
        });
    }

    public void PushInputEvent(string json)
    {
        try
        {
            var ev = JsonSerializer.Deserialize<InputHudEvent>(json, NativeCoreBridge.JsonOpts);
            if (ev is null) return;
            Dispatcher.UIThread.Post(() =>
            {
                var now = DateTime.UtcNow;
                if (ev.Kind == "click" && ev.X.HasValue && ev.Y.HasValue)
                {
                    int vx = ev.VirtualX ?? _vbounds.X;
                    int vy = ev.VirtualY ?? _vbounds.Y;
                    int vw = Math.Max(1, ev.VirtualWidth ?? _vbounds.Width);
                    int vh = Math.Max(1, ev.VirtualHeight ?? _vbounds.Height);

                    double sx = Bounds.Width > 10 ? Bounds.Width / vw : 1.0 / Math.Max(1.0, RenderScaling);
                    double sy = Bounds.Height > 10 ? Bounds.Height / vh : 1.0 / Math.Max(1.0, RenderScaling);

                    Color col = Color.Parse("#38BDF8");
                    if (!string.IsNullOrWhiteSpace(ev.Accent))
                    {
                        try { col = Color.Parse(ev.Accent); } catch { }
                    }
                    _ripples.Add(new ClickRipple
                    {
                        X = (ev.X.Value - vx) * sx,
                        Y = (ev.Y.Value - vy) * sy,
                        Color = col,
                        CreatedUtc = now
                    });
                }
                else if (ev.Kind == "key" && !string.IsNullOrWhiteSpace(ev.Label))
                {
                    _keys.Add(new KeyBadge { Label = ev.Label, CreatedUtc = now });
                    while (_keys.Count > 4) _keys.RemoveAt(0);
                }

                if (!_animTimer.IsEnabled) _animTimer.Start();
                InvalidateVisual();
            });
        }
        catch { }
    }

    public override void Render(DrawingContext context)
    {
        base.Render(context);
        var now = DateTime.UtcNow;

        // 1. Render expanding translucent mouse click ripples
        foreach (var r in _ripples)
        {
            double t = Math.Clamp((now - r.CreatedUtc).TotalMilliseconds / 520.0, 0.0, 1.0);
            double ease = 1.0 - Math.Pow(1.0 - t, 3.0);
            double radius = 8.0 + ease * 34.0;
            byte alpha = (byte)Math.Clamp((1.0 - t) * 215, 0, 255);
            byte fillAlpha = (byte)Math.Clamp((1.0 - t) * 58, 0, 255);

            var fill = new SolidColorBrush(Color.FromArgb(fillAlpha, r.Color.R, r.Color.G, r.Color.B));
            var stroke = new Pen(new SolidColorBrush(Color.FromArgb(alpha, r.Color.R, r.Color.G, r.Color.B)), 2.5);
            context.DrawEllipse(fill, stroke, new Point(r.X, r.Y), radius, radius);
        }

        // 2. Render bottom-center fading keystroke pill queue (up to 4 recent keys)
        if (_keys.Count > 0 && Bounds.Width > 40 && Bounds.Height > 80)
        {
            var pills = new List<(FormattedText Ft, double Width, double Alpha)>(_keys.Count);
            double totalW = 0;
            foreach (var k in _keys)
            {
                double age = (now - k.CreatedUtc).TotalMilliseconds;
                double alpha = age > 1250 ? Math.Clamp(1.0 - (age - 1250) / 450.0, 0.0, 1.0) : 1.0;
                var ft = new FormattedText(
                    k.Label,
                    System.Globalization.CultureInfo.CurrentCulture,
                    FlowDirection.LeftToRight,
                    new Typeface("Cascadia Code, Consolas, Segoe UI", FontStyle.Normal, FontWeight.SemiBold),
                    15,
                    new SolidColorBrush(Color.FromArgb((byte)(alpha * 255), 255, 255, 255)));
                double pw = ft.Width + 26;
                pills.Add((ft, pw, alpha));
                totalW += pw + 8;
            }
            totalW -= 8;

            // Anchor bottom-center of primary monitor inside the virtual desktop
            int primW = Win32Native.GetSystemMetrics(Win32Native.SM_CXSCREEN);
            int primH = Win32Native.GetSystemMetrics(Win32Native.SM_CYSCREEN);
            double sx = Bounds.Width / Math.Max(1.0, _vbounds.Width);
            double sy = Bounds.Height / Math.Max(1.0, _vbounds.Height);
            double primCenterX = (0 - _vbounds.X + primW * 0.5) * sx;
            double primBottomY = (0 - _vbounds.Y + primH) * sy - 110;

            double x = Math.Clamp(primCenterX - totalW * 0.5, 16, Math.Max(16, Bounds.Width - totalW - 16));
            double y = Math.Clamp(primBottomY, 20, Math.Max(20, Bounds.Height - 60));

            foreach (var (ft, pw, alpha) in pills)
            {
                var bg = new SolidColorBrush(Color.FromArgb((byte)(alpha * 224), 17, 30, 52));
                var border = new Pen(new SolidColorBrush(Color.FromArgb((byte)(alpha * 155), 148, 197, 255)), 1.2);
                var rect = new Rect(x, y, pw, 38);
                context.DrawRectangle(bg, border, rect, 11, 11);
                context.DrawText(ft, new Point(x + 13, y + (38 - ft.Height) * 0.5));
                x += pw + 8;
            }
        }
    }

    protected override void OnClosed(EventArgs e)
    {
        base.OnClosed(e);
        _animTimer.Stop();
    }
}
