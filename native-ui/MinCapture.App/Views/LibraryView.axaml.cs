using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Interactivity;
using Avalonia.Layout;
using Avalonia.Media;
using Avalonia.Media.Imaging;
using Avalonia.Threading;
using FluentAvalonia.UI.Controls;
using MinCapture.App.Models;
using MinCapture.App.Services;

namespace MinCapture.App.Views;

public partial class LibraryView : UserControl
{
    private NativeCoreBridge? _bridge;
    private string? _activeKind;
    private bool _favoritesOnly;
    private CancellationTokenSource? _searchDebounce;
    private CancellationTokenSource? _loadCts;
    private readonly List<Bitmap> _loadedBitmaps = new();

    public event Action<CaptureRecord>? OpenInStudioRequested;
    public event Action<CaptureRecord>? OpenInTrimmerRequested;
    public event Action<CaptureRecord>? PinCaptureRequested;
    public event Action<string>? StatusMessage;

    public LibraryView()
    {
        InitializeComponent();
        LocalizationService.Instance.LanguageChanged += _ => Dispatcher.UIThread.Post(ApplyLocalization);
        ApplyLocalization();
    }

    public void AttachBridge(NativeCoreBridge bridge)
    {
        _bridge = bridge;
    }

    private void ApplyLocalization()
    {
        var loc = LocalizationService.Instance;
        SearchBox.Watermark = loc.T(
            "Tìm theo tên hoặc văn bản OCR bên trong ảnh (hỗ trợ tiếng Việt không dấu)...",
            "Search by title or embedded OCR text (diacritic-insensitive)...");
        FilterAll.Content = loc.T("Tất cả", "All");
        FilterImg.Content = loc.T("Ảnh chụp", "Images");
        FilterScroll.Content = loc.T("Ảnh cuộn", "Scroll");
        FilterVid.Content = loc.T("Video", "Videos");
        FilterFav.Content = loc.T("★ Yêu thích", "★ Favorites");
    }

    public void ApplyExternalSearch(string query)
    {
        Dispatcher.UIThread.Post(() =>
        {
            SearchBox.Text = query;
            _ = LoadAsync();
        });
    }

    public async Task LoadAsync()
    {
        if (_bridge is null) return;

        // Always read Avalonia control properties on the UI thread (fixes cross-thread InvalidOperationException)
        string? search = await Dispatcher.UIThread.InvokeAsync(() => SearchBox.Text?.Trim());

        _loadCts?.Cancel();
        _loadCts?.Dispose();
        _loadCts = new CancellationTokenSource();
        var ct = _loadCts.Token;

        try
        {
            var items = await _bridge.InvokeAsync<List<CaptureRecord>>("list_captures", new
            {
                search = string.IsNullOrEmpty(search) ? null : search,
                kind = _activeKind,
                favoritesOnly = _favoritesOnly ? (bool?)true : null,
                limit = 120,
                offset = 0
            });
            if (ct.IsCancellationRequested) return;

            // Decode thumbnails off the UI thread so large libraries never stutter
            var decodedThumbs = await Task.Run(() =>
            {
                var map = new Dictionary<string, Bitmap?>(items.Count);
                foreach (var item in items)
                {
                    if (ct.IsCancellationRequested) break;
                    var path = item.PreviewImagePath;
                    if (!string.IsNullOrWhiteSpace(path) && File.Exists(path))
                    {
                        try
                        {
                            using var fs = File.OpenRead(path);
                            map[item.Id] = Bitmap.DecodeToWidth(fs, 340);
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
                foreach (var b in decodedThumbs.Values) b?.Dispose();
                return;
            }

            Dispatcher.UIThread.Post(() =>
            {
                if (ct.IsCancellationRequested)
                {
                    foreach (var b in decodedThumbs.Values) b?.Dispose();
                    return;
                }

                DisposeLoadedBitmaps();
                ItemsPanel.Children.Clear();
                var loc = LocalizationService.Instance;
                LibraryCountLabel.Text = loc.T(
                    $"Tìm thấy {items.Count} mục trong thư viện MinCapture",
                    $"Found {items.Count} items in MinCapture library");

                foreach (var item in items)
                {
                    decodedThumbs.TryGetValue(item.Id, out var bmp);
                    if (bmp is not null) _loadedBitmaps.Add(bmp);
                    ItemsPanel.Children.Add(CreateCard(item, bmp));
                }
            });
        }
        catch (OperationCanceledException) { }
        catch (Exception ex)
        {
            StatusMessage?.Invoke($"Lỗi truy vấn thư viện: {ex.Message}");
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

    private Control CreateCard(CaptureRecord rec, Bitmap? thumbBitmap)
    {
        var loc = LocalizationService.Instance;
        var thumbGrid = new Grid();
        if (thumbBitmap is not null)
        {
            thumbGrid.Children.Add(new Image { Source = thumbBitmap, Stretch = Stretch.UniformToFill });
        }
        else
        {
            thumbGrid.Children.Add(new SymbolIcon
            {
                Symbol = rec.IsVideo ? Symbol.Video : Symbol.Image,
                FontSize = 30,
                Opacity = 0.45
            });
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

        var thumb = new Border
        {
            Width = 256,
            Height = 148,
            CornerRadius = new CornerRadius(7),
            ClipToBounds = true,
            Background = new SolidColorBrush(Color.Parse("#10141D")),
            Child = thumbGrid
        };

        var favBtn = MakeIcon(rec.IsFavorite ? Symbol.StarFilled : Symbol.Star, loc.T("Yêu thích", "Favorite"), async () =>
        {
            if (_bridge is null) return;
            await _bridge.InvokeVoidAsync("update_capture_meta", new { id = rec.Id, isFavorite = !rec.IsFavorite });
            await LoadAsync();
        });

        Action openPrimary = rec.IsVideo
            ? () => OpenInTrimmerRequested?.Invoke(rec)
            : () => OpenInStudioRequested?.Invoke(rec);

        var editBtn = MakeIcon(
            rec.IsVideo ? Symbol.Cut : Symbol.Edit,
            rec.IsVideo ? loc.TrimVideoLabel : loc.T("Chỉnh sửa / OCR", "Edit / OCR"),
            openPrimary);

        var revealBtn = MakeIcon(Symbol.Folder, loc.T("Mở thư mục", "Reveal in Explorer"), async () =>
        {
            if (_bridge is null) return;
            try { await _bridge.InvokeVoidAsync("reveal_in_explorer", new { path = rec.FilePath }); }
            catch (Exception ex) { StatusMessage?.Invoke(ex.Message); }
        });

        var delBtn = MakeIcon(Symbol.Delete, loc.T("Xóa mục này", "Delete item"), async () =>
        {
            if (_bridge is null) return;
            try
            {
                await _bridge.InvokeVoidAsync("delete_capture", new { id = rec.Id, deleteFile = true });
                await LoadAsync();
                StatusMessage?.Invoke(loc.T("Đã xóa mục khỏi thư viện.", "Deleted item from library."));
            }
            catch (Exception ex) { StatusMessage?.Invoke(ex.Message); }
        });

        var actionsRow = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 2
        };
        actionsRow.Children.Add(editBtn);

        if (!rec.IsVideo)
        {
            var copyBtn = MakeIcon(Symbol.Copy, loc.T("Sao chép ảnh", "Copy Image"), async () =>
            {
                if (_bridge is null) return;
                try
                {
                    await _bridge.InvokeVoidAsync("copy_image_file", new { path = rec.FilePath });
                    StatusMessage?.Invoke(loc.T("Đã sao chép ảnh vào Clipboard.", "Copied image to Clipboard."));
                }
                catch (Exception ex) { StatusMessage?.Invoke(ex.Message); }
            });
            var pinBtn = MakeIcon(Symbol.Pin, loc.T("Ghim nổi", "Pin on Screen"), () => PinCaptureRequested?.Invoke(rec));
            actionsRow.Children.Add(copyBtn);
            actionsRow.Children.Add(pinBtn);
        }

        actionsRow.Children.Add(favBtn);
        actionsRow.Children.Add(revealBtn);
        actionsRow.Children.Add(delBtn);

        var stack = new StackPanel
        {
            Width = 256,
            Spacing = 8,
            Children =
            {
                thumb,
                new TextBlock
                {
                    Text = rec.Title,
                    FontWeight = FontWeight.SemiBold,
                    FontSize = 13,
                    TextTrimming = TextTrimming.CharacterEllipsis
                },
                new TextBlock
                {
                    Text = rec.HasOcr ? $"{rec.DisplayMeta} · OCR" : rec.DisplayMeta,
                    FontSize = 11.5,
                    Opacity = 0.7
                },
                actionsRow
            }
        };

        var card = new Border
        {
            Margin = new Thickness(0, 0, 14, 14),
            Child = stack
        };
        card.Classes.Add("media-glass-card");
        card.DoubleTapped += (_, _) => openPrimary();
        return card;
    }

    private static Button MakeIcon(Symbol s, string tip, Action click)
    {
        var b = new Button { Content = new SymbolIcon { Symbol = s, FontSize = 14 }, Padding = new Thickness(6, 5) };
        b.Classes.Add("icon-btn");
        ToolTip.SetTip(b, tip);
        b.Click += (_, _) => click();
        return b;
    }

    private void OnSearchTextChanged(object? sender, TextChangedEventArgs e)
    {
        _searchDebounce?.Cancel();
        _searchDebounce?.Dispose();
        _searchDebounce = new CancellationTokenSource();
        var token = _searchDebounce.Token;
        _ = Task.Run(async () =>
        {
            try
            {
                await Task.Delay(180, token);
                if (!token.IsCancellationRequested)
                    await LoadAsync();
            }
            catch (OperationCanceledException) { }
        }, token);
    }

    private void OnFilterClick(object? sender, RoutedEventArgs e)
    {
        var clicked = sender as ToggleButton;
        foreach (var btn in new[] { FilterAll, FilterImg, FilterScroll, FilterVid, FilterFav })
            btn.IsChecked = btn == clicked;

        _favoritesOnly = clicked == FilterFav;
        _activeKind = clicked == FilterImg ? "screenshot"
            : clicked == FilterScroll ? "scroll"
            : clicked == FilterVid ? "recording"
            : null;
        _ = LoadAsync();
    }

    private void OnRefreshClick(object? sender, RoutedEventArgs e) => _ = LoadAsync();

    protected override void OnDetachedFromVisualTree(VisualTreeAttachmentEventArgs e)
    {
        base.OnDetachedFromVisualTree(e);
        _searchDebounce?.Cancel();
        _loadCts?.Cancel();
        DisposeLoadedBitmaps();
    }
}
