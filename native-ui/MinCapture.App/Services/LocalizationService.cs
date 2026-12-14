using System.ComponentModel;

namespace MinCapture.App.Services;

/// <summary>
/// Full bilingual localization helper (Vietnamese default + English) synced with AppSettings.Language.
/// </summary>
public sealed class LocalizationService : INotifyPropertyChanged
{
    public static LocalizationService Instance { get; } = new();

    private string _language = "vi";
    public string Language
    {
        get => _language;
        set
        {
            var normalized = value == "en" ? "en" : "vi";
            if (_language == normalized) return;
            _language = normalized;
            PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(null));
            LanguageChanged?.Invoke(normalized);
        }
    }

    public bool IsVi => _language != "en";

    public event PropertyChangedEventHandler? PropertyChanged;
    public event Action<string>? LanguageChanged;

    public string T(string vi, string en) => IsVi ? vi : en;

    // Navigation & Shell
    public string NavHome => T("Trang chủ", "Home");
    public string NavBroadcast => T("Broadcast Studio", "Broadcast Studio");
    public string NavAnnotation => T("Annotation Studio", "Annotation Studio");
    public string NavLibrary => T("Thư viện OCR", "OCR Library");
    public string NavSettings => T("Cài đặt", "Settings");
    public string SearchPlaceholder => T("Tìm ảnh chụp & văn bản OCR (Ctrl+K)...", "Search captures & OCR text (Ctrl+K)...");

    // Hub
    public string CaptureRegionLabel => T("Chụp vùng chọn", "Capture Region");
    public string FullscreenLabel => T("Toàn màn", "Fullscreen");
    public string ScrollLabel => T("Chụp cuộn", "Scrolling");
    public string LocalOcrLabel => T("Local OCR", "Local OCR");
    public string ColorPickerLabel => T("Lấy màu", "Color Picker");
    public string BroadcastLabel => T("Broadcast", "Broadcast");
    public string QuickRecordLabel => T("Quay nhanh", "Quick Record");
    public string RecentCapturesHeading => T("Chụp gần đây", "Recent Captures");
    public string DelayLabel => T("Hẹn giờ", "Delay");
    public string LibraryAllLabel => T("Thư viện", "Library");
    public string EmptyCapturesTitle => T("Chưa có ảnh chụp hay bản ghi nào", "No captures or recordings yet");
    public string EmptyCapturesHint => T("Nhấn 'Chụp vùng chọn' hoặc phím tắt Ctrl+Shift+A để bắt đầu ngay.", "Click 'Capture Region' or press Ctrl+Shift+A to begin.");

    // System Tray
    public string TrayOpen => T("Mở MinCapture", "Open MinCapture");
    public string TrayRegion => T("Chụp vùng chọn", "Capture Region");
    public string TrayFullscreen => T("Chụp toàn màn hình", "Capture Fullscreen");
    public string TrayScroll => T("Chụp cuộn trang dài", "Scrolling Capture");
    public string TrayOcr => T("Quét Local OCR", "Local OCR Scan");
    public string TrayColor => T("Lấy mã màu màn hình", "Screen Color Picker");
    public string TrayRecord => T("Quay nhanh màn hình", "Quick Screen Record");
    public string TrayPinLast => T("Ghim ảnh chụp gần nhất", "Pin Latest Screenshot");
    public string TrayBroadcast => T("Mở Broadcast Studio", "Open Broadcast Studio");
    public string TrayCheckUpdates => T("Kiểm tra cập nhật...", "Check for Updates...");
    public string TrayExit => T("Thoát MinCapture", "Exit MinCapture");

    // Common Actions
    public string SaveLabel => T("Lưu", "Save");
    public string CancelLabel => T("Hủy", "Cancel");
    public string CopyLabel => T("Sao chép", "Copy");
    public string CloseLabel => T("Đóng", "Close");
    public string ApplyLabel => T("Áp dụng", "Apply");
    public string TrimVideoLabel => T("Cắt & Xuất Video / GIF", "Trim & Export Video / GIF");
}
