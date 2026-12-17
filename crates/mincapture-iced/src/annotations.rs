//! Vector Annotation Model, Pure-Rust RGBA8 Rasterizer & Iced Canvas Renderer.
//! Supports Arrows, Boxes/Rectangles, Ellipses, Lines, Freehand, Highlights, Step Number Badges,
//! Inline Text (with embedded Vietnamese Be Vietnam Pro via `ab_glyph`), Gaussian Blur, Pixelate Mosaic,
//! Solid Redact, Non-destructive Crop, Undo/Redo, and 6 Beautify Gradient Frame Presets (macOS / Win11 chrome).

use ab_glyph::{FontRef, PxScale};
use iced::alignment;
use iced::widget::canvas::{Frame, LineCap, LineJoin, Path, Stroke, Text as CanvasText};
use iced::{Color, Point, Size};
use image::{Rgba, RgbaImage};
use minstudio_ui::fonts::{DISPLAY_BOLD, UI_SEMIBOLD};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotationTool {
    Select,
    Arrow,
    Rectangle,
    Ellipse,
    Line,
    Freehand,
    Highlight,
    StepBadge,
    Text,
    Blur,
    Pixelate,
    Redact,
    Crop,
}

impl AnnotationTool {
    pub fn label(self, is_vi: bool) -> &'static str {
        match (self, is_vi) {
            (Self::Select, true) => "Chọn",
            (Self::Select, false) => "Select",
            (Self::Arrow, true) => "Mũi tên",
            (Self::Arrow, false) => "Arrow",
            (Self::Rectangle, true) => "Khung",
            (Self::Rectangle, false) => "Box",
            (Self::Ellipse, true) => "Hình tròn",
            (Self::Ellipse, false) => "Ellipse",
            (Self::Line, true) => "Đường",
            (Self::Line, false) => "Line",
            (Self::Freehand, true) => "Bút vẽ",
            (Self::Freehand, false) => "Pen",
            (Self::Highlight, true) => "Dạ quang",
            (Self::Highlight, false) => "Highlight",
            (Self::StepBadge, true) => "Số thứ tự",
            (Self::StepBadge, false) => "Step #",
            (Self::Text, true) => "Chữ",
            (Self::Text, false) => "Text",
            (Self::Blur, true) => "Làm mờ",
            (Self::Blur, false) => "Blur",
            (Self::Pixelate, true) => "Mosaic",
            (Self::Pixelate, false) => "Pixelate",
            (Self::Redact, true) => "Che đen",
            (Self::Redact, false) => "Redact",
            (Self::Crop, true) => "Cắt ảnh",
            (Self::Crop, false) => "Crop",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Select => "↖",
            Self::Arrow => "↗",
            Self::Rectangle => "▢",
            Self::Ellipse => "◯",
            Self::Line => "╱",
            Self::Freehand => "✎",
            Self::Highlight => "▬",
            Self::StepBadge => "①",
            Self::Text => "T",
            Self::Blur => "◌",
            Self::Pixelate => "▦",
            Self::Redact => "█",
            Self::Crop => "✂",
        }
    }
}

pub const ANNOTATION_PALETTE: &[(u8, u8, u8, &str)] = &[
    (239, 68, 68, "Crimson"),
    (34, 211, 238, "Laser Cyan"),
    (79, 70, 229, "Indigo"),
    (245, 158, 11, "Amber"),
    (16, 185, 129, "Emerald"),
    (255, 255, 255, "White"),
    (15, 23, 42, "Obsidian"),
];

#[derive(Debug, Clone)]
pub struct AnnotationItem {
    pub tool: AnnotationTool,
    pub color: [u8; 4],
    pub stroke_width: f32,
    /// Coordinates in image pixel space (or overlay selection-local pixel space)
    pub start: (f32, f32),
    pub end: (f32, f32),
    pub points: Vec<(f32, f32)>,
    pub text: String,
    pub step_number: u32,
}

impl AnnotationItem {
    pub fn iced_color(&self) -> Color {
        Color::from_rgba8(
            self.color[0],
            self.color[1],
            self.color[2],
            self.color[3] as f32 / 255.0,
        )
    }

    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        match self.tool {
            AnnotationTool::Freehand | AnnotationTool::Highlight if !self.points.is_empty() => {
                let mut min_x = f32::MAX;
                let mut min_y = f32::MAX;
                let mut max_x = f32::MIN;
                let mut max_y = f32::MIN;
                for &(x, y) in &self.points {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
                (min_x - 8.0, min_y - 8.0, (max_x - min_x + 16.0).max(16.0), (max_y - min_y + 16.0).max(16.0))
            }
            AnnotationTool::StepBadge => (self.start.0 - 18.0, self.start.1 - 18.0, 36.0, 36.0),
            AnnotationTool::Text => {
                let txt = if self.text.trim().is_empty() { "Note" } else { self.text.as_str() };
                let lines: Vec<&str> = txt.lines().collect();
                let max_ch = lines.iter().map(|l| l.chars().count()).max().unwrap_or(4) as f32;
                let w = (max_ch * 12.0 + 24.0).max(72.0);
                let h = (lines.len() as f32 * 26.0 + 14.0).max(32.0);
                (self.start.0 - 6.0, self.start.1 - 4.0, w, h)
            }
            _ => {
                let x = self.start.0.min(self.end.0);
                let y = self.start.1.min(self.end.1);
                let w = (self.end.0 - self.start.0).abs().max(8.0);
                let h = (self.end.1 - self.start.1).abs().max(8.0);
                (x, y, w, h)
            }
        }
    }

    pub fn hit_test(&self, px: f32, py: f32) -> bool {
        let (x, y, w, h) = self.bounds();
        px >= x - 8.0 && px <= x + w + 8.0 && py >= y - 8.0 && py <= y + h + 8.0
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        self.start.0 += dx;
        self.start.1 += dy;
        self.end.0 += dx;
        self.end.1 += dy;
        for pt in &mut self.points {
            pt.0 += dx;
            pt.1 += dy;
        }
    }
}

#[derive(Debug, Clone)]
pub struct BeautifyConfig {
    /// 0 = None, 1 = Laser Cyan-Indigo, 2 = Obsidian Aurora, 3 = Sunset Coral,
    /// 4 = Emerald Borealis, 5 = Titanium Slate, 6 = Luminous Pearl
    pub preset: u8,
    pub padding: u32,
    pub corner_radius: u32,
    /// "none" | "macos" | "win11"
    pub window_chrome: String,
}

impl Default for BeautifyConfig {
    fn default() -> Self {
        Self {
            preset: 0,
            padding: 44,
            corner_radius: 14,
            window_chrome: "none".to_string(),
        }
    }
}

pub fn beautify_preset_colors(preset: u8) -> Option<([u8; 3], [u8; 3])> {
    match preset {
        1 => Some(([34, 211, 238], [79, 70, 229])),   // Laser Cyan -> Indigo
        2 => Some(([15, 23, 42], [49, 46, 129])),     // Obsidian Aurora
        3 => Some(([244, 63, 94], [245, 158, 11])),   // Sunset Coral
        4 => Some(([16, 185, 129], [14, 165, 233])),  // Emerald Borealis
        5 => Some(([30, 41, 59], [71, 85, 105])),     // Titanium Slate
        6 => Some(([224, 242, 254], [224, 231, 255])), // Luminous Pearl
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct AnnotationSnapshot {
    pub items: Vec<AnnotationItem>,
    pub crop_rect: Option<(f32, f32, f32, f32)>,
    pub next_step: u32,
}

#[derive(Debug, Clone)]
pub struct AnnotationDoc {
    pub items: Vec<AnnotationItem>,
    pub active_item: Option<AnnotationItem>,
    pub selected_index: Option<usize>,
    pub crop_rect: Option<(f32, f32, f32, f32)>,
    pub active_tool: AnnotationTool,
    pub active_color: [u8; 4],
    pub stroke_width: f32,
    pub pending_text: String,
    pub next_step: u32,
    pub beautify: BeautifyConfig,
    undo_stack: Vec<AnnotationSnapshot>,
    redo_stack: Vec<AnnotationSnapshot>,
}

impl Default for AnnotationDoc {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            active_item: None,
            selected_index: None,
            crop_rect: None,
            active_tool: AnnotationTool::Arrow,
            active_color: [34, 211, 238, 255], // Laser Cyan
            stroke_width: 4.0,
            pending_text: "Ghi chú".to_string(),
            next_step: 1,
            beautify: BeautifyConfig::default(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }
}

impl AnnotationDoc {
    pub fn push_undo(&mut self) {
        self.undo_stack.push(AnnotationSnapshot {
            items: self.items.clone(),
            crop_rect: self.crop_rect,
            next_step: self.next_step,
        });
        if self.undo_stack.len() > 64 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(AnnotationSnapshot {
                items: self.items.clone(),
                crop_rect: self.crop_rect,
                next_step: self.next_step,
            });
            self.items = prev.items;
            self.crop_rect = prev.crop_rect;
            self.next_step = prev.next_step;
            self.selected_index = None;
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(AnnotationSnapshot {
                items: self.items.clone(),
                crop_rect: self.crop_rect,
                next_step: self.next_step,
            });
            self.items = next.items;
            self.crop_rect = next.crop_rect;
            self.next_step = next.next_step;
            self.selected_index = None;
            true
        } else {
            false
        }
    }

    pub fn delete_selected(&mut self) -> bool {
        if let Some(idx) = self.selected_index.take() {
            if idx < self.items.len() {
                self.push_undo();
                self.items.remove(idx);
                return true;
            }
        }
        false
    }

    pub fn clear_all(&mut self) {
        if self.items.is_empty() && self.crop_rect.is_none() {
            return;
        }
        self.push_undo();
        self.items.clear();
        self.crop_rect = None;
        self.selected_index = None;
        self.next_step = 1;
    }

    pub fn begin_draw(&mut self, img_x: f32, img_y: f32) {
        match self.active_tool {
            AnnotationTool::Select => {
                self.selected_index = self
                    .items
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|(_, item)| item.hit_test(img_x, img_y))
                    .map(|(i, _)| i);
            }
            AnnotationTool::StepBadge => {
                self.push_undo();
                let step = self.next_step;
                self.next_step += 1;
                self.items.push(AnnotationItem {
                    tool: AnnotationTool::StepBadge,
                    color: self.active_color,
                    stroke_width: self.stroke_width,
                    start: (img_x, img_y),
                    end: (img_x, img_y),
                    points: Vec::new(),
                    text: String::new(),
                    step_number: step,
                });
            }
            AnnotationTool::Text => {
                self.push_undo();
                let label = if self.pending_text.trim().is_empty() {
                    "Ghi chú".to_string()
                } else {
                    self.pending_text.clone()
                };
                self.items.push(AnnotationItem {
                    tool: AnnotationTool::Text,
                    color: self.active_color,
                    stroke_width: self.stroke_width,
                    start: (img_x, img_y),
                    end: (img_x, img_y),
                    points: Vec::new(),
                    text: label,
                    step_number: 0,
                });
            }
            tool => {
                self.active_item = Some(AnnotationItem {
                    tool,
                    color: self.active_color,
                    stroke_width: self.stroke_width,
                    start: (img_x, img_y),
                    end: (img_x, img_y),
                    points: if matches!(tool, AnnotationTool::Freehand | AnnotationTool::Highlight) {
                        vec![(img_x, img_y)]
                    } else {
                        Vec::new()
                    },
                    text: String::new(),
                    step_number: 0,
                });
            }
        }
    }

    pub fn update_draw(&mut self, img_x: f32, img_y: f32) {
        if let Some(ref mut item) = self.active_item {
            item.end = (img_x, img_y);
            if matches!(item.tool, AnnotationTool::Freehand | AnnotationTool::Highlight) {
                if let Some(&last) = item.points.last() {
                    let dist2 = (img_x - last.0).powi(2) + (img_y - last.1).powi(2);
                    if dist2 >= 4.0 {
                        item.points.push((img_x, img_y));
                    }
                } else {
                    item.points.push((img_x, img_y));
                }
            }
        }
    }

    pub fn finish_draw(&mut self) {
        if let Some(item) = self.active_item.take() {
            let dx = (item.end.0 - item.start.0).abs();
            let dy = (item.end.1 - item.start.1).abs();
            if item.tool == AnnotationTool::Crop {
                if dx >= 12.0 && dy >= 12.0 {
                    self.push_undo();
                    self.crop_rect = Some((
                        item.start.0.min(item.end.0),
                        item.start.1.min(item.end.1),
                        dx,
                        dy,
                    ));
                }
                return;
            }
            let meaningful = match item.tool {
                AnnotationTool::Freehand | AnnotationTool::Highlight => item.points.len() >= 2,
                _ => dx >= 4.0 || dy >= 4.0,
            };
            if meaningful {
                self.push_undo();
                self.items.push(item);
            }
        }
    }
}

// ============================================================================
// Iced Canvas Vector Drawing Helper (Shared by Overlay & Annotation Studio)
// ============================================================================

/// Renders a single `AnnotationItem` onto an Iced `canvas::Frame`, mapping image-space `(x, y)`
/// into viewport space via `(origin.x + x * sx, origin.y + y * sy)`.
pub fn draw_annotation_on_frame(
    frame: &mut Frame,
    item: &AnnotationItem,
    origin: Point,
    sx: f32,
    sy: f32,
    is_selected: bool,
) {
    let to_view = |(x, y): (f32, f32)| Point::new(origin.x + x * sx, origin.y + y * sy);
    let scale = (sx + sy) * 0.5;
    let sw = (item.stroke_width * scale).max(1.5);
    let col = item.iced_color();

    match item.tool {
        AnnotationTool::Arrow => {
            let p1 = to_view(item.start);
            let p2 = to_view(item.end);
            let dx = p2.x - p1.x;
            let dy = p2.y - p1.y;
            let len = (dx * dx + dy * dy).sqrt();
            if len > 2.0 {
                let angle = dy.atan2(dx);
                let head_len = (sw * 4.2).clamp(11.0, 28.0);
                let head_angle = 0.48_f32;
                let shaft_end = Point::new(
                    p2.x - angle.cos() * head_len * 0.65,
                    p2.y - angle.sin() * head_len * 0.65,
                );
                let shaft = Path::line(p1, shaft_end);
                frame.stroke(
                    &shaft,
                    Stroke::default()
                        .with_color(col)
                        .with_width(sw)
                        .with_line_cap(LineCap::Round),
                );

                let left = Point::new(
                    p2.x - head_len * (angle - head_angle).cos(),
                    p2.y - head_len * (angle - head_angle).sin(),
                );
                let right = Point::new(
                    p2.x - head_len * (angle + head_angle).cos(),
                    p2.y - head_len * (angle + head_angle).sin(),
                );
                let head = Path::new(|b| {
                    b.move_to(p2);
                    b.line_to(left);
                    b.line_to(right);
                    b.close();
                });
                frame.fill(&head, col);
            }
        }
        AnnotationTool::Rectangle => {
            let p1 = to_view(item.start);
            let p2 = to_view(item.end);
            let rect = Path::rounded_rectangle(
                Point::new(p1.x.min(p2.x), p1.y.min(p2.y)),
                Size::new((p2.x - p1.x).abs(), (p2.y - p1.y).abs()),
                4.0.into(),
            );
            frame.stroke(&rect, Stroke::default().with_color(col).with_width(sw));
        }
        AnnotationTool::Ellipse => {
            let p1 = to_view(item.start);
            let p2 = to_view(item.end);
            let cx = (p1.x + p2.x) * 0.5;
            let cy = (p1.y + p2.y) * 0.5;
            let rx = ((p2.x - p1.x).abs() * 0.5).max(2.0);
            let ry = ((p2.y - p1.y).abs() * 0.5).max(2.0);
            let ellipse = Path::new(|b| {
                const STEPS: usize = 48;
                for i in 0..=STEPS {
                    let a = (i as f32 / STEPS as f32) * std::f32::consts::TAU;
                    let pt = Point::new(cx + rx * a.cos(), cy + ry * a.sin());
                    if i == 0 {
                        b.move_to(pt);
                    } else {
                        b.line_to(pt);
                    }
                }
                b.close();
            });
            frame.stroke(&ellipse, Stroke::default().with_color(col).with_width(sw));
        }
        AnnotationTool::Line => {
            let p1 = to_view(item.start);
            let p2 = to_view(item.end);
            frame.stroke(
                &Path::line(p1, p2),
                Stroke::default()
                    .with_color(col)
                    .with_width(sw)
                    .with_line_cap(LineCap::Round),
            );
        }
        AnnotationTool::Freehand | AnnotationTool::Highlight => {
            if item.points.len() >= 2 {
                let path = Path::new(|b| {
                    for (i, &pt) in item.points.iter().enumerate() {
                        let vp = to_view(pt);
                        if i == 0 {
                            b.move_to(vp);
                        } else {
                            b.line_to(vp);
                        }
                    }
                });
                let (stroke_col, width) = if item.tool == AnnotationTool::Highlight {
                    (Color::from_rgba(col.r, col.g, col.b, 0.38), (sw * 4.0).max(14.0))
                } else {
                    (col, sw)
                };
                frame.stroke(
                    &path,
                    Stroke::default()
                        .with_color(stroke_col)
                        .with_width(width)
                        .with_line_cap(LineCap::Round)
                        .with_line_join(LineJoin::Round),
                );
            }
        }
        AnnotationTool::StepBadge => {
            let c = to_view(item.start);
            let r = (15.0 * scale).clamp(12.0, 26.0);
            let circle = Path::circle(c, r);
            frame.fill(&circle, col);
            frame.stroke(
                &circle,
                Stroke::default().with_color(Color::WHITE).with_width(2.0),
            );
            frame.fill_text(CanvasText {
                content: item.step_number.to_string(),
                position: c,
                color: Color::WHITE,
                size: iced::Pixels((r * 1.1).clamp(11.0, 24.0)),
                font: DISPLAY_BOLD,
                align_x: alignment::Horizontal::Center.into(),
                align_y: alignment::Vertical::Center,
                ..CanvasText::default()
            });
        }
        AnnotationTool::Text => {
            let p = to_view(item.start);
            let txt = if item.text.trim().is_empty() {
                "Ghi chú"
            } else {
                item.text.as_str()
            };
            let font_sz = (18.0 * scale).clamp(12.0, 36.0);
            let approx_w = (txt.chars().count() as f32 * font_sz * 0.62 + 18.0).max(58.0);
            let approx_h = font_sz + 12.0;
            let pill = Path::rounded_rectangle(
                Point::new(p.x - 6.0, p.y - 4.0),
                Size::new(approx_w, approx_h),
                6.0.into(),
            );
            frame.fill(&pill, Color::from_rgba(0.04, 0.06, 0.12, 0.80));
            frame.stroke(
                &pill,
                Stroke::default().with_color(col).with_width(1.5),
            );
            frame.fill_text(CanvasText {
                content: txt.to_string(),
                position: Point::new(p.x + 2.0, p.y + 1.0),
                color: Color::WHITE,
                size: iced::Pixels(font_sz),
                font: UI_SEMIBOLD,
                ..CanvasText::default()
            });
        }
        AnnotationTool::Blur | AnnotationTool::Pixelate | AnnotationTool::Redact => {
            let p1 = to_view(item.start);
            let p2 = to_view(item.end);
            let tl = Point::new(p1.x.min(p2.x), p1.y.min(p2.y));
            let sz = Size::new((p2.x - p1.x).abs(), (p2.y - p1.y).abs());
            let rect = Path::rectangle(tl, sz);
            match item.tool {
                AnnotationTool::Redact => {
                    frame.fill(&rect, Color::from_rgb8(8, 11, 18));
                    frame.stroke(
                        &rect,
                        Stroke::default()
                            .with_color(Color::from_rgba(0.58, 0.64, 0.72, 0.7))
                            .with_width(1.2),
                    );
                }
                AnnotationTool::Blur => {
                    frame.fill(&rect, Color::from_rgba(0.13, 0.83, 0.93, 0.22));
                    frame.stroke(
                        &rect,
                        Stroke::default()
                            .with_color(Color::from_rgb8(34, 211, 238))
                            .with_width(1.5),
                    );
                    if sz.width > 36.0 && sz.height > 18.0 {
                        frame.fill_text(CanvasText {
                            content: "BLUR".into(),
                            position: Point::new(tl.x + sz.width * 0.5, tl.y + sz.height * 0.5),
                            color: Color::from_rgba(1.0, 1.0, 1.0, 0.85),
                            size: iced::Pixels(11.0),
                            font: DISPLAY_BOLD,
                            align_x: alignment::Horizontal::Center.into(),
                            align_y: alignment::Vertical::Center,
                            ..CanvasText::default()
                        });
                    }
                }
                AnnotationTool::Pixelate => {
                    frame.fill(&rect, Color::from_rgba(0.31, 0.27, 0.90, 0.26));
                    // Draw subtle checkerboard preview
                    let step = 10.0_f32;
                    let cols = (sz.width / step).ceil() as usize;
                    let rows = (sz.height / step).ceil() as usize;
                    for r in 0..rows.min(40) {
                        for c in 0..cols.min(60) {
                            if (r + c) % 2 == 0 {
                                let cx = tl.x + c as f32 * step;
                                let cy = tl.y + r as f32 * step;
                                let cw = (tl.x + sz.width - cx).min(step);
                                let ch = (tl.y + sz.height - cy).min(step);
                                if cw > 0.5 && ch > 0.5 {
                                    frame.fill_rectangle(
                                        Point::new(cx, cy),
                                        Size::new(cw, ch),
                                        Color::from_rgba(0.05, 0.08, 0.16, 0.35),
                                    );
                                }
                            }
                        }
                    }
                    frame.stroke(
                        &rect,
                        Stroke::default()
                            .with_color(Color::from_rgb8(129, 140, 248))
                            .with_width(1.5),
                    );
                }
                _ => {}
            }
        }
        AnnotationTool::Crop => {
            let p1 = to_view(item.start);
            let p2 = to_view(item.end);
            let tl = Point::new(p1.x.min(p2.x), p1.y.min(p2.y));
            let sz = Size::new((p2.x - p1.x).abs(), (p2.y - p1.y).abs());
            frame.stroke(
                &Path::rectangle(tl, sz),
                Stroke::default()
                    .with_color(Color::from_rgb8(250, 204, 21))
                    .with_width(2.0),
            );
        }
        AnnotationTool::Select => {}
    }

    if is_selected {
        let (bx, by, bw, bh) = item.bounds();
        let tl = to_view((bx, by));
        let sel = Path::rectangle(tl, Size::new(bw * sx, bh * sy));
        frame.stroke(
            &sel,
            Stroke::default()
                .with_color(Color::from_rgb8(34, 211, 238))
                .with_width(1.8),
        );
    }
}

// ============================================================================
// Pure-Rust RGBA8 Software Rasterizer (Zero Skia / Zero FFI!)
// ============================================================================

fn blend_pixel(img: &mut RgbaImage, x: i32, y: i32, src: [u8; 4]) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return;
    }
    let a = src[3] as u32;
    if a == 0 {
        return;
    }
    if a == 255 {
        img.put_pixel(x as u32, y as u32, Rgba(src));
        return;
    }
    let dst = img.get_pixel(x as u32, y as u32).0;
    let inv = 255 - a;
    let out = [
        ((src[0] as u32 * a + dst[0] as u32 * inv + 127) / 255) as u8,
        ((src[1] as u32 * a + dst[1] as u32 * inv + 127) / 255) as u8,
        ((src[2] as u32 * a + dst[2] as u32 * inv + 127) / 255) as u8,
        255,
    ];
    img.put_pixel(x as u32, y as u32, Rgba(out));
}

fn fill_disc(img: &mut RgbaImage, cx: f32, cy: f32, r: f32, color: [u8; 4]) {
    let rad = r.max(0.5);
    let x0 = (cx - rad - 1.0).floor() as i32;
    let x1 = (cx + rad + 1.0).ceil() as i32;
    let y0 = (cy - rad - 1.0).floor() as i32;
    let y1 = (cy + rad + 1.0).ceil() as i32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let dist = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
            if dist <= rad - 0.5 {
                blend_pixel(img, x, y, color);
            } else if dist < rad + 0.5 {
                let cov = (rad + 0.5 - dist).clamp(0.0, 1.0);
                let mut c = color;
                c[3] = (color[3] as f32 * cov).round() as u8;
                blend_pixel(img, x, y, c);
            }
        }
    }
}

fn draw_thick_segment(
    img: &mut RgbaImage,
    p1: (f32, f32),
    p2: (f32, f32),
    width: f32,
    color: [u8; 4],
) {
    let dx = p2.0 - p1.0;
    let dy = p2.1 - p1.1;
    let dist = (dx * dx + dy * dy).sqrt();
    let rad = (width * 0.5).max(0.75);
    if dist < 0.5 {
        fill_disc(img, p1.0, p1.1, rad, color);
        return;
    }
    // Anti-aliased capsule distance field over bounding box
    let x0 = (p1.0.min(p2.0) - rad - 1.5).floor() as i32;
    let x1 = (p1.0.max(p2.0) + rad + 1.5).ceil() as i32;
    let y0 = (p1.1.min(p2.1) - rad - 1.5).floor() as i32;
    let y1 = (p1.1.max(p2.1) + rad + 1.5).ceil() as i32;
    let len_sq = dx * dx + dy * dy;

    for y in y0.max(0)..=y1.min(img.height() as i32 - 1) {
        for x in x0.max(0)..=x1.min(img.width() as i32 - 1) {
            let t = (((x as f32 - p1.0) * dx + (y as f32 - p1.1) * dy) / len_sq).clamp(0.0, 1.0);
            let px = p1.0 + t * dx;
            let py = p1.1 + t * dy;
            let d = ((x as f32 - px).powi(2) + (y as f32 - py).powi(2)).sqrt();
            if d <= rad - 0.5 {
                blend_pixel(img, x, y, color);
            } else if d < rad + 0.5 {
                let cov = (rad + 0.5 - d).clamp(0.0, 1.0);
                let mut c = color;
                c[3] = (color[3] as f32 * cov).round() as u8;
                blend_pixel(img, x, y, c);
            }
        }
    }
}

fn fill_triangle(img: &mut RgbaImage, a: (f32, f32), b: (f32, f32), c: (f32, f32), color: [u8; 4]) {
    let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as i32;
    let max_x = a.0.max(b.0).max(c.0).ceil().min(img.width() as f32 - 1.0) as i32;
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as i32;
    let max_y = a.1.max(b.1).max(c.1).ceil().min(img.height() as f32 - 1.0) as i32;

    let edge = |p0: (f32, f32), p1: (f32, f32), p: (f32, f32)| -> f32 {
        (p.0 - p0.0) * (p1.1 - p0.1) - (p.1 - p0.1) * (p1.0 - p0.0)
    };
    let area = edge(a, b, c);
    if area.abs() < 1e-4 {
        return;
    }

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = edge(b, c, p);
            let w1 = edge(c, a, p);
            let w2 = edge(a, b, p);
            if (area > 0.0 && w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0)
                || (area < 0.0 && w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0)
            {
                blend_pixel(img, x, y, color);
            }
        }
    }
}

fn apply_blur_region(img: &mut RgbaImage, rx: u32, ry: u32, rw: u32, rh: u32) {
    if rw < 2 || rh < 2 {
        return;
    }
    let sub = image::imageops::crop_imm(img, rx, ry, rw, rh).to_image();
    let blurred = image::imageops::blur(&sub, 7.5);
    image::imageops::replace(img, &blurred, rx as i64, ry as i64);
}

fn apply_pixelate_region(img: &mut RgbaImage, rx: u32, ry: u32, rw: u32, rh: u32, block: u32) {
    let b = block.max(6);
    let mut y = ry;
    while y < ry + rh {
        let bh = b.min(ry + rh - y);
        let mut x = rx;
        while x < rx + rw {
            let bw = b.min(rx + rw - x);
            let mut r_sum = 0u64;
            let mut g_sum = 0u64;
            let mut b_sum = 0u64;
            let mut cnt = 0u64;
            for py in y..y + bh {
                for px in x..x + bw {
                    let p = img.get_pixel(px, py).0;
                    r_sum += p[0] as u64;
                    g_sum += p[1] as u64;
                    b_sum += p[2] as u64;
                    cnt += 1;
                }
            }
            if cnt > 0 {
                let avg = Rgba([
                    (r_sum / cnt) as u8,
                    (g_sum / cnt) as u8,
                    (b_sum / cnt) as u8,
                    255,
                ]);
                for py in y..y + bh {
                    for px in x..x + bw {
                        img.put_pixel(px, py, avg);
                    }
                }
            }
            x += b;
        }
        y += b;
    }
}

fn fill_rect(img: &mut RgbaImage, rx: i32, ry: i32, rw: i32, rh: i32, color: [u8; 4]) {
    let x0 = rx.max(0);
    let y0 = ry.max(0);
    let x1 = (rx + rw).min(img.width() as i32);
    let y1 = (ry + rh).min(img.height() as i32);
    for y in y0..y1 {
        for x in x0..x1 {
            blend_pixel(img, x, y, color);
        }
    }
}

fn stroke_rect(img: &mut RgbaImage, x1: f32, y1: f32, x2: f32, y2: f32, sw: f32, col: [u8; 4]) {
    let l = x1.min(x2);
    let r = x1.max(x2);
    let t = y1.min(y2);
    let b = y1.max(y2);
    draw_thick_segment(img, (l, t), (r, t), sw, col);
    draw_thick_segment(img, (r, t), (r, b), sw, col);
    draw_thick_segment(img, (r, b), (l, b), sw, col);
    draw_thick_segment(img, (l, b), (l, t), sw, col);
}

/// Bakes all vector annotations, privacy blurs/pixelates/redacts, optional crop, and Beautify frame
/// into a final RGBA8 `RgbaImage`.
pub fn rasterize_annotated_image(
    base: &RgbaImage,
    items: &[AnnotationItem],
    crop_rect: Option<(f32, f32, f32, f32)>,
    beautify: Option<&BeautifyConfig>,
) -> RgbaImage {
    let mut canvas = base.clone();
    let (w, h) = canvas.dimensions();
    let font_opt = FontRef::try_from_slice(minstudio_ui::fonts::BE_VIETNAM_PRO_BOLD).ok();

    for item in items {
        let sw = item.stroke_width.max(1.5);
        match item.tool {
            AnnotationTool::Blur | AnnotationTool::Pixelate | AnnotationTool::Redact => {
                let x1 = item.start.0.min(item.end.0).clamp(0.0, w as f32) as u32;
                let y1 = item.start.1.min(item.end.1).clamp(0.0, h as f32) as u32;
                let x2 = item.start.0.max(item.end.0).clamp(0.0, w as f32) as u32;
                let y2 = item.start.1.max(item.end.1).clamp(0.0, h as f32) as u32;
                let rw = x2.saturating_sub(x1);
                let rh = y2.saturating_sub(y1);
                if rw >= 2 && rh >= 2 {
                    match item.tool {
                        AnnotationTool::Blur => apply_blur_region(&mut canvas, x1, y1, rw, rh),
                        AnnotationTool::Pixelate => {
                            apply_pixelate_region(&mut canvas, x1, y1, rw, rh, 12)
                        }
                        AnnotationTool::Redact => {
                            fill_rect(&mut canvas, x1 as i32, y1 as i32, rw as i32, rh as i32, [8, 11, 18, 255])
                        }
                        _ => {}
                    }
                }
            }
            AnnotationTool::Arrow => {
                let dx = item.end.0 - item.start.0;
                let dy = item.end.1 - item.start.1;
                let len = (dx * dx + dy * dy).sqrt();
                if len > 2.0 {
                    let angle = dy.atan2(dx);
                    let head_len = (sw * 4.2).clamp(14.0, 36.0);
                    let head_angle = 0.48_f32;
                    let shaft_end = (
                        item.end.0 - angle.cos() * head_len * 0.65,
                        item.end.1 - angle.sin() * head_len * 0.65,
                    );
                    draw_thick_segment(&mut canvas, item.start, shaft_end, sw, item.color);
                    let left = (
                        item.end.0 - head_len * (angle - head_angle).cos(),
                        item.end.1 - head_len * (angle - head_angle).sin(),
                    );
                    let right = (
                        item.end.0 - head_len * (angle + head_angle).cos(),
                        item.end.1 - head_len * (angle + head_angle).sin(),
                    );
                    fill_triangle(&mut canvas, item.end, left, right, item.color);
                }
            }
            AnnotationTool::Rectangle => {
                stroke_rect(
                    &mut canvas,
                    item.start.0,
                    item.start.1,
                    item.end.0,
                    item.end.1,
                    sw,
                    item.color,
                );
            }
            AnnotationTool::Ellipse => {
                let cx = (item.start.0 + item.end.0) * 0.5;
                let cy = (item.start.1 + item.end.1) * 0.5;
                let rx = ((item.end.0 - item.start.0).abs() * 0.5).max(2.0);
                let ry = ((item.end.1 - item.start.1).abs() * 0.5).max(2.0);
                const STEPS: usize = 64;
                let mut prev = (cx + rx, cy);
                for i in 1..=STEPS {
                    let a = (i as f32 / STEPS as f32) * std::f32::consts::TAU;
                    let curr = (cx + rx * a.cos(), cy + ry * a.sin());
                    draw_thick_segment(&mut canvas, prev, curr, sw, item.color);
                    prev = curr;
                }
            }
            AnnotationTool::Line => {
                draw_thick_segment(&mut canvas, item.start, item.end, sw, item.color);
            }
            AnnotationTool::Freehand | AnnotationTool::Highlight => {
                let mut col = item.color;
                let width = if item.tool == AnnotationTool::Highlight {
                    col[3] = 105;
                    (sw * 4.0).max(16.0)
                } else {
                    sw
                };
                for pair in item.points.windows(2) {
                    draw_thick_segment(&mut canvas, pair[0], pair[1], width, col);
                }
            }
            AnnotationTool::StepBadge => {
                let r = 17.0_f32;
                fill_disc(&mut canvas, item.start.0, item.start.1, r + 2.0, [255, 255, 255, 255]);
                fill_disc(&mut canvas, item.start.0, item.start.1, r, item.color);
                if let Some(ref font) = font_opt {
                    let label = item.step_number.to_string();
                    let px_scale = PxScale::from(21.0);
                    let approx_w = label.len() as f32 * 10.5;
                    let tx = (item.start.0 - approx_w * 0.5).round() as i32;
                    let ty = (item.start.1 - 10.5).round() as i32;
                    imageproc::drawing::draw_text_mut(
                        &mut canvas,
                        Rgba([255, 255, 255, 255]),
                        tx,
                        ty,
                        px_scale,
                        font,
                        &label,
                    );
                }
            }
            AnnotationTool::Text => {
                let label = if item.text.trim().is_empty() {
                    "Ghi chú"
                } else {
                    item.text.as_str()
                };
                let font_sz = 22.0_f32;
                let lines: Vec<&str> = label.lines().collect();
                let max_ch = lines.iter().map(|l| l.chars().count()).max().unwrap_or(4) as f32;
                let box_w = (max_ch * font_sz * 0.60 + 24.0).max(68.0);
                let box_h = (lines.len() as f32 * (font_sz + 6.0) + 14.0).max(34.0);
                let bx = item.start.0 - 8.0;
                let by = item.start.1 - 6.0;
                fill_rect(
                    &mut canvas,
                    bx as i32,
                    by as i32,
                    box_w as i32,
                    box_h as i32,
                    [10, 15, 30, 215],
                );
                stroke_rect(&mut canvas, bx, by, bx + box_w, by + box_h, 2.0, item.color);
                if let Some(ref font) = font_opt {
                    for (idx, line) in lines.iter().enumerate() {
                        imageproc::drawing::draw_text_mut(
                            &mut canvas,
                            Rgba([255, 255, 255, 255]),
                            item.start.0.round() as i32,
                            (item.start.1 + idx as f32 * (font_sz + 6.0)).round() as i32,
                            PxScale::from(font_sz),
                            font,
                            line,
                        );
                    }
                }
            }
            AnnotationTool::Select | AnnotationTool::Crop => {}
        }
    }

    // Apply non-destructive crop if present
    if let Some((cx, cy, cw, ch)) = crop_rect {
        let x1 = cx.clamp(0.0, canvas.width().saturating_sub(2) as f32) as u32;
        let y1 = cy.clamp(0.0, canvas.height().saturating_sub(2) as f32) as u32;
        let rw = (cw as u32).clamp(2, canvas.width().saturating_sub(x1).max(2));
        let rh = (ch as u32).clamp(2, canvas.height().saturating_sub(y1).max(2));
        canvas = image::imageops::crop_imm(&canvas, x1, y1, rw, rh).to_image();
    }

    // Apply Beautify gradient backdrop + optional window chrome
    if let Some(b) = beautify {
        if let Some((col_a, col_b)) = beautify_preset_colors(b.preset) {
            let pad = b.padding.clamp(12, 160);
            let title_h: u32 = match b.window_chrome.as_str() {
                "macos" | "win11" => 34,
                _ => 0,
            };
            let (cw, ch) = canvas.dimensions();
            let out_w = cw + pad * 2;
            let out_h = ch + pad * 2 + title_h;
            let mut out = RgbaImage::new(out_w, out_h);

            // Diagonal gradient backdrop
            for y in 0..out_h {
                let ty = y as f32 / out_h.max(1) as f32;
                for x in 0..out_w {
                    let tx = x as f32 / out_w.max(1) as f32;
                    let t = (tx * 0.55 + ty * 0.45).clamp(0.0, 1.0);
                    let r = (col_a[0] as f32 * (1.0 - t) + col_b[0] as f32 * t).round() as u8;
                    let g = (col_a[1] as f32 * (1.0 - t) + col_b[1] as f32 * t).round() as u8;
                    let bl = (col_a[2] as f32 * (1.0 - t) + col_b[2] as f32 * t).round() as u8;
                    out.put_pixel(x, y, Rgba([r, g, bl, 255]));
                }
            }

            // Soft drop shadow behind framed screenshot
            let card_x = pad as i32;
            let card_y = pad as i32;
            let card_w = cw as i32;
            let card_h = (ch + title_h) as i32;
            fill_rect(
                &mut out,
                card_x + 4,
                card_y + 10,
                card_w,
                card_h,
                [4, 8, 18, 95],
            );

            // Optional Window Chrome header bar
            if title_h > 0 {
                fill_rect(&mut out, card_x, card_y, card_w, title_h as i32, [18, 24, 38, 248]);
                if b.window_chrome == "macos" {
                    let cy = card_y as f32 + title_h as f32 * 0.5;
                    fill_disc(&mut out, card_x as f32 + 18.0, cy, 5.5, [255, 95, 86, 255]);
                    fill_disc(&mut out, card_x as f32 + 36.0, cy, 5.5, [255, 189, 46, 255]);
                    fill_disc(&mut out, card_x as f32 + 54.0, cy, 5.5, [39, 201, 63, 255]);
                } else if b.window_chrome == "win11" {
                    let cy = card_y as f32 + title_h as f32 * 0.5;
                    let rx = (card_x + card_w) as f32;
                    draw_thick_segment(&mut out, (rx - 74.0, cy), (rx - 64.0, cy), 1.6, [203, 213, 225, 255]);
                    stroke_rect(&mut out, rx - 50.0, cy - 5.0, rx - 40.0, cy + 5.0, 1.5, [203, 213, 225, 255]);
                    draw_thick_segment(&mut out, (rx - 24.0, cy - 5.0), (rx - 14.0, cy + 5.0), 1.6, [248, 113, 113, 255]);
                    draw_thick_segment(&mut out, (rx - 14.0, cy - 5.0), (rx - 24.0, cy + 5.0), 1.6, [248, 113, 113, 255]);
                }
            }

            // Copy screenshot with rounded corners mask
            let radius = b.corner_radius.min(32) as f32;
            for y in 0..ch {
                for x in 0..cw {
                    let mut inside = true;
                    if radius > 1.0 {
                        let lx = x as f32;
                        let ly = (y + title_h) as f32;
                        let total_h = (ch + title_h) as f32;
                        let total_w = cw as f32;
                        let check_corner = |cx: f32, cy: f32| -> bool {
                            (lx - cx).powi(2) + (ly - cy).powi(2) <= radius * radius
                        };
                        if lx < radius && ly < radius {
                            inside = check_corner(radius, radius);
                        } else if lx > total_w - radius && ly < radius {
                            inside = check_corner(total_w - radius, radius);
                        } else if lx < radius && ly > total_h - radius {
                            inside = check_corner(radius, total_h - radius);
                        } else if lx > total_w - radius && ly > total_h - radius {
                            inside = check_corner(total_w - radius, total_h - radius);
                        }
                    }
                    if inside {
                        out.put_pixel(pad + x, pad + title_h + y, *canvas.get_pixel(x, y));
                    }
                }
            }

            return out;
        }
    }

    canvas
}

/// Converts annotations drawn in overlay virtual-desktop pixel coordinates into cropped-region local coordinates.
pub fn localize_annotations_to_rect(
    items: &[AnnotationItem],
    crop_x: f32,
    crop_y: f32,
) -> Vec<AnnotationItem> {
    items
        .iter()
        .map(|it| {
            let mut copy = it.clone();
            copy.translate(-crop_x, -crop_y);
            copy
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rasterizes_arrow_box_blur_text_step_and_beautify() {
        let mut base = RgbaImage::from_pixel(240, 160, Rgba([24, 32, 48, 255]));
        // Add contrast strip so blur & pixelate have real pixels to transform
        for y in 40..90 {
            for x in 40..120 {
                let v = if (x + y) % 2 == 0 { 240 } else { 15 };
                base.put_pixel(x, y, Rgba([v, v, v, 255]));
            }
        }

        let items = vec![
            AnnotationItem {
                tool: AnnotationTool::Arrow,
                color: [34, 211, 238, 255],
                stroke_width: 4.0,
                start: (20.0, 20.0),
                end: (140.0, 80.0),
                points: Vec::new(),
                text: String::new(),
                step_number: 0,
            },
            AnnotationItem {
                tool: AnnotationTool::Rectangle,
                color: [239, 68, 68, 255],
                stroke_width: 3.0,
                start: (10.0, 10.0),
                end: (90.0, 70.0),
                points: Vec::new(),
                text: String::new(),
                step_number: 0,
            },
            AnnotationItem {
                tool: AnnotationTool::Blur,
                color: [0, 0, 0, 255],
                stroke_width: 2.0,
                start: (40.0, 40.0),
                end: (90.0, 80.0),
                points: Vec::new(),
                text: String::new(),
                step_number: 0,
            },
            AnnotationItem {
                tool: AnnotationTool::StepBadge,
                color: [79, 70, 229, 255],
                stroke_width: 3.0,
                start: (180.0, 40.0),
                end: (180.0, 40.0),
                points: Vec::new(),
                text: String::new(),
                step_number: 1,
            },
            AnnotationItem {
                tool: AnnotationTool::Text,
                color: [34, 211, 238, 255],
                stroke_width: 3.0,
                start: (110.0, 110.0),
                end: (110.0, 110.0),
                points: Vec::new(),
                text: "Chú thích 1".into(),
                step_number: 0,
            },
        ];

        let beautify = BeautifyConfig {
            preset: 1,
            padding: 24,
            corner_radius: 10,
            window_chrome: "macos".into(),
        };

        let rendered = rasterize_annotated_image(&base, &items, None, Some(&beautify));
        assert_eq!(rendered.width(), 240 + 48);
        assert_eq!(rendered.height(), 160 + 48 + 34);

        // Verify undo/redo doc logic
        let mut doc = AnnotationDoc::default();
        doc.active_tool = AnnotationTool::StepBadge;
        doc.begin_draw(50.0, 50.0);
        assert_eq!(doc.items.len(), 1);
        assert_eq!(doc.next_step, 2);
        assert!(doc.undo());
        assert_eq!(doc.items.len(), 0);
        assert_eq!(doc.next_step, 1);
        assert!(doc.redo());
        assert_eq!(doc.items.len(), 1);
    }
}
