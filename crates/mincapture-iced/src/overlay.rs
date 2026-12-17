//! Full-screen transparent multi-monitor Overlay Window:
//! - Displays frozen virtual desktop screenshot (`CachedCaptureSession`) with dim mask
//! - Automatic window frame snapping from `enumerate_visible_windows()`
//! - Interactive drag-to-select, move selection, and 8-handle resize
//! - Real-time mouse-tracking 8x Pixel Magnifier Loupe (15x15 @ 8x) + HEX/RGB/HSL/OKLCH cycling
//! - Inline Vector Annotation Toolbar directly on the Overlay (Arrow, Box, Blur, Text, Step #)
//! - VisionOS Laser Cyan-Indigo floating action bar (Copy, Save, Studio, Pin, OCR, QR, Scroll, Record, Cancel)

use std::sync::Arc;

use iced::alignment;
use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke, Text as CanvasText};
use iced::widget::{
    button, column, container, image as iced_image, row, stack, text, text_input, Canvas,
};
use iced::{
    Alignment, Color, Element, Event, Length, Padding, Point, Rectangle, Renderer, Size, Theme,
};
use mincapture_core::state::{CachedCaptureSession, WindowRectInfo};
use minstudio_ui::fonts::{DISPLAY_BOLD, MONO_BOLD, MONO_MEDIUM, UI_MEDIUM, UI_SEMIBOLD};
use minstudio_ui::theme::{
    ghost_btn_style, glass_elevated_style, glass_input_style, primary_btn_style, StudioTheme,
};

use crate::annotations::{
    draw_annotation_on_frame, localize_annotations_to_rect, AnnotationDoc, AnnotationItem,
    AnnotationTool, ANNOTATION_PALETTE,
};
use crate::loupe::format_pixel_at;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionDragMode {
    None,
    Create,
    Move,
    NW,
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
    Annotate,
}

#[derive(Debug, Clone)]
pub struct OverlayCommit {
    pub action: String, // "copy" | "save" | "studio" | "pin" | "ocr" | "qr" | "scroll" | "record" | "color"
    pub session_id: String,
    /// Selection relative to virtual desktop capture buffer (physical pixels)
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// Absolute Windows virtual desktop physical coordinates
    pub abs_x: i32,
    pub abs_y: i32,
    pub source_app: Option<String>,
    pub sampled_color: Option<String>,
    /// Vector annotations localized to the cropped selection region
    pub annotations: Vec<AnnotationItem>,
}

#[derive(Debug, Clone)]
pub enum OverlayMsg {
    PointerMoved(Point, Size),
    PointerPressed(Point, Size),
    PointerReleased(Point, Size),
    RightClicked,
    CycleColorFormat,
    SelectAnnotateTool(Option<AnnotationTool>),
    SelectColor([u8; 4]),
    TextChanged(String),
    UndoAnnotation,
    CommitAction(String),
    Cancel,
}

pub struct OverlayState {
    pub session: Arc<CachedCaptureSession>,
    pub bg_handle: iced_image::Handle,
    pub drag_mode: SelectionDragMode,
    pub has_selection: bool,
    pub drag_start: Point,
    pub drag_start_rect: Rectangle,
    pub cursor_pos: Point,
    pub viewport_size: Size,
    pub selection_view: Rectangle,
    pub hovered_window: Option<WindowRectInfo>,
    pub color_format_idx: usize,
    /// When `Some(tool)`, pointer events inside the selection draw vector annotations directly on the overlay
    pub active_annotate_tool: Option<AnnotationTool>,
    pub doc: AnnotationDoc,
}

impl OverlayState {
    pub fn new(session: Arc<CachedCaptureSession>, initial_logical_size: Size) -> Self {
        let bg_handle = iced_image::Handle::from_rgba(
            session.width,
            session.height,
            (*session.rgba).clone(),
        );
        Self {
            session,
            bg_handle,
            drag_mode: SelectionDragMode::None,
            has_selection: false,
            drag_start: Point::ORIGIN,
            drag_start_rect: Rectangle::new(Point::ORIGIN, Size::ZERO),
            cursor_pos: Point::new(initial_logical_size.width * 0.5, initial_logical_size.height * 0.5),
            viewport_size: initial_logical_size,
            selection_view: Rectangle::new(Point::ORIGIN, Size::ZERO),
            hovered_window: None,
            color_format_idx: 0,
            active_annotate_tool: None,
            doc: AnnotationDoc::default(),
        }
    }

    pub fn view_to_phys_scales(&self, bounds: Size) -> (f32, f32) {
        if bounds.width > 10.0 && bounds.height > 10.0 && self.session.width > 0 && self.session.height > 0 {
            (
                self.session.width as f32 / bounds.width,
                self.session.height as f32 / bounds.height,
            )
        } else {
            (1.0, 1.0)
        }
    }

    pub fn view_to_phys(&self, pt: Point, bounds: Size) -> (i32, i32) {
        let (sx, sy) = self.view_to_phys_scales(bounds);
        let max_w = self.session.width.saturating_sub(1) as i32;
        let max_h = self.session.height.saturating_sub(1) as i32;
        let px = (pt.x * sx).round() as i32;
        let py = (pt.y * sy).round() as i32;
        (px.clamp(0, max_w), py.clamp(0, max_h))
    }

    pub fn phys_to_view(&self, x: i32, y: i32, w: i32, h: i32, bounds: Size) -> Rectangle {
        let (sx, sy) = self.view_to_phys_scales(bounds);
        Rectangle::new(
            Point::new(
                (x - self.session.virtual_x) as f32 / sx,
                (y - self.session.virtual_y) as f32 / sy,
            ),
            Size::new(w as f32 / sx, h as f32 / sy),
        )
    }

    pub fn selection_handles(r: Rectangle) -> [(SelectionDragMode, Point); 8] {
        let cx = r.x + r.width * 0.5;
        let cy = r.y + r.height * 0.5;
        let right = r.x + r.width;
        let bottom = r.y + r.height;
        [
            (SelectionDragMode::NW, Point::new(r.x, r.y)),
            (SelectionDragMode::N, Point::new(cx, r.y)),
            (SelectionDragMode::NE, Point::new(right, r.y)),
            (SelectionDragMode::E, Point::new(right, cy)),
            (SelectionDragMode::SE, Point::new(right, bottom)),
            (SelectionDragMode::S, Point::new(cx, bottom)),
            (SelectionDragMode::SW, Point::new(r.x, bottom)),
            (SelectionDragMode::W, Point::new(r.x, cy)),
        ]
    }

    pub fn find_window_at_phys(&self, abs_x: i32, abs_y: i32) -> Option<WindowRectInfo> {
        find_hovered_window(&self.session.windows, abs_x, abs_y)
    }

    pub fn build_commit(&self, action: &str) -> OverlayCommit {
        let bounds = self.viewport_size;
        let (sx, sy) = self.view_to_phys_scales(bounds);
        let max_w = self.session.width.max(2) as i32;
        let max_h = self.session.height.max(2) as i32;

        let x = ((self.selection_view.x * sx).round() as i32).clamp(0, max_w - 2);
        let y = ((self.selection_view.y * sy).round() as i32).clamp(0, max_h - 2);
        let w = ((self.selection_view.width * sx).round() as i32)
            .clamp(2, (max_w - x).max(2)) as u32;
        let h = ((self.selection_view.height * sy).round() as i32)
            .clamp(2, (max_h - y).max(2)) as u32;

        let localized = localize_annotations_to_rect(&self.doc.items, x as f32, y as f32);

        OverlayCommit {
            action: action.to_string(),
            session_id: self.session.id.clone(),
            x,
            y,
            width: w,
            height: h,
            abs_x: self.session.virtual_x + x,
            abs_y: self.session.virtual_y + y,
            source_app: self.hovered_window.as_ref().map(|w| w.process_name.clone()),
            sampled_color: None,
            annotations: localized,
        }
    }

    /// Processes an overlay message and optionally returns a finished commit or cancel signal (`Some(Ok(commit))` / `Some(Err(()))`).
    pub fn update(&mut self, msg: OverlayMsg) -> Option<Result<OverlayCommit, ()>> {
        match msg {
            OverlayMsg::Cancel | OverlayMsg::RightClicked => return Some(Err(())),
            OverlayMsg::CycleColorFormat => {
                self.color_format_idx = (self.color_format_idx + 1) % 4;
            }
            OverlayMsg::SelectAnnotateTool(tool) => {
                self.active_annotate_tool = tool;
                if let Some(t) = tool {
                    self.doc.active_tool = t;
                }
            }
            OverlayMsg::SelectColor(col) => {
                self.doc.active_color = col;
            }
            OverlayMsg::TextChanged(s) => {
                self.doc.pending_text = s;
            }
            OverlayMsg::UndoAnnotation => {
                self.doc.undo();
            }
            OverlayMsg::CommitAction(act) => {
                if self.has_selection {
                    return Some(Ok(self.build_commit(&act)));
                }
            }
            OverlayMsg::PointerPressed(pt, bounds) => {
                self.viewport_size = bounds;
                self.cursor_pos = pt;

                // Color picker mode: single click copies formatted color and closes overlay
                if self.session.mode == "color" {
                    let (px, py) = self.view_to_phys(pt, bounds);
                    let (_, formatted) = format_pixel_at(
                        &self.session.rgba,
                        self.session.width,
                        self.session.height,
                        px as u32,
                        py as u32,
                        self.color_format_idx,
                    );
                    return Some(Ok(OverlayCommit {
                        action: "color".into(),
                        session_id: self.session.id.clone(),
                        x: px,
                        y: py,
                        width: 1,
                        height: 1,
                        abs_x: self.session.virtual_x + px,
                        abs_y: self.session.virtual_y + py,
                        source_app: None,
                        sampled_color: Some(formatted),
                        annotations: Vec::new(),
                    }));
                }

                // If an inline annotation tool is active and click is inside selection, draw vector annotation!
                if self.has_selection {
                    if let Some(tool) = self.active_annotate_tool {
                        if self.selection_view.contains(pt) {
                            let (px, py) = self.view_to_phys(pt, bounds);
                            self.doc.active_tool = tool;
                            self.doc.begin_draw(px as f32, py as f32);
                            if !matches!(tool, AnnotationTool::StepBadge | AnnotationTool::Text) {
                                self.drag_mode = SelectionDragMode::Annotate;
                            }
                            return None;
                        }
                    }

                    // Otherwise check 8 resize handles
                    for (mode, h_pt) in Self::selection_handles(self.selection_view) {
                        if (pt.x - h_pt.x).abs() <= 10.0 && (pt.y - h_pt.y).abs() <= 10.0 {
                            self.drag_mode = mode;
                            self.drag_start = pt;
                            self.drag_start_rect = self.selection_view;
                            return None;
                        }
                    }
                    // Or move interior when in selection mode
                    if self.active_annotate_tool.is_none() && self.selection_view.contains(pt) {
                        self.drag_mode = SelectionDragMode::Move;
                        self.drag_start = pt;
                        self.drag_start_rect = self.selection_view;
                        return None;
                    }
                }

                // Start a fresh drag selection
                self.drag_mode = SelectionDragMode::Create;
                self.has_selection = false;
                self.active_annotate_tool = None;
                self.doc.clear_all();
                self.drag_start = pt;
                self.selection_view = Rectangle::new(pt, Size::ZERO);
            }
            OverlayMsg::PointerMoved(pt, bounds) => {
                self.viewport_size = bounds;
                self.cursor_pos = pt;

                match self.drag_mode {
                    SelectionDragMode::Annotate => {
                        let (px, py) = self.view_to_phys(pt, bounds);
                        self.doc.update_draw(px as f32, py as f32);
                    }
                    SelectionDragMode::Create => {
                        self.selection_view = Rectangle::new(
                            Point::new(self.drag_start.x.min(pt.x), self.drag_start.y.min(pt.y)),
                            Size::new((pt.x - self.drag_start.x).abs(), (pt.y - self.drag_start.y).abs()),
                        );
                    }
                    SelectionDragMode::Move => {
                        let dx = pt.x - self.drag_start.x;
                        let dy = pt.y - self.drag_start.y;
                        let nx = (self.drag_start_rect.x + dx)
                            .clamp(0.0, (bounds.width - self.drag_start_rect.width).max(0.0));
                        let ny = (self.drag_start_rect.y + dy)
                            .clamp(0.0, (bounds.height - self.drag_start_rect.height).max(0.0));
                        self.selection_view = Rectangle::new(
                            Point::new(nx, ny),
                            Size::new(self.drag_start_rect.width, self.drag_start_rect.height),
                        );
                    }
                    SelectionDragMode::None => {
                        if !self.has_selection && self.session.mode != "color" {
                            let (px, py) = self.view_to_phys(pt, bounds);
                            let abs_x = self.session.virtual_x + px;
                            let abs_y = self.session.virtual_y + py;
                            self.hovered_window = self.find_window_at_phys(abs_x, abs_y);
                        }
                    }
                    handle => {
                        let mut left = self.drag_start_rect.x;
                        let mut top = self.drag_start_rect.y;
                        let mut right = self.drag_start_rect.x + self.drag_start_rect.width;
                        let mut bottom = self.drag_start_rect.y + self.drag_start_rect.height;
                        let dx = pt.x - self.drag_start.x;
                        let dy = pt.y - self.drag_start.y;

                        if matches!(handle, SelectionDragMode::NW | SelectionDragMode::W | SelectionDragMode::SW) {
                            left += dx;
                        }
                        if matches!(handle, SelectionDragMode::NE | SelectionDragMode::E | SelectionDragMode::SE) {
                            right += dx;
                        }
                        if matches!(handle, SelectionDragMode::NW | SelectionDragMode::N | SelectionDragMode::NE) {
                            top += dy;
                        }
                        if matches!(handle, SelectionDragMode::SW | SelectionDragMode::S | SelectionDragMode::SE) {
                            bottom += dy;
                        }
                        let x1 = left.min(right).clamp(0.0, bounds.width);
                        let x2 = left.max(right).clamp(0.0, bounds.width);
                        let y1 = top.min(bottom).clamp(0.0, bounds.height);
                        let y2 = top.max(bottom).clamp(0.0, bounds.height);
                        self.selection_view = Rectangle::new(
                            Point::new(x1, y1),
                            Size::new((x2 - x1).max(8.0), (y2 - y1).max(8.0)),
                        );
                    }
                }
            }
            OverlayMsg::PointerReleased(_pt, bounds) => {
                self.viewport_size = bounds;
                if self.drag_mode == SelectionDragMode::None {
                    return None;
                }
                let finished = self.drag_mode;
                self.drag_mode = SelectionDragMode::None;

                if finished == SelectionDragMode::Annotate {
                    self.doc.finish_draw();
                    return None;
                }

                // Single-click auto-snaps to hovered visible window!
                if finished == SelectionDragMode::Create
                    && self.selection_view.width < 6.0
                    && self.selection_view.height < 6.0
                {
                    if let Some(ref win) = self.hovered_window {
                        self.selection_view =
                            self.phys_to_view(win.x, win.y, win.width, win.height, bounds);
                    }
                }

                if self.selection_view.width >= 8.0 && self.selection_view.height >= 8.0 {
                    self.has_selection = true;
                    if finished == SelectionDragMode::Create {
                        match self.session.mode.as_str() {
                            "ocr" => return Some(Ok(self.build_commit("ocr"))),
                            "scroll" => return Some(Ok(self.build_commit("scroll"))),
                            "record" => return Some(Ok(self.build_commit("record"))),
                            _ => {}
                        }
                    }
                }
            }
        }
        None
    }
}

/// Pure hit-test helper matching topmost visible window in Z-order returned by `enumerate_visible_windows`.
pub fn find_hovered_window(
    windows: &[WindowRectInfo],
    abs_x: i32,
    abs_y: i32,
) -> Option<WindowRectInfo> {
    windows
        .iter()
        .find(|w| {
            abs_x >= w.x && abs_x <= w.x + w.width && abs_y >= w.y && abs_y <= w.y + w.height
        })
        .cloned()
}

struct OverlayCanvasProgram<'a> {
    state: &'a OverlayState,
    theme: StudioTheme,
    is_vi: bool,
}

impl<'a> canvas::Program<OverlayMsg> for OverlayCanvasProgram<'a> {
    type State = ();

    fn update(
        &self,
        _state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<OverlayMsg>> {
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(pos) = cursor.position_in(bounds) {
                    return Some(
                        canvas::Action::publish(OverlayMsg::PointerMoved(pos, bounds.size()))
                            .and_capture(),
                    );
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_in(bounds) {
                    return Some(
                        canvas::Action::publish(OverlayMsg::PointerPressed(pos, bounds.size()))
                            .and_capture(),
                    );
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                return Some(canvas::Action::publish(OverlayMsg::RightClicked).and_capture());
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let pos = cursor
                    .position_in(bounds)
                    .unwrap_or(self.state.cursor_pos);
                return Some(
                    canvas::Action::publish(OverlayMsg::PointerReleased(pos, bounds.size()))
                        .and_capture(),
                );
            }
            _ => {}
        }
        None
    }

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if let Some(pt) = cursor.position_in(bounds) {
            if self.state.has_selection {
                if self.state.active_annotate_tool.is_some() && self.state.selection_view.contains(pt)
                {
                    return mouse::Interaction::Crosshair;
                }
                for (mode, h_pt) in OverlayState::selection_handles(self.state.selection_view) {
                    if (pt.x - h_pt.x).abs() <= 10.0 && (pt.y - h_pt.y).abs() <= 10.0 {
                        return match mode {
                            SelectionDragMode::N | SelectionDragMode::S => {
                                mouse::Interaction::ResizingVertically
                            }
                            SelectionDragMode::E | SelectionDragMode::W => {
                                mouse::Interaction::ResizingHorizontally
                            }
                            SelectionDragMode::NW | SelectionDragMode::SE => {
                                mouse::Interaction::ResizingDiagonallyDown
                            }
                            SelectionDragMode::NE | SelectionDragMode::SW => {
                                mouse::Interaction::ResizingDiagonallyUp
                            }
                            _ => mouse::Interaction::Crosshair,
                        };
                    }
                }
                if self.state.selection_view.contains(pt) {
                    return mouse::Interaction::Grab;
                }
            }
        }
        mouse::Interaction::Crosshair
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        let mut frame = Frame::new(renderer, bounds.size());
        let full = Rectangle::new(Point::ORIGIN, bounds.size());

        // 1. Frozen desktop background
        frame.draw_image(
            full,
            canvas::Image::new(self.state.bg_handle.clone()),
        );

        let dim_color = Color::from_rgba8(6, 10, 18, 0.54);
        let accent = self.theme.accent_from; // #22D3EE Laser Cyan

        // 2. Determine active highlight rect (either selected/dragging rect or hovered snapped window)
        let (active_rect_opt, snapped_label) =
            if self.state.drag_mode != SelectionDragMode::None || self.state.has_selection {
                if self.state.selection_view.width >= 2.0 && self.state.selection_view.height >= 2.0
                {
                    (Some(self.state.selection_view), None)
                } else {
                    (None, None)
                }
            } else if let Some(ref win) = self.state.hovered_window {
                if self.state.session.mode != "color" {
                    let r = self.state.phys_to_view(
                        win.x,
                        win.y,
                        win.width,
                        win.height,
                        bounds.size(),
                    );
                    if r.width >= 6.0 && r.height >= 6.0 {
                        (
                            Some(r),
                            Some(if win.process_name.is_empty() {
                                win.title.clone()
                            } else {
                                format!("{} · {}", win.process_name, win.title)
                            }),
                        )
                    } else {
                        (None, None)
                    }
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            };

        if let Some(r) = active_rect_opt {
            // 4 dim strips surrounding the clear selection cutout
            let right = (r.x + r.width).min(bounds.width);
            let bottom = (r.y + r.height).min(bounds.height);
            let top = r.y.max(0.0);
            let left = r.x.max(0.0);

            if top > 0.0 {
                frame.fill_rectangle(Point::ORIGIN, Size::new(bounds.width, top), dim_color);
            }
            if bottom < bounds.height {
                frame.fill_rectangle(
                    Point::new(0.0, bottom),
                    Size::new(bounds.width, bounds.height - bottom),
                    dim_color,
                );
            }
            if left > 0.0 {
                frame.fill_rectangle(
                    Point::new(0.0, top),
                    Size::new(left, (bottom - top).max(0.0)),
                    dim_color,
                );
            }
            if right < bounds.width {
                frame.fill_rectangle(
                    Point::new(right, top),
                    Size::new(bounds.width - right, (bottom - top).max(0.0)),
                    dim_color,
                );
            }

            // Draw inline vector annotations inside the selection!
            let (sx, sy) = self.state.view_to_phys_scales(bounds.size());
            let inv_sx = if sx > 0.0001 { 1.0 / sx } else { 1.0 };
            let inv_sy = if sy > 0.0001 { 1.0 / sy } else { 1.0 };
            for item in &self.state.doc.items {
                draw_annotation_on_frame(&mut frame, item, Point::ORIGIN, inv_sx, inv_sy, false);
            }
            if let Some(ref active) = self.state.doc.active_item {
                draw_annotation_on_frame(&mut frame, active, Point::ORIGIN, inv_sx, inv_sy, false);
            }

            // Laser Cyan selection frame + subtle indigo outer halo
            frame.stroke_rectangle(
                Point::new(r.x, r.y),
                Size::new(r.width, r.height),
                Stroke::default().with_color(accent).with_width(2.0),
            );

            // 8 resize handles when selection is ready
            if self.state.has_selection && self.state.drag_mode == SelectionDragMode::None {
                for (_, h_pt) in OverlayState::selection_handles(r) {
                    let h_rect = Path::rounded_rectangle(
                        Point::new(h_pt.x - 4.5, h_pt.y - 4.5),
                        Size::new(9.0, 9.0),
                        2.5.into(),
                    );
                    frame.fill(&h_rect, accent);
                    frame.stroke(
                        &h_rect,
                        Stroke::default()
                            .with_color(Color::from_rgb8(8, 12, 22))
                            .with_width(1.2),
                    );
                }
            }

            // Dimension + snapped window title pill
            let pw = (r.width * sx).round() as u32;
            let ph = (r.height * sy).round() as u32;
            let badge_text = if let Some(ref win_lbl) = snapped_label {
                let short: String = win_lbl.chars().take(34).collect();
                format!("{pw} × {ph} · {short}")
            } else {
                format!("{pw} × {ph} px")
            };
            let pill_w = (badge_text.chars().count() as f32 * 6.8 + 18.0).min(bounds.width - 16.0);
            let pill_y = if r.y >= 30.0 { r.y - 28.0 } else { r.y + 8.0 };
            let pill_x = r.x.clamp(8.0, (bounds.width - pill_w - 8.0).max(8.0));
            let pill = Path::rounded_rectangle(
                Point::new(pill_x, pill_y),
                Size::new(pill_w, 22.0),
                6.0.into(),
            );
            frame.fill(&pill, Color::from_rgba8(12, 18, 32, 0.90));
            frame.stroke(
                &pill,
                Stroke::default()
                    .with_color(Color::from_rgba(accent.r, accent.g, accent.b, 0.6))
                    .with_width(1.0),
            );
            frame.fill_text(CanvasText {
                content: badge_text,
                position: Point::new(pill_x + 9.0, pill_y + 4.0),
                color: Color::WHITE,
                size: iced::Pixels(11.5),
                font: MONO_MEDIUM,
                ..CanvasText::default()
            });
        } else {
            frame.fill_rectangle(Point::ORIGIN, bounds.size(), dim_color);
        }

        // 3. Real-time Mouse-Tracking 8x Magnifier Loupe
        let show_loupe = !self.state.has_selection
            || matches!(
                self.state.drag_mode,
                SelectionDragMode::Create
                    | SelectionDragMode::NW
                    | SelectionDragMode::N
                    | SelectionDragMode::NE
                    | SelectionDragMode::E
                    | SelectionDragMode::SE
                    | SelectionDragMode::S
                    | SelectionDragMode::SW
                    | SelectionDragMode::W
            )
            || self.state.session.mode == "color";

        if show_loupe {
            self.draw_live_8x_loupe(&mut frame, bounds.size());
        }

        vec![frame.into_geometry()]
    }
}

impl<'a> OverlayCanvasProgram<'a> {
    fn draw_live_8x_loupe(&self, frame: &mut Frame, bounds: Size) {
        const GRID_HALF: i32 = 7; // 15x15 pixels @ 8x = 120x120
        const GRID_DIM: i32 = GRID_HALF * 2 + 1;
        const ZOOM: f32 = 8.0;
        const LOUPE_PX: f32 = GRID_DIM as f32 * ZOOM; // 120.0

        let cursor = self.state.cursor_pos;
        let (cpx, cpy) = self.state.view_to_phys(cursor, bounds);
        let fmt_idx = if self.state.session.mode == "color" {
            self.state.color_format_idx
        } else {
            self.state.color_format_idx
        };
        let (center_col, color_str) = format_pixel_at(
            &self.state.session.rgba,
            self.state.session.width,
            self.state.session.height,
            cpx as u32,
            cpy as u32,
            fmt_idx,
        );

        let info_str = format!("{color_str}  ({cpx}, {cpy})");
        let hint_str = match (self.state.session.mode.as_str(), self.is_vi) {
            ("color", true) => "Click copy · Phím C đổi HEX/RGB/HSL/OKLCH · Esc hủy",
            ("color", false) => "Click copy · C cycles HEX/RGB/HSL/OKLCH · Esc cancel",
            ("ocr", true) => "Kéo vùng cần quét chữ PP-OCRv5",
            ("ocr", false) => "Drag region for offline PP-OCRv5",
            ("scroll", true) => "Kéo khung cửa sổ cần chụp cuộn dài",
            ("scroll", false) => "Drag scrollable window region",
            ("record", true) => "Kéo vùng màn hình cần quay 60 FPS",
            ("record", false) => "Drag screen region to record 60 FPS",
            (_, true) => "Click bắt cửa sổ hoặc kéo chọn vùng · C đổi mã màu · Esc hủy",
            (_, false) => "Click window to snap or drag region · C color fmt · Esc cancel",
        };

        let card_w = (LOUPE_PX + 24.0)
            .max(info_str.chars().count() as f32 * 6.8 + 42.0)
            .max(236.0);
        let card_h = LOUPE_PX + 54.0;

        let mut lx = cursor.x + 22.0;
        let mut ly = cursor.y + 22.0;
        if lx + card_w + 10.0 > bounds.width {
            lx = cursor.x - card_w - 22.0;
        }
        if ly + card_h + 10.0 > bounds.height {
            ly = cursor.y - card_h - 22.0;
        }
        lx = lx.clamp(8.0, (bounds.width - card_w - 8.0).max(8.0));
        ly = ly.clamp(8.0, (bounds.height - card_h - 8.0).max(8.0));

        // VisionOS Dark Glass Card
        let card = Path::rounded_rectangle(
            Point::new(lx, ly),
            Size::new(card_w, card_h),
            12.0.into(),
        );
        frame.fill(&card, Color::from_rgba8(10, 15, 28, 0.94));
        frame.stroke(
            &card,
            Stroke::default()
                .with_color(Color::from_rgba(
                    self.theme.accent_from.r,
                    self.theme.accent_from.g,
                    self.theme.accent_from.b,
                    0.72,
                ))
                .with_width(1.4),
        );

        // 15x15 @ 8x pixel grid directly from frozen desktop RGBA
        let gx = lx + (card_w - LOUPE_PX) * 0.5;
        let gy = ly + 8.0;
        let sw = self.state.session.width as i32;
        let sh = self.state.session.height as i32;
        let raw = &self.state.session.rgba;

        for dy in -GRID_HALF..=GRID_HALF {
            let py = cpy + dy;
            for dx in -GRID_HALF..=GRID_HALF {
                let px = cpx + dx;
                let col = if px >= 0 && py >= 0 && px < sw && py < sh {
                    let idx = ((py as usize) * (sw as usize) + (px as usize)) * 4;
                    if idx + 3 < raw.len() {
                        Color::from_rgb8(raw[idx], raw[idx + 1], raw[idx + 2])
                    } else {
                        Color::from_rgb8(10, 14, 24)
                    }
                } else {
                    Color::from_rgb8(10, 14, 24)
                };
                let cx = gx + (dx + GRID_HALF) as f32 * ZOOM;
                let cy = gy + (dy + GRID_HALF) as f32 * ZOOM;
                frame.fill_rectangle(Point::new(cx, cy), Size::new(ZOOM - 0.35, ZOOM - 0.35), col);
            }
        }

        // Crosshair axes + Center Pixel Laser Cyan Reticle
        let mid_x = gx + GRID_HALF as f32 * ZOOM;
        let mid_y = gy + GRID_HALF as f32 * ZOOM;
        let axis_col = Color::from_rgba(
            self.theme.accent_from.r,
            self.theme.accent_from.g,
            self.theme.accent_from.b,
            0.42,
        );
        frame.fill_rectangle(Point::new(gx, mid_y), Size::new(LOUPE_PX, ZOOM), axis_col);
        frame.fill_rectangle(Point::new(mid_x, gy), Size::new(ZOOM, LOUPE_PX), axis_col);
        // Re-fill exact center pixel on top of crosshair tint
        frame.fill_rectangle(Point::new(mid_x, mid_y), Size::new(ZOOM, ZOOM), center_col);
        frame.stroke_rectangle(
            Point::new(mid_x, mid_y),
            Size::new(ZOOM, ZOOM),
            Stroke::default().with_color(Color::WHITE).with_width(1.8),
        );
        frame.stroke_rectangle(
            Point::new(gx, gy),
            Size::new(LOUPE_PX, LOUPE_PX),
            Stroke::default()
                .with_color(Color::from_rgba(1.0, 1.0, 1.0, 0.25))
                .with_width(1.0),
        );

        // 8X Badge corner tag
        frame.fill_text(CanvasText {
            content: "8X".into(),
            position: Point::new(lx + 10.0, ly + 10.0),
            color: self.theme.accent_from,
            size: iced::Pixels(10.5),
            font: MONO_BOLD,
            ..CanvasText::default()
        });

        // Color swatch + value
        let swatch = Path::rounded_rectangle(
            Point::new(lx + 10.0, gy + LOUPE_PX + 8.0),
            Size::new(14.0, 14.0),
            3.5.into(),
        );
        frame.fill(&swatch, center_col);
        frame.stroke(
            &swatch,
            Stroke::default().with_color(Color::WHITE).with_width(1.0),
        );

        frame.fill_text(CanvasText {
            content: info_str,
            position: Point::new(lx + 30.0, gy + LOUPE_PX + 9.0),
            color: Color::WHITE,
            size: iced::Pixels(11.0),
            font: MONO_MEDIUM,
            ..CanvasText::default()
        });

        frame.fill_text(CanvasText {
            content: hint_str.to_string(),
            position: Point::new(lx + 10.0, gy + LOUPE_PX + 27.0),
            color: Color::from_rgb8(148, 163, 184),
            size: iced::Pixels(9.8),
            font: UI_MEDIUM,
            align_x: alignment::Horizontal::Left.into(),
            align_y: alignment::Vertical::Top,
            ..CanvasText::default()
        });
    }
}

/// Renders the complete Overlay Window view (Interactive Canvas + Floating Inline Vector Annotation & Action Toolbar).
pub fn view_overlay<'a>(
    state: &'a OverlayState,
    t: StudioTheme,
    is_vi: bool,
) -> Element<'a, OverlayMsg> {
    let canvas_el: Element<'a, OverlayMsg> = Canvas::new(OverlayCanvasProgram {
        state,
        theme: t,
        is_vi,
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .into();

    let mut layers: Vec<Element<'a, OverlayMsg>> = vec![canvas_el];

    if state.has_selection && state.drag_mode == SelectionDragMode::None {
        let r = state.selection_view;
        let vw = state.viewport_size.width.max(640.0);
        let vh = state.viewport_size.height.max(480.0);

        // Row 1: Inline Vector Annotation Tools right on the Overlay!
        let vector_tools = [
            (None, "↖", if is_vi { "Chọn vùng" } else { "Resize" }),
            (Some(AnnotationTool::Arrow), "↗", if is_vi { "Mũi tên" } else { "Arrow" }),
            (Some(AnnotationTool::Rectangle), "▢", if is_vi { "Khung" } else { "Box" }),
            (Some(AnnotationTool::Blur), "◌", if is_vi { "Làm mờ" } else { "Blur" }),
            (Some(AnnotationTool::Text), "T", if is_vi { "Chữ" } else { "Text" }),
            (Some(AnnotationTool::StepBadge), "①", if is_vi { "Số" } else { "Step" }),
        ];

        let mut draw_row = row![].spacing(4).align_y(Alignment::Center);
        for (tool_opt, glyph, label) in vector_tools {
            let active = state.active_annotate_tool == tool_opt;
            draw_row = draw_row.push(
                button(
                    text(format!("{glyph} {label}"))
                        .font(UI_SEMIBOLD)
                        .size(11.0),
                )
                .padding(Padding::from([5, 8]))
                .style(ghost_btn_style(t, active, 8.0))
                .on_press(OverlayMsg::SelectAnnotateTool(tool_opt)),
            );
        }

        // Color swatches
        for &(cr, cg, cb, _name) in ANNOTATION_PALETTE.iter().take(5) {
            let rgba = [cr, cg, cb, 255];
            let active = state.doc.active_color == rgba;
            let dot_col = Color::from_rgb8(cr, cg, cb);
            draw_row = draw_row.push(
                button(
                    container(text(if active { "●" } else { "●" }).size(12.0).color(dot_col))
                        .center_x(Length::Fixed(16.0))
                        .center_y(Length::Fixed(16.0)),
                )
                .padding(Padding::from([2, 3]))
                .style(ghost_btn_style(t, active, 999.0))
                .on_press(OverlayMsg::SelectColor(rgba)),
            );
        }

        if state.doc.can_undo() {
            draw_row = draw_row.push(
                button(text("↶").font(DISPLAY_BOLD).size(12.0))
                    .padding(Padding::from([4, 8]))
                    .style(ghost_btn_style(t, false, 8.0))
                    .on_press(OverlayMsg::UndoAnnotation),
            );
        }

        // Row 2: Action Buttons (Copy, Save, Studio, Pin, OCR, QR, Scroll, Record, Cancel)
        let actions_row = row![
            button(
                text(if is_vi { "Sao chép" } else { "Copy" })
                    .font(UI_SEMIBOLD)
                    .size(11.5),
            )
            .padding(Padding::from([6, 12]))
            .style(primary_btn_style(t))
            .on_press(OverlayMsg::CommitAction("copy".into())),
            button(text(if is_vi { "Lưu" } else { "Save" }).font(UI_SEMIBOLD).size(11.5))
                .padding(Padding::from([6, 10]))
                .style(ghost_btn_style(t, false, 8.0))
                .on_press(OverlayMsg::CommitAction("save".into())),
            button(text("Studio").font(UI_SEMIBOLD).size(11.5))
                .padding(Padding::from([6, 10]))
                .style(ghost_btn_style(t, false, 8.0))
                .on_press(OverlayMsg::CommitAction("studio".into())),
            button(text(if is_vi { "Ghim" } else { "Pin" }).font(UI_SEMIBOLD).size(11.5))
                .padding(Padding::from([6, 10]))
                .style(ghost_btn_style(t, false, 8.0))
                .on_press(OverlayMsg::CommitAction("pin".into())),
            button(text("OCR").font(MONO_BOLD).size(11.0))
                .padding(Padding::from([6, 10]))
                .style(ghost_btn_style(t, false, 8.0))
                .on_press(OverlayMsg::CommitAction("ocr".into())),
            button(text("QR").font(MONO_BOLD).size(11.0))
                .padding(Padding::from([6, 9]))
                .style(ghost_btn_style(t, false, 8.0))
                .on_press(OverlayMsg::CommitAction("qr".into())),
            button(text(if is_vi { "Cuộn" } else { "Scroll" }).font(UI_SEMIBOLD).size(11.5))
                .padding(Padding::from([6, 10]))
                .style(ghost_btn_style(t, false, 8.0))
                .on_press(OverlayMsg::CommitAction("scroll".into())),
            button(text(if is_vi { "● Quay" } else { "● Rec" }).font(UI_SEMIBOLD).size(11.5))
                .padding(Padding::from([6, 10]))
                .style(ghost_btn_style(t, false, 8.0))
                .on_press(OverlayMsg::CommitAction("record".into())),
            button(text("✕").font(UI_SEMIBOLD).size(11.5))
                .padding(Padding::from([6, 9]))
                .style(ghost_btn_style(t, false, 8.0))
                .on_press(OverlayMsg::Cancel),
        ]
        .spacing(5)
        .align_y(Alignment::Center);

        let mut tb_col = column![draw_row, actions_row].spacing(6);

        if state.active_annotate_tool == Some(AnnotationTool::Text) {
            tb_col = tb_col.push(
                row![
                    text(if is_vi { "Nội dung chữ:" } else { "Text label:" })
                        .font(UI_MEDIUM)
                        .size(11.0)
                        .color(t.text_secondary),
                    text_input(
                        if is_vi { "Nhập chữ rồi nhấp lên ảnh..." } else { "Type text then click inside region..." },
                        &state.doc.pending_text,
                    )
                    .on_input(OverlayMsg::TextChanged)
                    .padding(Padding::from([5, 9]))
                    .width(Length::Fixed(280.0))
                    .style(glass_input_style(t)),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }

        let toolbar_card = container(tb_col)
            .padding(Padding::from([8, 12]))
            .style(glass_elevated_style(t));

        let approx_w = 620.0_f32;
        let approx_h = if state.active_annotate_tool == Some(AnnotationTool::Text) {
            116.0_f32
        } else {
            82.0_f32
        };

        let tx = (r.x + r.width - approx_w).clamp(12.0, (vw - approx_w - 12.0).max(12.0));
        let mut ty = r.y + r.height + 10.0;
        if ty + approx_h > vh - 12.0 {
            ty = (r.y - approx_h - 10.0).max(12.0);
        }

        let positioned_toolbar = container(toolbar_card)
            .padding(Padding {
                top: ty,
                left: tx,
                right: 0.0,
                bottom: 0.0,
            })
            .width(Length::Fill)
            .height(Length::Fill);

        layers.push(positioned_toolbar.into());
    }

    stack(layers)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_to_topmost_visible_window_and_builds_commit_with_localized_annotations() {
        let windows = vec![
            WindowRectInfo {
                hwnd: 1,
                title: "VS Code".into(),
                process_name: "Code".into(),
                x: 100,
                y: 80,
                width: 900,
                height: 600,
            },
            WindowRectInfo {
                hwnd: 2,
                title: "Desktop App".into(),
                process_name: "App".into(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
        ];

        let hit = find_hovered_window(&windows, 250, 200).expect("hit");
        assert_eq!(hit.process_name, "Code");

        let hit2 = find_hovered_window(&windows, 20, 20).expect("hit2");
        assert_eq!(hit2.process_name, "App");

        let sess = Arc::new(CachedCaptureSession {
            id: "s1".into(),
            mode: "region".into(),
            virtual_x: 0,
            virtual_y: 0,
            width: 1920,
            height: 1080,
            rgba: Arc::new(vec![18u8; 1920 * 1080 * 4]),
            bmp_bytes: Arc::new(Vec::new()),
            monitors: Vec::new(),
            windows,
        });

        let mut ov = OverlayState::new(sess, Size::new(1920.0, 1080.0));
        ov.selection_view = Rectangle::new(Point::new(100.0, 80.0), Size::new(400.0, 300.0));
        ov.has_selection = true;
        ov.active_annotate_tool = Some(AnnotationTool::StepBadge);
        ov.update(OverlayMsg::PointerPressed(
            Point::new(150.0, 120.0),
            Size::new(1920.0, 1080.0),
        ));

        let commit = ov.build_commit("copy");
        assert_eq!(commit.x, 100);
        assert_eq!(commit.y, 80);
        assert_eq!(commit.width, 400);
        assert_eq!(commit.height, 300);
        assert_eq!(commit.annotations.len(), 1);
        assert_eq!(commit.annotations[0].start, (50.0, 40.0));
    }
}
