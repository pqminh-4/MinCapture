using System.Text.Json;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.Layout;
using Avalonia.Media;
using Avalonia.Threading;
using FluentAvalonia.UI.Controls;
using MinCapture.App.Controls;
using MinCapture.App.Models;
using MinCapture.App.Services;
using MinCapture.App.Windows;

namespace MinCapture.App.Views;

public partial class BroadcastStudioView : UserControl
{
    private sealed class AudioRowWidgets
    {
        public required VuMeterBar Meter;
        public required Slider GainSlider;
        public required TextBlock DbLabel;
        public required TextBlock NameLabel;
        public required ToggleButton MuteBtn;
        public ToggleButton? RnnoiseBtn;
    }

    // Shared preview ref-count across MainWindow + BroadcastPopoutWindow so closing one
    // never kills the GPU preview pipeline for the other!
    private static int _activePreviewViewports;

    private NativeCoreBridge? _bridge;
    private BroadcastProject _project = new();
    private BroadcastRuntimeStatus _status = new();
    private BroadcastDeviceInventory _devices = new();
    private VirtualCamDriverStatus _vcamDriver = new();

    private string? _selectedSourceId;
    private DispatcherTimer? _frameTimer;
    private bool _previewStarted;
    private bool _updatingUi;
    private readonly SemaphoreSlim _pushLock = new(1, 1);
    private int _pushQueued;
    private DateTime _lastTransformPush = DateTime.MinValue;

    private readonly Dictionary<string, AudioRowWidgets> _audioWidgets = new();
    private string _audioLayoutSignature = "";

    public event Action<string>? StatusMessage;
    public event Action? PopoutRequested;
    public event Action<BroadcastProject>? ProjectHotkeysChanged;

    public BroadcastStudioView()
    {
        InitializeComponent();

        ProgramViewport.SourceSelected += OnViewportSourceSelected;
        ProgramViewport.SourceTransformChanged += OnViewportTransformChanged;
        ProgramViewport.SourceTransformCommitted += OnViewportTransformCommitted;
        PreviewViewport.SourceSelected += OnViewportSourceSelected;
        PreviewViewport.SourceTransformChanged += OnViewportTransformChanged;
        PreviewViewport.SourceTransformCommitted += OnViewportTransformCommitted;
    }

    public void AttachBridge(NativeCoreBridge bridge)
    {
        _bridge = bridge;
    }

    private Window? OwnerWindow => TopLevel.GetTopLevel(this) as Window;

    public async Task ActivatePreviewAsync()
    {
        if (_bridge is null) return;
        await LoadInitialAsync();
        if (!_previewStarted)
        {
            _previewStarted = true;
            var count = Interlocked.Increment(ref _activePreviewViewports);
            if (count == 1)
            {
                _status = await _bridge.InvokeAsync<BroadcastRuntimeStatus>("broadcast_start_preview");
            }
            else
            {
                _status = await _bridge.InvokeAsync<BroadcastRuntimeStatus>("broadcast_get_status");
            }
            Dispatcher.UIThread.Post(RefreshStatusUi);
        }

        if (_frameTimer is null)
        {
            _frameTimer = new DispatcherTimer(TimeSpan.FromMilliseconds(16), DispatcherPriority.Render, OnFrameTick);
            _frameTimer.Start();
        }
    }

    public async Task DeactivatePreviewAsync()
    {
        _frameTimer?.Stop();
        _frameTimer = null;
        if (_bridge is not null && _previewStarted)
        {
            _previewStarted = false;
            var remaining = Interlocked.Decrement(ref _activePreviewViewports);
            if (remaining <= 0)
            {
                Interlocked.Exchange(ref _activePreviewViewports, 0);
                try { await _bridge.InvokeAsync<BroadcastRuntimeStatus>("broadcast_stop_preview"); }
                catch { }
            }
        }
    }

    private void OnFrameTick(object? sender, EventArgs e)
    {
        if (_bridge is null || !IsVisible) return;
        ProgramViewport.PollFrame(_bridge);
        if (_project.StudioMode)
        {
            PreviewViewport.PollFrame(_bridge);
        }
    }

    public void HandleBroadcastStats(string json)
    {
        try
        {
            var st = JsonSerializer.Deserialize<BroadcastRuntimeStatus>(json, NativeCoreBridge.JsonOpts);
            if (st is null) return;
            _status = st;
            Dispatcher.UIThread.Post(RefreshStatusUi);
        }
        catch { }
    }

    public void HandleBroadcastMeters(string json)
    {
        try
        {
            var list = JsonSerializer.Deserialize<List<AudioMeterReading>>(json, NativeCoreBridge.JsonOpts);
            if (list is null) return;
            Dispatcher.UIThread.Post(() =>
            {
                foreach (var m in list)
                {
                    if (_audioWidgets.TryGetValue(m.ChannelId, out var w))
                    {
                        w.Meter.UpdateStereo(m.PeakLeftDb, m.PeakRightDb, m.RmsLeftDb, m.RmsRightDb, m.Muted, m.Clipping);
                    }
                }
            });
        }
        catch { }
    }

    public void HandleBroadcastProjectUpdated(string json)
    {
        try
        {
            var proj = JsonSerializer.Deserialize<BroadcastProject>(json, NativeCoreBridge.JsonOpts);
            if (proj is null) return;
            _project = proj;
            Dispatcher.UIThread.Post(RefreshProjectUi);
        }
        catch { }
    }

    public void HandleBroadcastError(string json)
    {
        string msg;
        try { msg = JsonSerializer.Deserialize<string>(json) ?? json.Trim('"'); }
        catch { msg = json.Trim('"'); }
        StatusMessage?.Invoke($"Broadcast: {msg}");
    }

    private async Task LoadInitialAsync()
    {
        if (_bridge is null) return;
        try
        {
            _project = await _bridge.InvokeAsync<BroadcastProject>("broadcast_get_project");
            _devices = await _bridge.InvokeAsync<BroadcastDeviceInventory>("broadcast_list_devices");
            _status = await _bridge.InvokeAsync<BroadcastRuntimeStatus>("broadcast_get_status");
            _vcamDriver = await _bridge.InvokeAsync<VirtualCamDriverStatus>("broadcast_vcam_driver_status");

            Dispatcher.UIThread.Post(() =>
            {
                RefreshProjectUi();
                RefreshStatusUi();
                RefreshVcamDriverUi();
            });
        }
        catch (Exception ex)
        {
            StatusMessage?.Invoke($"Lỗi tải Broadcast Studio: {ex.Message}");
        }
    }

    private Scene? ActiveEditingScene()
    {
        var id = _project.StudioMode ? _project.PreviewSceneId : _project.ProgramSceneId;
        return _project.Scenes.FirstOrDefault(s => s.Id == id) ?? _project.Scenes.FirstOrDefault();
    }

    private void RefreshProjectUi()
    {
        _updatingUi = true;
        try
        {
            StudioModeToggle.IsChecked = _project.StudioMode;
            PreviewViewport.IsVisible = _project.StudioMode;
            StudioTBarPanel.IsVisible = _project.StudioMode;
            if (_project.StudioMode)
            {
                Grid.SetColumn(ProgramViewport, 2);
                Grid.SetColumnSpan(ProgramViewport, 1);
            }
            else
            {
                Grid.SetColumn(ProgramViewport, 0);
                Grid.SetColumnSpan(ProgramViewport, 3);
            }

            SelectTag(TransitionCombo, _project.Transition.Kind);
            if (!TransitionMsBox.IsFocused)
                TransitionMsBox.Text = _project.Transition.DurationMs.ToString();

            // VCam controls + optional Scene target dropdown
            SelectTag(VcamTargetCombo, _project.Output.VirtualCam.Target);
            VcamScenePanel.IsVisible = string.Equals(_project.Output.VirtualCam.Target, "scene", StringComparison.OrdinalIgnoreCase);
            VcamSceneCombo.Items.Clear();
            foreach (var sc in _project.Scenes)
                VcamSceneCombo.Items.Add(new ComboBoxItem { Tag = sc.Id, Content = sc.Name });
            SelectTag(VcamSceneCombo, _project.Output.VirtualCam.SceneId ?? _project.ProgramSceneId);

            SelectTag(VcamFpsCombo, _project.Output.VirtualCam.Fps >= 50 ? "60" : "30");
            VcamMirrorCheck.IsChecked = _project.Output.VirtualCam.MirrorHorizontal;

            // Scenes list
            ScenesListPanel.Children.Clear();
            var editScene = ActiveEditingScene();
            foreach (var sc in _project.Scenes)
            {
                var isProgram = sc.Id == _project.ProgramSceneId;
                var isEditing = editScene?.Id == sc.Id;
                var rightText = isProgram ? "LIVE" : (!string.IsNullOrWhiteSpace(sc.Hotkey) ? sc.Hotkey : "");
                var btn = new Button
                {
                    HorizontalAlignment = HorizontalAlignment.Stretch,
                    HorizontalContentAlignment = HorizontalAlignment.Stretch,
                    Padding = new Thickness(10, 7),
                    CornerRadius = new CornerRadius(7),
                    Background = isEditing
                        ? new SolidColorBrush(Color.FromArgb(46, 96, 205, 255))
                        : Brushes.Transparent,
                    Content = new Grid
                    {
                        ColumnDefinitions = ColumnDefinitions.Parse("*,Auto"),
                        Children =
                        {
                            new TextBlock
                            {
                                Text = sc.Name,
                                FontWeight = isEditing ? FontWeight.SemiBold : FontWeight.Normal,
                                TextTrimming = TextTrimming.CharacterEllipsis
                            },
                            new TextBlock
                            {
                                [Grid.ColumnProperty] = 1,
                                Text = rightText,
                                FontSize = 10,
                                FontWeight = FontWeight.Bold,
                                Foreground = new SolidColorBrush(Color.Parse(isProgram ? "#34D399" : "#9BB4D4")),
                                VerticalAlignment = VerticalAlignment.Center
                            }
                        }
                    }
                };
                btn.Click += async (_, _) => await SelectSceneAsync(sc.Id);
                ScenesListPanel.Children.Add(btn);
            }

            // Sources list (top-to-bottom visually like OBS)
            SourcesListPanel.Children.Clear();
            if (editScene is not null)
            {
                for (int i = editScene.Sources.Count - 1; i >= 0; i--)
                {
                    var src = editScene.Sources[i];
                    var selected = src.Id == _selectedSourceId;
                    var eyeBtn = new Button
                    {
                        Content = new SymbolIcon { Symbol = src.Visible ? Symbol.View : Symbol.Cancel, FontSize = 13 },
                        Padding = new Thickness(5, 3)
                    };
                    eyeBtn.Classes.Add("icon-btn");
                    eyeBtn.Click += async (_, _) =>
                    {
                        src.Visible = !src.Visible;
                        await SaveProjectAsync();
                    };

                    var lockBtn = new Button
                    {
                        Content = new SymbolIcon { Symbol = src.Locked ? Symbol.ProtectedDocument : Symbol.Edit, FontSize = 12 },
                        Padding = new Thickness(5, 3),
                        Opacity = src.Locked ? 1.0 : 0.55
                    };
                    lockBtn.Classes.Add("icon-btn");
                    lockBtn.Click += async (_, _) =>
                    {
                        src.Locked = !src.Locked;
                        await SaveProjectAsync();
                    };

                    var rowBorder = new Border
                    {
                        Padding = new Thickness(8, 5),
                        CornerRadius = new CornerRadius(7),
                        Background = selected
                            ? new SolidColorBrush(Color.FromArgb(46, 96, 205, 255))
                            : new SolidColorBrush(Color.FromArgb(14, 255, 255, 255)),
                        Child = new Grid
                        {
                            ColumnDefinitions = ColumnDefinitions.Parse("*,Auto,Auto"),
                            Children =
                            {
                                new TextBlock
                                {
                                    Text = src.Name,
                                    FontSize = 12.5,
                                    VerticalAlignment = VerticalAlignment.Center,
                                    Opacity = src.Visible ? 1.0 : 0.45,
                                    TextTrimming = TextTrimming.CharacterEllipsis
                                },
                                new Border { [Grid.ColumnProperty] = 1, Child = eyeBtn },
                                new Border { [Grid.ColumnProperty] = 2, Child = lockBtn }
                            }
                        }
                    };
                    rowBorder.PointerPressed += (_, _) =>
                    {
                        _selectedSourceId = src.Id;
                        RefreshProjectUi();
                    };
                    SourcesListPanel.Children.Add(rowBorder);
                }
            }

            // Update Viewport overlay contexts
            var progScene = _project.Scenes.FirstOrDefault(s => s.Id == _project.ProgramSceneId) ?? _project.Scenes.FirstOrDefault();
            var prevScene = _project.Scenes.FirstOrDefault(s => s.Id == _project.PreviewSceneId) ?? progScene;
            ProgramViewport.UpdateSceneContext(progScene, _project.StudioMode ? null : _selectedSourceId, _project.CanvasWidth, _project.CanvasHeight);
            PreviewViewport.UpdateSceneContext(prevScene, _project.StudioMode ? _selectedSourceId : null, _project.CanvasWidth, _project.CanvasHeight);

            SyncAudioMixerInPlace();
        }
        finally
        {
            _updatingUi = false;
        }
    }

    /// <summary>
    /// Updates Audio Mixer widgets in-place instead of calling Children.Clear() on every
    /// `broadcast-project-updated` event, preventing Gain sliders from losing pointer capture mid-drag!
    /// </summary>
    private void SyncAudioMixerInPlace()
    {
        var sig = string.Join("|", _project.AudioChannels.Select(c => $"{c.Id}:{c.Kind}"));
        if (sig != _audioLayoutSignature)
        {
            _audioLayoutSignature = sig;
            AudioMixerPanel.Children.Clear();
            _audioWidgets.Clear();

            foreach (var ch in _project.AudioChannels)
            {
                var channelId = ch.Id;
                var meter = new VuMeterBar { IsMuted = ch.Muted };
                var nameLabel = new TextBlock { Text = ch.Name, FontSize = 12.5, FontWeight = FontWeight.Medium, TextTrimming = TextTrimming.CharacterEllipsis };
                var dbLabel = new TextBlock
                {
                    Text = $"{ch.GainDb:+0.0;-0.0;0.0} dB",
                    FontSize = 11,
                    Opacity = 0.72,
                    VerticalAlignment = VerticalAlignment.Center
                };

                var slider = new Slider
                {
                    Minimum = -40,
                    Maximum = 12,
                    Value = ch.GainDb,
                    Margin = new Thickness(0, -4, 0, -4)
                };
                slider.ValueChanged += (_, ev) =>
                {
                    if (_updatingUi) return;
                    var liveCh = _project.AudioChannels.FirstOrDefault(x => x.Id == channelId);
                    if (liveCh is null) return;
                    liveCh.GainDb = (float)ev.NewValue;
                    dbLabel.Text = $"{liveCh.GainDb:+0.0;-0.0;0.0} dB";
                    ThrottledPushProject();
                };

                var muteBtn = new ToggleButton
                {
                    Content = ch.Muted ? "Tắt" : "Bật",
                    IsChecked = ch.Muted,
                    FontSize = 11,
                    Padding = new Thickness(7, 3)
                };
                muteBtn.Click += async (_, _) =>
                {
                    var liveCh = _project.AudioChannels.FirstOrDefault(x => x.Id == channelId);
                    if (liveCh is null) return;
                    liveCh.Muted = muteBtn.IsChecked == true;
                    muteBtn.Content = liveCh.Muted ? "Tắt" : "Bật";
                    meter.IsMuted = liveCh.Muted;
                    await SaveProjectAsync();
                };

                var dspBtn = new Button
                {
                    Content = "DSP",
                    FontSize = 10.5,
                    Padding = new Thickness(7, 3)
                };
                ToolTip.SetTip(dspBtn, "RNNoise AI, Noise Gate, Compressor, Limiter");
                dspBtn.Click += async (_, _) =>
                {
                    var liveCh = _project.AudioChannels.FirstOrDefault(x => x.Id == channelId);
                    if (liveCh is null || OwnerWindow is null) return;
                    if (await BroadcastDialogs.ShowAudioFiltersAsync(OwnerWindow, liveCh))
                    {
                        await SaveProjectAsync();
                    }
                };

                var bottomGrid = new Grid
                {
                    ColumnDefinitions = ColumnDefinitions.Parse("*,Auto,Auto,Auto"),
                    ColumnSpacing = 5,
                    Children =
                    {
                        slider,
                        new Border { [Grid.ColumnProperty] = 1, Child = muteBtn },
                        new Border { [Grid.ColumnProperty] = 2, Child = dspBtn }
                    }
                };

                ToggleButton? rnnoiseBtn = null;
                if (ch.Kind == "mic_input")
                {
                    rnnoiseBtn = new ToggleButton
                    {
                        Content = "AI",
                        IsChecked = ch.Dsp.RnnoiseEnabled,
                        FontSize = 10.5,
                        Padding = new Thickness(6, 3)
                    };
                    ToolTip.SetTip(rnnoiseBtn, "Bật/Tắt khử ồn AI RNNoise");
                    rnnoiseBtn.Click += async (_, _) =>
                    {
                        var liveCh = _project.AudioChannels.FirstOrDefault(x => x.Id == channelId);
                        if (liveCh is null) return;
                        liveCh.Dsp.RnnoiseEnabled = rnnoiseBtn.IsChecked == true;
                        await SaveProjectAsync();
                    };
                    Grid.SetColumn(rnnoiseBtn, 3);
                    bottomGrid.Children.Add(rnnoiseBtn);
                }

                var row = new StackPanel
                {
                    Spacing = 5,
                    Children =
                    {
                        new Grid
                        {
                            ColumnDefinitions = ColumnDefinitions.Parse("*,Auto"),
                            Children =
                            {
                                nameLabel,
                                new Border { [Grid.ColumnProperty] = 1, Child = dbLabel }
                            }
                        },
                        meter,
                        bottomGrid
                    }
                };

                _audioWidgets[channelId] = new AudioRowWidgets
                {
                    Meter = meter,
                    GainSlider = slider,
                    DbLabel = dbLabel,
                    NameLabel = nameLabel,
                    MuteBtn = muteBtn,
                    RnnoiseBtn = rnnoiseBtn
                };
                AudioMixerPanel.Children.Add(row);
            }
            return;
        }

        // Update existing widgets in place without destroying controls mid-drag
        foreach (var ch in _project.AudioChannels)
        {
            if (!_audioWidgets.TryGetValue(ch.Id, out var w)) continue;
            w.NameLabel.Text = ch.Name;
            w.DbLabel.Text = $"{ch.GainDb:+0.0;-0.0;0.0} dB";
            w.MuteBtn.IsChecked = ch.Muted;
            w.MuteBtn.Content = ch.Muted ? "Tắt" : "Bật";
            w.Meter.IsMuted = ch.Muted;
            if (w.RnnoiseBtn is not null) w.RnnoiseBtn.IsChecked = ch.Dsp.RnnoiseEnabled;
            if (!w.GainSlider.IsPointerOver && Math.Abs(w.GainSlider.Value - ch.GainDb) > 0.05)
            {
                w.GainSlider.Value = ch.GainDb;
            }
        }
    }

    private void RefreshStatusUi()
    {
        TelemetryFpsText.Text = $"{_status.FpsActual:F1} FPS · DX12 ZERO-JPEG";
        TelemetryStatsText.Text = $"Render: {_status.RenderTimeMs:F1}ms · Dropped: {_status.DroppedFrames} · Disk: {_status.DiskFreeGb:F1} GB";

        if (_status.Recording)
        {
            var dur = TimeSpan.FromMilliseconds(_status.RecordElapsedMs);
            RecordBtn.Content = _status.Paused
                ? $"⏸ Đang tạm dừng ({dur:mm\\:ss})"
                : $"■ Dừng ghi ({dur:mm\\:ss})";
            RecordBtn.Classes.Set("fluent-danger", true);
            RecordBtn.Classes.Set("fluent-primary", false);
            PauseRecBtn.IsVisible = true;
            PauseRecBtn.Content = _status.Paused ? "▶ Tiếp tục ghi" : "⏸ Tạm dừng";
        }
        else
        {
            RecordBtn.Content = "● Bắt đầu Ghi hình";
            RecordBtn.Classes.Set("fluent-primary", true);
            RecordBtn.Classes.Set("fluent-danger", false);
            PauseRecBtn.IsVisible = false;
        }

        VirtualCamBtn.Content = _status.VirtualCamActive
            ? $"● Tắt Virtual Camera ({_status.VirtualCamClients} kết nối)"
            : "◎ Bật Virtual Camera";
        VcamLivePill.IsVisible = _status.VirtualCamActive;
        VcamPillText.Text = $"VCAM LIVE · {_status.VirtualCamClients} clients";

        ReplayBtn.Content = _status.ReplayBufferActive ? "■ Tắt Replay Buffer" : "↺ Bật Replay Buffer";
        SaveReplayBtn.IsVisible = _status.ReplayBufferActive;

        StreamBtn.Content = _status.Streaming ? "■ Dừng Livestream RTMP" : "◉ Phát RTMP Stream";
    }

    private void RefreshVcamDriverUi()
    {
        VcamDrawerStatus.Text = _vcamDriver.Registered
            ? $"✓ Đã đăng ký DirectShow ({_vcamDriver.FriendlyName}) · Mở Zoom / Chrome / OBS và chọn MinCapture Virtual Camera"
            : _vcamDriver.DllAvailable
                ? "Driver chưa đăng ký với Windows — nhấn 'Đăng ký Driver 1-click' bên dưới."
                : "Không tìm thấy mincapture-vcam64.dll trong thư mục resources.";
        VcamQuickRegisterBtn.IsVisible = !_vcamDriver.Registered && _vcamDriver.DllAvailable;
    }

    private async Task SelectSceneAsync(string sceneId)
    {
        if (_bridge is null) return;
        if (_project.StudioMode)
        {
            _project.PreviewSceneId = sceneId;
            await SaveProjectAsync();
        }
        else
        {
            await _bridge.InvokeVoidAsync("broadcast_trigger_transition", new { targetSceneId = sceneId, instant = false });
        }
    }

    private async Task SaveProjectAsync(bool refreshUi = true)
    {
        if (_bridge is null) return;
        await _pushLock.WaitAsync();
        try
        {
            _project = await _bridge.InvokeAsync<BroadcastProject>("broadcast_update_project", _project);
            if (refreshUi)
                Dispatcher.UIThread.Post(RefreshProjectUi);
        }
        catch (Exception ex)
        {
            StatusMessage?.Invoke($"Lỗi cập nhật Broadcast: {ex.Message}");
        }
        finally
        {
            _pushLock.Release();
        }
    }

    private void ThrottledPushProject()
    {
        if (_bridge is null) return;
        if (Interlocked.Exchange(ref _pushQueued, 1) == 1) return;

        _ = Task.Run(async () =>
        {
            var elapsed = (DateTime.UtcNow - _lastTransformPush).TotalMilliseconds;
            if (elapsed < 33)
                await Task.Delay((int)(33 - elapsed));

            Interlocked.Exchange(ref _pushQueued, 0);
            _lastTransformPush = DateTime.UtcNow;
            await SaveProjectAsync(refreshUi: false);
        });
    }

    private void OnViewportSourceSelected(string? id)
    {
        _selectedSourceId = id;
        RefreshProjectUi();
    }

    private void OnViewportTransformChanged(SceneSource src) => ThrottledPushProject();
    private async void OnViewportTransformCommitted(SceneSource src) => await SaveProjectAsync();

    // ── Scene CRUD ──────────────────────────────────────────────────────────

    private async void OnAddSceneClick(object? sender, RoutedEventArgs e)
    {
        var sc = new Scene
        {
            Id = Guid.NewGuid().ToString(),
            Name = $"Cảnh {_project.Scenes.Count + 1}",
            Sources = new()
        };
        _project.Scenes.Add(sc);
        if (_project.StudioMode) _project.PreviewSceneId = sc.Id;
        else _project.ProgramSceneId = sc.Id;
        await SaveProjectAsync();
    }

    private async void OnEditSceneClick(object? sender, RoutedEventArgs e)
    {
        var sc = ActiveEditingScene();
        if (sc is null || OwnerWindow is null) return;
        if (await BroadcastDialogs.ShowEditSceneAsync(OwnerWindow, sc))
        {
            await SaveProjectAsync();
            ProjectHotkeysChanged?.Invoke(_project);
        }
    }

    private async void OnDuplicateSceneClick(object? sender, RoutedEventArgs e)
    {
        var sc = ActiveEditingScene();
        if (sc is null) return;
        var cloneJson = JsonSerializer.Serialize(sc, NativeCoreBridge.JsonOpts);
        var copy = JsonSerializer.Deserialize<Scene>(cloneJson, NativeCoreBridge.JsonOpts);
        if (copy is null) return;
        copy.Id = Guid.NewGuid().ToString();
        copy.Name = $"{sc.Name} (Bản sao)";
        copy.Hotkey = null;
        foreach (var src in copy.Sources) src.Id = Guid.NewGuid().ToString();
        _project.Scenes.Add(copy);
        if (_project.StudioMode) _project.PreviewSceneId = copy.Id;
        else _project.ProgramSceneId = copy.Id;
        await SaveProjectAsync();
    }

    private async void OnDeleteSceneClick(object? sender, RoutedEventArgs e)
    {
        if (_project.Scenes.Count <= 1)
        {
            StatusMessage?.Invoke("Phải giữ lại ít nhất 1 cảnh trong Broadcast Studio.");
            return;
        }
        var sc = ActiveEditingScene();
        if (sc is null) return;
        _project.Scenes.Remove(sc);
        var fallback = _project.Scenes[0].Id;
        if (_project.ProgramSceneId == sc.Id) _project.ProgramSceneId = fallback;
        if (_project.PreviewSceneId == sc.Id) _project.PreviewSceneId = fallback;
        _selectedSourceId = null;
        await SaveProjectAsync();
        ProjectHotkeysChanged?.Invoke(_project);
    }

    // ── Source CRUD & Filters (All 7 Types via AddSourceDialog) ─────────────

    private async Task OpenAddSourceDialogAsync(string initialType)
    {
        if (_bridge is null || OwnerWindow is null) return;
        try
        {
            _devices = await _bridge.InvokeAsync<BroadcastDeviceInventory>("broadcast_list_devices");
            var res = await BroadcastDialogs.ShowAddSourceAsync(
                OwnerWindow, initialType, _devices, _project.CanvasWidth, _project.CanvasHeight);
            if (res is null) return;

            var scene = ActiveEditingScene();
            if (scene is null) return;
            var src = new SceneSource
            {
                Id = Guid.NewGuid().ToString(),
                Name = res.Name,
                Kind = res.Kind,
                Visible = true,
                Transform = res.Transform,
                Filters = new SourceFilters()
            };
            scene.Sources.Add(src);
            _selectedSourceId = src.Id;
            await SaveProjectAsync();
        }
        catch (Exception ex)
        {
            StatusMessage?.Invoke($"Lỗi thêm nguồn: {ex.Message}");
        }
    }

    private async void OnAddDisplaySource(object? sender, RoutedEventArgs e) => await OpenAddSourceDialogAsync("display");
    private async void OnAddWindowSource(object? sender, RoutedEventArgs e) => await OpenAddSourceDialogAsync("window");
    private async void OnAddWebcamSource(object? sender, RoutedEventArgs e) => await OpenAddSourceDialogAsync("webcam");
    private async void OnAddImageSource(object? sender, RoutedEventArgs e) => await OpenAddSourceDialogAsync("image");
    private async void OnAddMediaSource(object? sender, RoutedEventArgs e) => await OpenAddSourceDialogAsync("media");
    private async void OnAddTextSource(object? sender, RoutedEventArgs e) => await OpenAddSourceDialogAsync("text");
    private async void OnAddColorSource(object? sender, RoutedEventArgs e) => await OpenAddSourceDialogAsync("color");

    private async void OnSourceFiltersClick(object? sender, RoutedEventArgs e)
    {
        var sc = ActiveEditingScene();
        var src = sc?.Sources.FirstOrDefault(s => s.Id == _selectedSourceId);
        if (src is null || OwnerWindow is null)
        {
            StatusMessage?.Invoke("Hãy chọn một nguồn trong danh sách trước khi mở Bộ lọc.");
            return;
        }
        if (await BroadcastDialogs.ShowSourceFiltersAsync(OwnerWindow, src))
        {
            await SaveProjectAsync();
        }
    }

    private async void OnAdvancedAudioClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null || OwnerWindow is null) return;
        try
        {
            _devices = await _bridge.InvokeAsync<BroadcastDeviceInventory>("broadcast_list_devices");
            if (await BroadcastDialogs.ShowAdvancedAudioAsync(OwnerWindow, _project, _devices))
            {
                await SaveProjectAsync();
            }
        }
        catch (Exception ex) { StatusMessage?.Invoke(ex.Message); }
    }

    private async void OnOutputSettingsClick(object? sender, RoutedEventArgs e)
    {
        if (OwnerWindow is null) return;
        if (await BroadcastDialogs.ShowOutputSettingsAsync(OwnerWindow, _project))
        {
            await SaveProjectAsync();
            ProjectHotkeysChanged?.Invoke(_project);
            StatusMessage?.Invoke("Đã lưu cấu hình đầu ra Video / Replay / RTMP.");
        }
    }

    private async void OnMoveSourceUp(object? sender, RoutedEventArgs e)
    {
        var sc = ActiveEditingScene();
        if (sc is null || _selectedSourceId is null) return;
        var idx = sc.Sources.FindIndex(s => s.Id == _selectedSourceId);
        if (idx >= 0 && idx < sc.Sources.Count - 1)
        {
            (sc.Sources[idx], sc.Sources[idx + 1]) = (sc.Sources[idx + 1], sc.Sources[idx]);
            await SaveProjectAsync();
        }
    }

    private async void OnMoveSourceDown(object? sender, RoutedEventArgs e)
    {
        var sc = ActiveEditingScene();
        if (sc is null || _selectedSourceId is null) return;
        var idx = sc.Sources.FindIndex(s => s.Id == _selectedSourceId);
        if (idx > 0)
        {
            (sc.Sources[idx], sc.Sources[idx - 1]) = (sc.Sources[idx - 1], sc.Sources[idx]);
            await SaveProjectAsync();
        }
    }

    private async void OnFitSourceToCanvas(object? sender, RoutedEventArgs e)
    {
        var sc = ActiveEditingScene();
        var src = sc?.Sources.FirstOrDefault(s => s.Id == _selectedSourceId);
        if (src is null) return;
        src.Transform.X = 0;
        src.Transform.Y = 0;
        src.Transform.Width = _project.CanvasWidth;
        src.Transform.Height = _project.CanvasHeight;
        await SaveProjectAsync();
    }

    private async void OnDeleteSelectedSource(object? sender, RoutedEventArgs e)
    {
        var sc = ActiveEditingScene();
        if (sc is null || _selectedSourceId is null) return;
        sc.Sources.RemoveAll(s => s.Id == _selectedSourceId);
        _selectedSourceId = null;
        await SaveProjectAsync();
    }

    // ── Transitions & Transport ─────────────────────────────────────────────

    private async void OnToggleStudioMode(object? sender, RoutedEventArgs e)
    {
        _project.StudioMode = StudioModeToggle.IsChecked == true;
        await SaveProjectAsync();
    }

    private async void OnTransitionClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        await _bridge.InvokeVoidAsync("broadcast_trigger_transition", new { targetSceneId = _project.PreviewSceneId, instant = false });
    }

    private void OnTBarChanged(object? sender, RangeBaseValueChangedEventArgs e)
    {
        if (_bridge is null || _updatingUi) return;
        var val = (float)e.NewValue;
        _ = _bridge.InvokeVoidAsync("broadcast_set_tbar", new { progress = val });
        if (val >= 0.96f)
        {
            _updatingUi = true;
            TBarSlider.Value = 0;
            _updatingUi = false;
            _ = _bridge.InvokeVoidAsync("broadcast_trigger_transition", new { targetSceneId = _project.PreviewSceneId, instant = true });
        }
    }

    private async void OnToggleRecordClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        try
        {
            if (_status.Recording)
            {
                var rec = await _bridge.InvokeAsync<CaptureRecord>("broadcast_stop_record");
                _status = await _bridge.InvokeAsync<BroadcastRuntimeStatus>("broadcast_get_status");
                StatusMessage?.Invoke($"Đã lưu bản ghi Broadcast: {rec.Title}");
            }
            else
            {
                _status = await _bridge.InvokeAsync<BroadcastRuntimeStatus>("broadcast_start_record");
            }
            RefreshStatusUi();
        }
        catch (Exception ex) { StatusMessage?.Invoke($"Lỗi ghi hình: {ex.Message}"); }
    }

    private async void OnTogglePauseRecordClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        try
        {
            _status = await _bridge.InvokeAsync<BroadcastRuntimeStatus>(_status.Paused ? "broadcast_resume_record" : "broadcast_pause_record");
            RefreshStatusUi();
        }
        catch (Exception ex) { StatusMessage?.Invoke(ex.Message); }
    }

    private async void OnToggleVirtualCamClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        try
        {
            if (_status.VirtualCamActive)
            {
                _status = await _bridge.InvokeAsync<BroadcastRuntimeStatus>("broadcast_stop_virtual_cam");
                StatusMessage?.Invoke("Đã tắt MinCapture Virtual Camera.");
            }
            else
            {
                _vcamDriver = await _bridge.InvokeAsync<VirtualCamDriverStatus>("broadcast_vcam_driver_status");
                if (!_vcamDriver.Registered)
                {
                    VcamConfigCard.IsVisible = true;
                    RefreshVcamDriverUi();
                    StatusMessage?.Invoke("Vui lòng nhấn 'Đăng ký Driver 1-click' trước khi bật Virtual Camera.");
                    return;
                }
                _status = await _bridge.InvokeAsync<BroadcastRuntimeStatus>("broadcast_start_virtual_cam");
                StatusMessage?.Invoke("MinCapture Virtual Camera đang phát trực tiếp (DirectShow)!");
            }
            RefreshStatusUi();
        }
        catch (Exception ex) { StatusMessage?.Invoke($"Lỗi Virtual Camera: {ex.Message}"); }
    }

    private async void OnQuickRegisterVcamClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        try
        {
            _vcamDriver = await _bridge.InvokeAsync<VirtualCamDriverStatus>("broadcast_register_vcam");
            RefreshVcamDriverUi();
            StatusMessage?.Invoke("Đăng ký MinCapture Virtual Camera thành công!");
        }
        catch (Exception ex) { StatusMessage?.Invoke($"Lỗi đăng ký VCam: {ex.Message}"); }
    }

    private async void OnToggleReplayClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        try
        {
            _status = await _bridge.InvokeAsync<BroadcastRuntimeStatus>(
                _status.ReplayBufferActive ? "broadcast_stop_replay" : "broadcast_start_replay");
            RefreshStatusUi();
        }
        catch (Exception ex) { StatusMessage?.Invoke($"Lỗi Replay Buffer: {ex.Message}"); }
    }

    private async void OnSaveReplayClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        try
        {
            var rec = await _bridge.InvokeAsync<CaptureRecord>("broadcast_save_replay");
            StatusMessage?.Invoke($"Đã lưu Instant Replay: {rec.Title}");
        }
        catch (Exception ex) { StatusMessage?.Invoke($"Lỗi lưu Replay: {ex.Message}"); }
    }

    private async void OnToggleStreamClick(object? sender, RoutedEventArgs e)
    {
        if (_bridge is null) return;
        try
        {
            if (!_status.Streaming && string.IsNullOrWhiteSpace(_project.Output.Rtmp.StreamKey))
            {
                StatusMessage?.Invoke("Chưa nhập RTMP Stream Key — mở Cài đặt đầu ra / RTMP để cấu hình.");
                if (OwnerWindow is not null && await BroadcastDialogs.ShowOutputSettingsAsync(OwnerWindow, _project))
                {
                    await SaveProjectAsync();
                }
                if (string.IsNullOrWhiteSpace(_project.Output.Rtmp.StreamKey)) return;
            }
            _status = await _bridge.InvokeAsync<BroadcastRuntimeStatus>(
                _status.Streaming ? "broadcast_stop_stream" : "broadcast_start_stream");
            RefreshStatusUi();
        }
        catch (Exception ex) { StatusMessage?.Invoke($"Lỗi Stream RTMP: {ex.Message}"); }
    }

    private void OnToggleVcamDrawer(object? sender, RoutedEventArgs e)
    {
        VcamConfigCard.IsVisible = !VcamConfigCard.IsVisible;
        RefreshVcamDriverUi();
    }

    private async void OnVcamConfigChanged(object? sender, RoutedEventArgs e)
    {
        if (_updatingUi || _bridge is null) return;
        var target = (VcamTargetCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "program";
        _project.Output.VirtualCam.Target = target;
        VcamScenePanel.IsVisible = target == "scene";
        _project.Output.VirtualCam.SceneId = (VcamSceneCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString();
        _project.Output.VirtualCam.Fps = uint.TryParse((VcamFpsCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString(), out var f) ? f : 30;
        _project.Output.VirtualCam.MirrorHorizontal = VcamMirrorCheck.IsChecked == true;
        await SaveProjectAsync();
    }

    private async void OnTransitionKindChanged(object? sender, SelectionChangedEventArgs e)
    {
        if (_updatingUi || _bridge is null) return;
        await CommitTransitionSettingsAsync();
    }

    private async void OnTransitionMsCommit(object? sender, RoutedEventArgs e)
    {
        if (_updatingUi || _bridge is null) return;
        await CommitTransitionSettingsAsync();
    }

    private async void OnTransitionMsKeyDown(object? sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter)
        {
            await CommitTransitionSettingsAsync();
        }
    }

    private async Task CommitTransitionSettingsAsync()
    {
        _project.Transition.Kind = (TransitionCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "fade";
        if (uint.TryParse(TransitionMsBox.Text, out var ms))
            _project.Transition.DurationMs = Math.Clamp(ms, 50, 2000);
        await SaveProjectAsync();
    }

    private void OnPopoutClick(object? sender, RoutedEventArgs e) => PopoutRequested?.Invoke();

    private static void SelectTag(ComboBox cb, string? tag)
    {
        for (int i = 0; i < cb.Items.Count; i++)
        {
            if (cb.Items[i] is ComboBoxItem ci && string.Equals(ci.Tag?.ToString(), tag, StringComparison.OrdinalIgnoreCase))
            {
                cb.SelectedIndex = i;
                return;
            }
        }
        if (cb.Items.Count > 0) cb.SelectedIndex = 0;
    }
}
