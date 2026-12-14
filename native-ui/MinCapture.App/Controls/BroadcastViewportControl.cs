using Avalonia;
using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Media;
using Avalonia.Media.Imaging;
using Avalonia.Platform;
using MinCapture.App.Models;
using MinCapture.App.Services;

namespace MinCapture.App.Controls;

/// <summary>
/// True Zero-JPEG 60 FPS Broadcast Studio live viewport.
/// Copies raw RGBA8 pixels straight from `mincapture_ffi.dll`'s DX12 wgpu compositor
/// into an Avalonia `WriteableBitmap` locked buffer, and renders interactive OBS-style
/// source transform &amp; crop handles on top.
/// </summary>
public sealed class BroadcastViewportControl : Control
{
    private WriteableBitmap? _bitmap;
    private uint _bmpW;
    private uint _bmpH;
    private ulong _lastSeq;

    private Scene? _scene;
    private string? _selectedSourceId;
    private uint _canvasWidth = 1920;
    private uint _canvasHeight = 1080;

    private enum DragMode { None, Move, NW, N, NE, E, SE, S, SW, W }
    private DragMode _dragMode = DragMode.None;
    private Point _dragStartCanvas;
    private SourceTransform? _dragStartTransform;
    private Rect _destRect;

    public bool IsPreviewStage { get; set; }

    public event Action<string?>? SourceSelected;
    public event Action<SceneSource>? SourceTransformChanged;
    public event Action<SceneSource>? SourceTransformCommitted;

    public BroadcastViewportControl()
    {
        ClipToBounds = true;
    }

    public void UpdateSceneContext(Scene? scene, string? selectedSourceId, uint canvasW, uint canvasH)
    {
        _scene = scene;
        _selectedSourceId = selectedSourceId;
        _canvasWidth = Math.Max(320, canvasW);
        _canvasHeight = Math.Max(240, canvasH);
        InvalidateVisual();
    }

    public bool PollFrame(NativeCoreBridge bridge)
    {
        if (_bitmap is null)
        {
            // Probe dimensions first
            var probe = bridge.CopyBroadcastFrame(
                IsPreviewStage, _lastSeq, nint.Zero, 0,
                out var seq, out var w, out var h);
            if (probe == -2 || w == 0 || h == 0)
                return false;

            AllocateBitmap(w, h);
        }

        if (_bitmap is null) return false;

        int res;
        ulong newSeq;
        uint rw, rh;
        using (var fb = _bitmap.Lock())
        {
            var cap = (nuint)(_bmpW * _bmpH * 4);
            res = bridge.CopyBroadcastFrame(
                IsPreviewStage, _lastSeq, fb.Address, cap,
                out newSeq, out rw, out rh);
        }

        if (res == -1 && rw > 0 && rh > 0)
        {
            AllocateBitmap(rw, rh);
            using var fb2 = _bitmap!.Lock();
            res = bridge.CopyBroadcastFrame(
                IsPreviewStage, _lastSeq, fb2.Address, (nuint)(_bmpW * _bmpH * 4),
                out newSeq, out _, out _);
        }

        if (res == 1)
        {
            _lastSeq = newSeq;
            InvalidateVisual();
            return true;
        }
        return false;
    }

    private void AllocateBitmap(uint w, uint h)
    {
        _bitmap?.Dispose();
        _bmpW = w;
        _bmpH = h;
        _bitmap = new WriteableBitmap(
            new PixelSize((int)w, (int)h),
            new Vector(96, 96),
            PixelFormat.Rgba8888,
            AlphaFormat.Opaque);
    }

    public void ResetFrameState()
    {
        _lastSeq = 0;
    }

    private Rect ComputeCanvasRect()
    {
        var bounds = Bounds;
        if (bounds.Width <= 4 || bounds.Height <= 4)
            return default;

        double targetAspect = (double)_canvasWidth / _canvasHeight;
        double availAspect = bounds.Width / bounds.Height;
        double drawW, drawH;
        if (availAspect > targetAspect)
        {
            drawH = bounds.Height;
            drawW = drawH * targetAspect;
        }
        else
        {
            drawW = bounds.Width;
            drawH = drawW / targetAspect;
        }
        double x = (bounds.Width - drawW) * 0.5;
        double y = (bounds.Height - drawH) * 0.5;
        return new Rect(x, y, drawW, drawH);
    }

    private Point ViewToCanvas(Point p)
    {
        if (_destRect.Width <= 1 || _destRect.Height <= 1) return default;
        var cx = (p.X - _destRect.X) / _destRect.Width * _canvasWidth;
        var cy = (p.Y - _destRect.Y) / _destRect.Height * _canvasHeight;
        return new Point(cx, cy);
    }

    private Rect SourceToViewRect(SourceTransform t)
    {
        var sx = _destRect.Width / _canvasWidth;
        var sy = _destRect.Height / _canvasHeight;
        return new Rect(
            _destRect.X + t.X * sx,
            _destRect.Y + t.Y * sy,
            t.Width * sx,
            t.Height * sy);
    }

    public override void Render(DrawingContext context)
    {
        base.Render(context);
        var bounds = new Rect(0, 0, Bounds.Width, Bounds.Height);
        context.FillRectangle(new SolidColorBrush(Color.Parse("#0B0D12")), bounds);

        _destRect = ComputeCanvasRect();
        if (_destRect.Width <= 2 || _destRect.Height <= 2) return;

        // Subtle stage backdrop border
        context.DrawRectangle(
            new SolidColorBrush(Color.Parse("#080A0F")),
            new Pen(new SolidColorBrush(Color.FromArgb(40, 255, 255, 255)), 1),
            _destRect);

        if (_bitmap is not null)
        {
            context.DrawImage(_bitmap, new Rect(0, 0, _bmpW, _bmpH), _destRect);
        }
        else
        {
            var ft = new FormattedText(
                "Đang khởi tạo DX12 GPU Compositor...",
                System.Globalization.CultureInfo.CurrentCulture,
                FlowDirection.LeftToRight,
                new Typeface("Segoe UI Variable, Segoe UI"),
                13,
                new SolidColorBrush(Color.Parse("#94A3B8")));
            context.DrawText(ft, new Point(
                _destRect.X + (_destRect.Width - ft.Width) / 2,
                _destRect.Y + (_destRect.Height - ft.Height) / 2));
        }

        // Draw OBS-style selection overlay & 8 transform handles
        if (_scene is null || string.IsNullOrEmpty(_selectedSourceId)) return;
        var selected = _scene.Sources.FirstOrDefault(s => s.Id == _selectedSourceId && s.Visible);
        if (selected is null) return;

        var r = SourceToViewRect(selected.Transform);
        var accent = selected.Locked ? Color.Parse("#F59E0B") : Color.Parse("#60CDFF");
        var borderPen = new Pen(new SolidColorBrush(accent), 1.75);
        context.DrawRectangle(null, borderPen, r);

        if (!selected.Locked)
        {
            var handleBrush = new SolidColorBrush(accent);
            var handleStroke = new Pen(Brushes.Black, 1);
            foreach (var (_, pt) in GetHandlePoints(r))
            {
                var hr = new Rect(pt.X - 4.5, pt.Y - 4.5, 9, 9);
                context.DrawRectangle(handleBrush, handleStroke, hr, 2, 2);
            }
        }

        // Source dimension HUD badge
        var labelText = $"{selected.Name} · {(int)selected.Transform.X},{(int)selected.Transform.Y} ({(int)selected.Transform.Width}×{(int)selected.Transform.Height})";
        var badgeFt = new FormattedText(
            labelText,
            System.Globalization.CultureInfo.CurrentCulture,
            FlowDirection.LeftToRight,
            new Typeface("Cascadia Code, Consolas"),
            11,
            Brushes.White);
        var badgeRect = new Rect(
            Math.Max(_destRect.X + 6, r.X),
            Math.Max(_destRect.Y + 6, r.Y - 24),
            badgeFt.Width + 14,
            20);
        context.DrawRectangle(
            new SolidColorBrush(Color.FromArgb(205, 12, 16, 24)),
            new Pen(new SolidColorBrush(Color.FromArgb(120, 96, 205, 255)), 1),
            badgeRect, 4, 4);
        context.DrawText(badgeFt, new Point(badgeRect.X + 7, badgeRect.Y + 3));
    }

    private static (DragMode Mode, Point Pt)[] GetHandlePoints(Rect r) =>
    [
        (DragMode.NW, r.TopLeft),
        (DragMode.N, new Point(r.Center.X, r.Top)),
        (DragMode.NE, r.TopRight),
        (DragMode.E, new Point(r.Right, r.Center.Y)),
        (DragMode.SE, r.BottomRight),
        (DragMode.S, new Point(r.Center.X, r.Bottom)),
        (DragMode.SW, r.BottomLeft),
        (DragMode.W, new Point(r.Left, r.Center.Y)),
    ];

    protected override void OnPointerPressed(PointerPressedEventArgs e)
    {
        base.OnPointerPressed(e);
        if (_scene is null || !e.GetCurrentPoint(this).Properties.IsLeftButtonPressed) return;
        var pos = e.GetPosition(this);

        // 1. Check handles of currently selected source first
        var current = _scene.Sources.FirstOrDefault(s => s.Id == _selectedSourceId && s.Visible && !s.Locked);
        if (current is not null)
        {
            var r = SourceToViewRect(current.Transform);
            foreach (var (mode, pt) in GetHandlePoints(r))
            {
                if (Math.Abs(pos.X - pt.X) <= 8 && Math.Abs(pos.Y - pt.Y) <= 8)
                {
                    BeginDrag(current, mode, pos, e.Pointer);
                    return;
                }
            }
        }

        // 2. Hit-test sources top-to-bottom
        for (int i = _scene.Sources.Count - 1; i >= 0; i--)
        {
            var src = _scene.Sources[i];
            if (!src.Visible) continue;
            var r = SourceToViewRect(src.Transform);
            if (r.Contains(pos))
            {
                _selectedSourceId = src.Id;
                SourceSelected?.Invoke(src.Id);
                if (!src.Locked)
                {
                    BeginDrag(src, DragMode.Move, pos, e.Pointer);
                }
                InvalidateVisual();
                return;
            }
        }

        _selectedSourceId = null;
        SourceSelected?.Invoke(null);
        InvalidateVisual();
    }

    private void BeginDrag(SceneSource src, DragMode mode, Point viewPos, IPointer pointer)
    {
        _dragMode = mode;
        _dragStartCanvas = ViewToCanvas(viewPos);
        _dragStartTransform = new SourceTransform
        {
            X = src.Transform.X,
            Y = src.Transform.Y,
            Width = src.Transform.Width,
            Height = src.Transform.Height,
            RotationDeg = src.Transform.RotationDeg,
            CropLeft = src.Transform.CropLeft,
            CropTop = src.Transform.CropTop,
            CropRight = src.Transform.CropRight,
            CropBottom = src.Transform.CropBottom,
            FlipH = src.Transform.FlipH,
            FlipV = src.Transform.FlipV,
        };
        pointer.Capture(this);
    }

    protected override void OnPointerMoved(PointerEventArgs e)
    {
        base.OnPointerMoved(e);
        if (_dragMode == DragMode.None || _dragStartTransform is null || _scene is null) return;
        var src = _scene.Sources.FirstOrDefault(s => s.Id == _selectedSourceId);
        if (src is null || src.Locked) return;

        var cur = ViewToCanvas(e.GetPosition(this));
        var dx = (float)(cur.X - _dragStartCanvas.X);
        var dy = (float)(cur.Y - _dragStartCanvas.Y);
        var t0 = _dragStartTransform;
        var altCrop = e.KeyModifiers.HasFlag(KeyModifiers.Alt);
        var keepAspect = e.KeyModifiers.HasFlag(KeyModifiers.Shift);

        if (_dragMode == DragMode.Move)
        {
            var nx = t0.X + dx;
            var ny = t0.Y + dy;
            // Subtle magnetic snap to canvas edges (12px threshold)
            if (Math.Abs(nx) < 12) nx = 0;
            if (Math.Abs(ny) < 12) ny = 0;
            if (Math.Abs(nx + t0.Width - _canvasWidth) < 12) nx = _canvasWidth - t0.Width;
            if (Math.Abs(ny + t0.Height - _canvasHeight) < 12) ny = _canvasHeight - t0.Height;
            src.Transform.X = MathF.Round(nx);
            src.Transform.Y = MathF.Round(ny);
        }
        else if (altCrop && _dragMode is DragMode.W or DragMode.E or DragMode.N or DragMode.S)
        {
            var w0 = MathF.Max(16, t0.Width);
            var h0 = MathF.Max(16, t0.Height);
            if (_dragMode == DragMode.W) src.Transform.CropLeft = Math.Clamp(t0.CropLeft + dx / w0, 0f, 0.45f);
            if (_dragMode == DragMode.E) src.Transform.CropRight = Math.Clamp(t0.CropRight - dx / w0, 0f, 0.45f);
            if (_dragMode == DragMode.N) src.Transform.CropTop = Math.Clamp(t0.CropTop + dy / h0, 0f, 0.45f);
            if (_dragMode == DragMode.S) src.Transform.CropBottom = Math.Clamp(t0.CropBottom - dy / h0, 0f, 0.45f);
        }
        else
        {
            float nx = t0.X, ny = t0.Y, nw = t0.Width, nh = t0.Height;
            bool left = _dragMode is DragMode.NW or DragMode.W or DragMode.SW;
            bool right = _dragMode is DragMode.NE or DragMode.E or DragMode.SE;
            bool top = _dragMode is DragMode.NW or DragMode.N or DragMode.NE;
            bool bottom = _dragMode is DragMode.SW or DragMode.S or DragMode.SE;

            if (left) { nw = MathF.Max(48, t0.Width - dx); nx = t0.X + (t0.Width - nw); }
            if (right) { nw = MathF.Max(48, t0.Width + dx); }
            if (top) { nh = MathF.Max(48, t0.Height - dy); ny = t0.Y + (t0.Height - nh); }
            if (bottom) { nh = MathF.Max(48, t0.Height + dy); }

            if (keepAspect && (left || right) && (top || bottom) && t0.Height > 1)
            {
                var aspect = t0.Width / t0.Height;
                nh = MathF.Max(48, nw / aspect);
                if (top) ny = t0.Y + (t0.Height - nh);
            }

            src.Transform.X = MathF.Round(nx);
            src.Transform.Y = MathF.Round(ny);
            src.Transform.Width = MathF.Round(nw);
            src.Transform.Height = MathF.Round(nh);
        }

        InvalidateVisual();
        SourceTransformChanged?.Invoke(src);
    }

    protected override void OnPointerReleased(PointerReleasedEventArgs e)
    {
        base.OnPointerReleased(e);
        if (_dragMode != DragMode.None && _scene is not null)
        {
            var src = _scene.Sources.FirstOrDefault(s => s.Id == _selectedSourceId);
            _dragMode = DragMode.None;
            _dragStartTransform = null;
            e.Pointer.Capture(null);
            if (src is not null)
            {
                SourceTransformCommitted?.Invoke(src);
            }
        }
    }

    protected override void OnDetachedFromVisualTree(VisualTreeAttachmentEventArgs e)
    {
        base.OnDetachedFromVisualTree(e);
        _bitmap?.Dispose();
        _bitmap = null;
        _bmpW = 0;
        _bmpH = 0;
        _lastSeq = 0;
    }
}
