//! Annotation Studio Tab for `mincapture-iced`:
//! Full-featured interactive 2D Vector Annotation Canvas + Beautify Frame Composer +
//! Pure-Rust RGBA8 Export (Save, Copy to Clipboard, Pin to Floating Window, Run OCR).

use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Stroke};
use iced::widget::{
    button, column, container, image as iced_image, row, slider, text, text_input, Canvas, Space,
};
use iced::{
    Alignment, Color, Element, Event, Length, Padding, Point, Rectangle, Renderer, Size, Theme,
};
use image::RgbaImage;
use mincapture_core::storage::db::CaptureRecord;
use minstudio_ui::bento_tile;
use minstudio_ui::fonts::{DISPLAY_SEMIBOLD, MONO_BOLD, MONO_MEDIUM, UI_MEDIUM, UI_SEMIBOLD};
use minstudio_ui::theme::{
    badge_pill_style, bento_card_style, ghost_btn_style, glass_input_style, glass_slider_style,
    inset_box_style, primary_btn_style, StudioTheme,
};
use minstudio_ui::widgets::{keycap, section_heading, v_divider};

use crate::annotations::{
    draw_annotation_on_frame, rasterize_annotated_image, AnnotationDoc, AnnotationItem,
    AnnotationTool, ANNOTATION_PALETTE,
};

#[derive(Debug, Clone)]
pub enum StudioMsg {
    SelectTool(AnnotationTool),
    SelectColor([u8; 4]),
    SetStrokeWidth(f32),
    TextChanged(String),
    CanvasPress(Point, Size),
    CanvasMove(Point, Size),
    CanvasRelease,
    Undo,
    Redo,
    DeleteSelected,
    ClearAll,
    SetBeautifyPreset(u8),
    SetBeautifyPadding(u32),
    SetBeautifyRadius(u32),
    CycleBeautifyChrome,
    SaveAnnotated,
    CopyAnnotated,
    PinAnnotated,
    RunOcrOnStudio,
}

#[derive(Default)]
pub struct AnnotationStudioState {
    pub record: Option<CaptureRecord>,
    pub base_rgba: Option<RgbaImage>,
    pub bg_handle: Option<iced_image::Handle>,
    pub doc: AnnotationDoc,
    pub dragging: bool,
    pub last_drag_img_pt: Option<(f32, f32)>,
}

impl AnnotationStudioState {
    pub fn load_image(
        &mut self,
        record: CaptureRecord,
        img: RgbaImage,
        initial_items: Vec<AnnotationItem>,
    ) {
        let (w, h) = img.dimensions();
        self.bg_handle = Some(iced_image::Handle::from_rgba(w, h, img.as_raw().clone()));
        self.base_rgba = Some(img);
        self.record = Some(record);
        self.doc = AnnotationDoc::default();
        self.doc.items = initial_items;
        let max_step = self
            .doc
            .items
            .iter()
            .map(|i| i.step_number)
            .max()
            .unwrap_or(0);
        self.doc.next_step = max_step + 1;
        self.dragging = false;
        self.last_drag_img_pt = None;
    }

    pub fn render_final_rgba(&self) -> Option<RgbaImage> {
        let base = self.base_rgba.as_ref()?;
        Some(rasterize_annotated_image(
            base,
            &self.doc.items,
            self.doc.crop_rect,
            Some(&self.doc.beautify),
        ))
    }

    fn fit_rect(&self, bounds: Size) -> Option<(Rectangle, f32)> {
        let base = self.base_rgba.as_ref()?;
        let iw = base.width().max(1) as f32;
        let ih = base.height().max(1) as f32;
        let pad = 16.0;
        let avail_w = (bounds.width - pad * 2.0).max(32.0);
        let avail_h = (bounds.height - pad * 2.0).max(32.0);
        let scale = (avail_w / iw).min(avail_h / ih);
        let w = iw * scale;
        let h = ih * scale;
        Some((
            Rectangle::new(
                Point::new((bounds.width - w) * 0.5, (bounds.height - h) * 0.5),
                Size::new(w, h),
            ),
            scale,
        ))
    }

    pub fn update(&mut self, msg: StudioMsg) {
        match msg {
            StudioMsg::SelectTool(tool) => self.doc.active_tool = tool,
            StudioMsg::SelectColor(col) => self.doc.active_color = col,
            StudioMsg::SetStrokeWidth(sw) => self.doc.stroke_width = sw.clamp(1.5, 16.0),
            StudioMsg::TextChanged(s) => self.doc.pending_text = s,
            StudioMsg::Undo => {
                self.doc.undo();
            }
            StudioMsg::Redo => {
                self.doc.redo();
            }
            StudioMsg::DeleteSelected => {
                self.doc.delete_selected();
            }
            StudioMsg::ClearAll => self.doc.clear_all(),
            StudioMsg::SetBeautifyPreset(p) => self.doc.beautify.preset = p,
            StudioMsg::SetBeautifyPadding(p) => self.doc.beautify.padding = p.clamp(12, 120),
            StudioMsg::SetBeautifyRadius(r) => self.doc.beautify.corner_radius = r.clamp(0, 32),
            StudioMsg::CycleBeautifyChrome => {
                self.doc.beautify.window_chrome = match self.doc.beautify.window_chrome.as_str() {
                    "none" => "macos",
                    "macos" => "win11",
                    _ => "none",
                }
                .to_string();
            }
            StudioMsg::CanvasPress(pt, bounds) => {
                if let Some((fit, scale)) = self.fit_rect(bounds) {
                    let ix = (pt.x - fit.x) / scale.max(0.001);
                    let iy = (pt.y - fit.y) / scale.max(0.001);
                    self.doc.begin_draw(ix, iy);
                    self.dragging = true;
                    self.last_drag_img_pt = Some((ix, iy));
                }
            }
            StudioMsg::CanvasMove(pt, bounds) => {
                if !self.dragging {
                    return;
                }
                if let Some((fit, scale)) = self.fit_rect(bounds) {
                    let ix = (pt.x - fit.x) / scale.max(0.001);
                    let iy = (pt.y - fit.y) / scale.max(0.001);
                    if self.doc.active_tool == AnnotationTool::Select {
                        if let (Some(idx), Some((lx, ly))) =
                            (self.doc.selected_index, self.last_drag_img_pt)
                        {
                            if let Some(item) = self.doc.items.get_mut(idx) {
                                item.translate(ix - lx, iy - ly);
                            }
                        }
                        self.last_drag_img_pt = Some((ix, iy));
                    } else {
                        self.doc.update_draw(ix, iy);
                    }
                }
            }
            StudioMsg::CanvasRelease => {
                self.dragging = false;
                self.last_drag_img_pt = None;
                self.doc.finish_draw();
            }
            _ => {}
        }
    }
}

struct StudioCanvasProgram<'a> {
    state: &'a AnnotationStudioState,
    accent: Color,
}

impl<'a> canvas::Program<StudioMsg> for StudioCanvasProgram<'a> {
    type State = ();

    fn update(
        &self,
        _state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<StudioMsg>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let pos = cursor.position_in(bounds)?;
                Some(
                    canvas::Action::publish(StudioMsg::CanvasPress(pos, bounds.size()))
                        .and_capture(),
                )
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if self.state.dragging {
                    let pos = cursor.position_in(bounds)?;
                    return Some(
                        canvas::Action::publish(StudioMsg::CanvasMove(pos, bounds.size()))
                            .and_capture(),
                    );
                }
                None
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if self.state.dragging {
                    return Some(canvas::Action::publish(StudioMsg::CanvasRelease).and_capture());
                }
                None
            }
            _ => None,
        }
    }

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.state.doc.active_tool == AnnotationTool::Select {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::Crosshair
        }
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
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), Color::from_rgb8(8, 12, 22));

        if let (Some(handle), Some((fit, scale))) =
            (self.state.bg_handle.as_ref(), self.state.fit_rect(bounds.size()))
        {
            frame.draw_image(fit, canvas::Image::new(handle.clone()));

            for (i, item) in self.state.doc.items.iter().enumerate() {
                let sel = self.state.doc.selected_index == Some(i);
                draw_annotation_on_frame(&mut frame, item, fit.position(), scale, scale, sel);
            }
            if let Some(ref active) = self.state.doc.active_item {
                draw_annotation_on_frame(&mut frame, active, fit.position(), scale, scale, false);
            }
            if let Some((cx, cy, cw, ch)) = self.state.doc.crop_rect {
                frame.stroke_rectangle(
                    Point::new(fit.x + cx * scale, fit.y + cy * scale),
                    Size::new(cw * scale, ch * scale),
                    Stroke::default()
                        .with_color(Color::from_rgb8(250, 204, 21))
                        .with_width(2.0),
                );
            }
            frame.stroke_rectangle(
                fit.position(),
                fit.size(),
                Stroke::default()
                    .with_color(Color::from_rgba(self.accent.r, self.accent.g, self.accent.b, 0.35))
                    .with_width(1.2),
            );
        }

        vec![frame.into_geometry()]
    }
}

pub fn view_annotation_studio<'a>(
    state: &'a AnnotationStudioState,
    t: StudioTheme,
    is_vi: bool,
) -> Element<'a, StudioMsg> {
    if state.base_rgba.is_none() {
        return container(
            bento_tile(
                t,
                22,
                column![
                    row![
                        container(
                            text("VECTOR STUDIO")
                                .font(MONO_BOLD)
                                .size(10.0)
                                .color(t.accent_text),
                        )
                        .padding(Padding::from([3, 9]))
                        .style(badge_pill_style(t.accent_soft, t.accent_border, t.accent_text)),
                        Space::new().width(8),
                        text(if is_vi {
                            "Chú thích Vector 2D & Beautify Frame"
                        } else {
                            "2D Vector Annotation & Beautify Frame"
                        })
                        .font(DISPLAY_SEMIBOLD)
                        .size(16.0)
                        .color(t.text_primary),
                    ]
                    .align_y(Alignment::Center),
                    text(if is_vi {
                        "Chưa có ảnh nào được mở trong Studio. Hãy chụp chọn vùng, chụp cửa sổ hoặc mở ảnh bất kỳ từ Bộ sưu tập Bento / Thư viện FTS5."
                    } else {
                        "No image loaded in Studio yet. Capture a region/window or open any screenshot from the Bento Gallery or FTS5 Library."
                    })
                    .size(13.0)
                    .color(t.text_secondary),
                    row![
                        keycap(t, "Ctrl+Z Undo"),
                        keycap(t, "Ctrl+Y Redo"),
                        keycap(t, "13 Vector Tools"),
                        keycap(t, "RGBA8 Export"),
                    ]
                    .spacing(6),
                ]
                .spacing(12)
                .width(Length::Fill),
            ),
        )
        .width(Length::Fill)
        .into();
    }

    let doc_meta = match (&state.record, &state.base_rgba) {
        (Some(rec), Some(img)) => format!(
            "{} · {}×{} · {} items",
            rec.title,
            img.width(),
            img.height(),
            state.doc.items.len()
        ),
        (_, Some(img)) => format!(
            "{}×{} · {} items",
            img.width(),
            img.height(),
            state.doc.items.len()
        ),
        _ => String::new(),
    };

    let tools = [
        AnnotationTool::Select,
        AnnotationTool::Arrow,
        AnnotationTool::Rectangle,
        AnnotationTool::Ellipse,
        AnnotationTool::Line,
        AnnotationTool::Freehand,
        AnnotationTool::Highlight,
        AnnotationTool::StepBadge,
        AnnotationTool::Text,
        AnnotationTool::Blur,
        AnnotationTool::Pixelate,
        AnnotationTool::Redact,
        AnnotationTool::Crop,
    ];

    let mut tool_row = row![].spacing(4).align_y(Alignment::Center);
    for tool in tools {
        let active = state.doc.active_tool == tool;
        tool_row = tool_row.push(
            button(
                text(format!("{} {}", tool.icon(), tool.label(is_vi)))
                    .font(UI_MEDIUM)
                    .size(11.0),
            )
            .padding(Padding::from([6, 8]))
            .style(ghost_btn_style(t, active, 9.0))
            .on_press(StudioMsg::SelectTool(tool)),
        );
    }

    let mut palette_row = row![].spacing(5).align_y(Alignment::Center);
    for &(r, g, b, _name) in ANNOTATION_PALETTE {
        let rgba = [r, g, b, 255];
        let active = state.doc.active_color == rgba;
        palette_row = palette_row.push(
            button(text("●").size(14.0).color(Color::from_rgb8(r, g, b)))
                .padding(Padding::from([3, 6]))
                .style(ghost_btn_style(t, active, 999.0))
                .on_press(StudioMsg::SelectColor(rgba)),
        );
    }

    let header_bar = row![
        container(
            text("ANNOTATION STUDIO")
                .font(MONO_BOLD)
                .size(10.0)
                .color(t.accent_text),
        )
        .padding(Padding::from([3, 8]))
        .style(badge_pill_style(t.accent_soft, t.accent_border, t.accent_text)),
        text(doc_meta)
            .font(MONO_MEDIUM)
            .size(11.0)
            .color(t.text_secondary),
        Space::new().width(Length::Fill),
        button(text("↶ Undo").font(UI_MEDIUM).size(11.0))
            .padding(Padding::from([5, 9]))
            .style(ghost_btn_style(t, state.doc.can_undo(), 9.0))
            .on_press(StudioMsg::Undo),
        button(text("↷ Redo").font(UI_MEDIUM).size(11.0))
            .padding(Padding::from([5, 9]))
            .style(ghost_btn_style(t, state.doc.can_redo(), 9.0))
            .on_press(StudioMsg::Redo),
        button(text(if is_vi { "Xóa chọn" } else { "Delete" }).size(11.0))
            .padding(Padding::from([5, 9]))
            .style(ghost_btn_style(t, state.doc.selected_index.is_some(), 9.0))
            .on_press(StudioMsg::DeleteSelected),
        button(text(if is_vi { "Xóa hết" } else { "Clear" }).size(11.0))
            .padding(Padding::from([5, 9]))
            .style(ghost_btn_style(t, false, 9.0))
            .on_press(StudioMsg::ClearAll),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let controls_row = row![
        palette_row,
        v_divider(t, 20.0),
        text(format!("{:.0}px", state.doc.stroke_width))
            .font(MONO_MEDIUM)
            .size(11.0)
            .color(t.accent_text),
        container(
            slider(1.5..=14.0, state.doc.stroke_width, StudioMsg::SetStrokeWidth)
                .step(0.5_f32)
                .style(glass_slider_style(t)),
        )
        .width(Length::Fixed(96.0)),
        v_divider(t, 20.0),
        text_input(
            if is_vi { "Nội dung chữ..." } else { "Text label..." },
            &state.doc.pending_text,
        )
        .on_input(StudioMsg::TextChanged)
        .padding(Padding::from([5, 10]))
        .width(Length::Fixed(200.0))
        .style(glass_input_style(t)),
        Space::new().width(Length::Fill),
        keycap(t, "Ctrl+Z"),
        keycap(t, "Ctrl+Y"),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let toolbar = container(column![header_bar, tool_row, controls_row].spacing(9))
        .width(Length::Fill)
        .padding(14)
        .style(bento_card_style(t));

    let canvas_card = container(
        container(
            Canvas::new(StudioCanvasProgram {
                state,
                accent: t.accent_from,
            })
            .width(Length::Fill)
            .height(Length::Fixed(410.0)),
        )
        .width(Length::Fill)
        .padding(4)
        .style(inset_box_style(t)),
    )
    .width(Length::Fill)
    .padding(10)
    .style(bento_card_style(t));

    // Modular Spatial Bento Bottom Deck: Beautify Frame Bento Card + Instant Export Bento Card
    let mut presets_row = row![].spacing(5).align_y(Alignment::Center);
    for (idx, lbl) in [
        (0u8, "None"),
        (1, "Laser"),
        (2, "Obsidian"),
        (3, "Coral"),
        (4, "Emerald"),
        (5, "Slate"),
        (6, "Pearl"),
    ] {
        presets_row = presets_row.push(
            button(text(lbl).font(UI_MEDIUM).size(10.5))
                .padding(Padding::from([5, 9]))
                .style(ghost_btn_style(t, state.doc.beautify.preset == idx, 9.0))
                .on_press(StudioMsg::SetBeautifyPreset(idx)),
        );
    }

    let beautify_bento = container(
        column![
            row![
                section_heading(
                    t,
                    if is_vi {
                        "KHUNG BEAUTIFY & BO GÓC"
                    } else {
                        "BEAUTIFY FRAME COMPOSER"
                    },
                ),
                Space::new().width(Length::Fill),
                button(
                    text(format!("Chrome: {}", state.doc.beautify.window_chrome))
                        .font(MONO_MEDIUM)
                        .size(10.5),
                )
                .padding(Padding::from([4, 9]))
                .style(ghost_btn_style(
                    t,
                    state.doc.beautify.window_chrome != "none",
                    999.0,
                ))
                .on_press(StudioMsg::CycleBeautifyChrome),
            ]
            .align_y(Alignment::Center),
            presets_row,
            row![
                text(format!("Pad {}px", state.doc.beautify.padding))
                    .font(MONO_MEDIUM)
                    .size(10.5)
                    .color(t.text_secondary),
                container(
                    slider(
                        16.0..=96.0,
                        state.doc.beautify.padding as f32,
                        |v| StudioMsg::SetBeautifyPadding(v.round() as u32),
                    )
                    .step(4.0_f32)
                    .style(glass_slider_style(t)),
                )
                .width(Length::Fill),
                Space::new().width(10),
                text(format!("Radius {}px", state.doc.beautify.corner_radius))
                    .font(MONO_MEDIUM)
                    .size(10.5)
                    .color(t.text_secondary),
                container(
                    slider(
                        0.0..=28.0,
                        state.doc.beautify.corner_radius as f32,
                        |v| StudioMsg::SetBeautifyRadius(v.round() as u32),
                    )
                    .step(2.0_f32)
                    .style(glass_slider_style(t)),
                )
                .width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(10),
    )
    .width(Length::FillPortion(6))
    .padding(14)
    .style(bento_card_style(t));

    let export_bento = container(
        column![
            section_heading(
                t,
                if is_vi {
                    "XUẤT NHANH & GHIM NỔI"
                } else {
                    "INSTANT EXPORT & ACTIONS"
                },
            ),
            row![
                button(
                    container(
                        text(if is_vi { "Lưu RGBA8" } else { "Save Annotated" })
                            .font(UI_SEMIBOLD)
                            .size(12.0),
                    )
                    .width(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Center),
                )
                .width(Length::Fill)
                .padding(Padding::from([8, 12]))
                .style(primary_btn_style(t))
                .on_press(StudioMsg::SaveAnnotated),
                button(
                    container(
                        text(if is_vi { "Chép ảnh" } else { "Copy Image" })
                            .font(UI_SEMIBOLD)
                            .size(12.0),
                    )
                    .width(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Center),
                )
                .width(Length::Fill)
                .padding(Padding::from([8, 12]))
                .style(ghost_btn_style(t, true, 10.0))
                .on_press(StudioMsg::CopyAnnotated),
            ]
            .spacing(8),
            row![
                button(
                    container(
                        text(if is_vi { "📌 Ghim nổi" } else { "📌 Pin Screen" })
                            .font(UI_SEMIBOLD)
                            .size(11.5),
                    )
                    .width(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Center),
                )
                .width(Length::Fill)
                .padding(Padding::from([7, 10]))
                .style(ghost_btn_style(t, false, 10.0))
                .on_press(StudioMsg::PinAnnotated),
                button(
                    container(text("OCR PP-OCRv5").font(MONO_BOLD).size(11.0))
                        .width(Length::Fill)
                        .align_x(iced::alignment::Horizontal::Center),
                )
                .width(Length::Fill)
                .padding(Padding::from([7, 10]))
                .style(ghost_btn_style(t, false, 10.0))
                .on_press(StudioMsg::RunOcrOnStudio),
            ]
            .spacing(8),
        ]
        .spacing(10),
    )
    .width(Length::FillPortion(4))
    .padding(14)
    .style(bento_card_style(t));

    let bottom_bento = row![beautify_bento, export_bento]
        .spacing(12)
        .align_y(Alignment::Start);

    column![toolbar, canvas_card, bottom_bento]
        .spacing(12)
        .into()
}
