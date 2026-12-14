using System.Text.Json;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Layout;
using Avalonia.Media;
using Avalonia.Platform.Storage;
using MinCapture.App.Models;
using MinCapture.App.Services;

namespace MinCapture.App.Windows;

internal static class DialogChrome
{
    public static Window CreateFluentDialog(string title, double width, double height, Control content)
    {
        var win = new Window
        {
            Title = title,
            Width = width,
            Height = height,
            WindowStartupLocation = WindowStartupLocation.CenterOwner,
            CanResize = false,
            Background = new SolidColorBrush(Color.Parse("#0F1B2E")),
            Foreground = Brushes.White,
            Content = new Border
            {
                Padding = new Thickness(20),
                BorderBrush = new SolidColorBrush(Color.FromArgb(65, 255, 255, 255)),
                BorderThickness = new Thickness(1),
                Child = content
            }
        };
        win.Opened += (_, _) => ThemeService.Instance.ApplyAuroraGlass(win);
        return win;
    }

    public static StackPanel Labeled(string label, Control field) =>
        new()
        {
            Spacing = 5,
            Children =
            {
                new TextBlock { Text = label, FontSize = 12, Foreground = new SolidColorBrush(Color.Parse("#C4D7F0")) },
                field
            }
        };

    public static Grid SliderRow(string label, double min, double max, double value, string fmt, Action<double> onChanged)
    {
        var valText = new TextBlock
        {
            Text = value.ToString(fmt),
            FontSize = 11.5,
            FontFamily = new FontFamily("Cascadia Code, Consolas"),
            Foreground = new SolidColorBrush(Color.Parse("#A7C3E6")),
            VerticalAlignment = VerticalAlignment.Center
        };
        var slider = new Slider { Minimum = min, Maximum = max, Value = value };
        slider.ValueChanged += (_, e) =>
        {
            valText.Text = e.NewValue.ToString(fmt);
            onChanged(e.NewValue);
        };
        return new Grid
        {
            RowDefinitions = RowDefinitions.Parse("Auto,Auto"),
            Children =
            {
                new Grid
                {
                    ColumnDefinitions = ColumnDefinitions.Parse("*,Auto"),
                    Children =
                    {
                        new TextBlock { Text = label, FontSize = 12, Foreground = new SolidColorBrush(Color.Parse("#D7E6FA")) },
                        new Border { [Grid.ColumnProperty] = 1, Child = valText }
                    }
                },
                new Border { [Grid.RowProperty] = 1, Child = slider }
            }
        };
    }
}

public static class BroadcastDialogs
{
    public sealed record AddSourceResult(string Name, JsonElement Kind, SourceTransform Transform);

    public static async Task<AddSourceResult?> ShowAddSourceAsync(
        Window owner,
        string initialType,
        BroadcastDeviceInventory devices,
        uint canvasW,
        uint canvasH)
    {
        AddSourceResult? result = null;
        Window? dialog = null;

        var typeCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] types = ["display", "window", "webcam", "image", "text", "color", "media"];
        string[] labels =
        [
            "Màn hình (Windows Graphics Capture)",
            "Cửa sổ ứng dụng (Window Capture)",
            "Camera / Webcam (DirectShow / MSMF)",
            "Hình ảnh / Logo (PNG, JPG, WebP)",
            "Văn bản tiêu đề (Text Overlay)",
            "Nền màu Gradient (Obsidian / Aurora)",
            "Video / GIF lặp (Media File)"
        ];
        for (int i = 0; i < types.Length; i++)
            typeCombo.Items.Add(new ComboBoxItem { Tag = types[i], Content = labels[i] });
        typeCombo.SelectedIndex = Math.Max(0, Array.IndexOf(types, initialType));

        var nameBox = new TextBox { Watermark = "Tên hiển thị của nguồn..." };
        var detailHost = new StackPanel { Spacing = 10 };

        // Dynamic fields per source type
        var monitorCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        for (int i = 0; i < devices.Monitors.Count; i++)
        {
            var m = devices.Monitors[i];
            monitorCombo.Items.Add(new ComboBoxItem
            {
                Tag = i,
                Content = $"{m.Name} ({m.Width}×{m.Height}){(m.IsPrimary ? " ★ Chính" : "")}"
            });
        }
        if (monitorCombo.Items.Count > 0) monitorCombo.SelectedIndex = 0;
        var captureCursorCheck = new CheckBox { Content = "Hiển thị con trỏ chuột", IsChecked = true };

        var windowCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        var validWins = devices.Windows.Where(w => !w.Title.Contains("MinCapture", StringComparison.OrdinalIgnoreCase)).ToList();
        for (int i = 0; i < validWins.Count; i++)
        {
            var w = validWins[i];
            windowCombo.Items.Add(new ComboBoxItem { Tag = i, Content = $"{w.Title} ({w.ProcessName})" });
        }
        if (windowCombo.Items.Count > 0) windowCombo.SelectedIndex = 0;

        var webcamCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        for (int i = 0; i < devices.Webcams.Count; i++)
        {
            var c = devices.Webcams[i];
            webcamCombo.Items.Add(new ComboBoxItem { Tag = i, Content = c.Name });
        }
        if (webcamCombo.Items.Count > 0) webcamCombo.SelectedIndex = 0;

        var filePathBox = new TextBox { Watermark = "Đường dẫn tệp trên máy..." };
        var browseBtn = new Button { Content = "Chọn tệp..." };
        var loopCheck = new CheckBox { Content = "Lặp vô hạn (Loop)", IsChecked = true };

        var textContentBox = new TextBox { Text = "MinCapture Live Studio", Watermark = "Nội dung chữ..." };
        var textColorBox = new TextBox { Text = "#F4F6FB" };
        var textBgBox = new TextBox { Text = "#10141E" };
        var textSizeSlider = new Slider { Minimum = 16, Maximum = 96, Value = 48 };
        var textBoldCheck = new CheckBox { Content = "In đậm (Bold)", IsChecked = true };

        var colorABox = new TextBox { Text = "#0F172A" };
        var colorBBox = new TextBox { Text = "#1E3A5F" };
        var gradAngleSlider = new Slider { Minimum = 0, Maximum = 360, Value = 135 };

        string CurrentType() => (typeCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "display";

        void RebuildFields()
        {
            detailHost.Children.Clear();
            var t = CurrentType();
            switch (t)
            {
                case "display":
                    nameBox.Text = devices.Monitors.FirstOrDefault() is { } m ? $"Màn hình ({m.Width}×{m.Height})" : "Display 1";
                    detailHost.Children.Add(DialogChrome.Labeled("Chọn màn hình", monitorCombo));
                    detailHost.Children.Add(captureCursorCheck);
                    break;
                case "window":
                    nameBox.Text = validWins.FirstOrDefault()?.Title ?? "Window Capture";
                    detailHost.Children.Add(DialogChrome.Labeled("Chọn cửa sổ ứng dụng", windowCombo));
                    detailHost.Children.Add(captureCursorCheck);
                    break;
                case "webcam":
                    nameBox.Text = devices.Webcams.FirstOrDefault()?.Name ?? "Webcam";
                    detailHost.Children.Add(DialogChrome.Labeled("Chọn Camera / Webcam", webcamCombo));
                    break;
                case "image":
                case "media":
                    nameBox.Text = t == "image" ? "Hình ảnh / Logo" : "Video / GIF Media";
                    var row = new Grid { ColumnDefinitions = ColumnDefinitions.Parse("*,Auto"), ColumnSpacing = 8 };
                    row.Children.Add(filePathBox);
                    Grid.SetColumn(browseBtn, 1);
                    row.Children.Add(browseBtn);
                    detailHost.Children.Add(DialogChrome.Labeled(t == "image" ? "Tệp hình ảnh (PNG/JPG/WebP)" : "Tệp Video / GIF (MP4/WebM/GIF)", row));
                    if (t == "media") detailHost.Children.Add(loopCheck);
                    break;
                case "text":
                    nameBox.Text = "Tiêu đề Overlay";
                    detailHost.Children.Add(DialogChrome.Labeled("Nội dung văn bản", textContentBox));
                    var cRow = new Grid { ColumnDefinitions = ColumnDefinitions.Parse("*,*"), ColumnSpacing = 8 };
                    cRow.Children.Add(DialogChrome.Labeled("Màu chữ (HEX)", textColorBox));
                    var bgField = DialogChrome.Labeled("Màu nền (HEX)", textBgBox);
                    Grid.SetColumn(bgField, 1);
                    cRow.Children.Add(bgField);
                    detailHost.Children.Add(cRow);
                    detailHost.Children.Add(DialogChrome.Labeled("Cỡ chữ (px)", textSizeSlider));
                    detailHost.Children.Add(textBoldCheck);
                    break;
                case "color":
                    nameBox.Text = "Nền Gradient";
                    var gRow = new Grid { ColumnDefinitions = ColumnDefinitions.Parse("*,*"), ColumnSpacing = 8 };
                    gRow.Children.Add(DialogChrome.Labeled("Màu A (HEX)", colorABox));
                    var bField = DialogChrome.Labeled("Màu B (HEX)", colorBBox);
                    Grid.SetColumn(bField, 1);
                    gRow.Children.Add(bField);
                    detailHost.Children.Add(gRow);
                    detailHost.Children.Add(DialogChrome.Labeled("Góc chuyển màu (0-360°)", gradAngleSlider));
                    break;
            }
        }

        browseBtn.Click += async (_, _) =>
        {
            if (dialog is null) return;
            var t = CurrentType();
            var patterns = t == "image"
                ? new[] { "*.png", "*.jpg", "*.jpeg", "*.webp", "*.bmp" }
                : new[] { "*.mp4", "*.webm", "*.mkv", "*.mov", "*.gif" };
            var picked = await dialog.StorageProvider.OpenFilePickerAsync(new FilePickerOpenOptions
            {
                AllowMultiple = false,
                Title = t == "image" ? "Chọn tệp hình ảnh" : "Chọn tệp Video / GIF",
                FileTypeFilter = [new FilePickerFileType("Media") { Patterns = patterns }]
            });
            if (picked.Count > 0)
            {
                var p = picked[0].Path.LocalPath;
                filePathBox.Text = p;
                nameBox.Text = Path.GetFileNameWithoutExtension(p);
            }
        };

        typeCombo.SelectionChanged += (_, _) => RebuildFields();
        RebuildFields();

        var errText = new TextBlock { Foreground = new SolidColorBrush(Color.Parse("#F87171")), FontSize = 12, IsVisible = false };
        var cancelBtn = new Button { Content = "Hủy", Padding = new Thickness(14, 7) };
        var okBtn = new Button { Content = "Thêm nguồn", Padding = new Thickness(16, 7) };
        okBtn.Classes.Add("fluent-primary");

        cancelBtn.Click += (_, _) => dialog?.Close();
        okBtn.Click += (_, _) =>
        {
            var t = CurrentType();
            var name = string.IsNullOrWhiteSpace(nameBox.Text) ? t : nameBox.Text.Trim();
            object? kindObj = null;
            var transform = new SourceTransform { X = 0, Y = 0, Width = canvasW, Height = canvasH };

            switch (t)
            {
                case "display":
                    int mIdx = Math.Clamp(monitorCombo.SelectedIndex, 0, Math.Max(0, devices.Monitors.Count - 1));
                    var mon = mIdx < devices.Monitors.Count ? devices.Monitors[mIdx] : null;
                    kindObj = new { type = "display", monitor_id = mon?.Id, monitor_index = mIdx, capture_cursor = captureCursorCheck.IsChecked == true };
                    break;
                case "window":
                    if (validWins.Count == 0) { errText.Text = "Không có cửa sổ ứng dụng nào đang mở."; errText.IsVisible = true; return; }
                    var win = validWins[Math.Clamp(windowCombo.SelectedIndex, 0, validWins.Count - 1)];
                    kindObj = new { type = "window", hwnd = win.Hwnd, title = win.Title, process_name = win.ProcessName, capture_cursor = captureCursorCheck.IsChecked == true };
                    transform = new SourceTransform { X = 120, Y = 80, Width = canvasW * 0.75f, Height = canvasH * 0.75f };
                    break;
                case "webcam":
                    if (devices.Webcams.Count == 0) { errText.Text = "Không tìm thấy Webcam nào trên máy."; errText.IsVisible = true; return; }
                    var cam = devices.Webcams[Math.Clamp(webcamCombo.SelectedIndex, 0, devices.Webcams.Count - 1)];
                    float w = MathF.Round(canvasW * 0.24f);
                    float h = MathF.Round(w * 9f / 16f);
                    kindObj = new { type = "webcam", device_index = cam.Index, device_name = cam.Name };
                    transform = new SourceTransform { X = canvasW - w - 36, Y = canvasH - h - 36, Width = w, Height = h, FlipH = true };
                    break;
                case "image":
                    var imgPath = filePathBox.Text?.Trim() ?? "";
                    if (string.IsNullOrEmpty(imgPath) || !File.Exists(imgPath)) { errText.Text = "Vui lòng chọn tệp hình ảnh hợp lệ."; errText.IsVisible = true; return; }
                    kindObj = new { type = "image", file_path = imgPath };
                    transform = new SourceTransform { X = 80, Y = 80, Width = canvasW * 0.35f, Height = canvasH * 0.35f };
                    break;
                case "media":
                    var medPath = filePathBox.Text?.Trim() ?? "";
                    if (string.IsNullOrEmpty(medPath) || !File.Exists(medPath)) { errText.Text = "Vui lòng chọn tệp Video / GIF hợp lệ."; errText.IsVisible = true; return; }
                    kindObj = new { type = "media", file_path = medPath, looping = loopCheck.IsChecked == true };
                    break;
                case "text":
                    kindObj = new
                    {
                        type = "text",
                        content = string.IsNullOrWhiteSpace(textContentBox.Text) ? "MinCapture" : textContentBox.Text,
                        font_size = (float)textSizeSlider.Value,
                        color = string.IsNullOrWhiteSpace(textColorBox.Text) ? "#F4F6FB" : textColorBox.Text.Trim(),
                        bg_color = string.IsNullOrWhiteSpace(textBgBox.Text) ? "#10141E" : textBgBox.Text.Trim(),
                        bg_opacity = 0.75f,
                        bold = textBoldCheck.IsChecked == true
                    };
                    transform = new SourceTransform { X = 60, Y = 48, Width = 540, Height = 86 };
                    break;
                case "color":
                    kindObj = new
                    {
                        type = "color",
                        color_a = string.IsNullOrWhiteSpace(colorABox.Text) ? "#0F172A" : colorABox.Text.Trim(),
                        color_b = string.IsNullOrWhiteSpace(colorBBox.Text) ? "#1E3A5F" : colorBBox.Text.Trim(),
                        gradient_angle = (float)gradAngleSlider.Value
                    };
                    break;
            }

            if (kindObj is not null)
            {
                result = new AddSourceResult(name, JsonSerializer.SerializeToElement(kindObj), transform);
                dialog?.Close();
            }
        };

        var root = new Grid
        {
            RowDefinitions = RowDefinitions.Parse("Auto,*,Auto"),
            RowSpacing = 14,
            Children =
            {
                new TextBlock { Text = "Thêm nguồn vào cảnh (Add Source)", FontSize = 17, FontWeight = FontWeight.SemiBold },
                new ScrollViewer
                {
                    [Grid.RowProperty] = 1,
                    Content = new StackPanel
                    {
                        Spacing = 12,
                        Children =
                        {
                            DialogChrome.Labeled("Loại nguồn (Source Type)", typeCombo),
                            DialogChrome.Labeled("Tên nguồn", nameBox),
                            detailHost,
                            errText
                        }
                    }
                },
                new StackPanel
                {
                    [Grid.RowProperty] = 2,
                    Orientation = Orientation.Horizontal,
                    HorizontalAlignment = HorizontalAlignment.Right,
                    Spacing = 8,
                    Children = { cancelBtn, okBtn }
                }
            }
        };

        dialog = DialogChrome.CreateFluentDialog("Thêm nguồn Broadcast", 500, 460, root);
        await dialog.ShowDialog(owner);
        return result;
    }

    public static async Task<bool> ShowSourceFiltersAsync(Window owner, SceneSource source)
    {
        bool saved = false;
        Window? dialog = null;

        var f = source.Filters;
        var t = source.Transform;
        float opacity = f.Opacity, radius = f.CornerRadius, borderW = f.BorderWidth;
        bool chromaOn = f.ChromaKey.Enabled;
        float sim = f.ChromaKey.Similarity, smooth = f.ChromaKey.Smoothness, spill = f.ChromaKey.SpillReduction;
        float bright = f.ColorCorrection.Brightness, contrast = f.ColorCorrection.Contrast, sat = f.ColorCorrection.Saturation, gamma = f.ColorCorrection.Gamma;
        float rot = t.RotationDeg;

        var borderColorBox = new TextBox { Text = f.BorderColor };
        var chromaCheck = new CheckBox { Content = "Bật tách phông xanh (Chroma Key)", IsChecked = chromaOn };
        var chromaColorBox = new TextBox { Text = f.ChromaKey.KeyColor };
        var flipHCheck = new CheckBox { Content = "Lật ngang (Flip H)", IsChecked = t.FlipH };
        var flipVCheck = new CheckBox { Content = "Lật dọc (Flip V)", IsChecked = t.FlipV };

        var cancelBtn = new Button { Content = "Hủy", Padding = new Thickness(14, 7) };
        var okBtn = new Button { Content = "Áp dụng bộ lọc", Padding = new Thickness(16, 7) };
        okBtn.Classes.Add("fluent-primary");

        cancelBtn.Click += (_, _) => dialog?.Close();
        okBtn.Click += (_, _) =>
        {
            f.Opacity = opacity;
            f.CornerRadius = radius;
            f.BorderWidth = borderW;
            f.BorderColor = string.IsNullOrWhiteSpace(borderColorBox.Text) ? "#60CDFF" : borderColorBox.Text.Trim();
            f.ChromaKey.Enabled = chromaCheck.IsChecked == true;
            f.ChromaKey.KeyColor = string.IsNullOrWhiteSpace(chromaColorBox.Text) ? "#00FF00" : chromaColorBox.Text.Trim();
            f.ChromaKey.Similarity = sim;
            f.ChromaKey.Smoothness = smooth;
            f.ChromaKey.SpillReduction = spill;
            f.ColorCorrection.Brightness = bright;
            f.ColorCorrection.Contrast = contrast;
            f.ColorCorrection.Saturation = sat;
            f.ColorCorrection.Gamma = gamma;
            t.RotationDeg = rot;
            t.FlipH = flipHCheck.IsChecked == true;
            t.FlipV = flipVCheck.IsChecked == true;
            saved = true;
            dialog?.Close();
        };

        var stack = new StackPanel
        {
            Spacing = 11,
            Children =
            {
                new TextBlock { Text = "Biến đổi & Khung viền (Transform & Styling)", FontWeight = FontWeight.SemiBold, FontSize = 13.5 },
                DialogChrome.SliderRow("Độ mờ (Opacity)", 0.05, 1.0, opacity, "0.00", v => opacity = (float)v),
                DialogChrome.SliderRow("Bo góc (Corner Radius px)", 0, 120, radius, "0", v => radius = (float)v),
                DialogChrome.SliderRow("Độ dày viền (Border px)", 0, 20, borderW, "0.0", v => borderW = (float)v),
                DialogChrome.Labeled("Màu viền (HEX)", borderColorBox),
                DialogChrome.SliderRow("Xoay góc (Rotation°)", -180, 180, rot, "0", v => rot = (float)v),
                new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, Children = { flipHCheck, flipVCheck } },
                new Separator { Opacity = 0.2 },
                new TextBlock { Text = "Chroma Key (Green / Blue Screen)", FontWeight = FontWeight.SemiBold, FontSize = 13.5 },
                chromaCheck,
                DialogChrome.Labeled("Màu phông cần tách (HEX)", chromaColorBox),
                DialogChrome.SliderRow("Độ tương đồng (Similarity)", 0.01, 0.80, sim, "0.00", v => sim = (float)v),
                DialogChrome.SliderRow("Làm mịn biên (Smoothness)", 0.01, 0.50, smooth, "0.00", v => smooth = (float)v),
                DialogChrome.SliderRow("Khử ám xanh (Spill Reduction)", 0.0, 1.0, spill, "0.00", v => spill = (float)v),
                new Separator { Opacity = 0.2 },
                new TextBlock { Text = "Chỉnh màu (Color Correction)", FontWeight = FontWeight.SemiBold, FontSize = 13.5 },
                DialogChrome.SliderRow("Độ sáng (Brightness)", -0.5, 0.5, bright, "+0.00;-0.00;0.00", v => bright = (float)v),
                DialogChrome.SliderRow("Độ tương phản (Contrast)", 0.5, 2.0, contrast, "0.00", v => contrast = (float)v),
                DialogChrome.SliderRow("Độ bão hòa (Saturation)", 0.0, 2.0, sat, "0.00", v => sat = (float)v),
                DialogChrome.SliderRow("Gamma", 0.5, 2.0, gamma, "0.00", v => gamma = (float)v),
            }
        };

        var root = new Grid
        {
            RowDefinitions = RowDefinitions.Parse("Auto,*,Auto"),
            RowSpacing = 12,
            Children =
            {
                new TextBlock { Text = $"Bộ lọc nguồn: {source.Name}", FontSize = 17, FontWeight = FontWeight.SemiBold },
                new ScrollViewer { [Grid.RowProperty] = 1, Content = stack },
                new StackPanel
                {
                    [Grid.RowProperty] = 2,
                    Orientation = Orientation.Horizontal,
                    HorizontalAlignment = HorizontalAlignment.Right,
                    Spacing = 8,
                    Children = { cancelBtn, okBtn }
                }
            }
        };

        dialog = DialogChrome.CreateFluentDialog("Source Filters (DX12 Shader)", 500, 620, root);
        await dialog.ShowDialog(owner);
        return saved;
    }

    public static async Task<bool> ShowAudioFiltersAsync(Window owner, AudioChannelConfig ch)
    {
        bool saved = false;
        Window? dialog = null;
        var d = ch.Dsp;

        var rnnoise = new CheckBox { Content = "Khử ồn AI RNNoise 48kHz", IsChecked = d.RnnoiseEnabled };
        var gateOn = new CheckBox { Content = "Bật Noise Gate (Cắt tạp âm nền)", IsChecked = d.NoiseGateEnabled };
        float gateClose = d.GateCloseDb, gateOpen = d.GateOpenDb, gateHold = d.GateHoldMs;
        var compOn = new CheckBox { Content = "Bật Compressor (Cân bằng giọng nói)", IsChecked = d.CompressorEnabled };
        float compThresh = d.CompThresholdDb, compRatio = d.CompRatio, compMakeup = d.CompMakeupDb;
        var limOn = new CheckBox { Content = "Bật Soft Limiter (Chống rè vỡ tiếng)", IsChecked = d.LimiterEnabled };
        float limCeil = d.LimiterCeilingDb;

        var cancelBtn = new Button { Content = "Hủy", Padding = new Thickness(14, 7) };
        var okBtn = new Button { Content = "Lưu DSP", Padding = new Thickness(16, 7) };
        okBtn.Classes.Add("fluent-primary");

        cancelBtn.Click += (_, _) => dialog?.Close();
        okBtn.Click += (_, _) =>
        {
            d.RnnoiseEnabled = rnnoise.IsChecked == true;
            d.NoiseGateEnabled = gateOn.IsChecked == true;
            d.GateCloseDb = gateClose;
            d.GateOpenDb = gateOpen;
            d.GateHoldMs = gateHold;
            d.CompressorEnabled = compOn.IsChecked == true;
            d.CompThresholdDb = compThresh;
            d.CompRatio = compRatio;
            d.CompMakeupDb = compMakeup;
            d.LimiterEnabled = limOn.IsChecked == true;
            d.LimiterCeilingDb = limCeil;
            saved = true;
            dialog?.Close();
        };

        var stack = new StackPanel
        {
            Spacing = 11,
            Children =
            {
                rnnoise,
                new Separator { Opacity = 0.2 },
                gateOn,
                DialogChrome.SliderRow("Ngưỡng đóng Gate (Close dB)", -80, -10, gateClose, "0.0", v => gateClose = (float)v),
                DialogChrome.SliderRow("Ngưỡng mở Gate (Open dB)", -75, -5, gateOpen, "0.0", v => gateOpen = (float)v),
                DialogChrome.SliderRow("Thời gian giữ Gate (Hold ms)", 20, 600, gateHold, "0", v => gateHold = (float)v),
                new Separator { Opacity = 0.2 },
                compOn,
                DialogChrome.SliderRow("Ngưỡng nén (Threshold dB)", -48, -2, compThresh, "0.0", v => compThresh = (float)v),
                DialogChrome.SliderRow("Tỉ lệ nén (Ratio :1)", 1.2, 16, compRatio, "0.0", v => compRatio = (float)v),
                DialogChrome.SliderRow("Bù âm lượng (Makeup Gain dB)", 0, 18, compMakeup, "+0.0", v => compMakeup = (float)v),
                new Separator { Opacity = 0.2 },
                limOn,
                DialogChrome.SliderRow("Trần Limiter (Ceiling dB)", -12, 0, limCeil, "0.0", v => limCeil = (float)v),
            }
        };

        var root = new Grid
        {
            RowDefinitions = RowDefinitions.Parse("Auto,*,Auto"),
            RowSpacing = 12,
            Children =
            {
                new TextBlock { Text = $"Bộ lọc âm thanh DSP: {ch.Name}", FontSize = 17, FontWeight = FontWeight.SemiBold },
                new ScrollViewer { [Grid.RowProperty] = 1, Content = stack },
                new StackPanel
                {
                    [Grid.RowProperty] = 2,
                    Orientation = Orientation.Horizontal,
                    HorizontalAlignment = HorizontalAlignment.Right,
                    Spacing = 8,
                    Children = { cancelBtn, okBtn }
                }
            }
        };

        dialog = DialogChrome.CreateFluentDialog("Audio DSP Filters", 480, 580, root);
        await dialog.ShowDialog(owner);
        return saved;
    }

    public static async Task<bool> ShowAdvancedAudioAsync(Window owner, BroadcastProject project, BroadcastDeviceInventory devices)
    {
        bool saved = false;
        Window? dialog = null;

        var rowsPanel = new StackPanel { Spacing = 10 };

        void RebuildRows()
        {
            rowsPanel.Children.Clear();
            foreach (var ch in project.AudioChannels.ToList())
            {
                if (ch.Tracks.Length < 4) ch.Tracks = [true, true, false, false];
                var monoChk = new CheckBox { Content = "Mono", IsChecked = ch.Mono };
                monoChk.IsCheckedChanged += (_, _) => ch.Mono = monoChk.IsChecked == true;

                var syncBox = new TextBox { Text = ch.SyncOffsetMs.ToString(), Width = 72 };
                syncBox.TextChanged += (_, _) =>
                {
                    if (int.TryParse(syncBox.Text, out var ms)) ch.SyncOffsetMs = Math.Clamp(ms, -500, 1000);
                };

                var tracksPanel = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
                for (int t = 0; t < 4; t++)
                {
                    int idx = t;
                    var cb = new CheckBox { Content = $"T{idx + 1}", IsChecked = ch.Tracks[idx] };
                    cb.IsCheckedChanged += (_, _) => ch.Tracks[idx] = cb.IsChecked == true;
                    tracksPanel.Children.Add(cb);
                }

                var delBtn = new Button { Content = "Xóa", Padding = new Thickness(8, 3), FontSize = 11.5 };
                delBtn.Click += (_, _) =>
                {
                    if (project.AudioChannels.Count <= 1) return;
                    project.AudioChannels.Remove(ch);
                    RebuildRows();
                };

                rowsPanel.Children.Add(new Border
                {
                    Padding = new Thickness(12, 10),
                    CornerRadius = new CornerRadius(9),
                    Background = new SolidColorBrush(Color.FromArgb(20, 255, 255, 255)),
                    Child = new StackPanel
                    {
                        Spacing = 8,
                        Children =
                        {
                            new Grid
                            {
                                ColumnDefinitions = ColumnDefinitions.Parse("*,Auto"),
                                Children =
                                {
                                    new TextBlock { Text = $"{ch.Name} ({ch.Kind})", FontWeight = FontWeight.SemiBold, VerticalAlignment = VerticalAlignment.Center },
                                    new Border { [Grid.ColumnProperty] = 1, Child = delBtn }
                                }
                            },
                            new WrapPanel
                            {
                                Orientation = Orientation.Horizontal,
                                Children =
                                {
                                    new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, Margin = new Thickness(0,0,14,0), Children = { new TextBlock { Text = "Sync (ms):", VerticalAlignment = VerticalAlignment.Center, FontSize = 12 }, syncBox } },
                                    new Border { Margin = new Thickness(0,0,14,0), Child = monoChk },
                                    tracksPanel
                                }
                            }
                        }
                    }
                });
            }
        }
        RebuildRows();

        var addMicBtn = new Button { Content = "+ Thêm Micro" };
        addMicBtn.Click += (_, _) =>
        {
            project.AudioChannels.Add(new AudioChannelConfig
            {
                Id = $"mic-{Guid.NewGuid().ToString("N")[..6]}",
                Name = devices.AudioInputs.FirstOrDefault() ?? $"Microphone {project.AudioChannels.Count + 1}",
                Kind = "mic_input",
                DeviceName = devices.AudioInputs.FirstOrDefault(),
                Tracks = [true, false, true, false]
            });
            RebuildRows();
        };

        var addDesktopBtn = new Button { Content = "+ Thêm Desktop Loopback" };
        addDesktopBtn.Click += (_, _) =>
        {
            project.AudioChannels.Add(new AudioChannelConfig
            {
                Id = $"desk-{Guid.NewGuid().ToString("N")[..6]}",
                Name = devices.AudioOutputs.FirstOrDefault() ?? "Desktop Audio",
                Kind = "desktop_loopback",
                DeviceName = devices.AudioOutputs.FirstOrDefault(),
                Tracks = [true, true, false, false]
            });
            RebuildRows();
        };

        var okBtn = new Button { Content = "Lưu cấu hình âm thanh", Padding = new Thickness(16, 7) };
        okBtn.Classes.Add("fluent-primary");
        okBtn.Click += (_, _) => { saved = true; dialog?.Close(); };
        var cancelBtn = new Button { Content = "Đóng", Padding = new Thickness(14, 7) };
        cancelBtn.Click += (_, _) => dialog?.Close();

        var root = new Grid
        {
            RowDefinitions = RowDefinitions.Parse("Auto,*,Auto"),
            RowSpacing = 12,
            Children =
            {
                new Grid
                {
                    ColumnDefinitions = ColumnDefinitions.Parse("*,Auto,Auto"),
                    ColumnSpacing = 8,
                    Children =
                    {
                        new TextBlock { Text = "Thuộc tính Âm thanh Nâng cao (4-Track Routing)", FontSize = 16, FontWeight = FontWeight.SemiBold, VerticalAlignment = VerticalAlignment.Center },
                        new Border { [Grid.ColumnProperty] = 1, Child = addDesktopBtn },
                        new Border { [Grid.ColumnProperty] = 2, Child = addMicBtn }
                    }
                },
                new ScrollViewer { [Grid.RowProperty] = 1, Content = rowsPanel },
                new StackPanel
                {
                    [Grid.RowProperty] = 2,
                    Orientation = Orientation.Horizontal,
                    HorizontalAlignment = HorizontalAlignment.Right,
                    Spacing = 8,
                    Children = { cancelBtn, okBtn }
                }
            }
        };

        dialog = DialogChrome.CreateFluentDialog("Advanced Audio & 4-Track Matrix", 640, 500, root);
        await dialog.ShowDialog(owner);
        return saved;
    }

    public static async Task<bool> ShowOutputSettingsAsync(Window owner, BroadcastProject project)
    {
        bool saved = false;
        Window? dialog = null;
        var o = project.Output;

        var resCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        (string Tag, uint W, uint H, string Label)[] resOpts =
        [
            ("1280x720", 1280, 720, "1280 × 720 (HD)"),
            ("1920x1080", 1920, 1080, "1920 × 1080 (Full HD)"),
            ("2560x1440", 2560, 1440, "2560 × 1440 (2K QHD)"),
            ("3840x2160", 3840, 2160, "3840 × 2160 (4K UHD)")
        ];
        int resIdx = 1;
        for (int i = 0; i < resOpts.Length; i++)
        {
            resCombo.Items.Add(new ComboBoxItem { Tag = resOpts[i].Tag, Content = resOpts[i].Label });
            if (resOpts[i].W == project.CanvasWidth && resOpts[i].H == project.CanvasHeight) resIdx = i;
        }
        resCombo.SelectedIndex = resIdx;

        var fpsCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        fpsCombo.Items.Add(new ComboBoxItem { Tag = "30", Content = "30 FPS" });
        fpsCombo.Items.Add(new ComboBoxItem { Tag = "60", Content = "60 FPS" });
        fpsCombo.SelectedIndex = project.Fps >= 50 ? 1 : 0;

        var encCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] encs = ["auto", "h264_nvenc", "hevc_nvenc", "h264_qsv", "h264_amf", "libx264"];
        foreach (var e in encs) encCombo.Items.Add(new ComboBoxItem { Tag = e, Content = e == "auto" ? "Tự động (GPU)" : e });
        encCombo.SelectedIndex = Math.Max(0, Array.IndexOf(encs, o.Encoder));

        var rcCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] rcs = ["vbr", "cbr", "cqp"];
        foreach (var r in rcs) rcCombo.Items.Add(new ComboBoxItem { Tag = r, Content = r.ToUpperInvariant() });
        rcCombo.SelectedIndex = Math.Max(0, Array.IndexOf(rcs, o.RateControl));

        var bitrateBox = new TextBox { Text = o.BitrateKbps.ToString() };
        var cqpBox = new TextBox { Text = o.CqpLevel.ToString() };

        var contCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] conts = ["mkv", "mp4", "mov", "webm"];
        foreach (var c in conts) contCombo.Items.Add(new ComboBoxItem { Tag = c, Content = c.ToUpperInvariant() });
        contCombo.SelectedIndex = Math.Max(0, Array.IndexOf(conts, o.Container));

        var remuxChk = new CheckBox { Content = "Tự động Remux MKV → MP4 an toàn sau khi dừng ghi", IsChecked = o.AutoRemuxMp4 };
        var replaySecBox = new TextBox { Text = o.ReplayDurationSec.ToString() };
        var replayHkBox = new TextBox { Text = o.ReplayHotkey };

        var rtmpSvcCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        (string Tag, string Url, string Label)[] svcs =
        [
            ("youtube", "rtmp://a.rtmp.youtube.com/live2", "YouTube Live"),
            ("twitch", "rtmp://live.twitch.tv/app", "Twitch"),
            ("facebook", "rtmps://live-api-s.facebook.com:443/rtmp/", "Facebook Live (RTMPS)"),
            ("custom", o.Rtmp.ServerUrl, "Custom RTMP / RTMPS")
        ];
        int svcIdx = 0;
        for (int i = 0; i < svcs.Length; i++)
        {
            rtmpSvcCombo.Items.Add(new ComboBoxItem { Tag = svcs[i].Tag, Content = svcs[i].Label });
            if (svcs[i].Tag == o.Rtmp.Service) svcIdx = i;
        }
        rtmpSvcCombo.SelectedIndex = svcIdx;

        var rtmpUrlBox = new TextBox { Text = o.Rtmp.ServerUrl };
        var rtmpKeyBox = new TextBox { Text = o.Rtmp.StreamKey, PasswordChar = '•', Watermark = "Nhập Stream Key (được che ẩn)..." };
        rtmpSvcCombo.SelectionChanged += (_, _) =>
        {
            var idx = rtmpSvcCombo.SelectedIndex;
            if (idx >= 0 && idx < 3) rtmpUrlBox.Text = svcs[idx].Url;
        };

        var cancelBtn = new Button { Content = "Hủy", Padding = new Thickness(14, 7) };
        var okBtn = new Button { Content = "Lưu cài đặt đầu ra", Padding = new Thickness(16, 7) };
        okBtn.Classes.Add("fluent-primary");

        cancelBtn.Click += (_, _) => dialog?.Close();
        okBtn.Click += (_, _) =>
        {
            var selRes = resOpts[Math.Clamp(resCombo.SelectedIndex, 0, resOpts.Length - 1)];
            project.CanvasWidth = selRes.W;
            project.CanvasHeight = selRes.H;
            project.Fps = fpsCombo.SelectedIndex == 0 ? 30u : 60u;
            o.Encoder = (encCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "auto";
            o.RateControl = (rcCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "vbr";
            if (uint.TryParse(bitrateBox.Text, out var kb)) o.BitrateKbps = Math.Clamp(kb, 1000, 80000);
            if (uint.TryParse(cqpBox.Text, out var cqp)) o.CqpLevel = Math.Clamp(cqp, 12, 35);
            o.Container = (contCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "mkv";
            o.AutoRemuxMp4 = remuxChk.IsChecked == true;
            if (uint.TryParse(replaySecBox.Text, out var rsec)) o.ReplayDurationSec = Math.Clamp(rsec, 5, 180);
            o.ReplayHotkey = string.IsNullOrWhiteSpace(replayHkBox.Text) ? "Ctrl+Shift+B" : replayHkBox.Text.Trim();
            o.Rtmp.Service = (rtmpSvcCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "custom";
            o.Rtmp.ServerUrl = rtmpUrlBox.Text?.Trim() ?? "";
            o.Rtmp.StreamKey = rtmpKeyBox.Text?.Trim() ?? "";
            saved = true;
            dialog?.Close();
        };

        var grid2 = new Grid { ColumnDefinitions = ColumnDefinitions.Parse("*,*"), ColumnSpacing = 12 };
        grid2.Children.Add(DialogChrome.Labeled("Độ phân giải Canvas", resCombo));
        var fpsL = DialogChrome.Labeled("FPS", fpsCombo); Grid.SetColumn(fpsL, 1); grid2.Children.Add(fpsL);

        var grid3 = new Grid { ColumnDefinitions = ColumnDefinitions.Parse("*,*"), ColumnSpacing = 12 };
        grid3.Children.Add(DialogChrome.Labeled("Encoder Video", encCombo));
        var rcL = DialogChrome.Labeled("Rate Control", rcCombo); Grid.SetColumn(rcL, 1); grid3.Children.Add(rcL);

        var grid4 = new Grid { ColumnDefinitions = ColumnDefinitions.Parse("*,*,*"), ColumnSpacing = 10 };
        grid4.Children.Add(DialogChrome.Labeled("Bitrate (kbps)", bitrateBox));
        var cqpL = DialogChrome.Labeled("CQP (12-35)", cqpBox); Grid.SetColumn(cqpL, 1); grid4.Children.Add(cqpL);
        var contL = DialogChrome.Labeled("Container", contCombo); Grid.SetColumn(contL, 2); grid4.Children.Add(contL);

        var grid5 = new Grid { ColumnDefinitions = ColumnDefinitions.Parse("*,*"), ColumnSpacing = 12 };
        grid5.Children.Add(DialogChrome.Labeled("Replay Buffer (giây)", replaySecBox));
        var hkL = DialogChrome.Labeled("Phím tắt lưu Replay", replayHkBox); Grid.SetColumn(hkL, 1); grid5.Children.Add(hkL);

        var root = new Grid
        {
            RowDefinitions = RowDefinitions.Parse("Auto,*,Auto"),
            RowSpacing = 12,
            Children =
            {
                new TextBlock { Text = "Cài đặt đầu ra Video, Replay & Livestream RTMP", FontSize = 17, FontWeight = FontWeight.SemiBold },
                new ScrollViewer
                {
                    [Grid.RowProperty] = 1,
                    Content = new StackPanel
                    {
                        Spacing = 12,
                        Children =
                        {
                            grid2,
                            grid3,
                            grid4,
                            remuxChk,
                            new Separator { Opacity = 0.2 },
                            grid5,
                            new Separator { Opacity = 0.2 },
                            new TextBlock { Text = "Cấu hình Livestream RTMP / RTMPS", FontWeight = FontWeight.SemiBold, FontSize = 13.5 },
                            DialogChrome.Labeled("Nền tảng phát sóng", rtmpSvcCombo),
                            DialogChrome.Labeled("RTMP Server URL", rtmpUrlBox),
                            DialogChrome.Labeled("Stream Key (Bảo mật)", rtmpKeyBox)
                        }
                    }
                },
                new StackPanel
                {
                    [Grid.RowProperty] = 2,
                    Orientation = Orientation.Horizontal,
                    HorizontalAlignment = HorizontalAlignment.Right,
                    Spacing = 8,
                    Children = { cancelBtn, okBtn }
                }
            }
        };

        dialog = DialogChrome.CreateFluentDialog("Broadcast Output & RTMP Settings", 560, 620, root);
        await dialog.ShowDialog(owner);
        return saved;
    }

    public static async Task<bool> ShowEditSceneAsync(Window owner, Scene scene)
    {
        bool saved = false;
        Window? dialog = null;

        var nameBox = new TextBox { Text = scene.Name };
        var hkBox = new TextBox { Text = scene.Hotkey ?? "", Watermark = "VD: Ctrl+Alt+1 (để trống nếu không dùng)" };
        var cancelBtn = new Button { Content = "Hủy", Padding = new Thickness(14, 7) };
        var okBtn = new Button { Content = "Lưu cảnh", Padding = new Thickness(16, 7) };
        okBtn.Classes.Add("fluent-primary");

        cancelBtn.Click += (_, _) => dialog?.Close();
        okBtn.Click += (_, _) =>
        {
            if (!string.IsNullOrWhiteSpace(nameBox.Text)) scene.Name = nameBox.Text.Trim();
            scene.Hotkey = string.IsNullOrWhiteSpace(hkBox.Text) ? null : hkBox.Text.Trim();
            saved = true;
            dialog?.Close();
        };

        var root = new StackPanel
        {
            Spacing = 14,
            Children =
            {
                new TextBlock { Text = "Chỉnh sửa Cảnh (Scene)", FontSize = 16, FontWeight = FontWeight.SemiBold },
                DialogChrome.Labeled("Tên cảnh", nameBox),
                DialogChrome.Labeled("Phím tắt chuyển cảnh nhanh", hkBox),
                new StackPanel
                {
                    Orientation = Orientation.Horizontal,
                    HorizontalAlignment = HorizontalAlignment.Right,
                    Spacing = 8,
                    Children = { cancelBtn, okBtn }
                }
            }
        };

        dialog = DialogChrome.CreateFluentDialog("Sửa Cảnh", 420, 260, root);
        await dialog.ShowDialog(owner);
        return saved;
    }
}
