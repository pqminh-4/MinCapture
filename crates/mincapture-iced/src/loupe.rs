//! Signature Iced Canvas Widget for MinCapture:
//! 8x Precision Pixel Loupe Grid with Crosshair + Laser Cyan OCR Scanline + OKLCH/HEX/RGB/HSL formatting.

use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::Canvas;
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme};
use mincapture_core::capture::qr_color::sample_pixel_rgba;
use minstudio_ui::StudioTheme;

#[derive(Debug, Clone)]
pub struct PixelLoupeProgram {
    pub theme: StudioTheme,
    pub grid_colors: Vec<Color>,
    pub grid_dim: usize,
    pub scan_phase: f32,
}

impl<Message> canvas::Program<Message> for PixelLoupeProgram {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        let mut frame = Frame::new(renderer, bounds.size());
        let dim = self.grid_dim.max(5);
        let cell_w = bounds.width / dim as f32;
        let cell_h = bounds.height / dim as f32;

        for row in 0..dim {
            for col in 0..dim {
                let idx = row * dim + col;
                let col_px = self.grid_colors.get(idx).copied().unwrap_or_else(|| {
                    let t = (row + col) as f32 / (dim * 2) as f32;
                    Color::from_rgba(
                        self.theme.accent_from.r * (1.0 - t) + self.theme.accent_to.r * t,
                        self.theme.accent_from.g * (1.0 - t) + self.theme.accent_to.g * t,
                        self.theme.accent_from.b * (1.0 - t) + self.theme.accent_to.b * t,
                        0.45,
                    )
                });
                let rect = Path::rectangle(
                    Point::new(col as f32 * cell_w, row as f32 * cell_h),
                    Size::new((cell_w - 0.5).max(1.0), (cell_h - 0.5).max(1.0)),
                );
                frame.fill(&rect, col_px);
            }
        }

        // Laser Cyan-Indigo OCR Scanline
        let scan_y = (self.scan_phase.clamp(0.05, 0.95)) * bounds.height;
        let scan = Path::line(Point::new(0.0, scan_y), Point::new(bounds.width, scan_y));
        frame.stroke(
            &scan,
            Stroke::default()
                .with_color(self.theme.accent_from)
                .with_width(2.0),
        );

        // Center 8x Reticle Box
        let mid = dim / 2;
        let reticle = Path::rectangle(
            Point::new(mid as f32 * cell_w, mid as f32 * cell_h),
            Size::new(cell_w, cell_h),
        );
        frame.stroke(
            &reticle,
            Stroke::default().with_color(Color::WHITE).with_width(2.0),
        );

        vec![frame.into_geometry()]
    }
}

pub fn pixel_loupe_canvas<'a, Message: 'a>(
    theme: StudioTheme,
    grid_colors: Vec<Color>,
    grid_dim: usize,
    scan_phase: f32,
    size: f32,
) -> Element<'a, Message> {
    Canvas::new(PixelLoupeProgram {
        theme,
        grid_colors,
        grid_dim,
        scan_phase,
    })
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .into()
}

/// Samples a `dim x dim` pixel patch centered at `(cx, cy)` from a raw RGBA buffer for the 8x Loupe.
pub fn sample_loupe_patch(
    rgba: &[u8],
    width: u32,
    height: u32,
    cx: u32,
    cy: u32,
    dim: usize,
) -> Vec<Color> {
    let half = (dim / 2) as i32;
    let mut out = Vec::with_capacity(dim * dim);
    for dy in -half..=half {
        if out.len() >= dim * dim {
            break;
        }
        for dx in -half..=half {
            if out.len() >= dim * dim {
                break;
            }
            let x = (cx as i32 + dx).clamp(0, width.saturating_sub(1) as i32) as usize;
            let y = (cy as i32 + dy).clamp(0, height.saturating_sub(1) as i32) as usize;
            let idx = (y * width as usize + x) * 4;
            if idx + 3 < rgba.len() {
                out.push(Color::from_rgb8(rgba[idx], rgba[idx + 1], rgba[idx + 2]));
            } else {
                out.push(Color::BLACK);
            }
        }
    }
    out
}

/// Formats pixel `(px, py)` in a raw RGBA buffer as HEX (`0`), RGB (`1`), HSL (`2`), or OKLCH (`3`).
pub fn format_pixel_at(
    rgba: &[u8],
    width: u32,
    height: u32,
    px: u32,
    py: u32,
    format_idx: usize,
) -> (Color, String) {
    if let Ok(pc) = sample_pixel_rgba(rgba, width, height, px, py) {
        let color = Color::from_rgb8(pc.r, pc.g, pc.b);
        let formatted = match format_idx % 4 {
            1 => pc.rgb,
            2 => pc.hsl,
            3 => pc.oklch,
            _ => pc.hex,
        };
        (color, formatted)
    } else {
        (Color::BLACK, "#000000".to_string())
    }
}
