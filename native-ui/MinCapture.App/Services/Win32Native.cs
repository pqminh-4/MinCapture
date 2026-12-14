using System.Runtime.InteropServices;
using Microsoft.Win32;

namespace MinCapture.App.Services;

/// <summary>
/// Direct Win32 APIs for Windows 11 native window behavior:
/// - WDA_EXCLUDEFROMCAPTURE (hide Recorder HUD / Overlay cleanly from captures)
/// - WS_EX_TRANSPARENT click-through (Input HUD)
/// - Instant physical window positioning across multi-monitor HiDPI virtual desktop
/// - Instant DWM-flushed hide/restore for zero-ghost screen capture
/// - Global Hotkeys (`RegisterHotKey`) &amp; Windows Run-key startup registration
/// </summary>
public static class Win32Native
{
    public const uint WDA_NONE = 0x00000000;
    public const uint WDA_EXCLUDEFROMCAPTURE = 0x00000011;

    public const int GWL_EXSTYLE = -20;
    public const int WS_EX_TRANSPARENT = 0x00000020;
    public const int WS_EX_LAYERED = 0x00080000;
    public const int WS_EX_TOOLWINDOW = 0x00000080;
    public const int WS_EX_NOACTIVATE = 0x08000000;

    public const uint SWP_NOZORDER = 0x0004;
    public const uint SWP_NOACTIVATE = 0x0010;
    public const uint SWP_SHOWWINDOW = 0x0040;
    public static readonly nint HWND_TOPMOST = new(-1);

    public const int DWMWA_TRANSITIONS_FORCEDISABLED = 3;
    public const int DWMWA_USE_IMMERSIVE_DARK_MODE = 20;
    public const int DWMWA_WINDOW_CORNER_PREFERENCE = 33;
    public const int DWMWCP_ROUND = 2;
    public const int DWMWA_SYSTEMBACKDROP_TYPE = 38;
    public const int DWMSBT_MAINWINDOW = 2; // Mica
    public const int DWMSBT_TRANSIENTWINDOW = 3; // Acrylic
    public const int DWMSBT_TABBEDWINDOW = 4; // Mica Alt

    public const uint MOD_ALT = 0x0001;
    public const uint MOD_CONTROL = 0x0002;
    public const uint MOD_SHIFT = 0x0004;
    public const uint MOD_WIN = 0x0008;
    public const uint MOD_NOREPEAT = 0x4000;
    public const int WM_HOTKEY = 0x0312;

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool SetWindowDisplayAffinity(nint hWnd, uint dwAffinity);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern int GetWindowLong(nint hWnd, int nIndex);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern int SetWindowLong(nint hWnd, int nIndex, int dwNewLong);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool SetWindowPos(nint hWnd, nint hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);

    [DllImport("dwmapi.dll")]
    public static extern int DwmSetWindowAttribute(nint hwnd, int attr, ref int attrValue, int attrSize);

    [DllImport("dwmapi.dll")]
    public static extern int DwmFlush();

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool RegisterHotKey(nint hWnd, int id, uint fsModifiers, uint vk);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool UnregisterHotKey(nint hWnd, int id);

    public const int SM_XVIRTUALSCREEN = 76;
    public const int SM_YVIRTUALSCREEN = 77;
    public const int SM_CXVIRTUALSCREEN = 78;
    public const int SM_CYVIRTUALSCREEN = 79;
    public const int SM_CXSCREEN = 0;
    public const int SM_CYSCREEN = 1;

    [DllImport("user32.dll")]
    public static extern int GetSystemMetrics(int nIndex);

    public static (int X, int Y, int Width, int Height) GetVirtualScreenBounds() =>
        (GetSystemMetrics(SM_XVIRTUALSCREEN),
         GetSystemMetrics(SM_YVIRTUALSCREEN),
         Math.Max(1, GetSystemMetrics(SM_CXVIRTUALSCREEN)),
         Math.Max(1, GetSystemMetrics(SM_CYVIRTUALSCREEN)));

    public static void SetExcludeFromCapture(nint hwnd, bool exclude)
    {
        if (hwnd == nint.Zero) return;
        SetWindowDisplayAffinity(hwnd, exclude ? WDA_EXCLUDEFROMCAPTURE : WDA_NONE);
    }

    public static void SetClickThrough(nint hwnd, bool clickThrough)
    {
        if (hwnd == nint.Zero) return;
        var ex = GetWindowLong(hwnd, GWL_EXSTYLE);
        if (clickThrough)
            ex |= WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        else
            ex &= ~WS_EX_TRANSPARENT;
        SetWindowLong(hwnd, GWL_EXSTYLE, ex);
    }

    public static void SetPhysicalBoundsTopmost(nint hwnd, int x, int y, int width, int height)
    {
        if (hwnd == nint.Zero) return;
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, width, height, SWP_SHOWWINDOW);
    }

    public static void SetDwmAuroraBackdrop(nint hwnd)
    {
        if (hwnd == nint.Zero) return;
        var dark = 1;
        _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, ref dark, sizeof(int));
        var round = DWMWCP_ROUND;
        _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, ref round, sizeof(int));
        var backdrop = DWMSBT_TRANSIENTWINDOW;
        _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, ref backdrop, sizeof(int));
    }

    public static void DisableDwmTransitions(nint hwnd, bool disable)
    {
        if (hwnd == nint.Zero) return;
        var val = disable ? 1 : 0;
        _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, ref val, sizeof(int));
        _ = DwmFlush();
    }

    public static void SetStartupRegistry(bool enable)
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(
                @"SOFTWARE\Microsoft\Windows\CurrentVersion\Run", writable: true);
            if (key is null) return;
            const string appName = "MinCapture";
            if (enable)
            {
                var exe = Environment.ProcessPath;
                if (!string.IsNullOrWhiteSpace(exe))
                    key.SetValue(appName, $"\"{exe}\" --minimized");
            }
            else
            {
                key.DeleteValue(appName, throwOnMissingValue: false);
            }
        }
        catch
        {
            // Non-fatal
        }
    }

    public static bool TryParseHotkey(string combo, out uint modifiers, out uint vk)
    {
        modifiers = MOD_NOREPEAT;
        vk = 0;
        if (string.IsNullOrWhiteSpace(combo)) return false;

        foreach (var rawPart in combo.Split('+', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
        {
            var p = rawPart.ToUpperInvariant();
            switch (p)
            {
                case "CTRL":
                case "CONTROL":
                case "COMMANDORCONTROL":
                case "CMDORCTRL":
                    modifiers |= MOD_CONTROL;
                    break;
                case "SHIFT":
                    modifiers |= MOD_SHIFT;
                    break;
                case "ALT":
                case "OPTION":
                    modifiers |= MOD_ALT;
                    break;
                case "WIN":
                case "SUPER":
                case "META":
                case "CMD":
                case "COMMAND":
                    modifiers |= MOD_WIN;
                    break;
                default:
                    if (vk != 0)
                        return false; // Duplicate main key
                    if (p.Length == 1 && ((p[0] >= 'A' && p[0] <= 'Z') || (p[0] >= '0' && p[0] <= '9')))
                    {
                        vk = p[0];
                    }
                    else if (p.StartsWith('F') && int.TryParse(p[1..], out var fNum) && fNum is >= 1 and <= 24)
                    {
                        vk = (uint)(0x70 + fNum - 1);
                    }
                    else
                    {
                        vk = p switch
                        {
                            "PRINTSCREEN" or "PRTSC" or "SNAPSHOT" => 0x2C,
                            "SPACE" => 0x20,
                            "TAB" => 0x09,
                            "ENTER" or "RETURN" => 0x0D,
                            "ESC" or "ESCAPE" => 0x1B,
                            "BACKSPACE" => 0x08,
                            "INSERT" or "INS" => 0x2D,
                            "DELETE" or "DEL" => 0x2E,
                            "HOME" => 0x24,
                            "END" => 0x23,
                            "PAGEUP" or "PGUP" => 0x21,
                            "PAGEDOWN" or "PGDN" => 0x22,
                            "LEFT" => 0x25,
                            "UP" => 0x26,
                            "RIGHT" => 0x27,
                            "DOWN" => 0x28,
                            ";" or "SEMICOLON" => 0xBA,
                            "=" or "EQUAL" or "PLUS" => 0xBB,
                            "," or "COMMA" => 0xBC,
                            "-" or "MINUS" => 0xBD,
                            "." or "PERIOD" => 0xBE,
                            "/" or "SLASH" => 0xBF,
                            "`" or "BACKQUOTE" or "TILDE" => 0xC0,
                            "[" or "BRACKETLEFT" => 0xDB,
                            "\\" or "BACKSLASH" => 0xDC,
                            "]" or "BRACKETRIGHT" => 0xDD,
                            "'" or "QUOTE" => 0xDE,
                            _ => 0u
                        };
                        if (vk == 0) return false;
                    }
                    break;
            }
        }
        if (vk == 0) return false;

        // Prevent hijacking regular typing keys globally without a modifier (allow bare F1-F24 & PrintScreen)
        bool hasModifier = (modifiers & (MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_WIN)) != 0;
        bool isFunctionOrPrint = vk == 0x2C || (vk >= 0x70 && vk <= 0x87);
        return hasModifier || isFunctionOrPrint;
    }
}
