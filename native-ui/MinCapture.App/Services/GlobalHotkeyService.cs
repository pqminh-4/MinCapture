using System.Collections.Concurrent;
using System.Runtime.InteropServices;
using MinCapture.App.Models;

namespace MinCapture.App.Services;

/// <summary>
/// Pure Win32 `RegisterHotKey` listener running on a dedicated hidden HWND_MESSAGE thread.
/// Replaces `tauri-plugin-global-shortcut` with zero WebView overhead.
/// </summary>
public sealed class GlobalHotkeyService : IDisposable
{
    private const uint WM_QUIT = 0x0012;
    private const uint WM_USER_REBIND = 0x0401;
    private static readonly nint HWND_MESSAGE = new(-3);

    [StructLayout(LayoutKind.Sequential)]
    private struct MSG
    {
        public nint hwnd;
        public uint message;
        public nuint wParam;
        public nint lParam;
        public uint time;
        public int ptX;
        public int ptY;
    }

    [DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    private static extern nint CreateWindowExW(
        uint dwExStyle, string lpClassName, string lpWindowName, uint dwStyle,
        int x, int y, int nWidth, int nHeight, nint hWndParent, nint hMenu, nint hInstance, nint lpParam);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool DestroyWindow(nint hWnd);

    [DllImport("user32.dll")]
    private static extern int GetMessageW(out MSG lpMsg, nint hWnd, uint wMsgFilterMin, uint wMsgFilterMax);

    [DllImport("user32.dll")]
    private static extern bool TranslateMessage(ref MSG lpMsg);

    [DllImport("user32.dll")]
    private static extern nint DispatchMessageW(ref MSG lpMsg);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool PostMessageW(nint hWnd, uint msg, nuint wParam, nint lParam);

    private readonly Thread _thread;
    private readonly ManualResetEventSlim _ready = new(false);
    private nint _hwnd;
    private volatile bool _disposed;

    private readonly ConcurrentDictionary<int, string> _idToAction = new();
    private volatile List<(string Combo, string Action)> _pendingBindings = new();

    public event Action<string>? HotkeyTriggered;
    public event Action<List<(string Combo, string Action)>>? RegistrationConflicts;

    public GlobalHotkeyService()
    {
        _thread = new Thread(MessageLoop)
        {
            IsBackground = true,
            Name = "MinCapture-GlobalHotkeys"
        };
        _thread.Start();
        _ready.Wait(TimeSpan.FromSeconds(2));
    }

    public void RegisterBindings(HotkeyConfig config, BroadcastProject? broadcast = null)
    {
        var list = new List<(string Combo, string Action)>
        {
            (config.CaptureRegion, "region"),
            (config.CaptureFullscreen, "fullscreen"),
            (config.CaptureOcr, "ocr"),
            (config.CaptureScroll, "scroll"),
            (config.CaptureColor, "color"),
            (config.RecordToggle, "record"),
            (config.PinLast, "pin-last"),
        };

        if (broadcast is not null)
        {
            foreach (var scene in broadcast.Scenes)
            {
                if (!string.IsNullOrWhiteSpace(scene.Hotkey))
                    list.Add((scene.Hotkey!, $"scene:{scene.Id}"));
            }
            if (!string.IsNullOrWhiteSpace(broadcast.Output.ReplayHotkey))
                list.Add((broadcast.Output.ReplayHotkey, "save-replay"));
        }

        _pendingBindings = list;
        var hwnd = Volatile.Read(ref _hwnd);
        if (hwnd != nint.Zero)
        {
            PostMessageW(hwnd, WM_USER_REBIND, 0, 0);
        }
    }

    private void MessageLoop()
    {
        var hwnd = CreateWindowExW(0, "STATIC", "MinCaptureHotkeys", 0, 0, 0, 0, 0, HWND_MESSAGE, nint.Zero, nint.Zero, nint.Zero);
        Volatile.Write(ref _hwnd, hwnd);
        _ready.Set();
        if (hwnd == nint.Zero) return;

        ApplyPendingBindings();

        while (GetMessageW(out var msg, nint.Zero, 0, 0) > 0)
        {
            if (msg.message == WM_USER_REBIND)
            {
                ApplyPendingBindings();
            }
            else if (msg.message == Win32Native.WM_HOTKEY)
            {
                var id = (int)msg.wParam;
                if (_idToAction.TryGetValue(id, out var action))
                {
                    HotkeyTriggered?.Invoke(action);
                }
            }
            else
            {
                TranslateMessage(ref msg);
                DispatchMessageW(ref msg);
            }
        }

        UnregisterAll();
        DestroyWindow(hwnd);
        Volatile.Write(ref _hwnd, nint.Zero);
    }

    private void UnregisterAll()
    {
        var hwnd = Volatile.Read(ref _hwnd);
        if (hwnd == nint.Zero) return;
        foreach (var id in _idToAction.Keys)
        {
            Win32Native.UnregisterHotKey(hwnd, id);
        }
        _idToAction.Clear();
    }

    private void ApplyPendingBindings()
    {
        var hwnd = Volatile.Read(ref _hwnd);
        if (hwnd == nint.Zero) return;
        UnregisterAll();
        var nextId = 100;
        var conflicts = new List<(string Combo, string Action)>();
        foreach (var (combo, action) in _pendingBindings)
        {
            if (string.IsNullOrWhiteSpace(combo)) continue;
            if (Win32Native.TryParseHotkey(combo, out var mods, out var vk))
            {
                var id = nextId++;
                if (Win32Native.RegisterHotKey(hwnd, id, mods, vk))
                {
                    _idToAction[id] = action;
                }
                else
                {
                    conflicts.Add((combo, action));
                }
            }
            else
            {
                conflicts.Add((combo, action));
            }
        }
        if (conflicts.Count > 0)
        {
            RegistrationConflicts?.Invoke(conflicts);
        }
    }

    public void Dispose()
    {
        if (_disposed) return;
        _disposed = true;
        var hwnd = Volatile.Read(ref _hwnd);
        if (hwnd != nint.Zero)
        {
            PostMessageW(hwnd, WM_QUIT, 0, 0);
        }
        if (_thread.IsAlive)
        {
            _thread.Join(1200);
        }
        _ready.Dispose();
    }
}
