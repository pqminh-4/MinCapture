using System.Text.Json;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.Media;
using Avalonia.Threading;
using MinCapture.App.Controls;
using MinCapture.App.Models;
using MinCapture.App.Services;

namespace MinCapture.App.Views;

public partial class AnnotationStudioView : UserControl
{
    private NativeCoreBridge? _bridge;
    private CaptureRecord? _currentRecord;
    private List<OcrBox> _ocrBoxes = new();
    private Point _pendingTextImgPos;

    public event Action<CaptureRecord>? PinRequested;
    public event Action<string>? StatusMessage;

    public AnnotationStudioView()
    {
        InitializeComponent();

        Canvas.OcrBlockClicked += text =>
        {
            if (_bridge is null) return;
            _ = _bridge.InvokeVoidAsync("copy_text", new { text });
            StatusMessage?.Invoke($"Đã copy dòng OCR: \"{text}\"");
        };

        Canvas.AnnotationsChanged += () =>
        {
            ResetCropBtn.IsVisible = Canvas.HasCrop;
        };

        Canvas.ZoomChanged += zoom =>
        {
            ZoomLabelBtn.Content = $"{zoom * 100:F0}%";
        };

        Canvas.TextPlacementRequested += (viewPos, imgPos) =>
        {
            _pendingTextImgPos = imgPos;
            double tx = Math.Clamp(viewPos.X, 10, Math.Max(10, Canvas.Bounds.Width - 280));
            double ty = Math.Clamp(viewPos.Y, 10, Math.Max(10, Canvas.Bounds.Height - 110));
            Avalonia.Controls.Canvas.SetLeft(InlineTextHost, tx);
            Avalonia.Controls.Canvas.SetTop(InlineTextHost, ty);
            InlineTextBox.Text = "";
            InlineTextHost.IsVisible = true;
            InlineTextBox.Focus();
        };

        KeyDown += (_, e) =>
        {
            if (InlineTextHost.IsVisible) return;
            if (e.KeyModifiers.HasFlag(KeyModifiers.Control))
            {
                if (e.Key == Key.Z) { Canvas.Undo(); e.Handled = true; }
                else if (e.Key == Key.Y) { Canvas.Redo(); e.Handled = true; }
                else if (e.Key == Key.C && Canvas.HasImage) { _ = ExportAsync(true, false, true); e.Handled = true; }
                else if (e.Key == Key.S && Canvas.HasImage) { _ = ExportAsync(true, false, false); e.Handled = true; }
                else if (e.Key == Key.D0) { Canvas.ResetZoom(); e.Handled = true; }
            }
            else if (e.Key is Key.Delete or Key.Back && Canvas.HasSelection)
            {
                Canvas.DeleteSelected();
                e.Handled = true;
            }
        };
    }

    public void AttachBridge(NativeCoreBridge bridge)
    {
        _bridge = bridge;
    }

    public void LoadCapture(CaptureRecord record)
    {
        if (record.IsVideo)
        {
            StatusMessage?.Invoke("Tệp video được mở trong trình cắt Video Trimmer.");
            return;
        }
        _currentRecord = record;
        InlineTextHost.IsVisible = false;
        if (!Canvas.LoadImage(record.FilePath))
        {
            StatusMessage?.Invoke("Không thể đọc tệp ảnh để mở Annotation Studio.");
        }
        OcrOutputBox.Text = record.OcrText ?? "";
        _ocrBoxes.Clear();
        if (!string.IsNullOrWhiteSpace(record.OcrBlocksJson))
        {
            try
            {
                _ocrBoxes = JsonSerializer.Deserialize<List<OcrBox>>(record.OcrBlocksJson!, NativeCoreBridge.JsonOpts) ?? new();
            }
            catch { }
        }
        Canvas.SetOcrOverlay(_ocrBoxes, ShowOcrBoxesCheck.IsChecked == true);
        ResetCropBtn.IsVisible = false;
    }

    public void HandleCaptureOcrUpdated(string json)
    {
        try
        {
            var ev = JsonSerializer.Deserialize<CaptureOcrUpdatedEvent>(json, NativeCoreBridge.JsonOpts);
            if (ev is null || _currentRecord is null || ev.CaptureId != _currentRecord.Id) return;
            _currentRecord.OcrText = ev.OcrText;
            _currentRecord.OcrBlocksJson = ev.OcrBlocksJson;
            var boxes = string.IsNullOrWhiteSpace(ev.OcrBlocksJson)
                ? new List<OcrBox>()
                : JsonSerializer.Deserialize<List<OcrBox>>(ev.OcrBlocksJson!, NativeCoreBridge.JsonOpts) ?? new();
            Dispatcher.UIThread.Post(() =>
            {
                OcrOutputBox.Text = ev.OcrText;
                _ocrBoxes = boxes;
                Canvas.SetOcrOverlay(_ocrBoxes, ShowOcrBoxesCheck.IsChecked == true);
            });
        }
        catch { }
    }

    private void OnToolClick(object? sender, RoutedEventArgs e)
    {
        InlineTextHost.IsVisible = false;
        var clicked = sender as ToggleButton;
        ToggleButton[] all = [ToolSelect, ToolArrow, ToolRect, ToolEllipse, ToolLine, ToolPen, ToolHighlight, ToolStep, ToolText, ToolBlur, ToolPixelate, ToolRedact, ToolCrop];
        foreach (var b in all) b.IsChecked = b == clicked;

        Canvas.ActiveTool = clicked switch
        {
            var x when x == ToolSelect => AnnotationTool.Select,
            var x when x == ToolArrow => AnnotationTool.Arrow,
            var x when x == ToolRect => AnnotationTool.Rectangle,
            var x when x == ToolEllipse => AnnotationTool.Ellipse,
            var x when x == ToolLine => AnnotationTool.Line,
            var x when x == ToolPen => AnnotationTool.Freehand,
            var x when x == ToolHighlight => AnnotationTool.Highlight,
            var x when x == ToolStep => AnnotationTool.StepBadge,
            var x when x == ToolText => AnnotationTool.Text,
            var x when x == ToolBlur => AnnotationTool.Blur,
            var x when x == ToolPixelate => AnnotationTool.Pixelate,
            var x when x == ToolRedact => AnnotationTool.Redact,
            var x when x == ToolCrop => AnnotationTool.Crop,
            _ => AnnotationTool.Arrow
        };
    }

    private void OnInlineTextKeyDown(object? sender, KeyEventArgs e)
    {
        if (e.Key == Key.Escape)
        {
            InlineTextHost.IsVisible = false;
            e.Handled = true;
        }
        else if (e.Key == Key.Enter && !e.KeyModifiers.HasFlag(KeyModifiers.Shift))
        {
            CommitInlineText();
            e.Handled = true;
        }
    }

    private void OnInlineTextCommit(object? sender, RoutedEventArgs e) => CommitInlineText();
    private void OnInlineTextCancel(object? sender, RoutedEventArgs e) => InlineTextHost.IsVisible = false;

    private void CommitInlineText()
    {
        var txt = InlineTextBox.Text;
        InlineTextHost.IsVisible = false;
        if (!string.IsNullOrWhiteSpace(txt))
        {
            Canvas.AddInlineText(_pendingTextImgPos, txt);
        }
    }

    private void OnColorPick(object? sender, RoutedEventArgs e)
    {
        if (sender is Button b && b.Tag is string hex)
        {
            Canvas.ActiveColor = Color.Parse(hex);
        }
    }

    private void OnStrokeChanged(object? sender, RangeBaseValueChangedEventArgs e)
    {
        if (Canvas is null || StrokeWidthVal is null) return;
        Canvas.ActiveStrokeWidth = e.NewValue;
        StrokeWidthVal.Text = $"{e.NewValue:F1} px";
    }

    private void OnBeautifyChanged(object? sender, SelectionChangedEventArgs e)
    {
        if (Canvas is null || BeautifyPresetCombo is null) return;
        Canvas.BeautifyPreset = Math.Max(0, BeautifyPresetCombo.SelectedIndex);
        Canvas.BeautifyWindowChrome = (BeautifyChromeCombo?.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "none";
        Canvas.BeautifyAspect = (BeautifyAspectCombo?.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "auto";
        Canvas.BeautifyPadding = PaddingSlider?.Value ?? 48;
        Canvas.BeautifyCornerRadius = RadiusSlider?.Value ?? 12;
        Canvas.InvalidateVisual();
    }

    private void OnBeautifySliderChanged(object? sender, RangeBaseValueChangedEventArgs e)
    {
        if (Canvas is null || PaddingSlider is null || RadiusSlider is null) return;
        Canvas.BeautifyPadding = PaddingSlider.Value;
        Canvas.BeautifyCornerRadius = RadiusSlider.Value;
        if (PadValText is not null) PadValText.Text = $"{PaddingSlider.Value:F0} px";
        if (RadiusValText is not null) RadiusValText.Text = $"{RadiusSlider.Value:F0} px";
        Canvas.InvalidateVisual();
    }

    private void OnUndoClick(object? sender, RoutedEventArgs e) => Canvas.Undo();
    private void OnRedoClick(object? sender, RoutedEventArgs e) => Canvas.Redo();
    private void OnClearClick(object? sender, RoutedEventArgs e) => Canvas.ClearAll();
    private void OnResetCropClick(object? sender, RoutedEventArgs e) => Canvas.ResetCrop();
    private void OnResetZoomClick(object? sender, RoutedEventArgs e) => Canvas.ResetZoom();

    private async Task ExportAsync(bool copyToClipboard, bool saveAsNew, bool clipboardOnly)
    {
        if (_bridge is null || !Canvas.HasImage) return;
        var rendered = Canvas.RenderToRgbaBytes();
        if (rendered is null) return;

        try
        {
            // Direct zero-PNG / zero-base64 RGBA8 handoff to Rust FFI!
            var saved = await _bridge.SaveAnnotatedRgbaAsync(
                rendered.Value.Rgba,
                rendered.Value.Width,
                rendered.Value.Height,
                _currentRecord?.Id,
                _currentRecord?.Title,
                copyToClipboard,
                saveAsNew,
                clipboardOnly);

            if (saved is not null) _currentRecord = saved;
            StatusMessage?.Invoke(clipboardOnly
                ? "Đã sao chép ảnh đã chỉnh sửa vào Clipboard!"
                : saveAsNew ? "Đã lưu bản sao mới vào Thư viện!" : "Đã lưu đè thay đổi thành công!");
        }
        catch (Exception ex)
        {
            StatusMessage?.Invoke($"Lỗi lưu ảnh: {ex.Message}");
        }
    }

    private async void OnCopyClick(object? sender, RoutedEventArgs e) => await ExportAsync(true, false, true);
    private async void OnSaveOverwriteClick(object? sender, RoutedEventArgs e) => await ExportAsync(true, false, false);
    private async void OnSaveNewClick(object? sender, RoutedEventArgs e) => await ExportAsync(true, true, false);

    private void OnPinClick(object? sender, RoutedEventArgs e)
    {
        if (_currentRecord is not null) PinRequested?.Invoke(_currentRecord);
    }

    private async void OnRunOcrClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null || _currentRecord is null) return;
        RunOcrBtn.IsEnabled = false;
        OcrOutputBox.Text = "Đang chạy PP-OCRv5 ngoại tuyến...";
        try
        {
            var res = await _bridge.InvokeAsync<OcrResult>("ocr_capture_file", new
            {
                captureId = _currentRecord.Id,
                preserveCodeIndent = KeepCodeIndentCheck.IsChecked == true
            });
            Dispatcher.UIThread.Post(() =>
            {
                OcrOutputBox.Text = res.FullText;
                _ocrBoxes = res.Blocks;
                Canvas.SetOcrOverlay(_ocrBoxes, ShowOcrBoxesCheck.IsChecked == true);
                StatusMessage?.Invoke($"OCR hoàn tất ({res.Engine}) trong {res.ElapsedMs} ms — {res.Blocks.Count} khối chữ.");
            });
        }
        catch (Exception ex)
        {
            OcrOutputBox.Text = $"Lỗi OCR: {ex.Message}";
        }
        finally
        {
            RunOcrBtn.IsEnabled = true;
        }
    }

    private void OnToggleOcrBoxes(object? sender, RoutedEventArgs e)
    {
        Canvas?.SetOcrOverlay(_ocrBoxes, ShowOcrBoxesCheck.IsChecked == true);
    }

    private async void OnCopyOcrTextClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null || string.IsNullOrWhiteSpace(OcrOutputBox.Text)) return;
        await _bridge.InvokeVoidAsync("copy_text", new { text = OcrOutputBox.Text });
        StatusMessage?.Invoke("Đã sao chép văn bản OCR vào Clipboard!");
    }
}
