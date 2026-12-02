use image::imageops::FilterType;
use material_colors::color::Rgb;
use material_colors::dynamic_color::Variant;
use material_colors::quantize::{Quantizer, QuantizerCelebi};
use material_colors::scheme::Scheme;
use material_colors::score::Score;
use material_colors::theme::ThemeBuilder;
use metrolist_settings::{SettingsStore, ThemeMode, ThemePaletteStyle};
use metrolist_win::accent::{MatugenColorScheme, MatugenPalette};

pub const DEFAULT_SEED_ARGB: u32 = 0xff42_85f4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialScheme {
    pub primary: u32,
    pub on_primary: u32,
    pub primary_container: u32,
    pub on_primary_container: u32,
    pub inverse_primary: u32,
    pub secondary: u32,
    pub on_secondary: u32,
    pub secondary_container: u32,
    pub on_secondary_container: u32,
    pub tertiary: u32,
    pub on_tertiary: u32,
    pub tertiary_container: u32,
    pub on_tertiary_container: u32,
    pub background: u32,
    pub on_background: u32,
    pub surface: u32,
    pub on_surface: u32,
    pub surface_variant: u32,
    pub on_surface_variant: u32,
    pub surface_container_lowest: u32,
    pub surface_container_low: u32,
    pub surface_container: u32,
    pub surface_container_high: u32,
    pub surface_container_highest: u32,
    pub outline: u32,
    pub outline_variant: u32,
    pub error: u32,
    pub on_error: u32,
    pub is_dark: bool,
    pub pure_black: bool,
    pub source_color: u32,
}

#[inline]
pub fn rgb_to_argb(c: Rgb) -> u32 {
    0xff00_0000 | (u32::from(c.red) << 16) | (u32::from(c.green) << 8) | u32::from(c.blue)
}

#[inline]
pub fn argb_to_rgba_f32(argb: u32) -> [f32; 4] {
    [
        ((argb >> 16) & 0xff) as f32 / 255.0,
        ((argb >> 8) & 0xff) as f32 / 255.0,
        (argb & 0xff) as f32 / 255.0,
        ((argb >> 24) & 0xff) as f32 / 255.0,
    ]
}

#[inline]
pub fn with_alpha(argb: u32, alpha: u8) -> u32 {
    (argb & 0x00ff_ffff) | (u32::from(alpha) << 24)
}

#[inline]
pub fn blend_argb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let chan = |shift: u32| -> u32 {
        let ca = ((a >> shift) & 0xff) as f32;
        let cb = ((b >> shift) & 0xff) as f32;
        ((ca * inv + cb * t).round().clamp(0.0, 255.0)) as u32
    };
    (chan(24) << 24) | (chan(16) << 16) | (chan(8) << 8) | chan(0)
}

fn to_variant(style: ThemePaletteStyle) -> Variant {
    match style {
        ThemePaletteStyle::TONAL_SPOT => Variant::TonalSpot,
        ThemePaletteStyle::VIBRANT => Variant::Vibrant,
        ThemePaletteStyle::EXPRESSIVE => Variant::Expressive,
        ThemePaletteStyle::RAINBOW => Variant::Rainbow,
        ThemePaletteStyle::FRUIT_SALAD => Variant::FruitSalad,
        ThemePaletteStyle::MONOCHROME => Variant::Monochrome,
        ThemePaletteStyle::NEUTRAL => Variant::Neutral,
        ThemePaletteStyle::CONTENT => Variant::Content,
    }
}

/// Quantizes encoded cover artwork bytes with `QuantizerCelebi` + `Score` to pick the dominant seed color.
pub fn extract_seed_color_from_image_bytes(bytes: &[u8]) -> Option<u32> {
    let img = image::load_from_memory(bytes).ok()?;
    let small = if img.width() > 112 || img.height() > 112 {
        img.resize(112, 112, FilterType::Triangle)
    } else {
        img
    };
    let rgba = small.to_rgba8();
    let pixels: Vec<Rgb> = rgba
        .pixels()
        .filter(|p| p[3] >= 128)
        .map(|p| Rgb::new(p[0], p[1], p[2]))
        .collect();
    if pixels.is_empty() {
        return None;
    }
    let quantized = QuantizerCelebi::quantize(&pixels, 128);
    let scored = Score::score(&quantized.color_to_count, Some(4), None, Some(true));
    scored.first().copied().map(rgb_to_argb)
}

pub fn generate_material_scheme(
    seed_argb: u32,
    dark: bool,
    pure_black: bool,
    style: ThemePaletteStyle,
) -> MaterialScheme {
    let seed = Rgb::from_u32(seed_argb);
    let theme = ThemeBuilder::with_source(seed)
        .variant(to_variant(style))
        .build();
    let s: &Scheme = if dark {
        &theme.schemes.dark
    } else {
        &theme.schemes.light
    };

    let mut out = MaterialScheme {
        primary: rgb_to_argb(s.primary),
        on_primary: rgb_to_argb(s.on_primary),
        primary_container: rgb_to_argb(s.primary_container),
        on_primary_container: rgb_to_argb(s.on_primary_container),
        inverse_primary: rgb_to_argb(s.inverse_primary),
        secondary: rgb_to_argb(s.secondary),
        on_secondary: rgb_to_argb(s.on_secondary),
        secondary_container: rgb_to_argb(s.secondary_container),
        on_secondary_container: rgb_to_argb(s.on_secondary_container),
        tertiary: rgb_to_argb(s.tertiary),
        on_tertiary: rgb_to_argb(s.on_tertiary),
        tertiary_container: rgb_to_argb(s.tertiary_container),
        on_tertiary_container: rgb_to_argb(s.on_tertiary_container),
        background: rgb_to_argb(s.background),
        on_background: rgb_to_argb(s.on_background),
        surface: rgb_to_argb(s.surface),
        on_surface: rgb_to_argb(s.on_surface),
        surface_variant: rgb_to_argb(s.surface_variant),
        on_surface_variant: rgb_to_argb(s.on_surface_variant),
        surface_container_lowest: rgb_to_argb(s.surface_container_lowest),
        surface_container_low: rgb_to_argb(s.surface_container_low),
        surface_container: rgb_to_argb(s.surface_container),
        surface_container_high: rgb_to_argb(s.surface_container_high),
        surface_container_highest: rgb_to_argb(s.surface_container_highest),
        outline: rgb_to_argb(s.outline),
        outline_variant: rgb_to_argb(s.outline_variant),
        error: rgb_to_argb(s.error),
        on_error: rgb_to_argb(s.on_error),
        is_dark: dark,
        pure_black: dark && pure_black,
        source_color: 0xff00_0000 | (seed_argb & 0x00ff_ffff),
    };

    if dark && pure_black {
        apply_pure_black(&mut out);
    }
    out
}

pub fn scheme_from_matugen(
    matugen: &MatugenPalette,
    dark: bool,
    pure_black: bool,
) -> MaterialScheme {
    let m: &MatugenColorScheme = if dark { &matugen.dark } else { &matugen.light };
    let mut out = MaterialScheme {
        primary: m.primary,
        on_primary: m.on_primary,
        primary_container: m.primary_container,
        on_primary_container: m.on_primary_container,
        inverse_primary: m.inverse_primary,
        secondary: m.secondary,
        on_secondary: m.on_secondary,
        secondary_container: m.secondary_container,
        on_secondary_container: m.on_secondary_container,
        tertiary: m.tertiary,
        on_tertiary: m.on_tertiary,
        tertiary_container: m.tertiary_container,
        on_tertiary_container: m.on_tertiary_container,
        background: m.background,
        on_background: m.on_background,
        surface: m.surface,
        on_surface: m.on_surface,
        surface_variant: m.surface_variant,
        on_surface_variant: m.on_surface_variant,
        surface_container_lowest: m.surface,
        surface_container_low: m.surface,
        surface_container: m.surface_variant,
        surface_container_high: blend_argb(m.surface_variant, m.on_surface, 0.08),
        surface_container_highest: blend_argb(m.surface_variant, m.on_surface, 0.14),
        outline: m.outline,
        outline_variant: m.outline_variant,
        error: m.error,
        on_error: m.on_error,
        is_dark: dark,
        pure_black: dark && pure_black,
        source_color: matugen.source_color,
    };
    if dark && pure_black {
        apply_pure_black(&mut out);
    }
    out
}

fn apply_pure_black(scheme: &mut MaterialScheme) {
    scheme.background = 0xff00_0000;
    scheme.surface = 0xff00_0000;
    scheme.surface_container_lowest = 0xff00_0000;
    scheme.surface_container_low = 0xff0a_0a0a;
    scheme.surface_container = 0xff10_1010;
    scheme.surface_container_high = 0xff16_1616;
    scheme.surface_container_highest = 0xff1e_1e1e;
}

pub fn resolve_active_palette(
    settings: &SettingsStore,
    dynamic_cover_seed: Option<u32>,
    matugen_palette: Option<&MatugenPalette>,
    windows_accent: Option<u32>,
    windows_prefers_dark: bool,
) -> MaterialScheme {
    let mode = settings.theme_mode();
    let dark = match mode {
        ThemeMode::LIGHT => false,
        ThemeMode::DARK | ThemeMode::PURE_BLACK => true,
        ThemeMode::AUTO => windows_prefers_dark,
    };
    let pure_black = mode == ThemeMode::PURE_BLACK
        || (mode == ThemeMode::AUTO && dark && settings.auto_pure_black());

    if settings.matugen_theme()
        && let Some(mat) = matugen_palette
    {
        return scheme_from_matugen(mat, dark, pure_black);
    }

    let seed = if settings.dynamic_theme() {
        dynamic_cover_seed
    } else {
        None
    }
    .or_else(|| {
        let custom = settings.selected_theme_color();
        (custom != 0).then_some((custom as u32) | 0xff00_0000)
    })
    .or_else(|| {
        settings
            .material_you_enabled()
            .then_some(windows_accent)
            .flatten()
    })
    .unwrap_or(DEFAULT_SEED_ARGB);

    generate_material_scheme(seed, dark, pure_black, settings.theme_palette_style())
}
