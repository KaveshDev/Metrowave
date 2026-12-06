use std::sync::OnceLock;

use iced::widget::image::Handle as ImageHandle;

#[cfg(windows)]
pub const APP_ICO: &[u8] = include_bytes!("../../../assets/metrowave.ico");
pub const APP_LOGO_PNG: &[u8] = include_bytes!("../../../assets/metrowave-logo.png");

#[cfg(windows)]
pub const THUMB_PREV_ICO: &[u8] =
    include_bytes!("../../../metrolist-ref/desktopApp/src/jvmMain/resources/previous.ico");
#[cfg(windows)]
pub const THUMB_PLAY_ICO: &[u8] =
    include_bytes!("../../../metrolist-ref/desktopApp/src/jvmMain/resources/play.ico");
#[cfg(windows)]
pub const THUMB_PAUSE_ICO: &[u8] =
    include_bytes!("../../../metrolist-ref/desktopApp/src/jvmMain/resources/pause.ico");
#[cfg(windows)]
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

/// Decodes an image and center-crops/scales it to an exact square `max_dim x max_dim`
/// so widescreen (16:9) video thumbnails never overflow `cover_art_widget` bounds.
pub fn decode_resized_handle(bytes: &[u8], max_dim: u32) -> ImageHandle {
    let dim = max_dim.max(1);
    if let Ok(img) = image::load_from_memory(bytes) {
        let thumb = img.resize_to_fill(dim, dim, image::imageops::FilterType::Triangle);
        let rgba = thumb.to_rgba8();
        let (w, h) = rgba.dimensions();
        return ImageHandle::from_rgba(w.max(1), h.max(1), rgba.into_raw());
    }
    ImageHandle::from_bytes(bytes.to_vec())
}

pub fn app_logo_handle() -> ImageHandle {
    static HANDLE: OnceLock<ImageHandle> = OnceLock::new();
    HANDLE
        .get_or_init(|| decode_resized_handle(APP_LOGO_PNG, 64))
        .clone()
}

pub fn cover_liked_handle() -> ImageHandle {
    static H: OnceLock<ImageHandle> = OnceLock::new();
    H.get_or_init(|| decode_resized_handle(COVER_LIKED_WEBP, 192))
        .clone()
}

pub fn cover_downloaded_handle() -> ImageHandle {
    static H: OnceLock<ImageHandle> = OnceLock::new();
    H.get_or_init(|| decode_resized_handle(COVER_DOWNLOADED_WEBP, 192))
        .clone()
}

pub fn cover_cached_handle() -> ImageHandle {
    static H: OnceLock<ImageHandle> = OnceLock::new();
    H.get_or_init(|| decode_resized_handle(COVER_CACHED_WEBP, 192))
        .clone()
}

pub fn cover_uploaded_handle() -> ImageHandle {
    static H: OnceLock<ImageHandle> = OnceLock::new();
    H.get_or_init(|| decode_resized_handle(COVER_UPLOADED_WEBP, 192))
        .clone()
}

pub fn cover_top100_handle() -> ImageHandle {
    static H: OnceLock<ImageHandle> = OnceLock::new();
    H.get_or_init(|| decode_resized_handle(COVER_TOP100_WEBP, 192))
        .clone()
}

pub fn cover_podcasts_handle() -> ImageHandle {
    static H: OnceLock<ImageHandle> = OnceLock::new();
    H.get_or_init(|| decode_resized_handle(COVER_PODCASTS_WEBP, 192))
        .clone()
}

pub fn cover_episodes_handle() -> ImageHandle {
    static H: OnceLock<ImageHandle> = OnceLock::new();
    H.get_or_init(|| decode_resized_handle(COVER_EPISODES_WEBP, 192))
        .clone()
}

#[cfg(test)]
mod tests {
    use super::decode_resized_handle;
    use iced::widget::image::Handle as ImageHandle;
    use image::{ImageFormat, RgbImage};
    use std::io::Cursor;

    #[test]
    fn crops_widescreen_thumbnail_to_exact_square() {
        let wide = RgbImage::new(320, 180);
        let mut buf = Cursor::new(Vec::new());
        wide.write_to(&mut buf, ImageFormat::Png)
            .expect("encode png");
        let handle = decode_resized_handle(&buf.into_inner(), 128);
        match handle {
            ImageHandle::Rgba { width, height, .. } => {
                assert_eq!((width, height), (128, 128));
            }
            other => panic!("expected square Rgba handle, got {other:?}"),
        }
    }
}
