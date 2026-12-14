using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Shapes;
using Avalonia.Interactivity;
using Avalonia.Layout;
using Avalonia.Media;
using Avalonia.Media.Imaging;
using Avalonia.Threading;
using MinCapture.App.Models;
using MinCapture.App.Services;

namespace MinCapture.App.Views;

public partial class HubView : UserControl
{
    public event Action<string>? StartCaptureRequested; // "region" | "ocr" | "scroll" | "color" | "record"
    public event Action? FullscreenCaptureRequested;
    public event Action? NavigateToBroadcastRequested;
    public event Action? NavigateToLibraryRequested;
    public event Action<CaptureRecord>? OpenInStudioRequested;
    public event Action<CaptureRecord>? OpenInTrimmerRequested;
    public event Action<CaptureRecord>? PinCaptureRequested;
    public event Action<string>? StatusMessage;

    private NativeCoreBridge? _bridge;
    private AppSettings? _cachedSettings;
    private bool _updatingDelay;
    private CancellationTokenSource? _refreshCts;
    private readonly List<Bitmap> _loadedBitmaps = new();

    public uint SelectedDelaySeconds { get; private set; }

    public HubView()
    {
        InitializeComponent();
        LocalizationService.Instance.LanguageChanged += _ => Dispatcher.UIThread.Post(ApplyLocalization);
        ApplyLocalization();
    }

    public void AttachBridge(NativeCoreBridge bridge)
    {
        _bridge = bridge;
        _ = RefreshAsync();
        _ = LoadHealthChipAsync();
    }

    private void ApplyLocalization()
    {
        var loc = LocalizationService.Instance;
        PrimaryCtaLabel.Text = loc.CaptureRegionLabel;
        TileFullscreenLabel.Text = loc.FullscreenLabel;
        TileScrollLabel.Text = loc.ScrollLabel;
        TileOcrLabel.Text = loc.LocalOcrLabel;
        TileColorLabel.Text = loc.ColorPickerLabel;
        TileBroadcastLabel.Text = loc.BroadcastLabel;
        QuickRecordLabel.Text = loc.QuickRecordLabel;
        RecentHeadingText.Text = loc.RecentCapturesHeading;
        LibraryLinkText.Text = loc.LibraryAllLabel;
        EmptyTitleText.Text = loc.EmptyCapturesTitle;
        EmptyHintText.Text = loc.EmptyCapturesHint;
    }

    private async Task LoadHealthChipAsync()
    {
        if (_bridge is null) return;
        try
        {
            var rep = await _bridge.InvokeAsync<SystemComponentsReport>("inspect_system_components");
            Dispatcher.UIThread.Post(() =>
            {
                var gpuLabel = rep.Gpu.Available ? rep.Gpu.Backend : "CPU";
                var encLabel = rep.FfmpegAvailable ? rep.RecommendedEncoder : "No FFmpeg";
                HealthChipText.Text = $"{gpuLabel} · {encLabel}";
                HealthDot.Fill = new SolidColorBrush(Color.Parse(
                    rep.Gpu.Available && rep.FfmpegAvailable ? "#34D399" : "#FBBF24"));
            });
        }
        catch { }
    }

    public async Task RefreshAsync()
    {
        if (_bridge is null) return;

        _refreshCts?.Cancel();
        _refreshCts?.Dispose();
        _refreshCts = new CancellationTokenSource();
        var ct = _refreshCts.Token;

        try
        {
            var settingsTask = _bridge.InvokeAsync<AppSettings>("get_settings");
            var statsTask = _bridge.InvokeAsync<LibraryStats>("get_library_stats");
            var recentTask = _bridge.InvokeAsync<List<CaptureRecord>>("list_captures", new { limit = 8, offset = 0 });

            await Task.WhenAll(settingsTask, statsTask, recentTask);
            if (ct.IsCancellationRequested) return;

            var settings = settingsTask.Result;
            var stats = statsTask.Result;
            var recent = recentTask.Result;
            _cachedSettings = settings;
            SelectedDelaySeconds = settings.DelaySeconds;

            var decoded = await Task.Run(() =>
            {
                var map = new Dictionary<string, Bitmap?>(recent.Count);
                foreach (var item in recent)
                {
                    if (ct.IsCancellationRequested) break;
                    var path = item.PreviewImagePath;
                    if (!string.IsNullOrWhiteSpace(path) && File.Exists(path))
                    {
                        try
                        {
                            using var fs = File.OpenRead(path);
                            map[item.Id] = Bitmap.DecodeToWidth(fs, 380);
                        }
                        catch
                        {
                            map[item.Id] = null;
                        }
                    }
                }
                return map;
            }, ct);

            if (ct.IsCancellationRequested)
            {
                foreach (var b in decoded.Values) b?.Dispose();
                return;
            }

            Dispatcher.UIThread.Post(() =>
            {
                if (ct.IsCancellationRequested)
                {
                    foreach (var b in decoded.Values) b?.Dispose();
                    return;
                }

                RegionHotkeyLabel.Text = settings.Hotkeys.CaptureRegion;
                RecentStatsLabel.Text = $"{stats.TotalItems} {LocalizationService.Instance.T("mục", "items")} · {stats.OcrIndexed} OCR · {CaptureRecord.FormatBytes(stats.TotalBytes)}";

                _updatingDelay = true;
                try
                {
                    SelectDelayValue(settings.DelaySeconds);
                }
                finally { _updatingDelay = false; }

                RenderRecentCards(recent, decoded);
            });
        }
        catch (OperationCanceledException) { }
        catch (Exception ex)
        {
            StatusMessage?.Invoke($"Lỗi tải dữ liệu Hub: {ex.Message}");
        }
    }

    private void SelectDelayValue(uint secs)
    {
        for (int i = 0; i < DelayCombo.Items.Count; i++)
        {
            if (DelayCombo.Items[i] is ComboBoxItem ci && uint.TryParse(ci.Tag?.ToString(), out var v) && v == secs)
            {
                DelayCombo.SelectedIndex = i;
                return;
            }
        }
        DelayCombo.SelectedIndex = 0;
    }

    private async void OnDelayChanged(object? sender, SelectionChangedEventArgs e)
    {
        if (_updatingDelay || _bridge is null) return;
        if (DelayCombo.SelectedItem is ComboBoxItem ci && uint.TryParse(ci.Tag?.ToString(), out var secs))
        {
            SelectedDelaySeconds = secs;
            try
            {
                var settings = _cachedSettings ?? await _bridge.InvokeAsync<AppSettings>("get_settings");
                settings.DelaySeconds = secs;
                _cachedSettings = await _bridge.InvokeAsync<AppSettings>("save_settings", settings);
            }
            catch { }
        }
    }

    private void DisposeLoadedBitmaps()
    {
        foreach (var b in _loadedBitmaps)
        {
            try { b.Dispose(); } catch { }
        }
        _loadedBitmaps.Clear();
    }

    private void RenderRecentCards(List<CaptureRecord> items, Dictionary<string, Bitmap?> decoded)
    {
        DisposeLoadedBitmaps();
        RecentCardsGrid.Children.Clear();
        EmptyStatePanel.IsVisible = items.Count == 0;
        RecentCardsGrid.IsVisible = items.Count > 0;

        foreach (var item in items)
        {
            decoded.TryGetValue(item.Id, out var bmp);
            if (bmp is not null) _loadedBitmaps.Add(bmp);
            RecentCardsGrid.Children.Add(BuildCaptureCard(item, bmp));
        }
    }

    private Control BuildCaptureCard(CaptureRecord rec, Bitmap? bmp)
    {
        var loc = LocalizationService.Instance;
        var thumbGrid = new Grid();
        if (bmp is not null)
        {
            thumbGrid.Children.Add(new Image { Source = bmp, Stretch = Stretch.UniformToFill });
        }
        else
        {
            thumbGrid.Children.Add(CreateVectorIcon(rec.IsVideo ? "IconBroadcast" : "IconFullscreen", 26, "#7A95B8"));
        }

        if (rec.IsVideo)
        {
            var durText = rec.DurationMs.HasValue
                ? TimeSpan.FromMilliseconds(rec.DurationMs.Value).ToString(@"mm\:ss")
                : rec.FormatKind;
            thumbGrid.Children.Add(new Border
            {
                HorizontalAlignment = HorizontalAlignment.Right,
                VerticalAlignment = VerticalAlignment.Bottom,
                Margin = new Thickness(0, 0, 7, 7),
                Padding = new Thickness(7, 2),
                CornerRadius = new CornerRadius(6),
                Background = new SolidColorBrush(Color.FromArgb(205, 10, 16, 28)),
                Child = new TextBlock
                {
                    Text = $"▶ {durText}",
                    FontSize = 10.5,
                    FontWeight = FontWeight.SemiBold,
                    Foreground = Brushes.White
                }
            });
        }

        var thumbBorder = new Border
        {
            Height = 132,
            CornerRadius = new CornerRadius(10),
            ClipToBounds = true,
            BorderBrush = new SolidColorBrush(Color.FromArgb(46, 255, 255, 255)),
            BorderThickness = new Thickness(1),
            Background = new SolidColorBrush(Color.Parse("#0B1322")),
            Child = thumbGrid
        };

        Action openPrimary = rec.IsVideo
            ? () => OpenInTrimmerRequested?.Invoke(rec)
            : () => OpenInStudioRequested?.Invoke(rec);

        var actionsRow = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 2,
            Margin = new Thickness(-4, 2, 0, 0)
        };

        if (!rec.IsVideo)
        {
            actionsRow.Children.Add(CreateMiniAction("IconCopy", loc.T("Sao chép ảnh", "Copy image"), async () =>
            {
                if (_bridge is null) return;
                try
                {
                    await _bridge.InvokeVoidAsync("copy_image_file", new { path = rec.FilePath });
                    StatusMessage?.Invoke(loc.T("Đã sao chép ảnh vào Clipboard.", "Copied image to Clipboard."));
                }
                catch (Exception ex) { StatusMessage?.Invoke(ex.Message); }
            }));
        }

        actionsRow.Children.Add(CreateMiniAction(
            "IconAnnotate",
            rec.IsVideo ? loc.TrimVideoLabel : loc.T("Mở trong Annotation Studio", "Open in Annotation Studio"),
            openPrimary));

        if (!rec.IsVideo)
        {
            actionsRow.Children.Add(CreateMiniAction("IconPin", loc.T("Ghim nổi lên màn hình", "Pin on screen"), () =>
            {
                PinCaptureRequested?.Invoke(rec);
            }));
        }

        actionsRow.Children.Add(CreateMiniAction("IconFolder", loc.T("Mở trong File Explorer", "Reveal in File Explorer"), async () =>
        {
            if (_bridge is null) return;
            try { await _bridge.InvokeVoidAsync("reveal_in_explorer", new { path = rec.FilePath }); }
            catch (Exception ex) { StatusMessage?.Invoke(ex.Message); }
        }));

        var titleBlock = new TextBlock
        {
            Text = rec.Title,
            FontWeight = FontWeight.SemiBold,
            FontSize = 13.5,
            Foreground = new SolidColorBrush(Color.Parse("#F4F8FF")),
            TextTrimming = TextTrimming.CharacterEllipsis
        };

        var metaBlock = new TextBlock
        {
            Text = rec.DisplayMeta,
            FontSize = 11.5,
            Foreground = new SolidColorBrush(Color.Parse("#9BB4D4")),
            FontFamily = new FontFamily("Cascadia Code, Consolas, monospace")
        };

        var cardContent = new StackPanel
        {
            Spacing = 8,
            Children =
            {
                thumbBorder,
                new StackPanel { Spacing = 2, Margin = new Thickness(2, 2, 2, 0), Children = { titleBlock, metaBlock } },
                actionsRow
            }
        };

        var card = new Border
        {
            Margin = new Thickness(0, 0, 14, 14),
            Child = cardContent
        };
        card.Classes.Add("media-glass-card");
        card.DoubleTapped += (_, _) => openPrimary();
        return card;
    }

    private Control CreateVectorIcon(string resourceKey, double size, string strokeHex)
    {
        Geometry? geo = null;
        if (Application.Current?.TryFindResource(resourceKey, out var res) == true && res is Geometry g)
            geo = g;
        return new Avalonia.Controls.Shapes.Path
        {
            Data = geo,
            Stroke = new SolidColorBrush(Color.Parse(strokeHex)),
            StrokeThickness = 1.65,
            Stretch = Stretch.Uniform,
            Width = size,
            Height = size,
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center
        };
    }

    private Button CreateMiniAction(string iconKey, string tip, Action onClick)
    {
        var btn = new Button
        {
            Content = CreateVectorIcon(iconKey, 14, "#B5CBE6"),
            Padding = new Thickness(7, 5)
        };
        btn.Classes.Add("icon-btn");
        ToolTip.SetTip(btn, tip);
        btn.Click += (_, _) => onClick();
        return btn;
    }

    private void OnCaptureRegionClick(object? sender, RoutedEventArgs e) => StartCaptureRequested?.Invoke("region");
    private void OnFullscreenClick(object? sender, RoutedEventArgs e) => FullscreenCaptureRequested?.Invoke();
    private void OnScrollCaptureClick(object? sender, RoutedEventArgs e) => StartCaptureRequested?.Invoke("scroll");
    private void OnOcrCaptureClick(object? sender, RoutedEventArgs e) => StartCaptureRequested?.Invoke("ocr");
    private void OnColorPickerClick(object? sender, RoutedEventArgs e) => StartCaptureRequested?.Invoke("color");
    private void OnQuickRecordClick(object? sender, RoutedEventArgs e) => StartCaptureRequested?.Invoke("record");
    private void OnOpenBroadcastClick(object? sender, RoutedEventArgs e) => NavigateToBroadcastRequested?.Invoke();
    private void OnOpenLibraryClick(object? sender, RoutedEventArgs e) => NavigateToLibraryRequested?.Invoke();

    protected override void OnDetachedFromVisualTree(VisualTreeAttachmentEventArgs e)
    {
        base.OnDetachedFromVisualTree(e);
        _refreshCts?.Cancel();
        DisposeLoadedBitmaps();
    }
}
