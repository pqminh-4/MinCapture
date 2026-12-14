using System.Text.Json;
using Avalonia.Controls;
using Avalonia.Controls.ApplicationLifetimes;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.Media;
using Avalonia.Threading;
using MinCapture.App.Models;
using MinCapture.App.Services;
using MinCapture.App.Windows;

namespace MinCapture.App;

public partial class MainWindow : Window
{
    private readonly NativeCoreBridge _bridge;
    private readonly GlobalHotkeyService _hotkeys;
    private readonly IClassicDesktopStyleApplicationLifetime? _desktop;
    private readonly List<PinWindow> _openPins = new();
    private RecorderHudWindow? _recorderHud;
    private InputHudWindow? _inputHud;
    private WebcamWindow? _webcamPip;
    private BroadcastPopoutWindow? _broadcastPopout;

    private readonly DispatcherTimer _toastTimer;
    private bool _minimizeToTray = true;
    private bool _allowClose;
    private bool _backgroundInitialized;
    private string _activeTag = "home";

    public MainWindow(NativeCoreBridge bridge, GlobalHotkeyService hotkeys, IClassicDesktopStyleApplicationLifetime? desktop = null)
    {
        _bridge = bridge;
        _hotkeys = hotkeys;
        _desktop = desktop;
        InitializeComponent();

        _toastTimer = new DispatcherTimer(TimeSpan.FromSeconds(3.4), DispatcherPriority.Normal, (s, _) =>
        {
            ToastBanner.IsVisible = false;
            (s as DispatcherTimer)?.Stop();
        });

        HubPage.AttachBridge(_bridge);
        BroadcastPage.AttachBridge(_bridge);
        AnnotationPage.AttachBridge(_bridge);
        VideoTrimmerPage.AttachBridge(_bridge);
        LibraryPage.AttachBridge(_bridge);
        SettingsPage.AttachBridge(_bridge);

        WireViewEvents();
        WireCoreEvents();

        LocalizationService.Instance.LanguageChanged += _ => Dispatcher.UIThread.Post(ApplyLocalization);
        ApplyLocalization();

        void StartDragIfEmpty(object? sender, PointerPressedEventArgs e)
        {
            if (e.GetCurrentPoint(this).Properties.IsLeftButtonPressed && e.Source == sender)
                BeginMoveDrag(e);
        }
        SidebarDragHeader.PointerPressed += (_, e) =>
        {
            if (e.GetCurrentPoint(this).Properties.IsLeftButtonPressed)
                BeginMoveDrag(e);
        };
        TopWindowDragStrip.PointerPressed += (_, e) =>
        {
            if (e.GetCurrentPoint(this).Properties.IsLeftButtonPressed)
                BeginMoveDrag(e);
        };
        TitleBarGrid.PointerPressed += StartDragIfEmpty;

        Opened += async (_, _) =>
        {
            ThemeService.Instance.ApplyAuroraGlass(this);
            await InitializeBackgroundAsync();
        };

        KeyDown += async (_, e) =>
        {
            if (e.Key == Key.K && e.KeyModifiers.HasFlag(KeyModifiers.Control))
            {
                e.Handled = true;
                await OpenCommandPaletteAsync();
            }
        };

        Closing += (_, e) =>
        {
            if (!_allowClose && _minimizeToTray)
            {
                e.Cancel = true;
                Hide();
                _ = BroadcastPage.DeactivatePreviewAsync();
                return;
            }
            if (!_allowClose && !_minimizeToTray)
            {
                _allowClose = true;
                CleanupChildWindows();
                _desktop?.Shutdown();
            }
        };
    }

    private void ApplyLocalization()
    {
        var loc = LocalizationService.Instance;
        NavHomeText.Text = loc.NavHome;
        NavBroadcastText.Text = loc.NavBroadcast;
        NavAnnotationText.Text = loc.NavAnnotation;
        NavLibraryText.Text = loc.NavLibrary;
        NavSettingsText.Text = loc.NavSettings;
        GlobalSearchBox.Watermark = loc.SearchPlaceholder;
    }

    public async Task InitializeBackgroundAsync()
    {
        if (_backgroundInitialized) return;
        _backgroundInitialized = true;
        await SyncHotkeysAndStatusPillsAsync();
        ScheduleStartupUpdateCheck();
    }

    private void CleanupChildWindows()
    {
        _ = BroadcastPage.DeactivatePreviewAsync();
        _broadcastPopout?.Close();
        _recorderHud?.Close();
        _inputHud?.Close();
        _webcamPip?.Close();
        foreach (var p in _openPins.ToArray()) p.Close();
    }

    public void PrepareForExit()
    {
        _allowClose = true;
        CleanupChildWindows();
        Close();
    }

    public void RestoreFromTray()
    {
        if (_desktop is not null && _desktop.MainWindow is null)
            _desktop.MainWindow = this;
        Show();
        WindowState = WindowState.Normal;
        Activate();
        if (_activeTag == "broadcast")
        {
            _ = BroadcastPage.ActivatePreviewAsync();
        }
    }

    private void WireViewEvents()
    {
        HubPage.StartCaptureRequested += mode => _ = StartOverlayCaptureAsync(mode);
        HubPage.FullscreenCaptureRequested += () => _ = CaptureFullscreenAsync();
        HubPage.NavigateToBroadcastRequested += () => NavigateTo("broadcast");
        HubPage.NavigateToLibraryRequested += () => NavigateTo("library");
        HubPage.OpenInStudioRequested += OpenRecordInStudio;
        HubPage.OpenInTrimmerRequested += OpenVideoInTrimmer;
        HubPage.PinCaptureRequested += OpenPinWindow;
        HubPage.StatusMessage += ShowToast;

        LibraryPage.OpenInStudioRequested += OpenRecordInStudio;
        LibraryPage.OpenInTrimmerRequested += OpenVideoInTrimmer;
        LibraryPage.PinCaptureRequested += OpenPinWindow;
        LibraryPage.StatusMessage += ShowToast;

        AnnotationPage.PinRequested += OpenPinWindow;
        AnnotationPage.StatusMessage += ShowToast;

        VideoTrimmerPage.BackToLibraryRequested += () => NavigateTo("library");
        VideoTrimmerPage.StatusMessage += ShowToast;

        BroadcastPage.StatusMessage += ShowToast;
        BroadcastPage.PopoutRequested += OpenBroadcastPopout;
        BroadcastPage.ProjectHotkeysChanged += async proj =>
        {
            try
            {
                var s = await _bridge.InvokeAsync<AppSettings>("get_settings");
                _hotkeys.RegisterBindings(s.Hotkeys, proj);
            }
            catch { }
        };

        SettingsPage.StatusMessage += ShowToast;
        SettingsPage.CheckUpdatesRequested += () => _ = CheckForUpdatesAsync(manual: true);
        SettingsPage.SettingsSaved += async saved =>
        {
            _minimizeToTray = saved.MinimizeToTray;
            var proj = await _bridge.InvokeAsync<BroadcastProject>("broadcast_get_project");
            _hotkeys.RegisterBindings(saved.Hotkeys, proj);
            await RefreshTopStatusPillsAsync();
        };
    }

    private void WireCoreEvents()
    {
        _bridge.CoreEventReceived += (ev, json) =>
        {
            switch (ev)
            {
                case "mincapture://broadcast-stats":
                    BroadcastPage.HandleBroadcastStats(json);
                    _broadcastPopout?.StudioView.HandleBroadcastStats(json);
                    UpdateLiveStatusPillsFromStats(json);
                    break;
                case "mincapture://broadcast-meters":
                    BroadcastPage.HandleBroadcastMeters(json);
                    _broadcastPopout?.StudioView.HandleBroadcastMeters(json);
                    break;
                case "mincapture://broadcast-project-updated":
                    BroadcastPage.HandleBroadcastProjectUpdated(json);
                    _broadcastPopout?.StudioView.HandleBroadcastProjectUpdated(json);
                    break;
                case "mincapture://broadcast-error":
                    BroadcastPage.HandleBroadcastError(json);
                    break;
                case "mincapture://component-progress":
                    SettingsPage.HandleComponentProgress(json);
                    break;
                case "mincapture://recorder-state":
                    _recorderHud?.UpdateState(json);
                    break;
                case "mincapture://audio-levels":
                    _recorderHud?.UpdateAudioLevels(json);
                    break;
                case "mincapture://input-event":
                    _inputHud?.PushInputEvent(json);
                    break;
                case "mincapture://capture-ocr-updated":
                    AnnotationPage.HandleCaptureOcrUpdated(json);
                    _ = HubPage.RefreshAsync();
                    break;
                case "mincapture://export-progress":
                    VideoTrimmerPage.HandleExportProgress(json);
                    break;
                case "mincapture://scroll-progress":
                    HandleScrollProgress(json);
                    break;
                case "mincapture://settings-updated":
                    HandleSettingsUpdated(json);
                    break;
                case "mincapture://library-updated":
                    _ = HubPage.RefreshAsync();
                    _ = LibraryPage.LoadAsync();
                    break;
            }
        };

        _hotkeys.HotkeyTriggered += action =>
        {
            Dispatcher.UIThread.Post(() => HandleGlobalHotkey(action));
        };

        _hotkeys.RegistrationConflicts += conflicts =>
        {
            var names = string.Join(", ", conflicts.Select(c => c.Combo));
            ShowToast($"Phím tắt không đăng ký được (đang bị ứng dụng khác dùng hoặc sai cú pháp): {names}");
        };
    }

    private void HandleScrollProgress(string json)
    {
        try
        {
            var ev = JsonSerializer.Deserialize<ScrollProgressEvent>(json, NativeCoreBridge.JsonOpts);
            if (ev is null) return;
            ShowToast($"Chụp cuộn: khung {ev.Frame}/{ev.MaxFrames} · chiều cao {ev.TotalHeight}px (Esc để dừng)");
        }
        catch { }
    }

    private void HandleSettingsUpdated(string json)
    {
        try
        {
            var s = JsonSerializer.Deserialize<AppSettings>(json, NativeCoreBridge.JsonOpts);
            if (s is null) return;
            _minimizeToTray = s.MinimizeToTray;
            Dispatcher.UIThread.Post(() => LocalizationService.Instance.Language = s.Language);
        }
        catch { }
    }

    private void UpdateLiveStatusPillsFromStats(string json)
    {
        try
        {
            var st = JsonSerializer.Deserialize<BroadcastRuntimeStatus>(json, NativeCoreBridge.JsonOpts);
            if (st is null) return;
            Dispatcher.UIThread.Post(() =>
            {
                PillGpuText.Text = st.PreviewActive ? $"{st.FpsActual:F0} FPS GPU" : "60 FPS GPU";
                PillVcamDot.IsVisible = st.VirtualCamActive;
                PillVcamText.Text = st.VirtualCamActive
                    ? $"Virtual Cam LIVE ({st.VirtualCamClients})"
                    : "Virtual Cam Sẵn sàng";
            });
        }
        catch { }
    }

    private async Task RefreshTopStatusPillsAsync()
    {
        try
        {
            var vcamTask = _bridge.InvokeAsync<VirtualCamDriverStatus>("broadcast_vcam_driver_status");
            var ocrTask = _bridge.InvokeAsync<OcrModelStatus>("get_ocr_model_status");
            var diagTask = _bridge.InvokeAsync<SystemComponentsReport>("inspect_system_components");
            await Task.WhenAll(vcamTask, ocrTask, diagTask);

            var vcam = vcamTask.Result;
            var ocr = ocrTask.Result;
            var diag = diagTask.Result;

            Dispatcher.UIThread.Post(() =>
            {
                PillVcamText.Text = vcam.Registered ? "Virtual Cam Sẵn sàng" : "Virtual Cam chưa cài";
                PillOcrText.Text = ocr.OnnxReady ? "PP-OCRv5" : "WinRT OCR";
                SidebarStatusText.Text = diag.Gpu.Available
                    ? $"{diag.Gpu.Backend} Sẵn sàng"
                    : "Chế độ CPU";
                SidebarStatusDot.Background = new SolidColorBrush(Color.Parse(diag.Gpu.Available ? "#34D399" : "#FBBF24"));
            });
        }
        catch { }
    }

    private void HandleGlobalHotkey(string action)
    {
        if (action.StartsWith("scene:", StringComparison.Ordinal))
        {
            var sid = action["scene:".Length..];
            _ = _bridge.InvokeVoidAsync("broadcast_trigger_transition", new { targetSceneId = sid, instant = false });
            return;
        }

        switch (action)
        {
            case "region": _ = StartOverlayCaptureAsync("region"); break;
            case "fullscreen": _ = CaptureFullscreenAsync(); break;
            case "ocr": _ = StartOverlayCaptureAsync("ocr"); break;
            case "scroll": _ = StartOverlayCaptureAsync("scroll"); break;
            case "color": _ = StartOverlayCaptureAsync("color"); break;
            case "record": _ = ToggleQuickRecordFromCommandAsync(); break;
            case "pin-last": _ = PinLatestCaptureAsync(); break;
            case "save-replay":
                _ = Task.Run(async () =>
                {
                    try
                    {
                        var rec = await _bridge.InvokeAsync<CaptureRecord>("broadcast_save_replay");
                        ShowToast($"Đã lưu Instant Replay: {rec.Title}");
                    }
                    catch (Exception ex) { ShowToast(ex.Message); }
                });
                break;
        }
    }

    public async Task ToggleQuickRecordFromCommandAsync()
    {
        if (_recorderHud is not null)
        {
            await _recorderHud.StopAndCloseAsync();
        }
        else
        {
            await StartOverlayCaptureAsync("record");
        }
    }

    private async Task SyncHotkeysAndStatusPillsAsync()
    {
        try
        {
            var settings = await _bridge.InvokeAsync<AppSettings>("get_settings");
            var proj = await _bridge.InvokeAsync<BroadcastProject>("broadcast_get_project");
            _minimizeToTray = settings.MinimizeToTray;
            Dispatcher.UIThread.Post(() => LocalizationService.Instance.Language = settings.Language);
            _hotkeys.RegisterBindings(settings.Hotkeys, proj);
            await RefreshTopStatusPillsAsync();
        }
        catch { }
    }

    private void ScheduleStartupUpdateCheck()
    {
        _ = Task.Run(async () =>
        {
            await Task.Delay(TimeSpan.FromSeconds(8));
            try
            {
                var settings = await _bridge.InvokeAsync<AppSettings>("get_settings");
                if (settings.AutoCheckUpdates)
                {
                    await CheckForUpdatesAsync(manual: false);
                }
            }
            catch { }
        });
    }

    public async Task CheckForUpdatesAsync(bool manual)
    {
        try
        {
            if (manual) ShowToast("Đang kiểm tra bản cập nhật mới (GitHub Releases + Ed25519)...");
            var res = await _bridge.InvokeAsync<UpdateCheckResult>("check_for_updates", new { ignoreSkipped = manual });
            if (res.Available)
            {
                await Dispatcher.UIThread.InvokeAsync(async () =>
                {
                    RestoreFromTray();
                    await UtilityDialogs.ShowUpdateDialogAsync(this, _bridge, res);
                });
            }
            else if (manual)
            {
                ShowToast($"Bạn đang dùng phiên bản mới nhất (v{res.CurrentVersion}).");
            }
        }
        catch (Exception ex)
        {
            if (manual) ShowToast($"Không thể kiểm tra cập nhật: {ex.Message}");
        }
    }

    private async Task OpenCommandPaletteAsync()
    {
        var (actionId, searchQuery) = await UtilityDialogs.ShowCommandPaletteAsync(this);
        if (!string.IsNullOrWhiteSpace(searchQuery))
        {
            NavigateTo("library");
            LibraryPage.ApplyExternalSearch(searchQuery);
            return;
        }
        if (string.IsNullOrWhiteSpace(actionId)) return;

        if (actionId.StartsWith("nav:", StringComparison.Ordinal))
        {
            NavigateTo(actionId["nav:".Length..]);
            return;
        }

        switch (actionId)
        {
            case "check-updates": await CheckForUpdatesAsync(manual: true); break;
            default: HandleGlobalHotkey(actionId); break;
        }
    }

    private void OnNavButtonClick(object? sender, RoutedEventArgs e)
    {
        if (sender is Button btn && btn.Tag is string tag)
        {
            NavigateTo(tag);
        }
    }

    public void NavigateTo(string tag)
    {
        _activeTag = tag;
        Button[] navButtons = [NavHomeBtn, NavBroadcastBtn, NavAnnotationBtn, NavLibraryBtn, NavSettingsBtn];
        foreach (var btn in navButtons)
        {
            btn.Classes.Set("active", string.Equals(btn.Tag?.ToString(), tag, StringComparison.OrdinalIgnoreCase));
        }

        HubPage.IsVisible = tag == "home";
        BroadcastPage.IsVisible = tag == "broadcast";
        AnnotationPage.IsVisible = tag == "annotation";
        VideoTrimmerPage.IsVisible = tag == "trimmer";
        LibraryPage.IsVisible = tag == "library";
        SettingsPage.IsVisible = tag == "settings";

        if (tag == "broadcast")
        {
            _ = BroadcastPage.ActivatePreviewAsync();
        }
        else
        {
            _ = BroadcastPage.DeactivatePreviewAsync();
        }

        if (tag == "home") _ = HubPage.RefreshAsync();
        if (tag == "library") _ = LibraryPage.LoadAsync();
        if (tag == "settings") _ = SettingsPage.LoadAllAsync();
    }

    private void OpenRecordInStudio(CaptureRecord record)
    {
        if (record.IsVideo)
        {
            OpenVideoInTrimmer(record);
            return;
        }
        RestoreFromTray();
        AnnotationPage.LoadCapture(record);
        NavigateTo("annotation");
    }

    private void OpenVideoInTrimmer(CaptureRecord record)
    {
        RestoreFromTray();
        VideoTrimmerPage.LoadVideo(record);
        NavigateTo("trimmer");
    }

    private void OpenPinWindow(CaptureRecord record)
    {
        if (record.IsVideo)
        {
            ShowToast("Không thể ghim tệp video — hãy mở trong Video Trimmer.");
            return;
        }
        Dispatcher.UIThread.Post(() =>
        {
            var pin = new PinWindow(_bridge, record);
            _openPins.Add(pin);
            pin.Closed += (_, _) => _openPins.Remove(pin);
            pin.Show();
        });
    }

    public async Task PinLatestCaptureAsync()
    {
        try
        {
            var items = await _bridge.InvokeAsync<List<CaptureRecord>>("list_captures", new { limit = 12, offset = 0 });
            var img = items.FirstOrDefault(c => !c.IsVideo);
            if (img is not null) OpenPinWindow(img);
            else ShowToast("Chưa có ảnh chụp nào để ghim.");
        }
        catch { }
    }

    private void OpenBroadcastPopout()
    {
        if (_broadcastPopout is not null)
        {
            _broadcastPopout.Activate();
            return;
        }
        _broadcastPopout = new BroadcastPopoutWindow(_bridge);
        _broadcastPopout.StatusMessage += ShowToast;
        _broadcastPopout.ProjectHotkeysChanged += async proj =>
        {
            try
            {
                var s = await _bridge.InvokeAsync<AppSettings>("get_settings");
                _hotkeys.RegisterBindings(s.Hotkeys, proj);
            }
            catch { }
        };
        _broadcastPopout.Closed += (_, _) => _broadcastPopout = null;
        _broadcastPopout.Show();
    }

    private async Task ApplyCaptureDelayAsync()
    {
        uint delay = HubPage.SelectedDelaySeconds;
        if (delay == 0) return;
        for (uint rem = delay; rem > 0; rem--)
        {
            ShowToast($"Hẹn giờ chụp: còn {rem} giây...");
            await Task.Delay(1000);
        }
    }

    public async Task CaptureFullscreenAsync()
    {
        uint? monitorId = null;
        bool captureAll = false;

        try
        {
            var monitors = await _bridge.InvokeAsync<List<MonitorInfo>>("list_monitors");
            if (monitors.Count > 1 && IsVisible)
            {
                var picked = await UtilityDialogs.ShowMonitorPickerAsync(this, monitors);
                if (picked is null) return;
                monitorId = picked.MonitorId;
                captureAll = picked.CaptureAll;
            }
        }
        catch { }

        await ApplyCaptureDelayAsync();

        var wasVisible = IsVisible && WindowState != WindowState.Minimized;
        var hwnd = TryGetPlatformHandle()?.Handle ?? nint.Zero;
        if (wasVisible)
        {
            Win32Native.DisableDwmTransitions(hwnd, true);
            Hide();
            await Task.Delay(50);
        }

        try
        {
            var rec = await _bridge.InvokeAsync<CaptureRecord>("capture_fullscreen_now", new { monitorId, captureAll });
            var settings = await _bridge.InvokeAsync<AppSettings>("get_settings");
            Dispatcher.UIThread.Post(() =>
            {
                if (hwnd != nint.Zero) Win32Native.DisableDwmTransitions(hwnd, false);
                if (settings.OpenStudioAfterCapture)
                {
                    OpenRecordInStudio(rec);
                }
                else if (wasVisible)
                {
                    RestoreFromTray();
                }
                ShowToast($"Đã chụp toàn màn hình: {rec.Title}");
            });
        }
        catch (Exception ex)
        {
            Dispatcher.UIThread.Post(() =>
            {
                if (hwnd != nint.Zero) Win32Native.DisableDwmTransitions(hwnd, false);
                if (wasVisible) RestoreFromTray();
                ShowToast($"Lỗi chụp toàn màn hình: {ex.Message}");
            });
        }
    }

    public async Task StartOverlayCaptureAsync(string mode)
    {
        if (mode != "record")
            await ApplyCaptureDelayAsync();

        var wasVisible = IsVisible && WindowState != WindowState.Minimized;
        var hwnd = TryGetPlatformHandle()?.Handle ?? nint.Zero;
        if (wasVisible)
        {
            Win32Native.DisableDwmTransitions(hwnd, true);
            Hide();
            await Task.Delay(50);
        }

        try
        {
            var session = await _bridge.InvokeAsync<CaptureSessionPayload>("start_capture_session", new { mode });
            Dispatcher.UIThread.Post(() =>
            {
                var overlay = new OverlayWindow(_bridge, session);
                overlay.Cancelled += () =>
                {
                    _ = _bridge.InvokeVoidAsync("discard_capture_session", new { sessionId = session.SessionId });
                    if (hwnd != nint.Zero) Win32Native.DisableDwmTransitions(hwnd, false);
                    if (wasVisible) RestoreFromTray();
                };
                overlay.Completed += async res =>
                {
                    if (hwnd != nint.Zero) Win32Native.DisableDwmTransitions(hwnd, false);
                    await HandleOverlayResultAsync(res, wasVisible);
                };
                overlay.Show();
            });
        }
        catch (Exception ex)
        {
            Dispatcher.UIThread.Post(() =>
            {
                if (hwnd != nint.Zero) Win32Native.DisableDwmTransitions(hwnd, false);
                if (wasVisible) RestoreFromTray();
                ShowToast($"Lỗi mở lớp phủ chụp: {ex.Message}");
            });
        }
    }

    private async Task HandleOverlayResultAsync(OverlayCommitResult res, bool restoreMainIfNeeded)
    {
        try
        {
            switch (res.Action)
            {
                case "color":
                    if (!string.IsNullOrWhiteSpace(res.SampledHex))
                    {
                        await _bridge.InvokeVoidAsync("copy_text", new { text = res.SampledHex });
                        await _bridge.InvokeVoidAsync("discard_capture_session", new { sessionId = res.SessionId });
                        if (restoreMainIfNeeded) Dispatcher.UIThread.Post(RestoreFromTray);
                        ShowToast($"Đã sao chép mã màu {res.SampledHex} vào Clipboard!");
                    }
                    break;

                case "ocr":
                    var ocrRes = await _bridge.InvokeAsync<OcrResult>("ocr_session_region", new
                    {
                        sessionId = res.SessionId,
                        x = res.X,
                        y = res.Y,
                        width = res.Width,
                        height = res.Height
                    });
                    await _bridge.InvokeVoidAsync("discard_capture_session", new { sessionId = res.SessionId });
                    if (restoreMainIfNeeded) Dispatcher.UIThread.Post(RestoreFromTray);
                    ShowToast(string.IsNullOrWhiteSpace(ocrRes.FullText)
                        ? "Không nhận diện được chữ trong vùng chọn."
                        : $"OCR ({ocrRes.Engine}, {ocrRes.ElapsedMs}ms) — Đã copy {ocrRes.FullText.Length} ký tự!");
                    break;

                case "qr":
                    var qr = await _bridge.InvokeAsync<string?>("scan_qr_in_session", new
                    {
                        sessionId = res.SessionId,
                        x = res.X,
                        y = res.Y,
                        width = res.Width,
                        height = res.Height
                    });
                    await _bridge.InvokeVoidAsync("discard_capture_session", new { sessionId = res.SessionId });
                    if (restoreMainIfNeeded) Dispatcher.UIThread.Post(RestoreFromTray);
                    if (!string.IsNullOrWhiteSpace(qr))
                    {
                        await _bridge.InvokeVoidAsync("copy_text", new { text = qr });
                        ShowToast($"Mã QR đã sao chép: {qr}");
                    }
                    else
                    {
                        ShowToast("Không tìm thấy mã QR trong vùng đã chọn.");
                    }
                    break;

                case "scroll":
                    await _bridge.InvokeVoidAsync("discard_capture_session", new { sessionId = res.SessionId });
                    await Task.Delay(180);
                    var scrollRec = await _bridge.InvokeAsync<CaptureRecord>("run_scrolling_capture", new
                    {
                        x = res.AbsX,
                        y = res.AbsY,
                        width = res.Width,
                        height = res.Height,
                        maxFrames = 18,
                        stepDelayMs = 260
                    });
                    Dispatcher.UIThread.Post(() => OpenRecordInStudio(scrollRec));
                    ShowToast($"Chụp cuộn hoàn tất ({scrollRec.Width}×{scrollRec.Height})!");
                    break;

                case "record":
                    await _bridge.InvokeVoidAsync("discard_capture_session", new { sessionId = res.SessionId });
                    await StartQuickRecordingAsync(res.AbsX, res.AbsY, res.Width, res.Height);
                    break;

                default:
                    var rec = await _bridge.InvokeAsync<CaptureRecord>("commit_region_capture", new
                    {
                        sessionId = res.SessionId,
                        x = res.X,
                        y = res.Y,
                        width = res.Width,
                        height = res.Height,
                        action = res.Action,
                        sourceApp = res.SourceApp
                    });
                    if (res.Action == "pin")
                    {
                        OpenPinWindow(rec);
                    }
                    else if (res.Action == "studio")
                    {
                        Dispatcher.UIThread.Post(() => OpenRecordInStudio(rec));
                    }
                    else
                    {
                        if (restoreMainIfNeeded) Dispatcher.UIThread.Post(RestoreFromTray);
                        ShowToast(res.Action == "copy" ? "Đã sao chép ảnh chụp vào Clipboard!" : $"Đã lưu ảnh: {rec.Title}");
                    }
                    break;
            }
        }
        catch (Exception ex)
        {
            if (restoreMainIfNeeded) Dispatcher.UIThread.Post(RestoreFromTray);
            ShowToast($"Lỗi xử lý ảnh chụp: {ex.Message}");
        }
    }

    private async Task StartQuickRecordingAsync(int x, int y, uint width, uint height)
    {
        var settings = await _bridge.InvokeAsync<AppSettings>("get_settings");
        await _bridge.InvokeAsync<RecordingStatePayload>("start_recording", new { x, y, width, height });

        Dispatcher.UIThread.Post(() =>
        {
            bool wantInputHud = settings.Recorder.ShowKeystrokes || settings.Recorder.ShowClickEffects;
            bool wantWebcam = settings.Recorder.ShowWebcam;

            void CloseHelpers()
            {
                _ = _bridge.InvokeVoidAsync("set_input_hook", new { enabled = false });
                _inputHud?.Close();
                _inputHud = null;
                _webcamPip?.Close();
                _webcamPip = null;
            }

            void SetInputHud(bool enable)
            {
                if (enable && _inputHud is null)
                {
                    _ = _bridge.InvokeVoidAsync("set_input_hook", new
                    {
                        enabled = true,
                        clicks = settings.Recorder.ShowClickEffects || !settings.Recorder.ShowKeystrokes,
                        keys = settings.Recorder.ShowKeystrokes || !settings.Recorder.ShowClickEffects
                    });
                    _inputHud = new InputHudWindow();
                    _inputHud.Show();
                }
                else if (!enable && _inputHud is not null)
                {
                    _ = _bridge.InvokeVoidAsync("set_input_hook", new { enabled = false });
                    _inputHud.Close();
                    _inputHud = null;
                }
                _recorderHud?.SetHelperStates(_inputHud is not null, _webcamPip is not null);
            }

            void SetWebcam(bool enable)
            {
                if (enable && _webcamPip is null)
                {
                    _webcamPip = new WebcamWindow(_bridge, settings.Recorder.WebcamShape);
                    _webcamPip.Closed += (_, _) =>
                    {
                        _webcamPip = null;
                        _recorderHud?.SetHelperStates(_inputHud is not null, false);
                    };
                    _webcamPip.Show();
                }
                else if (!enable && _webcamPip is not null)
                {
                    _webcamPip.Close();
                    _webcamPip = null;
                }
                _recorderHud?.SetHelperStates(_inputHud is not null, _webcamPip is not null);
            }

            _recorderHud = new RecorderHudWindow(_bridge, settings.Recorder.HideHudFromCapture, wantInputHud, wantWebcam);
            _recorderHud.ToggleInputHudRequested += () => SetInputHud(_inputHud is null);
            _recorderHud.ToggleWebcamRequested += () => SetWebcam(_webcamPip is null);
            _recorderHud.RecordingStopped += rec =>
            {
                _recorderHud = null;
                CloseHelpers();
                Dispatcher.UIThread.Post(() =>
                {
                    OpenVideoInTrimmer(rec);
                    ShowToast($"Đã lưu video quay màn hình: {rec.Title}");
                });
            };
            _recorderHud.RecordingAborted += () =>
            {
                _recorderHud = null;
                CloseHelpers();
                Dispatcher.UIThread.Post(() =>
                {
                    RestoreFromTray();
                    ShowToast("Phiên quay màn hình đã dừng.");
                });
            };
            _recorderHud.Show();

            if (wantInputHud) SetInputHud(true);
            if (wantWebcam) SetWebcam(true);
        });
    }

    private void OnGlobalSearchKeyDown(object? sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter)
        {
            NavigateTo("library");
            LibraryPage.ApplyExternalSearch(GlobalSearchBox.Text ?? "");
        }
    }

    public void ShowToast(string message)
    {
        Dispatcher.UIThread.Post(() =>
        {
            ToastText.Text = message;
            ToastBanner.IsVisible = true;
            _toastTimer.Stop();
            _toastTimer.Start();
        });
    }
}
