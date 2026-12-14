using System.Text.Json;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Interactivity;
using Avalonia.Media;
using Avalonia.Threading;
using MinCapture.App.Models;
using MinCapture.App.Services;

namespace MinCapture.App.Windows;

public partial class RecorderHudWindow : Window
{
    private readonly NativeCoreBridge _bridge;
    private RecordingStatePayload _state = new() { Status = "recording" };
    private readonly DispatcherTimer _clock;
    private ulong _baseElapsedMs;
    private DateTime _syncUtc = DateTime.UtcNow;
    private bool _stopping;

    public event Action<CaptureRecord>? RecordingStopped;
    public event Action? RecordingAborted;
    public event Action? ToggleInputHudRequested;
    public event Action? ToggleWebcamRequested;

    public RecorderHudWindow(NativeCoreBridge bridge, bool hideFromCapture, bool inputHudActive = false, bool webcamActive = false)
    {
        _bridge = bridge;
        InitializeComponent();

        InputHudBtn.Opacity = inputHudActive ? 1.0 : 0.45;
        WebcamBtn.Opacity = webcamActive ? 1.0 : 0.45;

        Opened += async (_, _) =>
        {
            var hwnd = TryGetPlatformHandle()?.Handle ?? nint.Zero;
            if (hwnd != nint.Zero)
                Win32Native.SetExcludeFromCapture(hwnd, hideFromCapture);

            PositionBottomCenter();

            // Sync immediately with live recorder state so timer never stalls at 00:00
            try
            {
                var snap = await _bridge.InvokeAsync<RecordingStatePayload>("get_recording_state");
                ApplyState(snap);
            }
            catch { }
        };

        PointerPressed += (_, e) =>
        {
            if (e.GetCurrentPoint(this).Properties.IsLeftButtonPressed)
                BeginMoveDrag(e);
        };

        _clock = new DispatcherTimer(TimeSpan.FromMilliseconds(200), DispatcherPriority.Normal, (_, _) =>
        {
            ulong totalMs = _baseElapsedMs;
            if (_state.Status == "recording")
            {
                totalMs += (ulong)Math.Max(0, (DateTime.UtcNow - _syncUtc).TotalMilliseconds);
            }
            var elapsed = TimeSpan.FromMilliseconds(totalMs);
            TimerText.Text = elapsed.TotalHours >= 1
                ? $"{(int)elapsed.TotalHours:D2}:{elapsed.Minutes:D2}:{elapsed.Seconds:D2}"
                : $"{(int)elapsed.TotalMinutes:D2}:{elapsed.Seconds:D2}";
        });
        _clock.Start();
    }

    private void PositionBottomCenter()
    {
        var scale = RenderScaling > 0 ? RenderScaling : 1.0;
        int screenW = Win32Native.GetSystemMetrics(Win32Native.SM_CXSCREEN);
        int screenH = Win32Native.GetSystemMetrics(Win32Native.SM_CYSCREEN);
        int physW = (int)Math.Round(Width * scale);
        int physH = (int)Math.Round(Height * scale);
        Position = new PixelPoint(Math.Max(0, (screenW - physW) / 2), Math.Max(0, screenH - physH - (int)(64 * scale)));
    }

    public void SetHelperStates(bool inputHudActive, bool webcamActive)
    {
        Dispatcher.UIThread.Post(() =>
        {
            InputHudBtn.Opacity = inputHudActive ? 1.0 : 0.45;
            WebcamBtn.Opacity = webcamActive ? 1.0 : 0.45;
        });
    }

    private void ApplyState(RecordingStatePayload st)
    {
        _state = st;
        _baseElapsedMs = st.ElapsedMs;
        _syncUtc = DateTime.UtcNow;

        Dispatcher.UIThread.Post(() =>
        {
            PauseBtn.Content = st.Status == "paused" ? "▶" : "⏸";
            RecDot.Fill = new SolidColorBrush(st.Status == "paused" ? Color.Parse("#F59E0B") : Color.Parse("#EF4444"));
            MicBtn.Opacity = st.MicMuted ? 0.45 : 1.0;
            SysBtn.Opacity = st.SystemMuted ? 0.45 : 1.0;
            MicAudioBar.IsMuted = st.MicMuted;
            SysAudioBar.IsMuted = st.SystemMuted;

            if (st.Status == "idle" && !_stopping)
            {
                _stopping = true;
                _clock.Stop();
                RecordingAborted?.Invoke();
                Close();
            }
        });
    }

    public void UpdateState(string json)
    {
        try
        {
            var st = JsonSerializer.Deserialize<RecordingStatePayload>(json, NativeCoreBridge.JsonOpts);
            if (st is not null) ApplyState(st);
        }
        catch { }
    }

    public void UpdateAudioLevels(string json)
    {
        try
        {
            var lv = JsonSerializer.Deserialize<AudioLevelsEvent>(json, NativeCoreBridge.JsonOpts);
            if (lv is null) return;
            var sysDb = lv.System <= 0.0001f ? -60.0 : 20.0 * Math.Log10(lv.System);
            var micDb = lv.Mic <= 0.0001f ? -60.0 : 20.0 * Math.Log10(lv.Mic);
            Dispatcher.UIThread.Post(() =>
            {
                SysAudioBar.LevelDb = sysDb;
                MicAudioBar.LevelDb = micDb;
            });
        }
        catch { }
    }

    public async Task StopAndCloseAsync()
    {
        if (_stopping) return;
        _stopping = true;
        _clock.Stop();
        Dispatcher.UIThread.Post(() => StopBtn.IsEnabled = false);
        try
        {
            var rec = await _bridge.InvokeAsync<CaptureRecord>("stop_recording");
            RecordingStopped?.Invoke(rec);
        }
        catch
        {
            RecordingAborted?.Invoke();
        }
        Dispatcher.UIThread.Post(Close);
    }

    private async void OnPauseClick(object? sender, RoutedEventArgs e)
    {
        try
        {
            var st = await _bridge.InvokeAsync<RecordingStatePayload>(_state.Status == "paused" ? "resume_recording" : "pause_recording");
            ApplyState(st);
        }
        catch { }
    }

    private async void OnMicMuteClick(object? sender, RoutedEventArgs e)
    {
        try
        {
            var st = await _bridge.InvokeAsync<RecordingStatePayload>("set_recorder_mute", new { micMuted = !_state.MicMuted });
            ApplyState(st);
        }
        catch { }
    }

    private async void OnSysMuteClick(object? sender, RoutedEventArgs e)
    {
        try
        {
            var st = await _bridge.InvokeAsync<RecordingStatePayload>("set_recorder_mute", new { systemMuted = !_state.SystemMuted });
            ApplyState(st);
        }
        catch { }
    }

    private void OnToggleInputHudClick(object? sender, RoutedEventArgs e) => ToggleInputHudRequested?.Invoke();
    private void OnToggleWebcamClick(object? sender, RoutedEventArgs e) => ToggleWebcamRequested?.Invoke();
    private async void OnStopClick(object? sender, RoutedEventArgs e) => await StopAndCloseAsync();

    protected override void OnClosed(EventArgs e)
    {
        base.OnClosed(e);
        _clock.Stop();
    }
}
