using System.Text.Json;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Interactivity;
using Avalonia.Layout;
using Avalonia.Media;
using Avalonia.Platform.Storage;
using Avalonia.Threading;
using MinCapture.App.Models;
using MinCapture.App.Services;

namespace MinCapture.App.Views;

public partial class SettingsView : UserControl
{
    private NativeCoreBridge? _bridge;
    private AppSettings _current = new();
    private VirtualCamDriverStatus _lastVcam = new();

    public event Action<AppSettings>? SettingsSaved;
    public event Action<string>? StatusMessage;
    public event Action? CheckUpdatesRequested;

    public SettingsView()
    {
        InitializeComponent();
    }

    public void AttachBridge(NativeCoreBridge bridge)
    {
        _bridge = bridge;
    }

    public void HandleComponentProgress(string json)
    {
        try
        {
            var ev = JsonSerializer.Deserialize<ComponentProgressEvent>(json, NativeCoreBridge.JsonOpts);
            if (ev is null) return;
            Dispatcher.UIThread.Post(() =>
            {
                ComponentProgressBar.IsVisible = ev.Stage is "downloading" or "extracting" or "verifying";
                ComponentProgressBar.Value = ev.Percent;
                ComponentProgressLabel.IsVisible = true;
                ComponentProgressLabel.Text = $"{ev.Message} ({ev.Percent:F0}%)";
            });
        }
        catch { }
    }

    public async Task LoadAllAsync()
    {
        if (_bridge is null) return;
        try
        {
            var verTask = _bridge.InvokeAsync<string>("get_app_version");
            var settingsTask = _bridge.InvokeAsync<AppSettings>("get_settings");
            var ocrTask = _bridge.InvokeAsync<OcrModelStatus>("get_ocr_model_status");
            var diagTask = _bridge.InvokeAsync<SystemComponentsReport>("inspect_system_components");
            var vcamTask = _bridge.InvokeAsync<VirtualCamDriverStatus>("broadcast_vcam_driver_status");
            var probeTask = _bridge.InvokeAsync<HardwareProbeResult>("probe_hardware");

            await Task.WhenAll(verTask, settingsTask, ocrTask, diagTask, vcamTask, probeTask);

            var ver = verTask.Result;
            var settings = settingsTask.Result;
            var ocrStatus = ocrTask.Result;
            var diag = diagTask.Result;
            var vcam = vcamTask.Result;
            var probe = probeTask.Result;

            _current = settings;
            _lastVcam = vcam;

            Dispatcher.UIThread.Post(() =>
            {
                AppVersionText.Text = $"v{ver}";
                SelectComboTag(LanguageCombo, settings.Language);
                SaveDirBox.Text = settings.SaveDir;
                FileNameTemplateBox.Text = settings.FileNameTemplate;
                SelectComboTag(ImageFormatCombo, settings.ImageFormat);
                AutoCopyCheck.IsChecked = settings.AutoCopyScreenshot;
                OpenStudioCheck.IsChecked = settings.OpenStudioAfterCapture;
                MinimizeTrayCheck.IsChecked = settings.MinimizeToTray;
                StartupCheck.IsChecked = settings.LaunchAtStartup;
                AutoUpdateCheck.IsChecked = settings.AutoCheckUpdates;

                HkRegion.Text = settings.Hotkeys.CaptureRegion;
                HkFullscreen.Text = settings.Hotkeys.CaptureFullscreen;
                HkOcr.Text = settings.Hotkeys.CaptureOcr;
                HkScroll.Text = settings.Hotkeys.CaptureScroll;
                HkColor.Text = settings.Hotkeys.CaptureColor;
                HkRecord.Text = settings.Hotkeys.RecordToggle;
                HkPin.Text = settings.Hotkeys.PinLast;

                SelectComboTag(RecFpsCombo, settings.Recorder.Fps >= 50 ? "60" : "30");
                SelectComboTag(RecEncoderCombo, settings.Recorder.Encoder);
                SelectComboTag(RecFormatCombo, settings.Recorder.Format);
                RecCqSlider.Value = Math.Clamp(settings.Recorder.QualityCq, 12u, 32u);
                RecCqVal.Text = settings.Recorder.QualityCq.ToString();

                RecMicDeviceCombo.Items.Clear();
                RecMicDeviceCombo.Items.Add(new ComboBoxItem { Tag = "", Content = "Mặc định hệ thống" });
                foreach (var mic in probe.AudioInputDevices)
                    RecMicDeviceCombo.Items.Add(new ComboBoxItem { Tag = mic, Content = mic });
                SelectComboTag(RecMicDeviceCombo, settings.Recorder.MicDevice ?? "");

                SelectComboTag(RecWebcamShapeCombo, settings.Recorder.WebcamShape);
                RecSysAudioCheck.IsChecked = settings.Recorder.CaptureSystemAudio;
                RecMicCheck.IsChecked = settings.Recorder.CaptureMicrophone;
                RecWebcamCheck.IsChecked = settings.Recorder.ShowWebcam;
                RecClicksCheck.IsChecked = settings.Recorder.ShowClickEffects;
                RecKeysCheck.IsChecked = settings.Recorder.ShowKeystrokes;
                RecHideHudCheck.IsChecked = settings.Recorder.HideHudFromCapture;

                SelectComboTag(OcrEngineCombo, settings.Ocr.Engine);
                SelectComboTag(OcrLangCombo, settings.Ocr.Language);
                OcrAutoCopyCheck.IsChecked = settings.Ocr.AutoCopy;
                OcrAutoIndexCheck.IsChecked = settings.Ocr.AutoIndexCaptures;
                OcrCodeIndentCheck.IsChecked = settings.Ocr.PreserveCodeIndent;

                OcrStatusText.Text = ocrStatus.OnnxReady
                    ? $"PP-OCRv5 ONNX sẵn sàng ({CaptureRecord.FormatBytes(ocrStatus.TotalSizeBytes)}) tại: {ocrStatus.ModelsDir}"
                    : ocrStatus.WinrtAvailable
                        ? $"Chưa tải bộ model PP-OCRv5 ONNX (đang có WinRT OCR: {string.Join(", ", ocrStatus.WinrtLanguages)})."
                        : "Chưa có bộ model PP-OCRv5 ONNX. Nhấn nút bên dưới để tải 1-click.";
                DownloadOcrBtn.Content = ocrStatus.OnnxReady ? "Tải lại Model PP-OCRv5" : "Tải Model PP-OCRv5 (1-click)";

                RenderDiagnostics(diag);
                RenderVcamDriver(vcam);
            });
        }
        catch (Exception ex)
        {
            StatusMessage?.Invoke($"Lỗi tải cài đặt: {ex.Message}");
        }
    }

    private void OnCqChanged(object? sender, RangeBaseValueChangedEventArgs e)
    {
        if (RecCqVal is not null) RecCqVal.Text = ((int)Math.Round(e.NewValue)).ToString();
    }

    private void RenderDiagnostics(SystemComponentsReport rep)
    {
        DiagnosticsList.Children.Clear();

        var items = new (string Name, string Status, string Detail)[]
        {
            (
                "DX12 GPU Compositor",
                rep.Gpu.Available ? "ok" : "missing",
                rep.Gpu.Available
                    ? $"{rep.Gpu.AdapterName} ({rep.Gpu.Backend} · {rep.Gpu.DeviceType})"
                    : rep.Gpu.Error ?? "Không tìm thấy GPU hỗ trợ DirectX 12"
            ),
            (
                "FFmpeg Video & DirectShow Engine",
                rep.FfmpegAvailable ? "ok" : "missing",
                rep.FfmpegAvailable
                    ? $"{rep.FfmpegVersion} · Encoder khuyến nghị: {rep.RecommendedEncoder}"
                    : "Chưa tìm thấy FFmpeg — nhấn 'Tải FFmpeg tự động' (đã ghim SHA-256) hoặc nhập từ máy."
            ),
            (
                "PP-OCRv5 Offline Models",
                rep.OcrReady ? "ok" : "warning",
                rep.OcrReady
                    ? "Đã cài đủ 3 tệp det.onnx + rec.onnx + dictionary (đã kiểm SHA-256)"
                    : "Đang dùng WinRT dự phòng (có thể tải PP-OCRv5 ở mục OCR phía trên)"
            ),
            (
                "Thiết bị phần cứng (Màn hình / Camera / Âm thanh)",
                "ok",
                $"{rep.MonitorsCount} màn hình · {rep.WebcamsCount} webcam · {rep.AudioOutputsCount} loa · {rep.AudioInputsCount} micro"
            ),
            (
                "MinCapture Virtual Camera COM Driver",
                rep.VcamRegistered ? "ok" : "warning",
                rep.VcamRegistered
                    ? "Đã đăng ký DirectShow 64-bit sẵn sàng cho Zoom / Chrome / OBS"
                    : "Chưa đăng ký COM driver — nhấn nút đăng ký 1-click bên dưới"
            )
        };

        foreach (var (name, status, detail) in items)
        {
            var dotColor = status switch
            {
                "ok" => Color.Parse("#34D399"),
                "warning" => Color.Parse("#FBBF24"),
                _ => Color.Parse("#F87171")
            };
            var row = new Border
            {
                Padding = new Thickness(12, 8),
                CornerRadius = new CornerRadius(7),
                Background = new SolidColorBrush(Color.FromArgb(16, 255, 255, 255)),
                Child = new Grid
                {
                    ColumnDefinitions = ColumnDefinitions.Parse("Auto,*,Auto"),
                    ColumnSpacing = 10,
                    Children =
                    {
                        new Avalonia.Controls.Shapes.Ellipse
                        {
                            Width = 8, Height = 8,
                            Fill = new SolidColorBrush(dotColor),
                            VerticalAlignment = VerticalAlignment.Center
                        },
                        new StackPanel
                        {
                            [Grid.ColumnProperty] = 1,
                            Spacing = 1,
                            Children =
                            {
                                new TextBlock { Text = name, FontWeight = FontWeight.Medium, FontSize = 13 },
                                new TextBlock { Text = detail, FontSize = 11.5, Opacity = 0.72, TextWrapping = TextWrapping.Wrap }
                            }
                        },
                        new TextBlock
                        {
                            [Grid.ColumnProperty] = 2,
                            Text = status.ToUpperInvariant(),
                            FontSize = 11,
                            FontWeight = FontWeight.SemiBold,
                            Foreground = new SolidColorBrush(dotColor),
                            VerticalAlignment = VerticalAlignment.Center
                        }
                    }
                }
            };
            DiagnosticsList.Children.Add(row);
        }

        DownloadFfmpegBtn.IsVisible = !rep.FfmpegAvailable;
    }

    private void RenderVcamDriver(VirtualCamDriverStatus st)
    {
        _lastVcam = st;
        VcamDriverDetail.Text = st.Registered
            ? $"Đã đăng ký với Windows (DirectShow) · {st.RegisteredDllPath ?? st.BundledDllPath}"
            : st.DllAvailable
                ? $"Tìm thấy driver tại {st.BundledDllPath} — nhấn 'Đăng ký Virtual Camera' (1-click) để Zoom/Chrome/OBS nhận diện."
                : "Chưa tìm thấy mincapture-vcam64.dll trong thư mục ứng dụng.";
        RegisterVcamBtn.IsEnabled = st.DllAvailable;
        UnregisterVcamBtn.IsEnabled = st.Registered;
    }

    private static void SelectComboTag(ComboBox combo, string? tag)
    {
        for (int i = 0; i < combo.Items.Count; i++)
        {
            if (combo.Items[i] is ComboBoxItem item && string.Equals(item.Tag?.ToString(), tag, StringComparison.OrdinalIgnoreCase))
            {
                combo.SelectedIndex = i;
                return;
            }
        }
        if (combo.Items.Count > 0) combo.SelectedIndex = 0;
    }

    private static string GetSelectedTag(ComboBox combo, string fallback) =>
        (combo.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? fallback;

    private async void OnBrowseSaveDirClick(object? sender, RoutedEventArgs e)
    {
        var top = TopLevel.GetTopLevel(this);
        if (top is null) return;
        var folders = await top.StorageProvider.OpenFolderPickerAsync(new FolderPickerOpenOptions
        {
            Title = "Chọn thư mục lưu ảnh & video MinCapture",
            AllowMultiple = false
        });
        if (folders.Count > 0)
        {
            SaveDirBox.Text = folders[0].Path.LocalPath;
        }
    }

    private async void OnSaveSettingsClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        try
        {
            _current.AccentTheme = "aurora-glass";
            _current.Language = GetSelectedTag(LanguageCombo, "vi");
            _current.SaveDir = SaveDirBox.Text?.Trim() ?? _current.SaveDir;
            _current.FileNameTemplate = string.IsNullOrWhiteSpace(FileNameTemplateBox.Text)
                ? "MinCapture_{YYYY}-{MM}-{DD}_{HH}-{mm}-{ss}"
                : FileNameTemplateBox.Text.Trim();
            _current.ImageFormat = GetSelectedTag(ImageFormatCombo, "png");
            _current.AutoCopyScreenshot = AutoCopyCheck.IsChecked == true;
            _current.OpenStudioAfterCapture = OpenStudioCheck.IsChecked == true;
            _current.MinimizeToTray = MinimizeTrayCheck.IsChecked == true;
            _current.LaunchAtStartup = StartupCheck.IsChecked == true;
            _current.AutoCheckUpdates = AutoUpdateCheck.IsChecked == true;

            _current.Hotkeys.CaptureRegion = HkRegion.Text?.Trim() ?? "Ctrl+Shift+A";
            _current.Hotkeys.CaptureFullscreen = HkFullscreen.Text?.Trim() ?? "Ctrl+Shift+F";
            _current.Hotkeys.CaptureOcr = HkOcr.Text?.Trim() ?? "Ctrl+Shift+O";
            _current.Hotkeys.CaptureScroll = HkScroll.Text?.Trim() ?? "Ctrl+Shift+S";
            _current.Hotkeys.CaptureColor = HkColor.Text?.Trim() ?? "Ctrl+Shift+C";
            _current.Hotkeys.RecordToggle = HkRecord.Text?.Trim() ?? "Ctrl+Shift+R";
            _current.Hotkeys.PinLast = HkPin.Text?.Trim() ?? "Ctrl+Shift+P";

            _current.Recorder.Fps = uint.TryParse(GetSelectedTag(RecFpsCombo, "60"), out var fps) ? fps : 60;
            _current.Recorder.Encoder = GetSelectedTag(RecEncoderCombo, "auto");
            _current.Recorder.Format = GetSelectedTag(RecFormatCombo, "mp4");
            _current.Recorder.QualityCq = (uint)Math.Clamp(Math.Round(RecCqSlider.Value), 12, 32);
            var micTag = GetSelectedTag(RecMicDeviceCombo, "");
            _current.Recorder.MicDevice = string.IsNullOrWhiteSpace(micTag) ? null : micTag;
            _current.Recorder.WebcamShape = GetSelectedTag(RecWebcamShapeCombo, "circle");
            _current.Recorder.CaptureSystemAudio = RecSysAudioCheck.IsChecked == true;
            _current.Recorder.CaptureMicrophone = RecMicCheck.IsChecked == true;
            _current.Recorder.ShowWebcam = RecWebcamCheck.IsChecked == true;
            _current.Recorder.ShowClickEffects = RecClicksCheck.IsChecked == true;
            _current.Recorder.ShowKeystrokes = RecKeysCheck.IsChecked == true;
            _current.Recorder.HideHudFromCapture = RecHideHudCheck.IsChecked == true;

            _current.Ocr.Engine = GetSelectedTag(OcrEngineCombo, "auto");
            _current.Ocr.Language = GetSelectedTag(OcrLangCombo, "vi-en");
            _current.Ocr.AutoCopy = OcrAutoCopyCheck.IsChecked == true;
            _current.Ocr.AutoIndexCaptures = OcrAutoIndexCheck.IsChecked == true;
            _current.Ocr.PreserveCodeIndent = OcrCodeIndentCheck.IsChecked == true;

            var saved = await _bridge.InvokeAsync<AppSettings>("save_settings", _current);
            _current = saved;
            Win32Native.SetStartupRegistry(saved.LaunchAtStartup);
            LocalizationService.Instance.Language = saved.Language;

            SaveFeedbackLabel.Text = "✓ Đã lưu cài đặt thành công";
            SettingsSaved?.Invoke(saved);
            StatusMessage?.Invoke("Đã lưu cài đặt MinCapture.");
        }
        catch (Exception ex)
        {
            SaveFeedbackLabel.Text = $"Lỗi: {ex.Message}";
        }
    }

    private async void OnOpenSaveDirClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null || string.IsNullOrWhiteSpace(SaveDirBox.Text)) return;
        try { await _bridge.InvokeVoidAsync("reveal_in_explorer", new { path = SaveDirBox.Text }); }
        catch (Exception ex) { StatusMessage?.Invoke(ex.Message); }
    }

    private async void OnDownloadOcrClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        DownloadOcrBtn.IsEnabled = false;
        OcrStatusText.Text = "Đang tải bộ model PP-OCRv5 ONNX (~16 MB) và kiểm tra SHA-256...";
        try
        {
            var st = await _bridge.InvokeAsync<OcrModelStatus>("download_ocr_models");
            OcrStatusText.Text = st.OnnxReady ? $"✓ Đã tải xong PP-OCRv5 tại {st.ModelsDir}" : "Chưa đủ tệp model ONNX.";
            StatusMessage?.Invoke("Tải model PP-OCRv5 hoàn tất.");
        }
        catch (Exception ex)
        {
            OcrStatusText.Text = $"Lỗi tải OCR model: {ex.Message}";
        }
        finally
        {
            DownloadOcrBtn.IsEnabled = true;
        }
    }

    private async void OnImportLocalOcrClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        var top = TopLevel.GetTopLevel(this);
        if (top is null) return;

        var det = await top.StorageProvider.OpenFilePickerAsync(new FilePickerOpenOptions
        {
            Title = "Bước 1/3: Chọn file Detection model (det.onnx)",
            AllowMultiple = false,
            FileTypeFilter = [new FilePickerFileType("ONNX Model") { Patterns = ["*.onnx"] }]
        });
        if (det.Count == 0) return;

        var rec = await top.StorageProvider.OpenFilePickerAsync(new FilePickerOpenOptions
        {
            Title = "Bước 2/3: Chọn file Recognition model (rec.onnx)",
            AllowMultiple = false,
            FileTypeFilter = [new FilePickerFileType("ONNX Model") { Patterns = ["*.onnx"] }]
        });
        if (rec.Count == 0) return;

        var dict = await top.StorageProvider.OpenFilePickerAsync(new FilePickerOpenOptions
        {
            Title = "Bước 3/3: Chọn file Từ điển (dict.txt hoặc inference.yml)",
            AllowMultiple = false,
            FileTypeFilter = [new FilePickerFileType("Dictionary") { Patterns = ["*.txt", "*.yml", "*.yaml"] }]
        });
        if (dict.Count == 0) return;

        try
        {
            var st = await _bridge.InvokeAsync<OcrModelStatus>("import_local_ocr_models", new
            {
                detPath = det[0].Path.LocalPath,
                recPath = rec[0].Path.LocalPath,
                dictPath = dict[0].Path.LocalPath
            });
            OcrStatusText.Text = st.OnnxReady ? $"✓ Đã nhập bộ model ONNX cục bộ tại {st.ModelsDir}" : "Nhập model chưa hoàn tất.";
            StatusMessage?.Invoke("Đã nhập model PP-OCRv5 cục bộ thành công!");
        }
        catch (Exception ex)
        {
            OcrStatusText.Text = $"Lỗi nhập model: {ex.Message}";
        }
    }

    private async void OnImportFfmpegClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        var top = TopLevel.GetTopLevel(this);
        if (top is null) return;
        var picked = await top.StorageProvider.OpenFilePickerAsync(new FilePickerOpenOptions
        {
            Title = "Chọn tệp ffmpeg.exe",
            AllowMultiple = false,
            FileTypeFilter = [new FilePickerFileType("FFmpeg") { Patterns = ["ffmpeg.exe", "*.exe"] }]
        });
        if (picked.Count == 0) return;

        try
        {
            var rep = await _bridge.InvokeAsync<SystemComponentsReport>("import_local_ffmpeg", new
            {
                sourcePath = picked[0].Path.LocalPath
            });
            RenderDiagnostics(rep);
            StatusMessage?.Invoke("Đã nhập ffmpeg.exe cục bộ thành công!");
        }
        catch (Exception ex)
        {
            StatusMessage?.Invoke($"Lỗi nhập FFmpeg: {ex.Message}");
        }
    }

    private void OnCheckUpdatesClick(object? sender, RoutedEventArgs e) => CheckUpdatesRequested?.Invoke();

    private async void OnRefreshDiagnosticsClick(object? sender, RoutedEventArgs e) => await LoadAllAsync();

    private async void OnDownloadFfmpegClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        DownloadFfmpegBtn.IsEnabled = false;
        ComponentProgressBar.IsVisible = true;
        ComponentProgressLabel.IsVisible = true;
        ComponentProgressLabel.Text = "Đang tải FFmpeg 7.1.1 x64 và kiểm tra SHA-256...";
        try
        {
            var rep = await _bridge.InvokeAsync<SystemComponentsReport>("download_ffmpeg_component");
            RenderDiagnostics(rep);
            ComponentProgressBar.IsVisible = false;
            ComponentProgressLabel.Text = "✓ Đã cài đặt FFmpeg xác thực SHA-256 thành công!";
        }
        catch (Exception ex)
        {
            ComponentProgressBar.IsVisible = false;
            ComponentProgressLabel.Text = $"Lỗi tải FFmpeg: {ex.Message}";
        }
        finally
        {
            DownloadFfmpegBtn.IsEnabled = true;
        }
    }

    private async void OnRegisterVcamClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        RegisterVcamBtn.IsEnabled = false;
        try
        {
            var st = await _bridge.InvokeAsync<VirtualCamDriverStatus>("broadcast_register_vcam");
            RenderVcamDriver(st);
            StatusMessage?.Invoke("Đã đăng ký MinCapture Virtual Camera thành công!");
        }
        catch (Exception ex)
        {
            VcamDriverDetail.Text = $"Lỗi đăng ký: {ex.Message}";
        }
        finally
        {
            RegisterVcamBtn.IsEnabled = _lastVcam.DllAvailable;
        }
    }

    private async void OnUnregisterVcamClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        UnregisterVcamBtn.IsEnabled = false;
        try
        {
            var st = await _bridge.InvokeAsync<VirtualCamDriverStatus>("broadcast_unregister_vcam");
            RenderVcamDriver(st);
            StatusMessage?.Invoke("Đã gỡ đăng ký MinCapture Virtual Camera.");
        }
        catch (Exception ex)
        {
            VcamDriverDetail.Text = $"Lỗi gỡ đăng ký: {ex.Message}";
        }
        finally
        {
            UnregisterVcamBtn.IsEnabled = _lastVcam.Registered;
        }
    }
}
