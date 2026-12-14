using System.Text.Json;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Layout;
using Avalonia.Media;
using Avalonia.Threading;
using MinCapture.App.Models;
using MinCapture.App.Services;

namespace MinCapture.App.Windows;

public static class UtilityDialogs
{
    public sealed record MonitorPickResult(uint? MonitorId, bool CaptureAll);

    public static async Task<MonitorPickResult?> ShowMonitorPickerAsync(Window owner, List<MonitorInfo> monitors)
    {
        MonitorPickResult? picked = null;
        Window? dialog = null;

        var listPanel = new StackPanel { Spacing = 8 };
        foreach (var m in monitors)
        {
            var btn = new Button
            {
                HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Left,
                Padding = new Thickness(14, 11),
                CornerRadius = new CornerRadius(10),
                Content = new Grid
                {
                    ColumnDefinitions = ColumnDefinitions.Parse("*,Auto"),
                    Children =
                    {
                        new StackPanel
                        {
                            Spacing = 2,
                            Children =
                            {
                                new TextBlock { Text = $"{m.Name}{(m.IsPrimary ? " ★ Màn hình chính" : "")}", FontWeight = FontWeight.SemiBold, FontSize = 13.5 },
                                new TextBlock { Text = $"{m.Width} × {m.Height} · Tỉ lệ {m.ScaleFactor:P0} · Vị trí ({m.X}, {m.Y})", FontSize = 11.5, Opacity = 0.72 }
                            }
                        },
                        new TextBlock { [Grid.ColumnProperty] = 1, Text = "Chụp →", VerticalAlignment = VerticalAlignment.Center, Foreground = new SolidColorBrush(Color.Parse("#60CDFF")), FontWeight = FontWeight.SemiBold }
                    }
                }
            };
            btn.Click += (_, _) =>
            {
                picked = new MonitorPickResult(m.Id, false);
                dialog?.Close();
            };
            listPanel.Children.Add(btn);
        }

        var allBtn = new Button
        {
            HorizontalAlignment = HorizontalAlignment.Stretch,
            Padding = new Thickness(14, 11),
            CornerRadius = new CornerRadius(10),
            Content = $"Chụp gộp tất cả {monitors.Count} màn hình (Virtual Desktop)"
        };
        allBtn.Classes.Add("fluent-primary");
        allBtn.Click += (_, _) =>
        {
            picked = new MonitorPickResult(null, true);
            dialog?.Close();
        };
        listPanel.Children.Add(allBtn);

        var cancelBtn = new Button { Content = "Hủy", HorizontalAlignment = HorizontalAlignment.Right, Padding = new Thickness(14, 7) };
        cancelBtn.Click += (_, _) => dialog?.Close();

        var root = new Grid
        {
            RowDefinitions = RowDefinitions.Parse("Auto,*,Auto"),
            RowSpacing = 14,
            Children =
            {
                new TextBlock { Text = "Chọn màn hình cần chụp toàn màn", FontSize = 16, FontWeight = FontWeight.SemiBold },
                new ScrollViewer { [Grid.RowProperty] = 1, Content = listPanel },
                new Border { [Grid.RowProperty] = 2, Child = cancelBtn }
            }
        };

        dialog = DialogChrome.CreateFluentDialog("Chọn màn hình (Multi-Monitor)", 470, Math.Min(460, 190 + monitors.Count * 68), root);
        await dialog.ShowDialog(owner);
        return picked;
    }

    public sealed record CommandAction(string Id, string Title, string Hint, string Shortcut);

    public static async Task<(string? ActionId, string? SearchQuery)> ShowCommandPaletteAsync(Window owner)
    {
        string? selectedAction = null;
        string? searchJump = null;
        Window? dialog = null;

        var loc = LocalizationService.Instance;
        CommandAction[] allActions =
        [
            new("region", loc.T("Chụp vùng chọn (Window Snap + Loupe)", "Capture Region (Window Snap + Loupe)"), "Overlay", "Ctrl+Shift+A"),
            new("fullscreen", loc.T("Chụp toàn màn hình / Chọn màn hình", "Capture Fullscreen / Pick Monitor"), "Capture", "Ctrl+Shift+F"),
            new("scroll", loc.T("Chụp cuộn trang dài (Auto-Stitch)", "Scrolling Capture (Auto-Stitch)"), "Capture", "Ctrl+Shift+S"),
            new("ocr", loc.T("Quét chữ ngoại tuyến (Local PP-OCRv5)", "Local Offline OCR (PP-OCRv5)"), "OCR", "Ctrl+Shift+O"),
            new("color", loc.T("Lấy mã màu màn hình (HEX/RGB/HSL/OKLCH)", "Color Picker (HEX/RGB/HSL/OKLCH)"), "Tool", "Ctrl+Shift+C"),
            new("record", loc.T("Quay nhanh vùng màn hình 60 FPS", "Quick Screen Record 60 FPS"), "Record", "Ctrl+Shift+R"),
            new("pin-last", loc.T("Ghim ảnh chụp gần nhất lên màn hình", "Pin Latest Screenshot"), "Pin", "Ctrl+Shift+P"),
            new("nav:home", loc.T("Đi tới Trang chủ (Hub)", "Go to Home Hub"), "Nav", ""),
            new("nav:broadcast", loc.T("Đi tới Broadcast Studio DX12", "Go to Broadcast Studio DX12"), "Nav", ""),
            new("nav:annotation", loc.T("Đi tới Annotation Studio", "Go to Annotation Studio"), "Nav", ""),
            new("nav:library", loc.T("Đi tới Thư viện & Tìm kiếm OCR", "Go to OCR Library"), "Nav", ""),
            new("nav:settings", loc.T("Đi tới Cài đặt hệ thống", "Go to Settings"), "Nav", ""),
            new("check-updates", loc.T("Kiểm tra bản cập nhật mới (Ed25519)", "Check for Native Updates (Ed25519)"), "System", "")
        ];

        var searchBox = new TextBox
        {
            Watermark = loc.T("Gõ lệnh nhanh hoặc từ khóa tìm trong Thư viện OCR...", "Type command or search OCR Library..."),
            Height = 40
        };
        var itemsPanel = new StackPanel { Spacing = 4 };

        void Rebuild(string filter)
        {
            itemsPanel.Children.Clear();
            var q = filter.Trim();
            var matches = string.IsNullOrEmpty(q)
                ? allActions
                : allActions.Where(a => a.Title.Contains(q, StringComparison.OrdinalIgnoreCase) || a.Hint.Contains(q, StringComparison.OrdinalIgnoreCase)).ToArray();

            foreach (var act in matches)
            {
                var btn = new Button
                {
                    HorizontalAlignment = HorizontalAlignment.Stretch,
                    HorizontalContentAlignment = HorizontalAlignment.Stretch,
                    Padding = new Thickness(12, 9),
                    CornerRadius = new CornerRadius(8),
                    Background = Brushes.Transparent,
                    Content = new Grid
                    {
                        ColumnDefinitions = ColumnDefinitions.Parse("*,Auto"),
                        Children =
                        {
                            new TextBlock { Text = act.Title, FontSize = 13, VerticalAlignment = VerticalAlignment.Center },
                            new TextBlock
                            {
                                [Grid.ColumnProperty] = 1,
                                Text = string.IsNullOrEmpty(act.Shortcut) ? act.Hint : act.Shortcut,
                                FontSize = 11,
                                FontFamily = new FontFamily("Cascadia Code, Consolas"),
                                Opacity = 0.65,
                                VerticalAlignment = VerticalAlignment.Center
                            }
                        }
                    }
                };
                btn.Click += (_, _) =>
                {
                    selectedAction = act.Id;
                    dialog?.Close();
                };
                itemsPanel.Children.Add(btn);
            }

            if (!string.IsNullOrEmpty(q))
            {
                var jumpBtn = new Button
                {
                    HorizontalAlignment = HorizontalAlignment.Stretch,
                    HorizontalContentAlignment = HorizontalAlignment.Left,
                    Padding = new Thickness(12, 9),
                    CornerRadius = new CornerRadius(8),
                    Content = $"🔍 Tìm \"{q}\" trong Thư viện OCR (SQLite FTS5) →"
                };
                jumpBtn.Classes.Add("fluent-primary");
                jumpBtn.Click += (_, _) =>
                {
                    searchJump = q;
                    dialog?.Close();
                };
                itemsPanel.Children.Add(jumpBtn);
            }
        }

        searchBox.TextChanged += (_, _) => Rebuild(searchBox.Text ?? "");
        searchBox.KeyDown += (_, e) =>
        {
            if (e.Key == Key.Escape) { dialog?.Close(); e.Handled = true; }
            else if (e.Key == Key.Enter)
            {
                var q = (searchBox.Text ?? "").Trim();
                var first = allActions.FirstOrDefault(a => string.IsNullOrEmpty(q) || a.Title.Contains(q, StringComparison.OrdinalIgnoreCase));
                if (first is not null && !string.IsNullOrEmpty(q))
                    selectedAction = first.Id;
                else if (!string.IsNullOrEmpty(q))
                    searchJump = q;
                dialog?.Close();
                e.Handled = true;
            }
        };
        Rebuild("");

        var root = new Grid
        {
            RowDefinitions = RowDefinitions.Parse("Auto,*"),
            RowSpacing = 12,
            Children =
            {
                searchBox,
                new ScrollViewer { [Grid.RowProperty] = 1, Content = itemsPanel }
            }
        };

        dialog = DialogChrome.CreateFluentDialog("Command Palette (Ctrl+K)", 560, 440, root);
        dialog.Opened += (_, _) => searchBox.Focus();
        await dialog.ShowDialog(owner);
        return (selectedAction, searchJump);
    }

    public static async Task ShowUpdateDialogAsync(Window owner, NativeCoreBridge bridge, UpdateCheckResult info)
    {
        Window? dialog = null;
        var loc = LocalizationService.Instance;

        var progressBar = new ProgressBar { Minimum = 0, Maximum = 100, Height = 8, IsVisible = false };
        var statusText = new TextBlock
        {
            Text = loc.T("Xác thực chữ ký Ed25519 (Minisign) trước khi chạy bộ cài.", "Verifies Ed25519 (Minisign) cryptographic signature before launching installer."),
            FontSize = 11.5,
            Opacity = 0.78,
            TextWrapping = TextWrapping.Wrap
        };

        void OnCoreEvent(string ev, string json)
        {
            if (ev != "mincapture://update-progress") return;
            try
            {
                var p = JsonSerializer.Deserialize<UpdateProgressEvent>(json, NativeCoreBridge.JsonOpts);
                if (p is null) return;
                Dispatcher.UIThread.Post(() =>
                {
                    progressBar.IsVisible = p.Stage is "checking" or "downloading" or "verifying" or "installing";
                    progressBar.Value = p.Percent;
                    statusText.Text = $"{p.Message} ({p.Percent:F0}%)";
                });
            }
            catch { }
        }

        bridge.CoreEventReceived += OnCoreEvent;

        var skipBtn = new Button { Content = loc.T("Bỏ qua bản này", "Skip this version"), Padding = new Thickness(12, 7) };
        var laterBtn = new Button { Content = loc.T("Để sau", "Later"), Padding = new Thickness(12, 7) };
        var installBtn = new Button { Content = loc.T("Tải & Cài đặt ngay", "Download & Install"), Padding = new Thickness(16, 7) };
        installBtn.Classes.Add("fluent-primary");

        skipBtn.Click += async (_, _) =>
        {
            if (!string.IsNullOrWhiteSpace(info.LatestVersion))
            {
                try { await bridge.InvokeVoidAsync("skip_update_version", new { version = info.LatestVersion }); }
                catch { }
            }
            dialog?.Close();
        };
        laterBtn.Click += (_, _) => dialog?.Close();
        installBtn.Click += async (_, _) =>
        {
            installBtn.IsEnabled = false;
            skipBtn.IsEnabled = false;
            laterBtn.IsEnabled = false;
            progressBar.IsVisible = true;
            try
            {
                var launched = await bridge.InvokeAsync<bool>("download_and_install_update");
                if (launched)
                {
                    statusText.Text = loc.T("Đã khởi chạy bộ cài đặt bảo mật! Ứng dụng sẽ tự khởi động lại.", "Verified installer launched! App will restart automatically.");
                    await Task.Delay(900);
                    Environment.Exit(0);
                }
            }
            catch (Exception ex)
            {
                statusText.Text = $"Lỗi cập nhật: {ex.Message}";
                installBtn.IsEnabled = true;
                skipBtn.IsEnabled = true;
                laterBtn.IsEnabled = true;
            }
        };

        var notesBox = new TextBox
        {
            Text = string.IsNullOrWhiteSpace(info.ReleaseNotes) ? "Cải tiến hiệu năng, độ ổn định và tính năng mới cho MinCapture." : info.ReleaseNotes,
            IsReadOnly = true,
            TextWrapping = TextWrapping.Wrap,
            MinHeight = 120,
            MaxHeight = 200
        };

        var root = new Grid
        {
            RowDefinitions = RowDefinitions.Parse("Auto,Auto,*,Auto,Auto,Auto"),
            RowSpacing = 10,
            Children =
            {
                new TextBlock
                {
                    Text = loc.T($"Có bản cập nhật MinCapture v{info.LatestVersion}", $"MinCapture v{info.LatestVersion} Available"),
                    FontSize = 18,
                    FontWeight = FontWeight.SemiBold
                },
                new TextBlock
                {
                    [Grid.RowProperty] = 1,
                    Text = $"Phiên bản hiện tại: v{info.CurrentVersion} → Bản mới: v{info.LatestVersion}  ·  🔐 Ed25519 Signed",
                    FontSize = 12,
                    Foreground = new SolidColorBrush(Color.Parse("#60CDFF"))
                },
                new Border { [Grid.RowProperty] = 2, Child = notesBox },
                new Border { [Grid.RowProperty] = 3, Child = progressBar },
                new Border { [Grid.RowProperty] = 4, Child = statusText },
                new StackPanel
                {
                    [Grid.RowProperty] = 5,
                    Orientation = Orientation.Horizontal,
                    HorizontalAlignment = HorizontalAlignment.Right,
                    Spacing = 8,
                    Children = { skipBtn, laterBtn, installBtn }
                }
            }
        };

        dialog = DialogChrome.CreateFluentDialog("MinCapture Native Auto-Updater", 520, 400, root);
        dialog.Closed += (_, _) => bridge.CoreEventReceived -= OnCoreEvent;
        await dialog.ShowDialog(owner);
    }
}
