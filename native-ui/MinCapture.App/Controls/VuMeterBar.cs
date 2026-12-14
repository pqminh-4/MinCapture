using Avalonia;
using Avalonia.Controls;
using Avalonia.Media;

namespace MinCapture.App.Controls;

/// <summary>
/// Crisp segmented LED stereo audio VU meter (L/R peak + RMS + clipping indicator)
/// rendered directly via Avalonia DrawingContext with cached immutable brushes.
/// </summary>
public sealed class VuMeterBar : Control
{
    private static readonly IBrush InactiveBrush = new SolidColorBrush(Color.FromArgb(36, 148, 163, 184)).ToImmutable();
    private static readonly IBrush GreenBrush = new SolidColorBrush(Color.Parse("#22C55E")).ToImmutable();
    private static readonly IBrush LimeBrush = new SolidColorBrush(Color.Parse("#84CC16")).ToImmutable();
    private static readonly IBrush AmberBrush = new SolidColorBrush(Color.Parse("#F59E0B")).ToImmutable();
    private static readonly IBrush RedBrush = new SolidColorBrush(Color.Parse("#EF4444")).ToImmutable();
    private static readonly IBrush PeakHoldBrush = new SolidColorBrush(Color.FromArgb(220, 255, 255, 255)).ToImmutable();

    public static readonly StyledProperty<double> LevelDbProperty =
        AvaloniaProperty.Register<VuMeterBar, double>(nameof(LevelDb), -60.0);

    public static readonly StyledProperty<double> PeakLeftDbProperty =
        AvaloniaProperty.Register<VuMeterBar, double>(nameof(PeakLeftDb), double.NaN);

    public static readonly StyledProperty<double> PeakRightDbProperty =
        AvaloniaProperty.Register<VuMeterBar, double>(nameof(PeakRightDb), double.NaN);

    public static readonly StyledProperty<double> RmsLeftDbProperty =
        AvaloniaProperty.Register<VuMeterBar, double>(nameof(RmsLeftDb), double.NaN);

    public static readonly StyledProperty<double> RmsRightDbProperty =
        AvaloniaProperty.Register<VuMeterBar, double>(nameof(RmsRightDb), double.NaN);

    public static readonly StyledProperty<bool> ClippingProperty =
        AvaloniaProperty.Register<VuMeterBar, bool>(nameof(Clipping), false);

    public static readonly StyledProperty<bool> IsMutedProperty =
        AvaloniaProperty.Register<VuMeterBar, bool>(nameof(IsMuted), false);

    public double LevelDb
    {
        get => GetValue(LevelDbProperty);
        set => SetValue(LevelDbProperty, value);
    }

    public double PeakLeftDb
    {
        get => GetValue(PeakLeftDbProperty);
        set => SetValue(PeakLeftDbProperty, value);
    }

    public double PeakRightDb
    {
        get => GetValue(PeakRightDbProperty);
        set => SetValue(PeakRightDbProperty, value);
    }

    public double RmsLeftDb
    {
        get => GetValue(RmsLeftDbProperty);
        set => SetValue(RmsLeftDbProperty, value);
    }

    public double RmsRightDb
    {
        get => GetValue(RmsRightDbProperty);
        set => SetValue(RmsRightDbProperty, value);
    }

    public bool Clipping
    {
        get => GetValue(ClippingProperty);
        set => SetValue(ClippingProperty, value);
    }

    public bool IsMuted
    {
        get => GetValue(IsMutedProperty);
        set => SetValue(IsMutedProperty, value);
    }

    static VuMeterBar()
    {
        AffectsRender<VuMeterBar>(
            LevelDbProperty, PeakLeftDbProperty, PeakRightDbProperty,
            RmsLeftDbProperty, RmsRightDbProperty, ClippingProperty, IsMutedProperty);
    }

    public VuMeterBar()
    {
        Height = 10;
    }

    public void UpdateStereo(double peakL, double peakR, double rmsL, double rmsR, bool muted, bool clipping)
    {
        PeakLeftDb = peakL;
        PeakRightDb = peakR;
        RmsLeftDb = rmsL;
        RmsRightDb = rmsR;
        IsMuted = muted;
        Clipping = clipping;
        LevelDb = Math.Max(peakL, peakR);
    }

    private static IBrush SegmentBrush(int idx, int total, bool clipping)
    {
        if (clipping && idx == total - 1) return RedBrush;
        var frac = (double)idx / total;
        return frac < 0.62 ? GreenBrush : frac < 0.80 ? LimeBrush : frac < 0.92 ? AmberBrush : RedBrush;
    }

    private void DrawStrip(DrawingContext ctx, double y, double h, double w, double rmsDb, double peakDb)
    {
        const int segments = 28;
        const double gap = 1.8;
        var segW = Math.Max(2.0, (w - gap * (segments - 1)) / segments);
        var normRms = IsMuted ? 0.0 : Math.Clamp((rmsDb + 60.0) / 60.0, 0.0, 1.0);
        var normPeak = IsMuted ? 0.0 : Math.Clamp((peakDb + 60.0) / 60.0, 0.0, 1.0);
        var activeRms = (int)Math.Round(normRms * segments);
        var peakSeg = normPeak > 0.02 ? Math.Clamp((int)Math.Round(normPeak * segments) - 1, 0, segments - 1) : -1;

        for (int i = 0; i < segments; i++)
        {
            var x = i * (segW + gap);
            IBrush brush;
            if (i < activeRms)
            {
                brush = SegmentBrush(i, segments, Clipping);
            }
            else if (i == peakSeg)
            {
                brush = PeakHoldBrush;
            }
            else
            {
                brush = InactiveBrush;
            }
            ctx.DrawRectangle(brush, null, new Rect(x, y, segW, h), 1.2, 1.2);
        }
    }

    public override void Render(DrawingContext context)
    {
        base.Render(context);
        var w = Bounds.Width;
        var h = Bounds.Height;
        if (w <= 4 || h <= 2) return;

        bool hasStereo = !double.IsNaN(PeakLeftDb) && !double.IsNaN(PeakRightDb);
        if (hasStereo && h >= 8)
        {
            double rowH = (h - 2.0) / 2.0;
            double rL = double.IsNaN(RmsLeftDb) ? PeakLeftDb : RmsLeftDb;
            double rR = double.IsNaN(RmsRightDb) ? PeakRightDb : RmsRightDb;
            DrawStrip(context, 0, rowH, w, rL, PeakLeftDb);
            DrawStrip(context, rowH + 2.0, rowH, w, rR, PeakRightDb);
        }
        else
        {
            DrawStrip(context, 0, h, w, LevelDb, LevelDb);
        }
    }
}
