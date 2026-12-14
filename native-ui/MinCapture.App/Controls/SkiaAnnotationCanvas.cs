using Avalonia;
using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Media;
using Avalonia.Media.Imaging;
using Avalonia.Platform;
using MinCapture.App.Models;
using MinCapture.App.Services;
using SkiaSharp;

namespace MinCapture.App.Controls;

public enum AnnotationTool
{
    Select,
    Arrow,
    Rectangle,
    Ellipse,
    Line,
    Freehand,
    Highlight,
    StepBadge,
    Text,
    Blur,
    Pixelate,
    Redact,
    Crop
}

public sealed class AnnotationItem
{
    public AnnotationTool Tool { get; init; }
    public Color StrokeColor { get; set; } = Color.Parse("#EF4444");
    public double StrokeWidth { get; set; } = 3.5;
    public Point Start { get; set; }
    public Point End { get; set; }
    public List<Point> Points { get; } = new();
    public string Text { get; set; } = "";
    public int StepNumber { get; set; }

    public AnnotationItem Clone()
    {
        var copy = new AnnotationItem
        {
            Tool = Tool,
            StrokeColor = StrokeColor,
            StrokeWidth = StrokeWidth,
            Start = Start,
            End = End,
            Text = Text,
            StepNumber = StepNumber
        };
        copy.Points.AddRange(Points);
        return copy;
    }

    public Rect GetBounds()
    {
        if (Tool is AnnotationTool.Freehand or AnnotationTool.Highlight && Points.Count > 0)
        {
            double minX = Points.Min(p => p.X), maxX = Points.Max(p => p.X);
            double minY = Points.Min(p => p.Y), maxY = Points.Max(p => p.Y);
            return new Rect(minX - 6, minY - 6, Math.Max(12, maxX - minX + 12), Math.Max(12, maxY - minY + 12));
        }
        if (Tool == AnnotationTool.StepBadge)
            return new Rect(Start.X - 18, Start.Y - 18, 36, 36);
        if (Tool == AnnotationTool.Text)
        {
            var lines = (string.IsNullOrWhiteSpace(Text) ? "Ghi chú" : Text).Split('\n');
            double maxChars = lines.Max(l => l.Length);
            double w = Math.Max(64, maxChars * 11.5 + 20);
            double h = Math.Max(30, lines.Length * 26 + 12);
            return new Rect(Start.X - 8, Start.Y - 4, w, h);
        }
        return new Rect(
            Math.Min(Start.X, End.X),
            Math.Min(Start.Y, End.Y),
            Math.Max(4, Math.Abs(End.X - Start.X)),
            Math.Max(4, Math.Abs(End.Y - Start.Y)));
    }

    public void Translate(double dx, double dy)
    {
        Start = new Point(Start.X + dx, Start.Y + dy);
        End = new Point(End.X + dx, End.Y + dy);
        for (int i = 0; i < Points.Count; i++)
            Points[i] = new Point(Points[i].X + dx, Points[i].Y + dy);
    }
}

/// <summary>
/// Full-featured GPU-accelerated Skia 2D Annotation, Beautify &amp; OCR Overlay Canvas.
/// Features: real Gaussian Blur / Pixelate / Solid Redact over source pixels, Select/Move/Resize/Delete,
/// inline Text placement, non-destructive undoable Crop, Zoom &amp; Pan, 6 Beautify presets + Window Chrome +
/// Aspect Ratio, interactive OCR overlay, and zero-PNG direct RGBA8 export to Rust FFI.
/// </summary>
public sealed class SkiaAnnotationCanvas : Control
{
    private sealed class CanvasSnapshot
    {
        public List<AnnotationItem> Items { get; init; } = new();
        public Rect? CropRect { get; init; }
        public int NextStepNumber { get; init; }
    }

    private enum SelectDragKind { None, Move, ResizeStart, ResizeEnd, Pan }

    private Bitmap? _sourceBitmap;
    private SKBitmap? _sourceSkia;
    private readonly List<AnnotationItem> _items = new();
    private readonly Stack<CanvasSnapshot> _undoStack = new();
    private readonly Stack<CanvasSnapshot> _redoStack = new();
    private readonly Dictionary<AnnotationItem, Bitmap> _privacyPatchCache = new();

    private AnnotationItem? _activeItem;
    private AnnotationItem? _selectedItem;
    private SelectDragKind _selectDrag = SelectDragKind.None;
    private Point _dragStartImg;
    private Point _dragStartView;
    private Vector _panStartOffset;
    private AnnotationItem? _dragBeforeClone;

    private List<OcrBox> _ocrBoxes = new();
    private bool _showOcrBoxes;
    private Rect? _cropRect; // Non-destructive crop in source image pixels

    // Zoom & Pan
    public double ZoomFactor { get; private set; } = 1.0;
    private Vector _panOffset;

    // Beautify settings
    public double BeautifyPadding { get; set; } = 48;
    public double BeautifyCornerRadius { get; set; } = 12;
    public int BeautifyPreset { get; set; } = 0; // 0 = None, 1..6 = Gradients
    public string BeautifyWindowChrome { get; set; } = "none"; // "none" | "macos" | "win11"
    public string BeautifyAspect { get; set; } = "auto"; // "auto" | "16:9" | "4:3" | "1:1"

    // Active drawing settings
    public AnnotationTool ActiveTool { get; set; } = AnnotationTool.Arrow;
    public Color ActiveColor { get; set; } = Color.Parse("#EF4444");
    public double ActiveStrokeWidth { get; set; } = 3.5;
    public string PendingText { get; set; } = "Ghi chú";

    private int _nextStepNumber = 1;
    private Rect _imageRect;
    private Rect _exportFrameRect;
    private double _scale = 1.0;

    public event Action<string>? OcrBlockClicked;
    public event Action? AnnotationsChanged;
    public event Action<Point, Point>? TextPlacementRequested; // (viewPos, imagePos)
    public event Action<double>? ZoomChanged;

    public bool HasImage => _sourceBitmap is not null && _sourceSkia is not null;
    public bool CanUndo => _undoStack.Count > 0;
    public bool CanRedo => _redoStack.Count > 0;
    public bool HasCrop => _cropRect.HasValue;
    public bool HasSelection => _selectedItem is not null;

    public SkiaAnnotationCanvas()
    {
        ClipToBounds = true;
        Focusable = true;
    }

    public bool LoadImage(string filePath)
    {
        DisposeImages();
        _items.Clear();
        _undoStack.Clear();
        _redoStack.Clear();
        _ocrBoxes.Clear();
        _selectedItem = null;
        _activeItem = null;
        _cropRect = null;
        _nextStepNumber = 1;
        ZoomFactor = 1.0;
        _panOffset = default;

        if (!string.IsNullOrWhiteSpace(filePath) && File.Exists(filePath))
        {
            try
            {
                var bytes = File.ReadAllBytes(filePath);
                using var skStream = new SKMemoryStream(bytes);
                var decoded = SKBitmap.Decode(skStream);
                if (decoded is not null && decoded.Width > 0 && decoded.Height > 0)
                {
                    // Normalize to RGBA8888 so blur/pixelate/export always operate in canonical pixel layout
                    var skRgba = new SKBitmap(decoded.Width, decoded.Height, SKColorType.Rgba8888, SKAlphaType.Premul);
                    using (var c = new SKCanvas(skRgba))
                    {
                        c.DrawBitmap(decoded, 0, 0);
                    }
                    decoded.Dispose();
                    _sourceSkia = skRgba;

                    using var ms = new MemoryStream(bytes);
                    _sourceBitmap = new Bitmap(ms);
                }
            }
            catch
            {
                DisposeImages();
            }
        }

        InvalidateVisual();
        AnnotationsChanged?.Invoke();
        ZoomChanged?.Invoke(ZoomFactor);
        return HasImage;
    }

    private void DisposeImages()
    {
        ClearPrivacyCache();
        _sourceBitmap?.Dispose();
        _sourceBitmap = null;
        _sourceSkia?.Dispose();
        _sourceSkia = null;
    }

    private void ClearPrivacyCache()
    {
        foreach (var b in _privacyPatchCache.Values)
        {
            try { b.Dispose(); } catch { }
        }
        _privacyPatchCache.Clear();
    }

    private void PushUndoSnapshot()
    {
        _undoStack.Push(new CanvasSnapshot
        {
            Items = _items.Select(i => i.Clone()).ToList(),
            CropRect = _cropRect,
            NextStepNumber = _nextStepNumber
        });
        _redoStack.Clear();
    }

    private void RestoreSnapshot(CanvasSnapshot snap)
    {
        ClearPrivacyCache();
        _items.Clear();
        _items.AddRange(snap.Items.Select(i => i.Clone()));
        _cropRect = snap.CropRect;
        _nextStepNumber = snap.NextStepNumber;
        _selectedItem = null;
        InvalidateVisual();
        AnnotationsChanged?.Invoke();
    }

    public void SetOcrOverlay(List<OcrBox> boxes, bool visible)
    {
        _ocrBoxes = boxes;
        _showOcrBoxes = visible;
        InvalidateVisual();
    }

    public void AddInlineText(Point imgPos, string text)
    {
        if (string.IsNullOrWhiteSpace(text)) return;
        PushUndoSnapshot();
        var item = new AnnotationItem
        {
            Tool = AnnotationTool.Text,
            StrokeColor = ActiveColor,
            StrokeWidth = ActiveStrokeWidth,
            Start = imgPos,
            End = imgPos,
            Text = text.TrimEnd()
        };
        _items.Add(item);
        _selectedItem = item;
        InvalidateVisual();
        AnnotationsChanged?.Invoke();
    }

    public void DeleteSelected()
    {
        if (_selectedItem is null) return;
        PushUndoSnapshot();
        if (_privacyPatchCache.Remove(_selectedItem, out var bmp))
            bmp.Dispose();
        _items.Remove(_selectedItem);
        _selectedItem = null;
        InvalidateVisual();
        AnnotationsChanged?.Invoke();
    }

    public void ResetCrop()
    {
        if (!_cropRect.HasValue) return;
        PushUndoSnapshot();
        _cropRect = null;
        InvalidateVisual();
        AnnotationsChanged?.Invoke();
    }

    public void ResetZoom()
    {
        ZoomFactor = 1.0;
        _panOffset = default;
        ZoomChanged?.Invoke(ZoomFactor);
        InvalidateVisual();
    }

    public void AdjustZoom(double factor)
    {
        ZoomFactor = Math.Clamp(ZoomFactor * factor, 0.25, 6.0);
        if (Math.Abs(ZoomFactor - 1.0) < 0.03)
        {
            ZoomFactor = 1.0;
            _panOffset = default;
        }
        ZoomChanged?.Invoke(ZoomFactor);
        InvalidateVisual();
    }

    public void Undo()
    {
        if (_undoStack.Count == 0) return;
        _redoStack.Push(new CanvasSnapshot
        {
            Items = _items.Select(i => i.Clone()).ToList(),
            CropRect = _cropRect,
            NextStepNumber = _nextStepNumber
        });
        RestoreSnapshot(_undoStack.Pop());
    }

    public void Redo()
    {
        if (_redoStack.Count == 0) return;
        _undoStack.Push(new CanvasSnapshot
        {
            Items = _items.Select(i => i.Clone()).ToList(),
            CropRect = _cropRect,
            NextStepNumber = _nextStepNumber
        });
        RestoreSnapshot(_redoStack.Pop());
    }

    public void ClearAll()
    {
        if (_items.Count == 0 && !_cropRect.HasValue) return;
        PushUndoSnapshot();
        ClearPrivacyCache();
        _items.Clear();
        _selectedItem = null;
        _nextStepNumber = 1;
        InvalidateVisual();
        AnnotationsChanged?.Invoke();
    }

    private Rect ActiveSourceRect()
    {
        if (_sourceSkia is null) return default;
        if (_cropRect.HasValue) return _cropRect.Value;
        return new Rect(0, 0, _sourceSkia.Width, _sourceSkia.Height);
    }

    private double ChromeTitleHeight() =>
        BeautifyPreset > 0 && BeautifyWindowChrome is "macos" or "win11" ? 34.0 : 0.0;

    private (double FrameW, double FrameH, double ImgX, double ImgY, double ImgW, double ImgH, double ChromeH) ComputeExportLayout()
    {
        var src = ActiveSourceRect();
        double imgW = Math.Max(1, src.Width);
        double imgH = Math.Max(1, src.Height);
        double pad = BeautifyPreset > 0 ? BeautifyPadding : 0;
        double chromeH = ChromeTitleHeight();
        double baseW = imgW + pad * 2;
        double baseH = imgH + chromeH + pad * 2;

        double frameW = baseW;
        double frameH = baseH;
        if (BeautifyPreset > 0 && BeautifyAspect != "auto")
        {
            double targetRatio = BeautifyAspect switch
            {
                "16:9" => 16.0 / 9.0,
                "4:3" => 4.0 / 3.0,
                "1:1" => 1.0,
                _ => baseW / baseH
            };
            if (baseW / baseH < targetRatio)
                frameW = Math.Ceiling(baseH * targetRatio);
            else
                frameH = Math.Ceiling(baseW / targetRatio);
        }

        double cardW = imgW;
        double cardH = imgH + chromeH;
        double imgX = (frameW - cardW) * 0.5;
        double imgY = (frameH - cardH) * 0.5 + chromeH;
        return (frameW, frameH, imgX, imgY, imgW, imgH, chromeH);
    }

    private static (SKColor[] Colors, float[] Stops) GetBeautifyGradientSpec(int preset) => preset switch
    {
        1 => ([SKColor.Parse("#0F274A"), SKColor.Parse("#1D4E89"), SKColor.Parse("#0B1B33")], [0f, 0.5f, 1f]),
        2 => ([SKColor.Parse("#1F2937"), SKColor.Parse("#111827")], [0f, 1f]),
        3 => ([SKColor.Parse("#312E81"), SKColor.Parse("#0F766E")], [0f, 1f]),
        4 => ([SKColor.Parse("#DBEAFE"), SKColor.Parse("#EFF6FF"), SKColor.Parse("#BFDBFE")], [0f, 0.5f, 1f]),
        5 => ([SKColor.Parse("#4C1D95"), SKColor.Parse("#BE185D"), SKColor.Parse("#EA580C")], [0f, 0.55f, 1f]),
        6 => ([SKColor.Parse("#064E3B"), SKColor.Parse("#0F172A"), SKColor.Parse("#1E293B")], [0f, 0.55f, 1f]),
        _ => ([], [])
    };

    private IBrush? CreateBeautifyBrush()
    {
        var (colors, stops) = GetBeautifyGradientSpec(BeautifyPreset);
        if (colors.Length == 0) return null;
        var brush = new LinearGradientBrush
        {
            StartPoint = new RelativePoint(0, 0, RelativeUnit.Relative),
            EndPoint = new RelativePoint(1, 1, RelativeUnit.Relative)
        };
        for (int i = 0; i < colors.Length; i++)
        {
            var c = colors[i];
            brush.GradientStops.Add(new GradientStop(Color.FromArgb(c.Alpha, c.Red, c.Green, c.Blue), stops[i]));
        }
        return brush;
    }

    private void UpdateLayoutMetrics()
    {
        if (!HasImage || Bounds.Width <= 10 || Bounds.Height <= 10)
        {
            _imageRect = default;
            _exportFrameRect = default;
            _scale = 1.0;
            return;
        }

        var layout = ComputeExportLayout();
        double availW = Math.Max(40, Bounds.Width - 36);
        double availH = Math.Max(40, Bounds.Height - 36);
        double baseScale = Math.Min(availW / layout.FrameW, availH / layout.FrameH);
        _scale = baseScale * ZoomFactor;

        double drawTotalW = layout.FrameW * _scale;
        double drawTotalH = layout.FrameH * _scale;
        double fx = (Bounds.Width - drawTotalW) * 0.5 + _panOffset.X;
        double fy = (Bounds.Height - drawTotalH) * 0.5 + _panOffset.Y;

        _exportFrameRect = new Rect(fx, fy, drawTotalW, drawTotalH);
        _imageRect = new Rect(
            fx + layout.ImgX * _scale,
            fy + layout.ImgY * _scale,
            layout.ImgW * _scale,
            layout.ImgH * _scale);
    }

    private Point ViewToImage(Point viewPt)
    {
        if (_scale <= 0.0001) return default;
        var src = ActiveSourceRect();
        return new Point(
            src.X + (viewPt.X - _imageRect.X) / _scale,
            src.Y + (viewPt.Y - _imageRect.Y) / _scale);
    }

    private Point ImageToView(Point imgPt)
    {
        var src = ActiveSourceRect();
        return new Point(
            _imageRect.X + (imgPt.X - src.X) * _scale,
            _imageRect.Y + (imgPt.Y - src.Y) * _scale);
    }

    private Bitmap? GetOrBuildPrivacyPatch(AnnotationItem item)
    {
        if (_sourceSkia is null || item.Tool is not (AnnotationTool.Blur or AnnotationTool.Pixelate))
            return null;
        if (_privacyPatchCache.TryGetValue(item, out var cached))
            return cached;

        var rawRect = item.GetBounds();
        int x = Math.Clamp((int)Math.Floor(rawRect.X), 0, Math.Max(0, _sourceSkia.Width - 1));
        int y = Math.Clamp((int)Math.Floor(rawRect.Y), 0, Math.Max(0, _sourceSkia.Height - 1));
        int w = Math.Clamp((int)Math.Ceiling(rawRect.Width), 1, Math.Max(1, _sourceSkia.Width - x));
        int h = Math.Clamp((int)Math.Ceiling(rawRect.Height), 1, Math.Max(1, _sourceSkia.Height - y));
        if (w < 2 || h < 2) return null;

        using var patch = new SKBitmap(w, h, SKColorType.Rgba8888, SKAlphaType.Premul);
        using (var canvas = new SKCanvas(patch))
        {
            if (item.Tool == AnnotationTool.Blur)
            {
                using var paint = new SKPaint
                {
                    ImageFilter = SKImageFilter.CreateBlur(14f, 14f, SKShaderTileMode.Clamp)
                };
                canvas.DrawBitmap(_sourceSkia, new SKRect(x, y, x + w, y + h), new SKRect(0, 0, w, h), paint);
            }
            else
            {
                int blockSize = Math.Max(8, Math.Min(24, Math.Max(w, h) / 10));
                int sw = Math.Max(1, w / blockSize);
                int sh = Math.Max(1, h / blockSize);
                using var tiny = new SKBitmap(sw, sh, SKColorType.Rgba8888, SKAlphaType.Premul);
                using (var tc = new SKCanvas(tiny))
                {
                    tc.DrawBitmap(_sourceSkia, new SKRect(x, y, x + w, y + h), new SKRect(0, 0, sw, sh));
                }
                using var nearestPaint = new SKPaint { FilterQuality = SKFilterQuality.None };
                canvas.DrawBitmap(tiny, new SKRect(0, 0, sw, sh), new SKRect(0, 0, w, h), nearestPaint);
            }
        }

        using var skImg = SKImage.FromBitmap(patch);
        using var data = skImg.Encode(SKEncodedImageFormat.Png, 100);
        using var ms = new MemoryStream(data.ToArray());
        var avaloniaBmp = new Bitmap(ms);
        _privacyPatchCache[item] = avaloniaBmp;
        return avaloniaBmp;
    }

    public override void Render(DrawingContext context)
    {
        base.Render(context);
        UpdateLayoutMetrics();

        if (_sourceBitmap is null || _sourceSkia is null)
        {
            var ft = new FormattedText(
                LocalizationService.Instance.T(
                    "Chọn ảnh từ Thư viện hoặc nhấn Chụp vùng chọn để mở Annotation Studio",
                    "Select an image from Library or take a screenshot to open Annotation Studio"),
                System.Globalization.CultureInfo.CurrentCulture,
                FlowDirection.LeftToRight,
                new Typeface("Segoe UI Variable, Segoe UI"),
                14,
                new SolidColorBrush(Color.Parse("#8C99AC")));
            context.DrawText(ft, new Point(
                Math.Max(16, (Bounds.Width - ft.Width) / 2),
                Math.Max(16, (Bounds.Height - ft.Height) / 2)));
            return;
        }

        var src = ActiveSourceRect();
        double chromeH = ChromeTitleHeight() * _scale;
        var cardRect = new Rect(_imageRect.X, _imageRect.Y - chromeH, _imageRect.Width, _imageRect.Height + chromeH);

        var bgBrush = CreateBeautifyBrush();
        if (bgBrush is not null)
        {
            context.DrawRectangle(bgBrush, null, _exportFrameRect, 14 * _scale, 14 * _scale);
            // Multi-layer soft optical drop shadow
            double r = BeautifyCornerRadius * _scale;
            context.DrawRectangle(new SolidColorBrush(Color.FromArgb(40, 0, 0, 0)), null,
                new Rect(cardRect.X - 4 * _scale, cardRect.Y + 14 * _scale, cardRect.Width + 8 * _scale, cardRect.Height + 6 * _scale), r, r);
            context.DrawRectangle(new SolidColorBrush(Color.FromArgb(72, 0, 0, 0)), null,
                new Rect(cardRect.X, cardRect.Y + 8 * _scale, cardRect.Width, cardRect.Height), r, r);
        }

        double clipRadius = bgBrush is not null ? BeautifyCornerRadius * _scale : 0;
        using (clipRadius > 0.5 ? context.PushClip(new RoundedRect(cardRect, clipRadius)) : context.PushClip(cardRect))
        {
            if (chromeH > 1)
            {
                var barRect = new Rect(cardRect.X, cardRect.Y, cardRect.Width, chromeH);
                context.FillRectangle(new SolidColorBrush(Color.Parse("#1C222D")), barRect);
                if (BeautifyWindowChrome == "macos")
                {
                    double cy = cardRect.Y + chromeH * 0.5;
                    double rad = 5.5 * _scale;
                    context.DrawEllipse(new SolidColorBrush(Color.Parse("#FF5F56")), null, new Point(cardRect.X + 18 * _scale, cy), rad, rad);
                    context.DrawEllipse(new SolidColorBrush(Color.Parse("#FFBD2E")), null, new Point(cardRect.X + 36 * _scale, cy), rad, rad);
                    context.DrawEllipse(new SolidColorBrush(Color.Parse("#27C93F")), null, new Point(cardRect.X + 54 * _scale, cy), rad, rad);
                }
                else
                {
                    var gBrush = new SolidColorBrush(Color.FromArgb(190, 226, 232, 240));
                    var gPen = new Pen(gBrush, Math.Max(1.0, 1.3 * _scale));
                    double cy = cardRect.Y + chromeH * 0.5;
                    double rx = cardRect.Right;
                    context.DrawLine(gPen, new Point(rx - 86 * _scale, cy), new Point(rx - 76 * _scale, cy));
                    context.DrawRectangle(null, gPen, new Rect(rx - 56 * _scale, cy - 4.5 * _scale, 9 * _scale, 9 * _scale));
                    context.DrawLine(gPen, new Point(rx - 26 * _scale, cy - 4.5 * _scale), new Point(rx - 17 * _scale, cy + 4.5 * _scale));
                    context.DrawLine(gPen, new Point(rx - 17 * _scale, cy - 4.5 * _scale), new Point(rx - 26 * _scale, cy + 4.5 * _scale));
                }
            }

            context.DrawImage(_sourceBitmap, src, _imageRect);

            foreach (var item in _items)
                DrawAnnotation(context, item, src, _imageRect, _scale);

            if (_activeItem is not null)
                DrawAnnotation(context, _activeItem, src, _imageRect, _scale);
        }

        // Selection box + handles
        if (_selectedItem is not null)
        {
            var sb = _selectedItem.GetBounds();
            var vr = new Rect(
                _imageRect.X + (sb.X - src.X) * _scale,
                _imageRect.Y + (sb.Y - src.Y) * _scale,
                sb.Width * _scale,
                sb.Height * _scale);
            var selPen = new Pen(new SolidColorBrush(Color.Parse("#60CDFF")), 1.5, DashStyle.Dash);
            context.DrawRectangle(null, selPen, vr.Inflate(4));

            if (_selectedItem.Tool is AnnotationTool.Arrow or AnnotationTool.Line or AnnotationTool.Rectangle
                or AnnotationTool.Ellipse or AnnotationTool.Blur or AnnotationTool.Pixelate or AnnotationTool.Redact)
            {
                var hBrush = new SolidColorBrush(Color.Parse("#60CDFF"));
                var hPen = new Pen(Brushes.Black, 1);
                var sp = ImageToView(_selectedItem.Start);
                var ep = ImageToView(_selectedItem.End);
                context.DrawEllipse(hBrush, hPen, sp, 5, 5);
                context.DrawEllipse(hBrush, hPen, ep, 5, 5);
            }
        }

        if (_showOcrBoxes && _ocrBoxes.Count > 0)
        {
            var boxFill = new SolidColorBrush(Color.FromArgb(42, 96, 205, 255));
            var boxPen = new Pen(new SolidColorBrush(Color.FromArgb(200, 96, 205, 255)), 1.25);
            foreach (var b in _ocrBoxes)
            {
                var r = new Rect(
                    _imageRect.X + (b.X - src.X) * _scale,
                    _imageRect.Y + (b.Y - src.Y) * _scale,
                    b.Width * _scale,
                    b.Height * _scale);
                context.DrawRectangle(boxFill, boxPen, r, 3, 3);
            }
        }
    }

    private void DrawAnnotation(DrawingContext ctx, AnnotationItem item, Rect src, Rect imgRect, double scale)
    {
        Point Map(Point p) => new(imgRect.X + (p.X - src.X) * scale, imgRect.Y + (p.Y - src.Y) * scale);
        var p1 = Map(item.Start);
        var p2 = Map(item.End);
        var rect = new Rect(
            Math.Min(p1.X, p2.X),
            Math.Min(p1.Y, p2.Y),
            Math.Abs(p2.X - p1.X),
            Math.Abs(p2.Y - p1.Y));

        var strokeW = Math.Max(1.2, item.StrokeWidth * scale);
        var brush = new SolidColorBrush(item.StrokeColor);
        var pen = new Pen(brush, strokeW, lineCap: PenLineCap.Round, lineJoin: PenLineJoin.Round);

        switch (item.Tool)
        {
            case AnnotationTool.Rectangle:
                ctx.DrawRectangle(null, pen, rect, 4 * scale, 4 * scale);
                break;

            case AnnotationTool.Ellipse:
                ctx.DrawEllipse(null, pen, rect.Center, rect.Width / 2, rect.Height / 2);
                break;

            case AnnotationTool.Line:
                ctx.DrawLine(pen, p1, p2);
                break;

            case AnnotationTool.Arrow:
                ctx.DrawLine(pen, p1, p2);
                var angle = Math.Atan2(p2.Y - p1.Y, p2.X - p1.X);
                var headLen = Math.Max(12, strokeW * 4.2);
                var a1 = new Point(
                    p2.X - headLen * Math.Cos(angle - Math.PI / 6),
                    p2.Y - headLen * Math.Sin(angle - Math.PI / 6));
                var a2 = new Point(
                    p2.X - headLen * Math.Cos(angle + Math.PI / 6),
                    p2.Y - headLen * Math.Sin(angle + Math.PI / 6));
                var geo = new StreamGeometry();
                using (var gc = geo.Open())
                {
                    gc.BeginFigure(p2, true);
                    gc.LineTo(a1);
                    gc.LineTo(a2);
                    gc.EndFigure(true);
                }
                ctx.DrawGeometry(brush, null, geo);
                break;

            case AnnotationTool.Freehand:
            case AnnotationTool.Highlight:
                if (item.Points.Count < 2) break;
                var drawPen = item.Tool == AnnotationTool.Highlight
                    ? new Pen(new SolidColorBrush(Color.FromArgb(115, item.StrokeColor.R, item.StrokeColor.G, item.StrokeColor.B)),
                        Math.Max(12, strokeW * 4.5), lineCap: PenLineCap.Round, lineJoin: PenLineJoin.Round)
                    : pen;
                var fg = new StreamGeometry();
                using (var gc = fg.Open())
                {
                    gc.BeginFigure(Map(item.Points[0]), false);
                    for (int i = 1; i < item.Points.Count; i++)
                        gc.LineTo(Map(item.Points[i]));
                    gc.EndFigure(false);
                }
                ctx.DrawGeometry(null, drawPen, fg);
                break;

            case AnnotationTool.Blur:
            case AnnotationTool.Pixelate:
                if (rect.Width < 4 || rect.Height < 4) break;
                var patch = item == _activeItem ? null : GetOrBuildPrivacyPatch(item);
                if (patch is not null)
                {
                    using (ctx.PushClip(new RoundedRect(rect, 4 * scale)))
                    {
                        ctx.DrawImage(patch, new Rect(0, 0, patch.PixelSize.Width, patch.PixelSize.Height), rect);
                    }
                }
                else
                {
                    // Live dragging preview outline
                    var previewFill = new SolidColorBrush(Color.FromArgb(135, 18, 28, 46));
                    var previewPen = new Pen(new SolidColorBrush(Color.Parse("#60CDFF")), 1.5, DashStyle.Dash);
                    ctx.DrawRectangle(previewFill, previewPen, rect, 4 * scale, 4 * scale);
                }
                break;

            case AnnotationTool.Redact:
                if (rect.Width < 3 || rect.Height < 3) break;
                ctx.DrawRectangle(new SolidColorBrush(Color.Parse("#090D16")), null, rect, 3 * scale, 3 * scale);
                break;

            case AnnotationTool.StepBadge:
                var rad = Math.Max(14, 16 * scale);
                ctx.DrawEllipse(brush, new Pen(Brushes.White, Math.Max(1.5, 2 * scale)), p1, rad, rad);
                var numFt = new FormattedText(
                    item.StepNumber.ToString(),
                    System.Globalization.CultureInfo.CurrentCulture,
                    FlowDirection.LeftToRight,
                    new Typeface("Segoe UI Variable, Segoe UI", FontStyle.Normal, FontWeight.Bold),
                    Math.Max(11, 14 * scale),
                    Brushes.White);
                ctx.DrawText(numFt, new Point(p1.X - numFt.Width / 2, p1.Y - numFt.Height / 2));
                break;

            case AnnotationTool.Text:
                var txt = string.IsNullOrWhiteSpace(item.Text) ? "Ghi chú" : item.Text;
                var ft = new FormattedText(
                    txt,
                    System.Globalization.CultureInfo.CurrentCulture,
                    FlowDirection.LeftToRight,
                    new Typeface("Segoe UI Variable, Segoe UI", FontStyle.Normal, FontWeight.SemiBold),
                    Math.Max(12, 20 * scale),
                    Brushes.White);
                var pill = new Rect(p1.X - 8 * scale, p1.Y - 4 * scale, ft.Width + 16 * scale, ft.Height + 8 * scale);
                ctx.DrawRectangle(new SolidColorBrush(Color.FromArgb(220, item.StrokeColor.R, item.StrokeColor.G, item.StrokeColor.B)),
                    null, pill, 6 * scale, 6 * scale);
                ctx.DrawText(ft, p1);
                break;

            case AnnotationTool.Crop:
                var cropPen = new Pen(new SolidColorBrush(Color.Parse("#60CDFF")), 2, DashStyle.Dash);
                ctx.DrawRectangle(new SolidColorBrush(Color.FromArgb(30, 96, 205, 255)), cropPen, rect);
                break;
        }
    }

    protected override void OnPointerWheelChanged(PointerWheelEventArgs e)
    {
        base.OnPointerWheelChanged(e);
        if (!HasImage) return;
        if (e.KeyModifiers.HasFlag(KeyModifiers.Control))
        {
            AdjustZoom(e.Delta.Y > 0 ? 1.12 : 1.0 / 1.12);
            e.Handled = true;
        }
    }

    protected override void OnPointerPressed(PointerPressedEventArgs e)
    {
        base.OnPointerPressed(e);
        Focus();
        if (!HasImage) return;

        var props = e.GetCurrentPoint(this).Properties;
        var viewPos = e.GetPosition(this);

        // Middle-mouse drag pans the zoomed canvas
        if (props.IsMiddleButtonPressed)
        {
            _selectDrag = SelectDragKind.Pan;
            _dragStartView = viewPos;
            _panStartOffset = _panOffset;
            e.Pointer.Capture(this);
            return;
        }
        if (!props.IsLeftButtonPressed) return;

        var imgPos = ViewToImage(viewPos);

        if (ActiveTool == AnnotationTool.Select)
        {
            // 1. Check handles of selected item first
            if (_selectedItem is not null &&
                _selectedItem.Tool is AnnotationTool.Arrow or AnnotationTool.Line or AnnotationTool.Rectangle
                    or AnnotationTool.Ellipse or AnnotationTool.Blur or AnnotationTool.Pixelate or AnnotationTool.Redact)
            {
                var sp = ImageToView(_selectedItem.Start);
                var ep = ImageToView(_selectedItem.End);
                if (Math.Abs(viewPos.X - sp.X) <= 10 && Math.Abs(viewPos.Y - sp.Y) <= 10)
                {
                    BeginSelectDrag(SelectDragKind.ResizeStart, imgPos, viewPos, e.Pointer);
                    return;
                }
                if (Math.Abs(viewPos.X - ep.X) <= 10 && Math.Abs(viewPos.Y - ep.Y) <= 10)
                {
                    BeginSelectDrag(SelectDragKind.ResizeEnd, imgPos, viewPos, e.Pointer);
                    return;
                }
            }

            // 2. Hit-test annotations top-to-bottom
            for (int i = _items.Count - 1; i >= 0; i--)
            {
                if (_items[i].GetBounds().Inflate(8).Contains(imgPos))
                {
                    _selectedItem = _items[i];
                    BeginSelectDrag(SelectDragKind.Move, imgPos, viewPos, e.Pointer);
                    InvalidateVisual();
                    AnnotationsChanged?.Invoke();
                    return;
                }
            }

            // 3. Fallback: click on an OCR block to copy its text
            if (_showOcrBoxes)
            {
                foreach (var b in _ocrBoxes)
                {
                    if (imgPos.X >= b.X && imgPos.X <= b.X + b.Width && imgPos.Y >= b.Y && imgPos.Y <= b.Y + b.Height)
                    {
                        OcrBlockClicked?.Invoke(b.Text);
                        return;
                    }
                }
            }

            _selectedItem = null;
            InvalidateVisual();
            AnnotationsChanged?.Invoke();
            return;
        }

        if (ActiveTool == AnnotationTool.StepBadge)
        {
            PushUndoSnapshot();
            var badge = new AnnotationItem
            {
                Tool = AnnotationTool.StepBadge,
                StrokeColor = ActiveColor,
                Start = imgPos,
                End = imgPos,
                StepNumber = _nextStepNumber++
            };
            _items.Add(badge);
            _selectedItem = badge;
            InvalidateVisual();
            AnnotationsChanged?.Invoke();
            return;
        }

        if (ActiveTool == AnnotationTool.Text)
        {
            TextPlacementRequested?.Invoke(viewPos, imgPos);
            return;
        }

        _selectedItem = null;
        _activeItem = new AnnotationItem
        {
            Tool = ActiveTool,
            StrokeColor = ActiveColor,
            StrokeWidth = ActiveStrokeWidth,
            Start = imgPos,
            End = imgPos,
        };
        _activeItem.Points.Add(imgPos);
        e.Pointer.Capture(this);
        InvalidateVisual();
    }

    private void BeginSelectDrag(SelectDragKind kind, Point imgPos, Point viewPos, IPointer pointer)
    {
        _selectDrag = kind;
        _dragStartImg = imgPos;
        _dragStartView = viewPos;
        _dragBeforeClone = _selectedItem?.Clone();
        PushUndoSnapshot();
        pointer.Capture(this);
    }

    protected override void OnPointerMoved(PointerEventArgs e)
    {
        base.OnPointerMoved(e);
        var viewPos = e.GetPosition(this);

        if (_selectDrag == SelectDragKind.Pan)
        {
            _panOffset = _panStartOffset + new Vector(viewPos.X - _dragStartView.X, viewPos.Y - _dragStartView.Y);
            InvalidateVisual();
            return;
        }

        if (_selectDrag != SelectDragKind.None && _selectedItem is not null)
        {
            var imgPos = ViewToImage(viewPos);
            if (_selectDrag == SelectDragKind.Move && _dragBeforeClone is not null)
            {
                double dx = imgPos.X - _dragStartImg.X;
                double dy = imgPos.Y - _dragStartImg.Y;
                _selectedItem.Start = new Point(_dragBeforeClone.Start.X + dx, _dragBeforeClone.Start.Y + dy);
                _selectedItem.End = new Point(_dragBeforeClone.End.X + dx, _dragBeforeClone.End.Y + dy);
                _selectedItem.Points.Clear();
                foreach (var pt in _dragBeforeClone.Points)
                    _selectedItem.Points.Add(new Point(pt.X + dx, pt.Y + dy));
            }
            else if (_selectDrag == SelectDragKind.ResizeStart)
            {
                _selectedItem.Start = imgPos;
            }
            else if (_selectDrag == SelectDragKind.ResizeEnd)
            {
                _selectedItem.End = imgPos;
            }

            if (_privacyPatchCache.Remove(_selectedItem, out var oldPatch))
                oldPatch.Dispose();
            InvalidateVisual();
            return;
        }

        if (_activeItem is null) return;
        var curImg = ViewToImage(viewPos);
        _activeItem.End = curImg;
        if (_activeItem.Tool is AnnotationTool.Freehand or AnnotationTool.Highlight)
        {
            _activeItem.Points.Add(curImg);
        }
        InvalidateVisual();
    }

    protected override void OnPointerReleased(PointerReleasedEventArgs e)
    {
        base.OnPointerReleased(e);
        if (_selectDrag != SelectDragKind.None)
        {
            _selectDrag = SelectDragKind.None;
            _dragBeforeClone = null;
            e.Pointer.Capture(null);
            InvalidateVisual();
            AnnotationsChanged?.Invoke();
            return;
        }

        if (_activeItem is null) return;
        e.Pointer.Capture(null);

        if (_activeItem.Tool == AnnotationTool.Crop)
        {
            ApplyNonDestructiveCrop(_activeItem);
            _activeItem = null;
            InvalidateVisual();
            AnnotationsChanged?.Invoke();
            return;
        }

        PushUndoSnapshot();
        _items.Add(_activeItem);
        _selectedItem = _activeItem;
        _activeItem = null;
        InvalidateVisual();
        AnnotationsChanged?.Invoke();
    }

    private void ApplyNonDestructiveCrop(AnnotationItem crop)
    {
        if (_sourceSkia is null) return;
        int srcW = _sourceSkia.Width;
        int srcH = _sourceSkia.Height;
        if (srcW < 16 || srcH < 16) return;

        int maxX = Math.Max(0, srcW - 16);
        int maxY = Math.Max(0, srcH - 16);
        int x = Math.Clamp((int)Math.Floor(Math.Min(crop.Start.X, crop.End.X)), 0, maxX);
        int y = Math.Clamp((int)Math.Floor(Math.Min(crop.Start.Y, crop.End.Y)), 0, maxY);
        int w = Math.Clamp((int)Math.Ceiling(Math.Abs(crop.End.X - crop.Start.X)), 16, Math.Max(16, srcW - x));
        int h = Math.Clamp((int)Math.Ceiling(Math.Abs(crop.End.Y - crop.Start.Y)), 16, Math.Max(16, srcH - y));

        PushUndoSnapshot();
        _cropRect = new Rect(x, y, w, h);
    }

    /// <summary>
    /// Renders full-resolution Beautify + Window Chrome + Real Skia Blur/Pixelate/Redact +
    /// Crisp Vector Annotations directly into a raw RGBA8888 byte buffer for zero-PNG Rust FFI export!
    /// </summary>
    public (byte[] Rgba, uint Width, uint Height)? RenderToRgbaBytes()
    {
        if (_sourceSkia is null) return null;
        var src = ActiveSourceRect();
        var layout = ComputeExportLayout();
        int outW = Math.Max(2, (int)Math.Round(layout.FrameW));
        int outH = Math.Max(2, (int)Math.Round(layout.FrameH));

        using var surface = SKSurface.Create(new SKImageInfo(outW, outH, SKColorType.Rgba8888, SKAlphaType.Premul));
        if (surface is null) return null;
        var canvas = surface.Canvas;
        canvas.Clear(SKColors.Transparent);

        var cardRect = new SKRect(
            (float)layout.ImgX,
            (float)(layout.ImgY - layout.ChromeH),
            (float)(layout.ImgX + layout.ImgW),
            (float)(layout.ImgY + layout.ImgH));
        var imgDestRect = new SKRect(
            (float)layout.ImgX,
            (float)layout.ImgY,
            (float)(layout.ImgX + layout.ImgW),
            (float)(layout.ImgY + layout.ImgH));

        var (gradColors, gradStops) = GetBeautifyGradientSpec(BeautifyPreset);
        if (gradColors.Length > 0)
        {
            using var bgPaint = new SKPaint
            {
                IsAntialias = true,
                Shader = SKShader.CreateLinearGradient(
                    new SKPoint(0, 0),
                    new SKPoint(outW, outH),
                    gradColors,
                    gradStops,
                    SKShaderTileMode.Clamp)
            };
            canvas.DrawRoundRect(new SKRect(0, 0, outW, outH), 14f, 14f, bgPaint);

            // Real Gaussian drop shadow behind framed screenshot
            using var shadowPaint = new SKPaint
            {
                IsAntialias = true,
                Color = new SKColor(0, 0, 0, 150),
                ImageFilter = SKImageFilter.CreateDropShadowOnly(0, 14, 24, 24, new SKColor(0, 0, 0, 150))
            };
            float r = (float)BeautifyCornerRadius;
            canvas.DrawRoundRect(cardRect, r, r, shadowPaint);
        }

        canvas.Save();
        if (gradColors.Length > 0 && BeautifyCornerRadius > 0.5)
        {
            using var clipPath = new SKPath();
            clipPath.AddRoundRect(cardRect, (float)BeautifyCornerRadius, (float)BeautifyCornerRadius);
            canvas.ClipPath(clipPath, antialias: true);
        }
        else
        {
            canvas.ClipRect(cardRect);
        }

        // Window chrome title bar
        if (layout.ChromeH > 1)
        {
            var barRect = new SKRect(cardRect.Left, cardRect.Top, cardRect.Right, cardRect.Top + (float)layout.ChromeH);
            using var barPaint = new SKPaint { Color = SKColor.Parse("#1C222D"), IsAntialias = true };
            canvas.DrawRect(barRect, barPaint);
            float cy = barRect.MidY;
            if (BeautifyWindowChrome == "macos")
            {
                using var pRed = new SKPaint { Color = SKColor.Parse("#FF5F56"), IsAntialias = true };
                using var pYel = new SKPaint { Color = SKColor.Parse("#FFBD2E"), IsAntialias = true };
                using var pGrn = new SKPaint { Color = SKColor.Parse("#27C93F"), IsAntialias = true };
                canvas.DrawCircle(barRect.Left + 18, cy, 5.5f, pRed);
                canvas.DrawCircle(barRect.Left + 36, cy, 5.5f, pYel);
                canvas.DrawCircle(barRect.Left + 54, cy, 5.5f, pGrn);
            }
            else
            {
                using var gPaint = new SKPaint { Color = new SKColor(226, 232, 240, 200), Style = SKPaintStyle.Stroke, StrokeWidth = 1.4f, IsAntialias = true };
                float rx = barRect.Right;
                canvas.DrawLine(rx - 86, cy, rx - 76, cy, gPaint);
                canvas.DrawRect(rx - 56, cy - 4.5f, 9, 9, gPaint);
                canvas.DrawLine(rx - 26, cy - 4.5f, rx - 17, cy + 4.5f, gPaint);
                canvas.DrawLine(rx - 17, cy - 4.5f, rx - 26, cy + 4.5f, gPaint);
            }
        }

        var skSrc = new SKRect((float)src.X, (float)src.Y, (float)src.Right, (float)src.Bottom);
        canvas.DrawBitmap(_sourceSkia, skSrc, imgDestRect);

        // Render all annotations at full native image resolution onto Skia canvas
        foreach (var item in _items)
        {
            DrawAnnotationSkia(canvas, item, src, layout.ImgX, layout.ImgY);
        }

        canvas.Restore();

        // Read back unpremultiplied RGBA8888 directly for Rust core
        var rgbaBytes = new byte[outW * outH * 4];
        var dstInfo = new SKImageInfo(outW, outH, SKColorType.Rgba8888, SKAlphaType.Unpremul);
        var gcHandle = System.Runtime.InteropServices.GCHandle.Alloc(rgbaBytes, System.Runtime.InteropServices.GCHandleType.Pinned);
        try
        {
            surface.ReadPixels(dstInfo, gcHandle.AddrOfPinnedObject(), outW * 4, 0, 0);
        }
        finally
        {
            gcHandle.Free();
        }
        return (rgbaBytes, (uint)outW, (uint)outH);
    }

    private void DrawAnnotationSkia(SKCanvas canvas, AnnotationItem item, Rect src, double ox, double oy)
    {
        if (_sourceSkia is null) return;
        SKPoint Map(Point p) => new((float)(ox + (p.X - src.X)), (float)(oy + (p.Y - src.Y)));

        var p1 = Map(item.Start);
        var p2 = Map(item.End);
        var rect = SKRect.Create(
            Math.Min(p1.X, p2.X),
            Math.Min(p1.Y, p2.Y),
            Math.Abs(p2.X - p1.X),
            Math.Abs(p2.Y - p1.Y));

        var skCol = new SKColor(item.StrokeColor.R, item.StrokeColor.G, item.StrokeColor.B, item.StrokeColor.A);
        using var strokePaint = new SKPaint
        {
            Color = skCol,
            Style = SKPaintStyle.Stroke,
            StrokeWidth = (float)Math.Max(1.5, item.StrokeWidth),
            StrokeCap = SKStrokeCap.Round,
            StrokeJoin = SKStrokeJoin.Round,
            IsAntialias = true
        };
        using var fillPaint = new SKPaint
        {
            Color = skCol,
            Style = SKPaintStyle.Fill,
            IsAntialias = true
        };

        switch (item.Tool)
        {
            case AnnotationTool.Rectangle:
                canvas.DrawRoundRect(rect, 4, 4, strokePaint);
                break;

            case AnnotationTool.Ellipse:
                canvas.DrawOval(rect, strokePaint);
                break;

            case AnnotationTool.Line:
                canvas.DrawLine(p1, p2, strokePaint);
                break;

            case AnnotationTool.Arrow:
                canvas.DrawLine(p1, p2, strokePaint);
                double angle = Math.Atan2(p2.Y - p1.Y, p2.X - p1.X);
                double headLen = Math.Max(14, item.StrokeWidth * 4.2);
                using (var path = new SKPath())
                {
                    path.MoveTo(p2);
                    path.LineTo((float)(p2.X - headLen * Math.Cos(angle - Math.PI / 6)), (float)(p2.Y - headLen * Math.Sin(angle - Math.PI / 6)));
                    path.LineTo((float)(p2.X - headLen * Math.Cos(angle + Math.PI / 6)), (float)(p2.Y - headLen * Math.Sin(angle + Math.PI / 6)));
                    path.Close();
                    canvas.DrawPath(path, fillPaint);
                }
                break;

            case AnnotationTool.Freehand:
            case AnnotationTool.Highlight:
                if (item.Points.Count < 2) break;
                if (item.Tool == AnnotationTool.Highlight)
                {
                    strokePaint.Color = new SKColor(skCol.Red, skCol.Green, skCol.Blue, 115);
                    strokePaint.StrokeWidth = (float)Math.Max(14, item.StrokeWidth * 4.5);
                }
                using (var path = new SKPath())
                {
                    path.MoveTo(Map(item.Points[0]));
                    for (int i = 1; i < item.Points.Count; i++)
                        path.LineTo(Map(item.Points[i]));
                    canvas.DrawPath(path, strokePaint);
                }
                break;

            case AnnotationTool.Blur:
                if (rect.Width < 3 || rect.Height < 3) break;
                {
                    var rawB = item.GetBounds();
                    var srcSub = new SKRect((float)rawB.X, (float)rawB.Y, (float)rawB.Right, (float)rawB.Bottom);
                    canvas.Save();
                    canvas.ClipRoundRect(new SKRoundRect(rect, 4), antialias: true);
                    using var blurPaint = new SKPaint
                    {
                        ImageFilter = SKImageFilter.CreateBlur(14f, 14f, SKShaderTileMode.Clamp)
                    };
                    canvas.DrawBitmap(_sourceSkia, srcSub, rect, blurPaint);
                    canvas.Restore();
                }
                break;

            case AnnotationTool.Pixelate:
                if (rect.Width < 3 || rect.Height < 3) break;
                {
                    var rawB = item.GetBounds();
                    int sx = Math.Clamp((int)Math.Floor(rawB.X), 0, Math.Max(0, _sourceSkia.Width - 1));
                    int sy = Math.Clamp((int)Math.Floor(rawB.Y), 0, Math.Max(0, _sourceSkia.Height - 1));
                    int sw0 = Math.Clamp((int)Math.Ceiling(rawB.Width), 1, Math.Max(1, _sourceSkia.Width - sx));
                    int sh0 = Math.Clamp((int)Math.Ceiling(rawB.Height), 1, Math.Max(1, _sourceSkia.Height - sy));
                    int block = Math.Max(8, Math.Min(24, Math.Max(sw0, sh0) / 10));
                    int tw = Math.Max(1, sw0 / block);
                    int th = Math.Max(1, sh0 / block);
                    using var tiny = new SKBitmap(tw, th, SKColorType.Rgba8888, SKAlphaType.Premul);
                    using (var tc = new SKCanvas(tiny))
                        tc.DrawBitmap(_sourceSkia, new SKRect(sx, sy, sx + sw0, sy + sh0), new SKRect(0, 0, tw, th));
                    using var nearestPaint = new SKPaint { FilterQuality = SKFilterQuality.None };
                    canvas.Save();
                    canvas.ClipRoundRect(new SKRoundRect(rect, 4), antialias: true);
                    canvas.DrawBitmap(tiny, new SKRect(0, 0, tw, th), rect, nearestPaint);
                    canvas.Restore();
                }
                break;

            case AnnotationTool.Redact:
                if (rect.Width < 3 || rect.Height < 3) break;
                using (var darkPaint = new SKPaint { Color = SKColor.Parse("#090D16"), IsAntialias = true })
                    canvas.DrawRoundRect(rect, 3, 3, darkPaint);
                break;

            case AnnotationTool.StepBadge:
                canvas.DrawCircle(p1, 16, fillPaint);
                using (var ring = new SKPaint { Color = SKColors.White, Style = SKPaintStyle.Stroke, StrokeWidth = 2, IsAntialias = true })
                    canvas.DrawCircle(p1, 16, ring);
                using (var tf = SKTypeface.FromFamilyName("Segoe UI", SKFontStyle.Bold))
                using (var txtPaint = new SKPaint { Color = SKColors.White, IsAntialias = true, Typeface = tf, TextSize = 15 })
                {
                    string num = item.StepNumber.ToString();
                    float w = txtPaint.MeasureText(num);
                    canvas.DrawText(num, p1.X - w / 2f, p1.Y + 5.5f, txtPaint);
                }
                break;

            case AnnotationTool.Text:
                {
                    var lines = (string.IsNullOrWhiteSpace(item.Text) ? "Ghi chú" : item.Text).Replace("\r\n", "\n").Split('\n');
                    using var tf = SKTypeface.FromFamilyName("Segoe UI", SKFontStyle.Bold);
                    using var txtPaint = new SKPaint { Color = SKColors.White, IsAntialias = true, Typeface = tf, TextSize = 20 };
                    float maxW = lines.Max(l => txtPaint.MeasureText(l));
                    float lineH = 26f;
                    var pillRect = SKRect.Create(p1.X - 8, p1.Y - 4, maxW + 16, lines.Length * lineH + 8);
                    using var pillPaint = new SKPaint { Color = new SKColor(skCol.Red, skCol.Green, skCol.Blue, 224), IsAntialias = true };
                    canvas.DrawRoundRect(pillRect, 6, 6, pillPaint);
                    for (int i = 0; i < lines.Length; i++)
                    {
                        canvas.DrawText(lines[i], p1.X, p1.Y + 18 + i * lineH, txtPaint);
                    }
                }
                break;
        }
    }

    protected override void OnDetachedFromVisualTree(VisualTreeAttachmentEventArgs e)
    {
        base.OnDetachedFromVisualTree(e);
        DisposeImages();
    }
}
