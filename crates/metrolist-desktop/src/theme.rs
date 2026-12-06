use iced::theme::Palette;
use iced::widget::{button, container, scrollable, text_input};
use iced::{Background, Border, Color, Shadow, Theme, Vector};
use metrolist_core::MaterialScheme;

#[inline]
pub fn scheme_color(argb: u32) -> Color {
    let a = ((argb >> 24) & 0xff) as f32 / 255.0;
    let r = ((argb >> 16) & 0xff) as f32 / 255.0;
    let g = ((argb >> 8) & 0xff) as f32 / 255.0;
    let b = (argb & 0xff) as f32 / 255.0;
    Color::from_rgba(r, g, b, a)
}

#[derive(Debug, Clone)]
pub struct MetroColors {
    pub primary: Color,
    pub on_primary: Color,
    pub primary_container: Color,
    pub on_primary_container: Color,
    pub secondary: Color,
    pub secondary_container: Color,
    pub on_secondary_container: Color,
    pub tertiary: Color,
    pub background: Color,
    pub on_background: Color,
    pub surface: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub surface_container_lowest: Color,
    pub surface_container_low: Color,
    pub surface_container: Color,
    pub surface_container_high: Color,
    pub surface_container_highest: Color,
    pub outline: Color,
    pub outline_variant: Color,
    pub error: Color,
    #[allow(dead_code)]
    pub is_dark: bool,
}

impl From<&MaterialScheme> for MetroColors {
    fn from(s: &MaterialScheme) -> Self {
        Self {
            primary: scheme_color(s.primary),
            on_primary: scheme_color(s.on_primary),
            primary_container: scheme_color(s.primary_container),
            on_primary_container: scheme_color(s.on_primary_container),
            secondary: scheme_color(s.secondary),
            secondary_container: scheme_color(s.secondary_container),
            on_secondary_container: scheme_color(s.on_secondary_container),
            tertiary: scheme_color(s.tertiary),
            background: scheme_color(s.background),
            on_background: scheme_color(s.on_background),
            surface: scheme_color(s.surface),
            on_surface: scheme_color(s.on_surface),
            on_surface_variant: scheme_color(s.on_surface_variant),
            surface_container_lowest: scheme_color(s.surface_container_lowest),
            surface_container_low: scheme_color(s.surface_container_low),
            surface_container: scheme_color(s.surface_container),
            surface_container_high: scheme_color(s.surface_container_high),
            surface_container_highest: scheme_color(s.surface_container_highest),
            outline: scheme_color(s.outline),
            outline_variant: scheme_color(s.outline_variant),
            error: scheme_color(s.error),
            is_dark: s.is_dark,
        }
    }
}

pub fn iced_theme_from_scheme(s: &MaterialScheme) -> Theme {
    Theme::custom(
        "Metrolist",
        Palette {
            background: scheme_color(s.background),
            text: scheme_color(s.on_background),
            primary: scheme_color(s.primary),
            success: scheme_color(s.tertiary),
            warning: Color::from_rgb(0.95, 0.72, 0.25),
            danger: scheme_color(s.error),
        },
    )
}

pub fn surface_container_style(bg: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: radius.into(),
        },
        ..Default::default()
    }
}

pub fn outlined_card_style(
    bg: Color,
    border_color: Color,
    radius: f32,
) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: radius.into(),
        },
        ..Default::default()
    }
}

pub fn dialog_card_style(c: &MetroColors) -> container::Style {
    container::Style {
        background: Some(Background::Color(c.surface_container_high)),
        border: Border {
            color: c.outline_variant,
            width: 1.0,
            radius: 20.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
            offset: Vector::new(0.0, 12.0),
            blur_radius: 28.0,
        },
        text_color: Some(c.on_surface),
        snap: true,
    }
}

pub fn filled_btn(c: MetroColors, radius: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Hovered => mix_color(c.primary, c.on_primary, 0.08),
            button::Status::Pressed => mix_color(c.primary, c.on_primary, 0.14),
            button::Status::Disabled => Color {
                a: 0.38,
                ..c.surface_container_highest
            },
            button::Status::Active => c.primary,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: c.on_primary,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius.into(),
            },
            ..Default::default()
        }
    }
}

pub fn tonal_btn(
    c: MetroColors,
    selected: bool,
    radius: f32,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let base = if selected {
            c.secondary_container
        } else {
            c.surface_container_high
        };
        let fg = if selected {
            c.on_secondary_container
        } else {
            c.on_surface
        };
        let bg = match status {
            button::Status::Hovered => mix_color(base, fg, 0.08),
            button::Status::Pressed => mix_color(base, fg, 0.14),
            button::Status::Disabled => Color { a: 0.35, ..base },
            button::Status::Active => base,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius.into(),
            },
            ..Default::default()
        }
    }
}

pub fn ghost_btn(c: MetroColors, radius: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Hovered => Some(Background::Color(Color {
                a: 0.08,
                ..c.on_surface
            })),
            button::Status::Pressed => Some(Background::Color(Color {
                a: 0.14,
                ..c.on_surface
            })),
            _ => None,
        };
        button::Style {
            background: bg,
            text_color: c.on_surface,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius.into(),
            },
            ..Default::default()
        }
    }
}

pub fn danger_btn(c: MetroColors, radius: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Hovered => Some(Background::Color(Color { a: 0.22, ..c.error })),
            button::Status::Pressed => Some(Background::Color(Color { a: 0.34, ..c.error })),
            _ => None,
        };
        let fg = match status {
            button::Status::Hovered | button::Status::Pressed => c.error,
            _ => c.on_surface_variant,
        };
        button::Style {
            background: bg,
            text_color: fg,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius.into(),
            },
            ..Default::default()
        }
    }
}

pub fn outlined_btn(
    c: MetroColors,
    selected: bool,
    radius: f32,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if selected {
            c.secondary_container
        } else {
            match status {
                button::Status::Hovered => Color {
                    a: 0.08,
                    ..c.on_surface
                },
                button::Status::Pressed => Color {
                    a: 0.14,
                    ..c.on_surface
                },
                _ => Color::TRANSPARENT,
            }
        };
        let fg = if selected {
            c.on_secondary_container
        } else {
            c.on_surface
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: if selected {
                    c.primary
                } else {
                    c.outline_variant
                },
                width: 1.0,
                radius: radius.into(),
            },
            ..Default::default()
        }
    }
}

pub fn nav_item_btn(
    c: MetroColors,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            match status {
                button::Status::Hovered => {
                    mix_color(c.secondary_container, c.on_secondary_container, 0.06)
                }
                _ => c.secondary_container,
            }
        } else {
            match status {
                button::Status::Hovered => Color {
                    a: 0.08,
                    ..c.on_surface
                },
                button::Status::Pressed => Color {
                    a: 0.14,
                    ..c.on_surface
                },
                _ => Color::TRANSPARENT,
            }
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active {
                c.on_secondary_container
            } else {
                c.on_surface_variant
            },
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 14.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn search_input_style(
    c: MetroColors,
) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let border_col = match status {
            text_input::Status::Focused { .. } => c.primary,
            text_input::Status::Hovered => c.outline,
            _ => c.outline_variant,
        };
        text_input::Style {
            background: Background::Color(c.surface_container_highest),
            border: Border {
                color: border_col,
                width: 1.0,
                radius: 20.0.into(),
            },
            icon: c.on_surface_variant,
            placeholder: c.on_surface_variant,
            value: c.on_surface,
            selection: Color {
                a: 0.35,
                ..c.primary
            },
        }
    }
}

pub fn thin_scrollable_style(
    c: MetroColors,
) -> impl Fn(&Theme, scrollable::Status) -> scrollable::Style {
    move |theme, status| {
        let mut s = scrollable::default(theme, status);
        s.vertical_rail.background = Some(Background::Color(Color::TRANSPARENT));
        s.vertical_rail.scroller.background = Background::Color(Color {
            a: 0.25,
            ..c.on_surface_variant
        });
        s.horizontal_rail.background = Some(Background::Color(Color::TRANSPARENT));
        s.horizontal_rail.scroller.background = Background::Color(Color {
            a: 0.25,
            ..c.on_surface_variant
        });
        s
    }
}

/// Morphing M3 Expressive play/pause pill button matching `MetrolistPlayPauseButton`.
/// `play_morph` transitions `0.0` (circular paused pill) <-> `1.0` (rounded squircle while playing),
/// and shrinks slightly (`12.0`) when actively pressed.
pub fn expressive_play_btn(
    c: MetroColors,
    play_morph: f32,
    base_radius: f32,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let rest_r = base_radius * (1.0 - 0.34 * play_morph.clamp(0.0, 1.0));
        let (bg, radius) = match status {
            button::Status::Hovered => (mix_color(c.primary, c.on_primary, 0.08), rest_r),
            button::Status::Pressed => (
                mix_color(c.primary, c.on_primary, 0.16),
                (rest_r * 0.72).max(10.0),
            ),
            button::Status::Disabled => (
                Color {
                    a: 0.38,
                    ..c.primary
                },
                rest_r,
            ),
            button::Status::Active => (c.primary, rest_r),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: c.on_primary,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius.into(),
            },
            ..Default::default()
        }
    }
}

pub fn list_row_btn(
    c: MetroColors,
    active: bool,
    radius: f32,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let base_bg = if active {
            mix_color(c.surface_container_low, c.secondary_container, 0.45)
        } else {
            c.surface_container_low
        };
        let base_border = if active {
            Color {
                a: 0.55,
                ..c.primary
            }
        } else {
            c.outline_variant
        };
        let (bg, border_col) = match status {
            button::Status::Hovered => (
                mix_color(base_bg, c.surface_container_highest, 0.72),
                mix_color(base_border, c.primary, 0.62),
            ),
            button::Status::Pressed => (
                mix_color(base_bg, c.surface_container_highest, 0.90),
                c.primary,
            ),
            _ => (base_bg, base_border),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: c.on_surface,
            border: Border {
                color: border_col,
                width: 1.0,
                radius: radius.into(),
            },
            ..Default::default()
        }
    }
}

pub fn mix_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color {
        r: a.r * inv + b.r * t,
        g: a.g * inv + b.g * t,
        b: a.b * inv + b.b * t,
        a: a.a,
    }
}
