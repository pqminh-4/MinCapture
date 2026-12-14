using Avalonia;
using Avalonia.Controls;
using Avalonia.Media;

namespace MinCapture.App.Controls;

/// <summary>
/// Renders high-contrast sweeping sapphire &amp; cyan aurora silk ribbons and atmospheric light pools.
/// Designed to sit behind an Avalonia `BlurEffect` (`Radius="86"`) inside a clipped root container,
/// producing true Apple visionOS / macOS Liquid Glass optical frosted diffusion with zero hard edges.
/// </summary>
public sealed class AuroraGlassBackdropControl : Control
{
    public AuroraGlassBackdropControl()
    {
        IsHitTestVisible = false;
        ClipToBounds = false;
    }

    public override void Render(DrawingContext context)
    {
        base.Render(context);
        var w = Bounds.Width;
        var h = Bounds.Height;
        if (w <= 4 || h <= 4) return;

        // Overscan rectangle so BlurEffect never fades edges toward transparent
        var pad = 120.0;
        var full = new Rect(-pad, -pad, w + pad * 2, h + pad * 2);

        // 1. Deep sapphire twilight glass base
        var baseGrad = new LinearGradientBrush
        {
            StartPoint = new RelativePoint(0.0, 0.0, RelativeUnit.Relative),
            EndPoint = new RelativePoint(1.0, 1.0, RelativeUnit.Relative),
            GradientStops =
            {
                new GradientStop(Color.Parse("#EE1D2E46"), 0.0),
                new GradientStop(Color.Parse("#EE233854"), 0.45),
                new GradientStop(Color.Parse("#EE18283E"), 1.0),
            }
        };
        context.FillRectangle(baseGrad, full);

        // 2. Broad luminous cyan-sapphire aurora ribbon sweeping diagonally from lower-left to top-right
        var ribbon1 = new StreamGeometry();
        using (var gc = ribbon1.Open())
        {
            gc.BeginFigure(new Point(-pad, h * 0.78), true);
            gc.CubicBezierTo(
                new Point(w * 0.28, h * 0.36),
                new Point(w * 0.62, h * 0.56),
                new Point(w + pad, h * 0.10));
            gc.LineTo(new Point(w + pad, h * 0.46));
            gc.CubicBezierTo(
                new Point(w * 0.68, h * 0.84),
                new Point(w * 0.30, h * 0.64),
                new Point(-pad, h * 1.02));
            gc.EndFigure(true);
        }
        var ribbonBrush1 = new LinearGradientBrush
        {
            StartPoint = new RelativePoint(0.0, 0.8, RelativeUnit.Relative),
            EndPoint = new RelativePoint(1.0, 0.2, RelativeUnit.Relative),
            GradientStops =
            {
                new GradientStop(Color.FromArgb(145, 92, 152, 214), 0.0),
                new GradientStop(Color.FromArgb(170, 122, 184, 240), 0.42),
                new GradientStop(Color.FromArgb(195, 108, 188, 246), 0.72),
                new GradientStop(Color.FromArgb(135, 76, 152, 224), 1.0),
            }
        };
        context.DrawGeometry(ribbonBrush1, null, ribbon1);

        // 3. Soft milky ice-blue mist behind the detached left sidebar (mid-lower left)
        var leftMist = new RadialGradientBrush
        {
            Center = new RelativePoint(0.14, 0.60, RelativeUnit.Relative),
            GradientOrigin = new RelativePoint(0.14, 0.60, RelativeUnit.Relative),
            RadiusX = new RelativeScalar(0.30, RelativeUnit.Relative),
            RadiusY = new RelativeScalar(0.42, RelativeUnit.Relative),
            GradientStops =
            {
                new GradientStop(Color.FromArgb(160, 146, 188, 232), 0.0),
                new GradientStop(Color.FromArgb(65, 96, 142, 194), 0.55),
                new GradientStop(Color.FromArgb(0, 26, 44, 70), 1.0),
            }
        };
        context.FillRectangle(leftMist, full);

        // 4. Luminous sky-cyan glass highlight pool behind the Hero Deck right side
        var heroPool = new RadialGradientBrush
        {
            Center = new RelativePoint(0.74, 0.34, RelativeUnit.Relative),
            GradientOrigin = new RelativePoint(0.74, 0.34, RelativeUnit.Relative),
            RadiusX = new RelativeScalar(0.36, RelativeUnit.Relative),
            RadiusY = new RelativeScalar(0.30, RelativeUnit.Relative),
            GradientStops =
            {
                new GradientStop(Color.FromArgb(145, 134, 198, 248), 0.0),
                new GradientStop(Color.FromArgb(52, 92, 156, 218), 0.60),
                new GradientStop(Color.FromArgb(0, 22, 38, 62), 1.0),
            }
        };
        context.FillRectangle(heroPool, full);
    }
}
