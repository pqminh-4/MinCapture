using Avalonia.Controls;
using MinCapture.App.Models;
using MinCapture.App.Services;

namespace MinCapture.App.Windows;

public partial class BroadcastPopoutWindow : Window
{
    public event Action<string>? StatusMessage;
    public event Action<BroadcastProject>? ProjectHotkeysChanged;

    public BroadcastPopoutWindow(NativeCoreBridge bridge)
    {
        InitializeComponent();
        StudioView.AttachBridge(bridge);
        StudioView.StatusMessage += m => StatusMessage?.Invoke(m);
        StudioView.ProjectHotkeysChanged += p => ProjectHotkeysChanged?.Invoke(p);

        Opened += async (_, _) =>
        {
            ThemeService.Instance.ApplyAuroraGlass(this);
            await StudioView.ActivatePreviewAsync();
        };

        Closing += async (_, _) =>
        {
            await StudioView.DeactivatePreviewAsync();
        };
    }
}
