using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.ApplicationLifetimes;
using Avalonia.Markup.Xaml;
using Avalonia.Platform;
using Avalonia.Threading;
using MinCapture.App.Services;

namespace MinCapture.App;

public partial class App : Application
{
    private NativeCoreBridge? _bridge;
    private GlobalHotkeyService? _hotkeys;
    private TrayIcon? _trayIcon;
    private MainWindow? _mainWindow;
    private IClassicDesktopStyleApplicationLifetime? _desktop;

    public override void Initialize()
    {
        AvaloniaXamlLoader.Load(this);
    }

    public override void OnFrameworkInitializationCompleted()
    {
        if (ApplicationLifetime is IClassicDesktopStyleApplicationLifetime desktop)
        {
            _desktop = desktop;
            _bridge = new NativeCoreBridge();
            _hotkeys = new GlobalHotkeyService();
            _mainWindow = new MainWindow(_bridge, _hotkeys, desktop);

            desktop.ShutdownMode = ShutdownMode.OnExplicitShutdown;

            SetupSystemTray(desktop);
            LocalizationService.Instance.LanguageChanged += _ => Dispatcher.UIThread.Post(RebuildTrayMenu);

            var startMinimized = desktop.Args?.Any(a => a.Equals("--minimized", StringComparison.OrdinalIgnoreCase)) == true;
            if (startMinimized)
            {
                // Keep MainWindow unshown for true zero-flash tray startup, while still initializing hotkeys & updater
                _ = _mainWindow.InitializeBackgroundAsync();
            }
            else
            {
                desktop.MainWindow = _mainWindow;
            }

            desktop.ShutdownRequested += (_, _) =>
            {
                _trayIcon?.Dispose();
                _hotkeys?.Dispose();
                _bridge?.Dispose();
            };
        }

        base.OnFrameworkInitializationCompleted();
    }

    private void SetupSystemTray(IClassicDesktopStyleApplicationLifetime desktop)
    {
        using var iconStream = AssetLoader.Open(new Uri("avares://MinCapture/Assets/mincapture.ico"));
        _trayIcon = new TrayIcon
        {
            Icon = new WindowIcon(iconStream),
            ToolTipText = "MinCapture — Windows 11 Native Capture, Local OCR & Broadcast Studio",
            IsVisible = true
        };
        _trayIcon.Clicked += (_, _) => _mainWindow?.RestoreFromTray();
        RebuildTrayMenu();
    }

    private void RebuildTrayMenu()
    {
        if (_trayIcon is null || _desktop is null) return;
        var loc = LocalizationService.Instance;
        var menu = new NativeMenu();

        var openItem = new NativeMenuItem(loc.TrayOpen);
        openItem.Click += (_, _) => _mainWindow?.RestoreFromTray();

        var regionItem = new NativeMenuItem($"{loc.TrayRegion} (Ctrl+Shift+A)");
        regionItem.Click += (_, _) => _ = _mainWindow?.StartOverlayCaptureAsync("region");

        var fullItem = new NativeMenuItem($"{loc.TrayFullscreen} (Ctrl+Shift+F)");
        fullItem.Click += (_, _) => _ = _mainWindow?.CaptureFullscreenAsync();

        var scrollItem = new NativeMenuItem($"{loc.TrayScroll} (Ctrl+Shift+S)");
        scrollItem.Click += (_, _) => _ = _mainWindow?.StartOverlayCaptureAsync("scroll");

        var ocrItem = new NativeMenuItem($"{loc.TrayOcr} (Ctrl+Shift+O)");
        ocrItem.Click += (_, _) => _ = _mainWindow?.StartOverlayCaptureAsync("ocr");

        var colorItem = new NativeMenuItem($"{loc.TrayColor} (Ctrl+Shift+C)");
        colorItem.Click += (_, _) => _ = _mainWindow?.StartOverlayCaptureAsync("color");

        var recordItem = new NativeMenuItem($"{loc.TrayRecord} (Ctrl+Shift+R)");
        recordItem.Click += (_, _) => _ = _mainWindow?.ToggleQuickRecordFromCommandAsync();

        var pinLastItem = new NativeMenuItem($"{loc.TrayPinLast} (Ctrl+Shift+P)");
        pinLastItem.Click += (_, _) => _ = _mainWindow?.PinLatestCaptureAsync();

        var broadcastItem = new NativeMenuItem(loc.TrayBroadcast);
        broadcastItem.Click += (_, _) =>
        {
            _mainWindow?.RestoreFromTray();
            _mainWindow?.NavigateTo("broadcast");
        };

        var updateItem = new NativeMenuItem(loc.TrayCheckUpdates);
        updateItem.Click += (_, _) =>
        {
            _mainWindow?.RestoreFromTray();
            _ = _mainWindow?.CheckForUpdatesAsync(manual: true);
        };

        var exitItem = new NativeMenuItem(loc.TrayExit);
        exitItem.Click += (_, _) =>
        {
            _mainWindow?.PrepareForExit();
            _desktop.Shutdown();
        };

        menu.Items.Add(openItem);
        menu.Items.Add(new NativeMenuItemSeparator());
        menu.Items.Add(regionItem);
        menu.Items.Add(fullItem);
        menu.Items.Add(scrollItem);
        menu.Items.Add(ocrItem);
        menu.Items.Add(colorItem);
        menu.Items.Add(recordItem);
        menu.Items.Add(pinLastItem);
        menu.Items.Add(new NativeMenuItemSeparator());
        menu.Items.Add(broadcastItem);
        menu.Items.Add(updateItem);
        menu.Items.Add(new NativeMenuItemSeparator());
        menu.Items.Add(exitItem);

        _trayIcon.Menu = menu;
    }
}
