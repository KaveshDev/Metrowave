use std::sync::OnceLock;

pub const APP_ICO: &[u8] =
    include_bytes!("../../../metrolist-ref/desktopApp/src/desktopMain/resources/logo.ico");
pub const APP_LOGO_PNG: &[u8] =
    include_bytes!("../../../metrolist-ref/desktopApp/src/desktopMain/resources/logo.png");
pub const APP_LOGO_DARK_PNG: &[u8] =
    include_bytes!("../../../metrolist-ref/desktopApp/src/desktopMain/resources/logo_dark.png");
pub const APP_LOGO_SVG: &[u8] =
    include_bytes!("../../../metrolist-ref/desktopApp/src/desktopMain/resources/logo.svg");

pub const THUMB_PREV_ICO: &[u8] =
    include_bytes!("../../../metrolist-ref/desktopApp/src/jvmMain/resources/previous.ico");
pub const THUMB_PLAY_ICO: &[u8] =
    include_bytes!("../../../metrolist-ref/desktopApp/src/jvmMain/resources/play.ico");
pub const THUMB_PAUSE_ICO: &[u8] =
    include_bytes!("../../../metrolist-ref/desktopApp/src/jvmMain/resources/pause.ico");
pub const THUMB_NEXT_ICO: &[u8] =
    include_bytes!("../../../metrolist-ref/desktopApp/src/jvmMain/resources/next.ico");

pub const COVER_LIKED_WEBP: &[u8] = include_bytes!(
    "../../../metrolist-ref/shared/src/commonMain/composeResources/drawable/library_cover_liked.webp"
);
pub const COVER_DOWNLOADED_WEBP: &[u8] = include_bytes!(
    "../../../metrolist-ref/shared/src/commonMain/composeResources/drawable/library_cover_downloaded.webp"
);
pub const COVER_CACHED_WEBP: &[u8] = include_bytes!(
    "../../../metrolist-ref/shared/src/commonMain/composeResources/drawable/library_cover_cached.webp"
);
pub const COVER_UPLOADED_WEBP: &[u8] = include_bytes!(
    "../../../metrolist-ref/shared/src/commonMain/composeResources/drawable/library_cover_uploaded.webp"
);
pub const COVER_TOP100_WEBP: &[u8] = include_bytes!(
    "../../../metrolist-ref/shared/src/commonMain/composeResources/drawable/library_cover_top100.webp"
);
pub const COVER_PODCASTS_WEBP: &[u8] = include_bytes!(
    "../../../metrolist-ref/shared/src/commonMain/composeResources/drawable/library_cover_podcasts.webp"
);
pub const COVER_EPISODES_WEBP: &[u8] = include_bytes!(
    "../../../metrolist-ref/shared/src/commonMain/composeResources/drawable/library_cover_episodes_for_later.webp"
);

pub const WRAPPED_FLEX_TTF: &[u8] = include_bytes!(
    "../../../metrolist-ref/shared/src/commonMain/composeResources/font/wrapped_flex.ttf"
);

pub fn app_logo_rgba() -> (Vec<u8>, u32, u32) {
    static DECODED: OnceLock<(Vec<u8>, u32, u32)> = OnceLock::new();
    DECODED
        .get_or_init(|| {
            if let Ok(img) = image::load_from_memory(APP_LOGO_PNG) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                return (rgba.into_raw(), w, h);
            }
            (vec![0xff; 16 * 16 * 4], 16, 16)
        })
        .clone()
}
