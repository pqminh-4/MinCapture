using Avalonia;
using Avalonia.Controls;
using Avalonia.Styling;

namespace MinCapture.App.Services;

/// <summary>
/// Manages the dedicated Aurora Liquid Glass Sapphire Windows 11 Acrylic/Mica backdrop.
/// Locked cleanly to the dark sapphire liquid-glass aesthetic (no Light/Dark toggle).
/// </summary>
public sealed class ThemeService
{
    public static ThemeService Instance { get; } = new();

    public string CurrentMode => "aurora-glass";
    public bool IsDarkActive => true;

    public void ApplyAuroraGlass(Window window)
    {
        if (Application.Current is not null)
        {
            Application.Current.RequestedThemeVariant = ThemeVariant.Dark;
        }

        // Prefer AcrylicBlur so the translucent sapphire-aurora glass refracts the real Windows 11 desktop behind it
        window.TransparencyLevelHint =
        [
            WindowTransparencyLevel.AcrylicBlur,
            WindowTransparencyLevel.Mica,
            WindowTransparencyLevel.None
        ];

        var handle = window.TryGetPlatformHandle()?.Handle ?? nint.Zero;
        if (handle != nint.Zero)
        {
            Win32Native.SetDwmAuroraBackdrop(handle);
        }
    }
}
