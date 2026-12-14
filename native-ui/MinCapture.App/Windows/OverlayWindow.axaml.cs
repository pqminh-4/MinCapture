using Avalonia;
using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.Media;
using Avalonia.Media.Imaging;
using Avalonia.Platform;
using MinCapture.App.Models;
using MinCapture.App.Services;

namespace MinCapture.App.Windows;

public sealed class OverlayCommitResult
{
    public required string Action { get; init; } // "copy" | "save" | "studio" | "pin" | "ocr" | "qr" | "scroll" | "record" | "color"
    public required string SessionId { get; init; }
    public int X { get; init; }
    public int Y { get; init; }
    public uint Width { get; init; }
    public uint Height { get; init; }
    public int AbsX { get; init; }
    public int AbsY { get; init; }
    public string? SourceApp { get; init; }
    public string? SampledHex { get; init; }
}

/// <summary>
/// Instant native multi-monitor frozen desktop capture overlay with automatic window snapping,
/// post-selection move &amp; 8-handle resize, allocation-free 8x pixel magnifier loupe +
/// HEX/RGB/HSL/OKLCH color cycling, and floating Fluent action bar.
/// </summary>
public partial class OverlayWindow : Window
{
    private static readonly IBrush DimBrush = new SolidColorBrush(Color.FromArgb(128, 6, 10, 18)).ToImmutable();
    private static readonly IBrush AccentBrush = new SolidColorBrush(Color.Parse("#60CDFF")).ToImmutable();
    private static readonly Pen AccentPen = new(AccentBrush, 2);
    private static readonly Pen HandleStrokePen = new(Brushes.Black, 1);
    private static readonly IBrush PillBgBrush = new SolidColorBrush(Color.FromArgb(224, 16, 20, 28)).ToImmutable();
    private static readonly IBrush LoupeBgBrush = new SolidColorBrush(Color.FromArgb(238, 18, 22, 30)).ToImmutable();
    private static readonly Pen LoupeBorderPen = new(new SolidColorBrush(Color.FromArgb(90, 255, 255, 255)).ToImmutable(), 1);
    private static readonly IBrush HintBrush = new SolidColorBrush(Color.Parse("#94A3B8")).ToImmutable();
    private static readonly Pen CrosshairPen = new(AccentBrush, 1.5);
    private static readonly Pen SwatchPen = new(Brushes.White, 1);

    private enum SelectionDragMode { None, Create, Move, NW, N, NE, E, SE, S, SW, W }

    private readonly NativeCoreBridge _bridge;
    private readonly CaptureSessionPayload _session;
    private WriteableBitmap? _frozenBitmap;
    private WriteableBitmap? _loupeBitmap;
    private byte[]? _rawRgba;

    private SelectionDragMode _dragMode = SelectionDragMode.None;
    private bool _hasSelection;
    private bool _resolved;
    private Point _dragStart;
    private Rect _dragStartRect;
    private Point _cursorPos;
    private Rect _selectionView;
    private WindowRectInfo? _hoveredWin;
    private string _currentColorText = "#000000";
    private int _colorFormatIdx; // 0 = HEX, 1 = RGB, 2 = HSL, 3 = OKLCH

    private double _dpiScale = 1.0;

    public event Action<OverlayCommitResult>? Completed;
    public event Action? Cancelled;

    public OverlayWindow(NativeCoreBridge bridge, CaptureSessionPayload session)
    {
        _bridge = bridge;
        _session = session;
        InitializeComponent();

        LoadFrozenDesktopRgba();
        _loupeBitmap = new WriteableBitmap(
            new PixelSize(15, 15),
            new Vector(96, 96),
            PixelFormat.Rgba8888,
            AlphaFormat.Opaque);

        Opened += (_, _) =>
        {
            var hwnd = TryGetPlatformHandle()?.Handle ?? nint.Zero;
            if (hwnd != nint.Zero)
            {
                Win32Native.SetPhysicalBoundsTopmost(
                    hwnd,
                    _session.VirtualX,
                    _session.VirtualY,
                    (int)_session.Width,
                    (int)_session.Height);
            }
            _dpiScale = RenderScaling > 0 ? RenderScaling : 1.0;
            Focus();
            InvalidateVisual();
        };

        KeyDown += (_, e) =>
        {
            if (e.Key == Key.Escape)
            {
                CancelAndClose();
            }
            else if (e.Key is Key.C or Key.Tab && _session.Mode == "color")
            {
                _colorFormatIdx = (_colorFormatIdx + 1) % 4;
                e.Handled = true;
                InvalidateVisual();
            }
            else if (e.Key == Key.Enter && _hasSelection)
            {
                Commit(_session.Mode switch
                {
                    "ocr" => "ocr",
                    "scroll" => "scroll",
                    "record" => "record",
                    _ => "studio"
                });
            }
        };
    }

    private void LoadFrozenDesktopRgba()
    {
        var w = _session.Width;
        var h = _session.Height;
        if (w == 0 || h == 0) return;

        var bmp = new WriteableBitmap(
            new PixelSize((int)w, (int)h),
            new Vector(96, 96),
            PixelFormat.Rgba8888,
            AlphaFormat.Opaque);

        using (var fb = bmp.Lock())
        {
            var cap = (nuint)((ulong)w * h * 4);
            var ok = _bridge.CopySessionRgba(_session.SessionId, fb.Address, cap, out _, out _);
            if (ok == 1)
            {
                _rawRgba = new byte[w * h * 4];
                System.Runtime.InteropServices.Marshal.Copy(fb.Address, _rawRgba, 0, _rawRgba.Length);
            }
        }
        _frozenBitmap = bmp;
    }

    private (double sx, double sy) GetViewToPhysScales()
    {
        if (Bounds.Width > 10 && Bounds.Height > 10 && _session.Width > 0 && _session.Height > 0)
        {
            return (_session.Width / Bounds.Width, _session.Height / Bounds.Height);
        }
        var s = RenderScaling > 0 ? RenderScaling : _dpiScale;
        return (s, s);
    }

    private (int px, int py) ViewToPhys(Point pt)
    {
        var (sx, sy) = GetViewToPhysScales();
        int maxW = Math.Max(0, (int)_session.Width - 1);
        int maxH = Math.Max(0, (int)_session.Height - 1);
        int px = Math.Clamp((int)Math.Round(pt.X * sx), 0, maxW);
        int py = Math.Clamp((int)Math.Round(pt.Y * sy), 0, maxH);
        return (px, py);
    }

    private Rect PhysToView(int x, int y, int w, int h)
    {
        var (sx, sy) = GetViewToPhysScales();
        return new Rect(
            (x - _session.VirtualX) / sx,
            (y - _session.VirtualY) / sy,
            w / sx,
            h / sy);
    }

    private Color ReadPixelColor(int px, int py)
    {
        if (_rawRgba is null || px < 0 || py < 0 || px >= _session.Width || py >= _session.Height)
            return Colors.Black;
        var idx = (py * (int)_session.Width + px) * 4;
        if (idx + 3 >= _rawRgba.Length) return Colors.Black;
        return Color.FromRgb(_rawRgba[idx], _rawRgba[idx + 1], _rawRgba[idx + 2]);
    }

    private static string FormatColor(Color c, int mode)
    {
        if (mode == 0) return $"#{c.R:X2}{c.G:X2}{c.B:X2}";
        if (mode == 1) return $"rgb({c.R}, {c.G}, {c.B})";

        double r = c.R / 255.0, g = c.G / 255.0, b = c.B / 255.0;
        if (mode == 2)
        {
            double max = Math.Max(r, Math.Max(g, b));
            double min = Math.Min(r, Math.Min(g, b));
            double l = (max + min) * 0.5;
            double d = max - min;
            double s = d < 1e-6 ? 0 : d / (1.0 - Math.Abs(2.0 * l - 1.0));
            double h = 0;
            if (d > 1e-6)
            {
                if (max == r) h = 60.0 * (((g - b) / d) % 6.0);
                else if (max == g) h = 60.0 * (((b - r) / d) + 2.0);
                else h = 60.0 * (((r - g) / d) + 4.0);
                if (h < 0) h += 360.0;
            }
            return $"hsl({Math.Round(h):0}, {Math.Round(s * 100):0}%, {Math.Round(l * 100):0}%)";
        }

        // OKLCH approximation (sRGB -> Linear -> OKLab -> OKLCH)
        static double ToLin(double v) => v <= 0.04045 ? v / 12.92 : Math.Pow((v + 0.055) / 1.055, 2.4);
        double lr = ToLin(r), lg = ToLin(g), lb = ToLin(b);
        double l_ = Math.Cbrt(0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb);
        double m_ = Math.Cbrt(0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb);
        double s_ = Math.Cbrt(0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb);
        double okL = 0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_;
        double okA = 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_;
        double okB = 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_;
        double C = Math.Sqrt(okA * okA + okB * okB);
        double H = Math.Atan2(okB, okA) * 180.0 / Math.PI;
        if (H < 0) H += 360.0;
        return $"oklch({okL * 100.0:F1}% {C:F3} {H:F1})";
    }

    private static (SelectionDragMode Mode, Point Pt)[] GetSelectionHandles(Rect r) =>
    [
        (SelectionDragMode.NW, r.TopLeft),
        (SelectionDragMode.N, new Point(r.Center.X, r.Top)),
        (SelectionDragMode.NE, r.TopRight),
        (SelectionDragMode.E, new Point(r.Right, r.Center.Y)),
        (SelectionDragMode.SE, r.BottomRight),
        (SelectionDragMode.S, new Point(r.Center.X, r.Bottom)),
        (SelectionDragMode.SW, r.BottomLeft),
        (SelectionDragMode.W, new Point(r.Left, r.Center.Y)),
    ];

    public override void Render(DrawingContext context)
    {
        base.Render(context);
        var fullRect = new Rect(0, 0, Bounds.Width, Bounds.Height);
        if (_frozenBitmap is not null)
        {
            context.DrawImage(_frozenBitmap, new Rect(0, 0, _session.Width, _session.Height), fullRect);
        }

        Rect activeRect = default;
        bool hasActive = false;

        if (_dragMode != SelectionDragMode.None || _hasSelection)
        {
            activeRect = _selectionView;
            hasActive = activeRect.Width >= 2 && activeRect.Height >= 2;
        }
        else if (_hoveredWin is not null && _session.Mode != "color")
        {
            activeRect = PhysToView(_hoveredWin.X, _hoveredWin.Y, _hoveredWin.Width, _hoveredWin.Height);
            hasActive = activeRect.Width >= 4 && activeRect.Height >= 4;
        }

        if (hasActive)
        {
            context.FillRectangle(DimBrush, new Rect(0, 0, fullRect.Width, Math.Max(0, activeRect.Y)));
            context.FillRectangle(DimBrush, new Rect(0, activeRect.Bottom, fullRect.Width, Math.Max(0, fullRect.Height - activeRect.Bottom)));
            context.FillRectangle(DimBrush, new Rect(0, activeRect.Y, Math.Max(0, activeRect.X), activeRect.Height));
            context.FillRectangle(DimBrush, new Rect(activeRect.Right, activeRect.Y, Math.Max(0, fullRect.Width - activeRect.Right), activeRect.Height));

            context.DrawRectangle(null, AccentPen, activeRect);

            if (_hasSelection && _dragMode == SelectionDragMode.None)
            {
                foreach (var (_, pt) in GetSelectionHandles(activeRect))
                {
                    context.DrawRectangle(AccentBrush, HandleStrokePen, new Rect(pt.X - 4, pt.Y - 4, 8, 8), 2, 2);
                }
            }

            var (sx, sy) = GetViewToPhysScales();
            var pw = (int)Math.Round(activeRect.Width * sx);
            var ph = (int)Math.Round(activeRect.Height * sy);
            var dimFt = new FormattedText(
                $"{pw} × {ph}",
                System.Globalization.CultureInfo.CurrentCulture,
                FlowDirection.LeftToRight,
                new Typeface("Cascadia Code, Consolas"),
                11.5,
                Brushes.White);
            var pillY = activeRect.Y >= 28 ? activeRect.Y - 26 : activeRect.Y + 6;
            var pillRect = new Rect(Math.Max(6, activeRect.X), pillY, dimFt.Width + 14, 21);
            context.DrawRectangle(PillBgBrush, null, pillRect, 5, 5);
            context.DrawText(dimFt, new Point(pillRect.X + 7, pillRect.Y + 3));
        }
        else
        {
            context.FillRectangle(DimBrush, fullRect);
        }

        if (!_hasSelection || _dragMode != SelectionDragMode.None || _session.Mode == "color")
        {
            DrawLoupe(context, _cursorPos);
        }
    }

    private void DrawLoupe(DrawingContext ctx, Point cursor)
    {
        if (_rawRgba is null || _loupeBitmap is null) return;
        const int gridHalf = 7; // 15x15 pixels @ 8x = 120x120
        const int gridDim = gridHalf * 2 + 1;
        const int zoom = 8;
        const int loupeSize = gridDim * zoom; // 120

        var (cpx, cpy) = ViewToPhys(cursor);
        var centerColor = ReadPixelColor(cpx, cpy);
        _currentColorText = FormatColor(centerColor, _session.Mode == "color" ? _colorFormatIdx : 0);

        // Copy 15x15 RGBA pixels into reusable WriteableBitmap (zero Brush allocations!)
        using (var fb = _loupeBitmap.Lock())
        {
            unsafe
            {
                byte* dst = (byte*)fb.Address;
                int stride = fb.RowBytes;
                for (int dy = -gridHalf; dy <= gridHalf; dy++)
                {
                    int py = cpy + dy;
                    byte* row = dst + (dy + gridHalf) * stride;
                    for (int dx = -gridHalf; dx <= gridHalf; dx++)
                    {
                        int px = cpx + dx;
                        int off = (dx + gridHalf) * 4;
                        if (px >= 0 && py >= 0 && px < _session.Width && py < _session.Height)
                        {
                            int srcIdx = (py * (int)_session.Width + px) * 4;
                            row[off] = _rawRgba[srcIdx];
                            row[off + 1] = _rawRgba[srcIdx + 1];
                            row[off + 2] = _rawRgba[srcIdx + 2];
                            row[off + 3] = 255;
                        }
                        else
                        {
                            row[off] = 12;
                            row[off + 1] = 16;
                            row[off + 2] = 24;
                            row[off + 3] = 255;
                        }
                    }
                }
            }
        }

        var infoFt = new FormattedText(
            $"{_currentColorText} ({cpx},{cpy})",
            System.Globalization.CultureInfo.CurrentCulture,
            FlowDirection.LeftToRight,
            new Typeface("Cascadia Code, Consolas"),
            10.5,
            Brushes.White);

        double cardW = Math.Max(loupeSize + 12, infoFt.Width + 42);
        double cardH = loupeSize + 46;

        double lx = cursor.X + 20;
        double ly = cursor.Y + 20;
        if (lx + cardW + 8 > Bounds.Width) lx = cursor.X - cardW - 20;
        if (ly + cardH + 8 > Bounds.Height) ly = cursor.Y - cardH - 20;
        lx = Math.Max(6, lx);
        ly = Math.Max(6, ly);

        var cardRect = new Rect(lx, ly, cardW, cardH);
        ctx.DrawRectangle(LoupeBgBrush, LoupeBorderPen, cardRect, 10, 10);

        var gridOrigin = new Point(lx + (cardW - loupeSize) * 0.5, ly + 4);
        var gridDest = new Rect(gridOrigin.X, gridOrigin.Y, loupeSize, loupeSize);
        using (ctx.PushRenderOptions(new RenderOptions { BitmapInterpolationMode = BitmapInterpolationMode.None }))
        {
            ctx.DrawImage(_loupeBitmap, new Rect(0, 0, gridDim, gridDim), gridDest);
        }

        ctx.DrawRectangle(
            null,
            CrosshairPen,
            new Rect(gridOrigin.X + gridHalf * zoom, gridOrigin.Y + gridHalf * zoom, zoom, zoom));

        var swatch = new Rect(lx + 8, ly + loupeSize + 10, 14, 14);
        ctx.DrawRectangle(new SolidColorBrush(centerColor), SwatchPen, swatch, 3, 3);
        ctx.DrawText(infoFt, new Point(lx + 28, ly + loupeSize + 10));

        var loc = LocalizationService.Instance;
        var modeHint = _session.Mode switch
        {
            "color" => loc.T("Click copy · Phím C đổi HEX/RGB/HSL/OKLCH · Esc hủy", "Click copy · C cycles HEX/RGB/HSL/OKLCH · Esc cancel"),
            "ocr" => loc.T("Kéo vùng cần quét chữ OCR", "Drag region to scan OCR"),
            "scroll" => loc.T("Kéo vùng cửa sổ cần chụp cuộn", "Drag region for scrolling capture"),
            "record" => loc.T("Kéo vùng cần quay video", "Drag region to record"),
            _ => loc.T("Click cửa sổ hoặc kéo chọn vùng · Kéo góc chỉnh lại", "Click window or drag region · Drag handles to adjust")
        };
        var hintFt = new FormattedText(
            modeHint,
            System.Globalization.CultureInfo.CurrentCulture,
            FlowDirection.LeftToRight,
            new Typeface("Segoe UI Variable, Segoe UI"),
            9.5,
            HintBrush);
        ctx.DrawText(hintFt, new Point(lx + 8, ly + loupeSize + 28));
    }

    protected override void OnPointerPressed(PointerPressedEventArgs e)
    {
        base.OnPointerPressed(e);
        var pt = e.GetCurrentPoint(this);
        if (pt.Properties.IsRightButtonPressed)
        {
            CancelAndClose();
            return;
        }
        if (!pt.Properties.IsLeftButtonPressed) return;

        if (FloatingToolbar.IsVisible)
        {
            var tbPos = e.GetPosition(FloatingToolbar);
            if (tbPos.X >= 0 && tbPos.Y >= 0 && tbPos.X <= FloatingToolbar.Bounds.Width && tbPos.Y <= FloatingToolbar.Bounds.Height)
                return;
        }

        _cursorPos = e.GetPosition(this);
        if (_session.Mode == "color")
        {
            var (px, py) = ViewToPhys(_cursorPos);
            var col = ReadPixelColor(px, py);
            var formatted = FormatColor(col, _colorFormatIdx);
            _resolved = true;
            Completed?.Invoke(new OverlayCommitResult
            {
                Action = "color",
                SessionId = _session.SessionId,
                X = px,
                Y = py,
                Width = 1,
                Height = 1,
                AbsX = _session.VirtualX + px,
                AbsY = _session.VirtualY + py,
                SampledHex = formatted
            });
            Close();
            return;
        }

        // If a selection already exists, allow dragging handles or moving selection interior!
        if (_hasSelection)
        {
            foreach (var (mode, hPt) in GetSelectionHandles(_selectionView))
            {
                if (Math.Abs(_cursorPos.X - hPt.X) <= 9 && Math.Abs(_cursorPos.Y - hPt.Y) <= 9)
                {
                    _dragMode = mode;
                    _dragStart = _cursorPos;
                    _dragStartRect = _selectionView;
                    FloatingToolbar.IsVisible = false;
                    e.Pointer.Capture(this);
                    InvalidateVisual();
                    return;
                }
            }
            if (_selectionView.Contains(_cursorPos))
            {
                _dragMode = SelectionDragMode.Move;
                _dragStart = _cursorPos;
                _dragStartRect = _selectionView;
                FloatingToolbar.IsVisible = false;
                e.Pointer.Capture(this);
                InvalidateVisual();
                return;
            }
        }

        _dragMode = SelectionDragMode.Create;
        _hasSelection = false;
        FloatingToolbar.IsVisible = false;
        _dragStart = _cursorPos;
        _selectionView = new Rect(_dragStart, new Size(0, 0));
        e.Pointer.Capture(this);
        InvalidateVisual();
    }

    protected override void OnPointerMoved(PointerEventArgs e)
    {
        base.OnPointerMoved(e);
        _cursorPos = e.GetPosition(this);

        if (_dragMode == SelectionDragMode.Create)
        {
            _selectionView = new Rect(
                Math.Min(_dragStart.X, _cursorPos.X),
                Math.Min(_dragStart.Y, _cursorPos.Y),
                Math.Abs(_cursorPos.X - _dragStart.X),
                Math.Abs(_cursorPos.Y - _dragStart.Y));
        }
        else if (_dragMode == SelectionDragMode.Move)
        {
            double dx = _cursorPos.X - _dragStart.X;
            double dy = _cursorPos.Y - _dragStart.Y;
            double nx = Math.Clamp(_dragStartRect.X + dx, 0, Math.Max(0, Bounds.Width - _dragStartRect.Width));
            double ny = Math.Clamp(_dragStartRect.Y + dy, 0, Math.Max(0, Bounds.Height - _dragStartRect.Height));
            _selectionView = new Rect(nx, ny, _dragStartRect.Width, _dragStartRect.Height);
        }
        else if (_dragMode != SelectionDragMode.None)
        {
            double left = _dragStartRect.Left;
            double top = _dragStartRect.Top;
            double right = _dragStartRect.Right;
            double bottom = _dragStartRect.Bottom;
            double dx = _cursorPos.X - _dragStart.X;
            double dy = _cursorPos.Y - _dragStart.Y;

            if (_dragMode is SelectionDragMode.NW or SelectionDragMode.W or SelectionDragMode.SW) left += dx;
            if (_dragMode is SelectionDragMode.NE or SelectionDragMode.E or SelectionDragMode.SE) right += dx;
            if (_dragMode is SelectionDragMode.NW or SelectionDragMode.N or SelectionDragMode.NE) top += dy;
            if (_dragMode is SelectionDragMode.SW or SelectionDragMode.S or SelectionDragMode.SE) bottom += dy;

            double x1 = Math.Clamp(Math.Min(left, right), 0, Bounds.Width);
            double x2 = Math.Clamp(Math.Max(left, right), 0, Bounds.Width);
            double y1 = Math.Clamp(Math.Min(top, bottom), 0, Bounds.Height);
            double y2 = Math.Clamp(Math.Max(top, bottom), 0, Bounds.Height);
            _selectionView = new Rect(x1, y1, Math.Max(8, x2 - x1), Math.Max(8, y2 - y1));
        }
        else if (!_hasSelection)
        {
            var (px, py) = ViewToPhys(_cursorPos);
            var absX = _session.VirtualX + px;
            var absY = _session.VirtualY + py;
            _hoveredWin = _session.Windows.FirstOrDefault(w =>
                absX >= w.X && absX <= w.X + w.Width && absY >= w.Y && absY <= w.Y + w.Height);
        }
        InvalidateVisual();
    }

    protected override void OnPointerReleased(PointerReleasedEventArgs e)
    {
        base.OnPointerReleased(e);
        if (_dragMode == SelectionDragMode.None) return;
        var finishedMode = _dragMode;
        _dragMode = SelectionDragMode.None;
        e.Pointer.Capture(null);

        if (finishedMode == SelectionDragMode.Create &&
            _selectionView.Width < 6 && _selectionView.Height < 6 && _hoveredWin is not null)
        {
            _selectionView = PhysToView(_hoveredWin.X, _hoveredWin.Y, _hoveredWin.Width, _hoveredWin.Height);
        }

        if (_selectionView.Width >= 8 && _selectionView.Height >= 8)
        {
            _hasSelection = true;
            if (finishedMode == SelectionDragMode.Create)
            {
                if (_session.Mode == "ocr") { Commit("ocr"); return; }
                if (_session.Mode == "scroll") { Commit("scroll"); return; }
                if (_session.Mode == "record") { Commit("record"); return; }
            }

            PositionToolbar();
            FloatingToolbar.IsVisible = true;
        }
        InvalidateVisual();
    }

    private void PositionToolbar()
    {
        double tbW = 540;
        double tx = Math.Clamp(_selectionView.Right - tbW, 10, Math.Max(10, Bounds.Width - tbW - 10));
        double ty = _selectionView.Bottom + 10;
        if (ty + 48 > Bounds.Height) ty = Math.Max(10, _selectionView.Top - 52);
        Canvas.SetLeft(FloatingToolbar, tx);
        Canvas.SetTop(FloatingToolbar, ty);
    }

    private void Commit(string action)
    {
        var (sx, sy) = GetViewToPhysScales();
        int maxW = Math.Max(2, (int)_session.Width);
        int maxH = Math.Max(2, (int)_session.Height);

        int x = Math.Clamp((int)Math.Round(_selectionView.X * sx), 0, maxW - 2);
        int y = Math.Clamp((int)Math.Round(_selectionView.Y * sy), 0, maxH - 2);
        uint w = (uint)Math.Clamp((int)Math.Round(_selectionView.Width * sx), 2, Math.Max(2, maxW - x));
        uint h = (uint)Math.Clamp((int)Math.Round(_selectionView.Height * sy), 2, Math.Max(2, maxH - y));

        _resolved = true;
        Completed?.Invoke(new OverlayCommitResult
        {
            Action = action,
            SessionId = _session.SessionId,
            X = x,
            Y = y,
            Width = w,
            Height = h,
            AbsX = _session.VirtualX + x,
            AbsY = _session.VirtualY + y,
            SourceApp = _hoveredWin?.ProcessName
        });
        Close();
    }

    private void CancelAndClose()
    {
        if (!_resolved)
        {
            _resolved = true;
            Cancelled?.Invoke();
        }
        Close();
    }

    private void OnCopyClick(object? sender, RoutedEventArgs e) => Commit("copy");
    private void OnStudioClick(object? sender, RoutedEventArgs e) => Commit("studio");
    private void OnSaveClick(object? sender, RoutedEventArgs e) => Commit("save");
    private void OnPinClick(object? sender, RoutedEventArgs e) => Commit("pin");
    private void OnOcrClick(object? sender, RoutedEventArgs e) => Commit("ocr");
    private void OnQrClick(object? sender, RoutedEventArgs e) => Commit("qr");
    private void OnScrollClick(object? sender, RoutedEventArgs e) => Commit("scroll");
    private void OnRecordClick(object? sender, RoutedEventArgs e) => Commit("record");
    private void OnCancelClick(object? sender, RoutedEventArgs e) => CancelAndClose();

    protected override void OnClosed(EventArgs e)
    {
        base.OnClosed(e);
        if (!_resolved)
        {
            _resolved = true;
            Cancelled?.Invoke();
        }
        _frozenBitmap?.Dispose();
        _frozenBitmap = null;
        _loupeBitmap?.Dispose();
        _loupeBitmap = null;
        _rawRgba = null;
    }
}
