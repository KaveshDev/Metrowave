use std::f32::consts::TAU;

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Path, Stroke};
use iced::widget::{Row, Space, container, image, mouse_area, row, stack, text};
use iced::{
    Alignment, Background, Border, Color, Element, Length, Padding, Point, Radians, Rectangle,
    Renderer, Size, Theme,
};
use metrolist_media::{EqualizerProfile, evaluate_eq_response_db};
use metrolist_settings::SliderStyle;

use crate::icons::{Icon, render_icon};
use crate::state::Message;
use crate::theme::{MetroColors, mix_color};

pub fn format_duration_ms(ms: i64) -> String {
    let total_secs = (ms.max(0)) / 1000;
    format_duration_secs(total_secs)
}

/// Truncates a single-line UI label safely on Unicode scalar boundaries with `"..."`.
pub fn ellipsize(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        let trimmed: String = prefix
            .chars()
            .take(max_chars.saturating_sub(3).max(1))
            .collect();
        format!("{}...", trimmed.trim_end())
    } else {
        prefix
    }
}

pub fn format_duration_secs(secs: i64) -> String {
    let secs = secs.max(0);
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn cover_art_widget<'a, Message: 'a>(
    handle: Option<image::Handle>,
    size: f32,
    radius: f32,
    fallback_label: &str,
    colors: &MetroColors,
) -> Element<'a, Message> {
    if let Some(h) = handle {
        image(h)
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .content_fit(iced::ContentFit::Cover)
            .border_radius(radius)
            .into()
    } else {
        let initial: String = fallback_label
            .trim()
            .chars()
            .take(1)
            .collect::<String>()
            .to_uppercase();
        let bg = colors.primary_container;
        let fg = colors.on_primary_container;
        container(
            text(if initial.is_empty() {
                "M".into()
            } else {
                initial
            })
            .size((size * 0.38).clamp(12.0, 44.0))
            .color(fg),
        )
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius.into(),
            },
            ..Default::default()
        })
        .into()
    }
}

#[derive(Debug, Clone)]
pub struct SeekSliderWidget<M> {
    pub progress: f32,
    pub style: SliderStyle,
    pub thickness: f32,
    pub phase_radians: f32,
    pub wave_amplitude: f32,
    pub active_color: Color,
    pub track_color: Color,
    pub on_seek: fn(f32) -> M,
}

#[derive(Default)]
pub struct SeekSliderState {
    pub dragging: bool,
    pub hover: bool,
    pub preview_fraction: Option<f32>,
}

impl<M: Clone> canvas::Program<M> for SeekSliderWidget<M> {
    type State = SeekSliderState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        let width = bounds.width.max(1.0);
        let frac_at = |p: Point| ((p.x - bounds.x) / width).clamp(0.0, 1.0);

        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(p) = cursor.position_in(bounds) {
                    state.dragging = true;
                    let f = frac_at(p);
                    state.preview_fraction = Some(f);
                    return Some(canvas::Action::publish((self.on_seek)(f)).and_capture());
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                state.hover = cursor.is_over(bounds);
                if state.dragging
                    && let Some(p) = cursor.position()
                {
                    let f = frac_at(p);
                    state.preview_fraction = Some(f);
                    return Some(canvas::Action::publish((self.on_seek)(f)).and_capture());
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.dragging =>
            {
                state.dragging = false;
                let f = cursor
                    .position()
                    .map(frac_at)
                    .or(state.preview_fraction)
                    .unwrap_or(self.progress);
                state.preview_fraction = None;
                return Some(canvas::Action::publish((self.on_seek)(f)).and_capture());
            }
            _ => {}
        }
        None
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let frac = state
            .preview_fraction
            .unwrap_or(self.progress)
            .clamp(0.0, 1.0);
        let mid_y = bounds.height * 0.5;
        let pad_x = 8.0f32;
        let usable_w = (bounds.width - pad_x * 2.0).max(4.0);
        let split_x = pad_x + usable_w * frac;
        let thick = self.thickness.clamp(2.5, 7.0);
        let thumb_gap = if self.style == SliderStyle::SLIM {
            0.0
        } else {
            4.5
        };

        // Inactive right track (separated cleanly around vertical capsule thumb)
        let right_start = (split_x + thumb_gap).min(pad_x + usable_w);
        if right_start < pad_x + usable_w {
            let inactive = Path::line(
                Point::new(right_start, mid_y),
                Point::new(pad_x + usable_w, mid_y),
            );
            frame.stroke(
                &inactive,
                Stroke::default()
                    .with_width((thick * 0.85).max(2.5))
                    .with_color(self.track_color)
                    .with_line_cap(canvas::LineCap::Round),
            );
        }

        let eff_amp = if matches!(
            self.style,
            SliderStyle::WAVY | SliderStyle::LINEAR_WAVY | SliderStyle::SQUIGGLY
        ) {
            self.wave_amplitude.clamp(0.0, 1.0)
        } else {
            0.0
        };

        let left_end = (split_x - thumb_gap).max(pad_x);
        if left_end > pad_x + 1.0 {
            if eff_amp > 0.02 && left_end > pad_x + 6.0 {
                let max_amp = match self.style {
                    SliderStyle::SQUIGGLY => (thick * 0.85).clamp(2.5, 4.8),
                    SliderStyle::WAVY | SliderStyle::LINEAR_WAVY => (thick * 0.65).clamp(2.0, 3.8),
                    _ => 0.0,
                } * eff_amp;
                let wavelength: f32 = if self.style == SliderStyle::SQUIGGLY {
                    20.0
                } else {
                    26.0
                };
                // Smooth cubic Bezier spline segments approximating cosine wave cleanly (matches SquigglyProgress.kt)
                let seg_w = (wavelength * 0.5).max(8.0);
                let mut builder = canvas::path::Builder::new();
                let eval_y = |x: f32| -> f32 {
                    let t = ((x - pad_x) / (left_end - pad_x)).clamp(0.0, 1.0);
                    let edge_taper = (t * 8.0).min(1.0) * ((1.0 - t) * 7.0).min(1.0);
                    let arg = (x / wavelength) * TAU - self.phase_radians;
                    mid_y + arg.sin() * max_amp * edge_taper
                };
                let mut x0 = pad_x;
                let mut y0 = eval_y(x0);
                builder.move_to(Point::new(x0, y0));
                while x0 < left_end - 0.5 {
                    let x1 = (x0 + seg_w).min(left_end);
                    let dx = x1 - x0;
                    let y1 = eval_y(x1);
                    let d_arg = TAU / wavelength;
                    let slope0 =
                        ((x0 / wavelength) * TAU - self.phase_radians).cos() * d_arg * max_amp;
                    let slope1 =
                        ((x1 / wavelength) * TAU - self.phase_radians).cos() * d_arg * max_amp;
                    let c1 = Point::new(x0 + dx / 3.0, y0 + slope0 * dx / 3.0);
                    let c2 = Point::new(x1 - dx / 3.0, y1 - slope1 * dx / 3.0);
                    builder.bezier_curve_to(c1, c2, Point::new(x1, y1));
                    x0 = x1;
                    y0 = y1;
                }
                frame.stroke(
                    &builder.build(),
                    Stroke::default()
                        .with_width(thick)
                        .with_color(self.active_color)
                        .with_line_cap(canvas::LineCap::Round),
                );
            } else {
                let active = Path::line(Point::new(pad_x, mid_y), Point::new(left_end, mid_y));
                frame.stroke(
                    &active,
                    Stroke::default()
                        .with_width(thick)
                        .with_color(self.active_color)
                        .with_line_cap(canvas::LineCap::Round),
                );
            }
        }

        // Material 3 Expressive vertical capsule thumb (thickens slightly on hover/drag)
        if self.style != SliderStyle::SLIM {
            let thumb_w = if state.dragging || state.hover {
                5.0
            } else {
                3.8
            };
            let thumb_h = if state.dragging || state.hover {
                17.0
            } else {
                14.0
            };
            let thumb = Path::rounded_rectangle(
                Point::new(split_x - thumb_w * 0.5, mid_y - thumb_h * 0.5),
                Size::new(thumb_w, thumb_h),
                (thumb_w * 0.5).into(),
            );
            frame.fill(&thumb, self.active_color);
        }

        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.dragging {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

pub fn seek_slider<'a, M: Clone + 'a>(widget: SeekSliderWidget<M>) -> Element<'a, M> {
    Canvas::new(widget)
        .width(Length::Fill)
        .height(Length::Fixed(24.0))
        .into()
}

pub struct EqCurveCanvas {
    pub profile: EqualizerProfile,
    pub line_color: Color,
    pub grid_color: Color,
    pub fill_color: Color,
}

impl<M> canvas::Program<M> for EqCurveCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let w = bounds.width.max(20.0);
        let h = bounds.height.max(20.0);
        let mid_y = h * 0.5;

        // Horizontal dB reference lines (+12, +6, 0, -6, -12 dB)
        for db in [-12.0f32, -6.0, 0.0, 6.0, 12.0] {
            let y = mid_y - (db / 16.0) * (h * 0.45);
            let p = Path::line(Point::new(0.0, y), Point::new(w, y));
            let alpha = if db == 0.0 { 0.45 } else { 0.16 };
            frame.stroke(
                &p,
                Stroke::default().with_width(1.0).with_color(Color {
                    a: alpha,
                    ..self.grid_color
                }),
            );
        }

        let points = 96usize;
        let log_min = 20.0f64.ln();
        let log_max = 20_000.0f64.ln();
        let mut line_builder = canvas::path::Builder::new();
        let mut fill_builder = canvas::path::Builder::new();

        for i in 0..=points {
            let t = i as f64 / points as f64;
            let freq = (log_min + t * (log_max - log_min)).exp();
            let db =
                evaluate_eq_response_db(&self.profile, freq, 48_000.0).clamp(-16.0, 16.0) as f32;
            let x = (t as f32) * w;
            let y = mid_y - (db / 16.0) * (h * 0.45);
            if i == 0 {
                line_builder.move_to(Point::new(x, y));
                fill_builder.move_to(Point::new(x, mid_y));
                fill_builder.line_to(Point::new(x, y));
            } else {
                line_builder.line_to(Point::new(x, y));
                fill_builder.line_to(Point::new(x, y));
            }
        }
        fill_builder.line_to(Point::new(w, mid_y));
        fill_builder.close();

        frame.fill(
            &fill_builder.build(),
            Color {
                a: 0.16,
                ..self.fill_color
            },
        );
        frame.stroke(
            &line_builder.build(),
            Stroke::default()
                .with_width(2.2)
                .with_color(self.line_color),
        );
        vec![frame.into_geometry()]
    }
}

pub struct SpectrumCanvas {
    pub levels: [f32; 18],
    pub bar_color: Color,
    pub cap_color: Color,
}

impl<M> canvas::Program<M> for SpectrumCanvas {
    type State = std::sync::Mutex<[f32; 18]>;

    fn draw(
        &self,
        peaks_state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let count = self.levels.len() as f32;
        let slot = bounds.width / count;
        let bar_w = (slot * 0.64).max(2.5);
        let mut peaks = peaks_state.lock().expect("spectrum peaks");
        for (i, &lvl) in self.levels.iter().enumerate() {
            let norm = lvl.clamp(0.03, 1.0);
            if norm >= peaks[i] {
                peaks[i] = norm;
            } else {
                peaks[i] = (peaks[i] - 0.018).max(norm);
            }
            let h = (bounds.height * norm).max(2.5);
            let x = i as f32 * slot + (slot - bar_w) * 0.5;
            let y = bounds.height - h;
            let rect = Path::rounded_rectangle(Point::new(x, y), Size::new(bar_w, h), 2.5.into());
            let tint = mix_color(self.bar_color, self.cap_color, norm * 0.45);
            frame.fill(&rect, Color { a: 0.88, ..tint });

            let peak_y =
                (bounds.height - bounds.height * peaks[i] - 2.0).clamp(0.0, bounds.height - 2.5);
            let cap =
                Path::rounded_rectangle(Point::new(x, peak_y), Size::new(bar_w, 2.0), 1.0.into());
            frame.fill(
                &cap,
                Color {
                    a: 0.72,
                    ..self.cap_color
                },
            );
        }
        vec![frame.into_geometry()]
    }
}

pub fn spectrum_visualizer_widget<'a, M: 'a>(
    levels: [f32; 18],
    width: Length,
    height: f32,
    bar_color: Color,
    cap_color: Color,
) -> Element<'a, M> {
    Canvas::new(SpectrumCanvas {
        levels,
        bar_color,
        cap_color,
    })
    .width(width)
    .height(Length::Fixed(height))
    .into()
}

pub fn smooth_cubic_out(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

/// Computes the inclusive-exclusive slice range `(start, end)` for virtualized scrolling
/// given uniform row `stride`, scroll `offset_y`, viewport height, and symmetric overscan rows.
pub fn virtual_window_range(
    total: usize,
    stride: f32,
    offset_y: f32,
    viewport_h: f32,
    overscan: usize,
) -> (usize, usize) {
    if total == 0 || stride <= 0.0 {
        return (0, 0);
    }
    let y = offset_y.max(0.0);
    let h = viewport_h.max(stride);
    let first = (y / stride).floor() as usize;
    let visible = (h / stride).ceil() as usize + 1;
    let start = first.saturating_sub(overscan).min(total);
    let end = (first + visible + overscan).min(total);
    (start, end)
}

/// Zero-reflow hover container: keeps outer padding and 1 px border constant across hover frames
/// while smoothly blending surface tone, primary border highlight, and optional play-pill badge opacity.
#[allow(clippy::too_many_arguments)]
pub fn hover_card<'a>(
    c: &MetroColors,
    hover_t: f32,
    hover_key: String,
    radius: f32,
    pad: impl Into<Padding>,
    content: Element<'a, Message>,
    on_press: Option<Message>,
    show_play_badge: bool,
) -> Element<'a, Message> {
    let t = smooth_cubic_out(hover_t);
    let bg = mix_color(
        c.surface_container_low,
        c.surface_container_highest,
        0.72 * t,
    );
    let border_col = mix_color(c.outline_variant, c.primary, (0.62 * t).clamp(0.0, 1.0));

    let body: Element<'a, Message> = if show_play_badge && t > 0.02 {
        let badge_bg = Color {
            a: 0.92 * t,
            ..c.primary
        };
        let badge_fg = Color {
            a: t,
            ..c.on_primary
        };
        let badge = container(
            container(render_icon(Icon::Play, 15.0, badge_fg))
                .width(Length::Fixed(30.0))
                .height(Length::Fixed(30.0))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(move |_| container::Style {
                    background: Some(Background::Color(badge_bg)),
                    border: Border {
                        radius: 15.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
        )
        .width(Length::Fill)
        .padding([6, 6])
        .align_x(Alignment::End)
        .align_y(Alignment::Start);

        stack![content, badge].into()
    } else {
        content
    };

    let area = mouse_area(
        container(body)
            .padding(pad)
            .style(move |_| container::Style {
                background: Some(Background::Color(bg)),
                border: Border {
                    color: border_col,
                    width: 1.0,
                    radius: radius.into(),
                },
                ..Default::default()
            }),
    )
    .on_enter(Message::CardHoverChanged(hover_key.clone(), true))
    .on_exit(Message::CardHoverChanged(hover_key, false));

    if let Some(msg) = on_press {
        area.interaction(iced::mouse::Interaction::Pointer)
            .on_press(msg)
            .into()
    } else {
        area.into()
    }
}

/// Smooth Material 3 Expressive spinning arc indicator.
pub struct SpinnerCanvas {
    pub phase_radians: f32,
    pub color: Color,
    pub stroke_width: f32,
}

impl<M> canvas::Program<M> for SpinnerCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let r = (bounds.width.min(bounds.height) * 0.5 - self.stroke_width).max(3.0);
        let center = Point::new(bounds.width * 0.5, bounds.height * 0.5);
        let track = Path::circle(center, r);
        frame.stroke(
            &track,
            Stroke::default()
                .with_width(self.stroke_width)
                .with_color(Color {
                    a: 0.22,
                    ..self.color
                }),
        );
        let sweep = (1.4 + 0.9 * (self.phase_radians * 0.7).sin()).clamp(0.8, 4.4);
        let start = self.phase_radians % TAU;
        let arc_path = Path::new(|b| {
            b.arc(canvas::path::Arc {
                center,
                radius: r,
                start_angle: Radians(start),
                end_angle: Radians(start + sweep),
            });
        });
        frame.stroke(
            &arc_path,
            Stroke::default()
                .with_width(self.stroke_width)
                .with_color(self.color)
                .with_line_cap(canvas::LineCap::Round),
        );
        vec![frame.into_geometry()]
    }
}

pub fn loading_spinner<'a, M: 'a>(size: f32, color: Color, phase_radians: f32) -> Element<'a, M> {
    Canvas::new(SpinnerCanvas {
        phase_radians,
        color,
        stroke_width: (size * 0.13).clamp(2.0, 3.5),
    })
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .into()
}

pub fn loading_indicator_row<'a, M: 'a>(
    c: &MetroColors,
    label: &str,
    phase_radians: f32,
) -> Element<'a, M> {
    let r: Row<'a, M> = row![
        loading_spinner(20.0, c.primary, phase_radians),
        Space::new().width(Length::Fixed(10.0)),
        text(label.to_string()).size(14).color(c.on_surface_variant),
    ]
    .align_y(Alignment::Center);
    container(r).padding([20, 12]).into()
}

/// Animated 3-bar active track equalizer indicator (60fps when playing, paused resting bars when paused).
pub struct EqualizerBarsCanvas {
    pub phase_radians: f32,
    pub is_playing: bool,
    pub color: Color,
}

impl<M> canvas::Program<M> for EqualizerBarsCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let w = bounds.width.max(12.0);
        let h = bounds.height.max(12.0);
        let bar_w = (w / 5.5).clamp(2.2, 4.0);
        let gap = (w - bar_w * 3.0) * 0.25;
        let x0 = gap;
        let freqs = [1.0f32, 1.45, 0.85];
        let offsets = [0.0f32, 2.1, 4.2];
        for i in 0..3 {
            let level = if self.is_playing {
                0.28 + 0.72 * (0.5 + 0.5 * (self.phase_radians * freqs[i] + offsets[i]).sin())
            } else {
                0.35 + 0.12 * (i as f32)
            };
            let bh = (h * level).max(bar_w);
            let x = x0 + (bar_w + gap) * i as f32;
            let y = h - bh;
            let bar = Path::rounded_rectangle(Point::new(x, y), Size::new(bar_w, bh), 1.5.into());
            frame.fill(&bar, self.color);
        }
        vec![frame.into_geometry()]
    }
}

pub fn pill_badge<'a, M: 'a>(label: &str, bg: Color, fg: Color) -> Element<'a, M> {
    container(text(label.to_string()).size(10).color(fg))
        .padding([2, 7])
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                radius: 8.0.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

pub fn equalizer_bars_widget<'a, M: 'a>(
    size: f32,
    color: Color,
    phase_radians: f32,
    is_playing: bool,
) -> Element<'a, M> {
    Canvas::new(EqualizerBarsCanvas {
        phase_radians,
        is_playing,
        color,
    })
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .into()
}

#[cfg(test)]
mod virtual_tests {
    use super::virtual_window_range;

    #[test]
    fn computes_bounded_visible_slice_with_overscan() {
        assert_eq!(virtual_window_range(0, 58.0, 0.0, 600.0, 4), (0, 0));
        assert_eq!(virtual_window_range(2000, 58.0, 0.0, 580.0, 4), (0, 15));
        assert_eq!(
            virtual_window_range(2000, 58.0, 5800.0, 580.0, 4),
            (96, 115)
        );
        assert_eq!(
            virtual_window_range(120, 58.0, 6800.0, 580.0, 4),
            (113, 120)
        );
        assert_eq!(
            virtual_window_range(120, 58.0, 10000.0, 580.0, 4),
            (120, 120)
        );
    }
}
