//! Secondary Floating Windows for `mincapture-iced` multi-window `iced::daemon`:
//! 1. `PinWindowState` — Always-on-top frameless pinned screenshot (drag, scroll resize,
//!    Ctrl+scroll opacity 25%..100%, 1-click offline PP-OCRv5, Copy Image, Close).
//! 2. `RecorderHudState` — Always-on-top floating Quick Recorder control bar (`WDA_EXCLUDEFROMCAPTURE`)
//!    with live elapsed timer, Pause/Resume, Stop, Mic/System mute, and Input HUD toggle.
//! 3. `InputHudState` — Full-virtual-desktop transparent click-through overlay rendering expanding
//!    mouse click ripples and fading keystroke shortcut pills from `InputHookController`.

use std::time::Instant;

use iced::alignment;
use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke, Text as CanvasText};
use iced::widget::{button, container, image as iced_image, mouse_area, row, stack, text, Canvas, Space};
use iced::{
    Alignment, Background, Border, Color, Element, Event, Length, Padding, Point, Rectangle,
    Renderer, Shadow, Size, Theme, Vector,
};
use mincapture_core::recorder::pipeline::RecordingStatePayload;
use mincapture_core::storage::db::CaptureRecord;
use minstudio_ui::fonts::{MONO_BOLD, MONO_MEDIUM, UI_SEMIBOLD};
use minstudio_ui::theme::{badge_pill_style, ghost_btn_style, glass_elevated_style, StudioTheme};

// ============================================================================
// 1. Floating Always-On-Top PinWindow
// ============================================================================

#[derive(Debug, Clone)]
pub enum PinMsg {
    Drag,
    ZoomDelta(f32),
    OpacityDelta(f32),
    RunOcr,
    CopyImage,
    Close,
}

#[derive(Debug, Clone)]
pub struct PinWindowState {
    pub record: CaptureRecord,
    pub image_handle: iced_image::Handle,
    pub aspect: f32,
    pub logical_size: Size,
    pub opacity: f32,
    pub ocr_busy: bool,
    pub status_badge: Option<(String, Instant)>,
}

impl PinWindowState {
    pub fn new(record: CaptureRecord, img: &image::RgbaImage) -> Self {
        let (w, h) = img.dimensions();
        let aspect = (w.max(1) as f32 / h.max(1) as f32).max(0.2);
        let init_w = (w as f32).clamp(200.0, 740.0);
        let mut init_h = init_w / aspect;
        let mut final_w = init_w;
        if init_h > 560.0 {
            init_h = 560.0;
            final_w = (init_h * aspect).max(160.0);
        }
        let handle = iced_image::Handle::from_rgba(w, h, img.as_raw().clone());
        Self {
            record,
            image_handle: handle,
            aspect,
            logical_size: Size::new(final_w.max(160.0), init_h.max(110.0)),
            opacity: 1.0,
            ocr_busy: false,
            status_badge: None,
        }
    }

    pub fn set_badge(&mut self, msg: impl Into<String>) {
        self.status_badge = Some((msg.into(), Instant::now()));
    }

    pub fn adjust_zoom(&mut self, delta_y: f32) -> Size {
        let factor = if delta_y > 0.0 { 1.08 } else { 0.92 };
        let mut new_w = (self.logical_size.width * factor).clamp(150.0, 1400.0);
        let mut new_h = new_w / self.aspect;
        if new_h < 100.0 {
            new_h = 100.0;
            new_w = new_h * self.aspect;
        }
        if new_h > 960.0 {
            new_h = 960.0;
            new_w = new_h * self.aspect;
        }
        self.logical_size = Size::new(new_w.round(), new_h.round());
        self.logical_size
    }

    pub fn adjust_opacity(&mut self, delta: f32) -> f32 {
        self.opacity = (self.opacity + delta).clamp(0.25, 1.0);
        self.set_badge(format!("{}%", (self.opacity * 100.0).round() as i32));
        self.opacity
    }
}

pub fn view_pin_window<'a>(
    pin: &'a PinWindowState,
    t: StudioTheme,
    is_vi: bool,
    ctrl_held: bool,
) -> Element<'a, PinMsg> {
    let img = iced_image(pin.image_handle.clone())
        .width(Length::Fill)
        .height(Length::Fill);

    let drag_surface = mouse_area(img)
        .on_press(PinMsg::Drag)
        .on_scroll(move |delta| {
            let dy = match delta {
                mouse::ScrollDelta::Lines { y, .. } => y,
                mouse::ScrollDelta::Pixels { y, .. } => y / 40.0,
            };
            if ctrl_held {
                PinMsg::OpacityDelta(if dy > 0.0 { 0.08 } else { -0.08 })
            } else {
                PinMsg::ZoomDelta(dy)
            }
        });

    let toolbar = container(
        row![
            button(
                text(if pin.ocr_busy {
                    "OCR..."
                } else {
                    "OCR"
                })
                .font(MONO_BOLD)
                .size(10.5),
            )
            .padding(Padding::from([4, 8]))
            .style(ghost_btn_style(t, pin.ocr_busy, 7.0))
            .on_press(PinMsg::RunOcr),
            button(
                text(if is_vi { "Chép" } else { "Copy" })
                    .font(UI_SEMIBOLD)
                    .size(10.5),
            )
            .padding(Padding::from([4, 8]))
            .style(ghost_btn_style(t, false, 7.0))
            .on_press(PinMsg::CopyImage),
            button(text("−").font(MONO_BOLD).size(11.0))
                .padding(Padding::from([3, 7]))
                .style(ghost_btn_style(t, false, 7.0))
                .on_press(PinMsg::OpacityDelta(-0.12)),
            text(format!("{}%", (pin.opacity * 100.0).round() as i32))
                .font(MONO_MEDIUM)
                .size(10.0)
                .color(t.accent_text),
            button(text("+").font(MONO_BOLD).size(11.0))
                .padding(Padding::from([3, 7]))
                .style(ghost_btn_style(t, false, 7.0))
                .on_press(PinMsg::OpacityDelta(0.12)),
            button(text("✕").font(UI_SEMIBOLD).size(10.5))
                .padding(Padding::from([4, 8]))
                .style(ghost_btn_style(t, false, 7.0))
                .on_press(PinMsg::Close),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([4, 7]))
    .style(glass_elevated_style(t));

    let mut layers: Vec<Element<'a, PinMsg>> = vec![
        drag_surface.into(),
        container(toolbar)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::Start)
            .padding(6)
            .into(),
    ];

    if let Some((ref badge, at)) = pin.status_badge {
        if at.elapsed().as_secs_f32() < 2.6 {
            layers.push(
                container(
                    container(
                        text(badge)
                            .font(MONO_MEDIUM)
                            .size(11.0)
                            .color(Color::WHITE),
                    )
                    .padding(Padding::from([5, 10]))
                    .style(badge_pill_style(
                        Color::from_rgba8(10, 15, 28, 0.88),
                        t.accent_border,
                        Color::WHITE,
                    )),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::End)
                .padding(10)
                .into(),
            );
        }
    }

    container(stack(layers).width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(Color::from_rgb8(8, 12, 22))),
            border: Border {
                color: t.accent_from,
                width: 1.5,
                radius: 10.0.into(),
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.55),
                offset: Vector::new(0.0, 6.0),
                blur_radius: 18.0,
            },
            ..Default::default()
        })
        .into()
}

// ============================================================================
// 2. Floating Recorder HUD Pill Window (Always-On-Top, Exclude From Capture)
// ============================================================================

#[derive(Debug, Clone)]
pub enum RecorderHudMsg {
    Drag,
    TogglePause,
    ToggleMicMute,
    ToggleSystemMute,
    ToggleInputHud,
    Stop,
}

pub fn format_elapsed_mmss(ms: u64) -> String {
    let total_secs = ms / 1000;
    let hrs = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hrs > 0 {
        format!("{hrs:02}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

pub fn view_recorder_hud<'a>(
    rec_state: &'a RecordingStatePayload,
    input_hud_active: bool,
    t: StudioTheme,
    is_vi: bool,
) -> Element<'a, RecorderHudMsg> {
    let paused = rec_state.status == "paused";
    let dot_col = if paused {
        Color::from_rgb8(245, 158, 11)
    } else {
        Color::from_rgb8(239, 68, 68)
    };

    let drag_handle = mouse_area(
        row![
            text("●").size(14.0).color(dot_col),
            text(format_elapsed_mmss(rec_state.elapsed_ms))
                .font(MONO_BOLD)
                .size(14.0)
                .color(Color::WHITE),
            text(format!("{}fps", rec_state.fps))
                .font(MONO_MEDIUM)
                .size(10.5)
                .color(t.accent_text),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .on_press(RecorderHudMsg::Drag);

    let bar = container(
        row![
            drag_handle,
            Space::new().width(6),
            button(
                text(if paused {
                    if is_vi { "▶ Tiếp" } else { "▶ Resume" }
                } else if is_vi {
                    "⏸ Dừng tạm"
                } else {
                    "⏸ Pause"
                })
                .font(UI_SEMIBOLD)
                .size(11.0),
            )
            .padding(Padding::from([5, 9]))
            .style(ghost_btn_style(t, paused, 8.0))
            .on_press(RecorderHudMsg::TogglePause),
            button(
                text(if rec_state.mic_muted { "Mic OFF" } else { "Mic ON" })
                    .font(MONO_MEDIUM)
                    .size(10.5),
            )
            .padding(Padding::from([5, 8]))
            .style(ghost_btn_style(t, !rec_state.mic_muted, 8.0))
            .on_press(RecorderHudMsg::ToggleMicMute),
            button(
                text(if rec_state.system_muted { "Sys OFF" } else { "Sys ON" })
                    .font(MONO_MEDIUM)
                    .size(10.5),
            )
            .padding(Padding::from([5, 8]))
            .style(ghost_btn_style(t, !rec_state.system_muted, 8.0))
            .on_press(RecorderHudMsg::ToggleSystemMute),
            button(
                text(if input_hud_active { "HUD ON" } else { "HUD" })
                    .font(MONO_MEDIUM)
                    .size(10.5),
            )
            .padding(Padding::from([5, 8]))
            .style(ghost_btn_style(t, input_hud_active, 8.0))
            .on_press(RecorderHudMsg::ToggleInputHud),
            button(
                text(if is_vi { "■ Dừng" } else { "■ Stop" })
                    .font(UI_SEMIBOLD)
                    .size(11.5)
                    .color(Color::WHITE),
            )
            .padding(Padding::from([5, 12]))
            .style(move |_, _| button::Style {
                background: Some(Background::Color(Color::from_rgb8(220, 38, 38))),
                text_color: Color::WHITE,
                border: Border {
                    color: Color::from_rgb8(248, 113, 113),
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            })
            .on_press(RecorderHudMsg::Stop),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .padding(Padding::from([6, 12]))
    .style(move |_| container::Style {
        background: Some(Background::Color(Color::from_rgba8(10, 15, 28, 0.94))),
        border: Border {
            color: t.accent_border,
            width: 1.4,
            radius: 14.0.into(),
        },
        ..Default::default()
    });

    bar.into()
}

// ============================================================================
// 3. Full-Desktop Click-Through Input HUD Window (Click Ripples + Keystroke Pills)
// ============================================================================

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputEventPayload {
    pub kind: String, // "click" | "key"
    pub label: String,
    pub accent: String,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub virtual_x: i32,
    pub virtual_y: i32,
    pub virtual_width: i32,
    pub virtual_height: i32,
}

#[derive(Debug, Clone)]
pub struct ClickRipple {
    pub norm_x: f32,
    pub norm_y: f32,
    pub color: Color,
    pub created: Instant,
}

#[derive(Debug, Clone)]
pub struct KeyPill {
    pub label: String,
    pub created: Instant,
}

#[derive(Debug, Default)]
pub struct InputHudState {
    pub ripples: Vec<ClickRipple>,
    pub keys: Vec<KeyPill>,
}

impl InputHudState {
    pub fn push_event(&mut self, ev: InputEventPayload) {
        let now = Instant::now();
        if ev.kind == "click" {
            if let (Some(px), Some(py)) = (ev.x, ev.y) {
                let vw = ev.virtual_width.max(1) as f32;
                let vh = ev.virtual_height.max(1) as f32;
                let norm_x = ((px - ev.virtual_x) as f32 / vw).clamp(0.0, 1.0);
                let norm_y = ((py - ev.virtual_y) as f32 / vh).clamp(0.0, 1.0);
                let color = match ev.accent.as_str() {
                    "titanium" => Color::from_rgb8(226, 194, 133),
                    "violet" => Color::from_rgb8(139, 92, 246),
                    _ => Color::from_rgb8(34, 211, 238), // Laser Cyan
                };
                self.ripples.push(ClickRipple {
                    norm_x,
                    norm_y,
                    color,
                    created: now,
                });
                if self.ripples.len() > 24 {
                    self.ripples.remove(0);
                }
            }
        } else if ev.kind == "key" && !ev.label.trim().is_empty() {
            self.keys.push(KeyPill {
                label: ev.label,
                created: now,
            });
            while self.keys.len() > 4 {
                self.keys.remove(0);
            }
        }
    }

    pub fn prune(&mut self) {
        self.ripples.retain(|r| r.created.elapsed().as_millis() <= 540);
        self.keys.retain(|k| k.created.elapsed().as_millis() <= 1750);
    }

    pub fn is_animating(&self) -> bool {
        !self.ripples.is_empty() || !self.keys.is_empty()
    }
}

struct InputHudCanvas<'a> {
    state: &'a InputHudState,
}

impl<'a, Message> canvas::Program<Message> for InputHudCanvas<'a> {
    type State = ();

    fn update(
        &self,
        _state: &mut Self::State,
        _event: &Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        None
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

        // 1. Expanding translucent click ripples
        for r in &self.state.ripples {
            let t = (r.created.elapsed().as_secs_f32() / 0.52).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - t).powi(3);
            let radius = 8.0 + ease * 36.0;
            let alpha = (1.0 - t).clamp(0.0, 1.0);

            let center = Point::new(r.norm_x * bounds.width, r.norm_y * bounds.height);
            let circle = Path::circle(center, radius);
            frame.fill(
                &circle,
                Color::from_rgba(r.color.r, r.color.g, r.color.b, alpha * 0.25),
            );
            frame.stroke(
                &circle,
                Stroke::default()
                    .with_color(Color::from_rgba(r.color.r, r.color.g, r.color.b, alpha * 0.90))
                    .with_width(2.5),
            );
        }

        // 2. Bottom-center fading keystroke pill queue
        if !self.state.keys.is_empty() && bounds.width > 120.0 && bounds.height > 120.0 {
            let mut widths = Vec::with_capacity(self.state.keys.len());
            let mut total_w = 0.0_f32;
            for k in &self.state.keys {
                let pw = (k.label.chars().count() as f32 * 9.5 + 26.0).max(46.0);
                widths.push(pw);
                total_w += pw + 8.0;
            }
            total_w -= 8.0;

            let mut x = ((bounds.width - total_w) * 0.5).max(16.0);
            let y = (bounds.height - 96.0).max(20.0);

            for (k, pw) in self.state.keys.iter().zip(widths) {
                let age_ms = k.created.elapsed().as_secs_f32() * 1000.0;
                let alpha = if age_ms > 1250.0 {
                    (1.0 - (age_ms - 1250.0) / 480.0).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let pill = Path::rounded_rectangle(
                    Point::new(x, y),
                    Size::new(pw, 38.0),
                    11.0.into(),
                );
                frame.fill(&pill, Color::from_rgba8(12, 22, 42, alpha * 0.88));
                frame.stroke(
                    &pill,
                    Stroke::default()
                        .with_color(Color::from_rgba8(34, 211, 238, alpha * 0.72))
                        .with_width(1.3),
                );
                frame.fill_text(CanvasText {
                    content: k.label.clone(),
                    position: Point::new(x + pw * 0.5, y + 19.0),
                    color: Color::from_rgba(1.0, 1.0, 1.0, alpha),
                    size: iced::Pixels(15.0),
                    font: MONO_BOLD,
                    align_x: alignment::Horizontal::Center.into(),
                    align_y: alignment::Vertical::Center,
                    ..CanvasText::default()
                });
                x += pw + 8.0;
            }
        }

        vec![frame.into_geometry()]
    }
}

pub fn view_input_hud<'a, Message: 'a>(state: &'a InputHudState) -> Element<'a, Message> {
    Canvas::new(InputHudCanvas { state })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
