
use rune::{
    El, SurfaceFit, col,
    el, row,
};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use crate::ui::overlays::{
    push_modal,
    secondary_button,
};

use super::widgets::{empty_state_box, parity_modal_header};
use super::close_parity_overlay;

// ===========================================================================
// 4. Overlay::ImageLightbox
// ===========================================================================

pub(super) fn push_image_lightbox(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let title = if s.lightbox_title.trim().is_empty() {
        "Image Preview"
    } else {
        s.lightbox_title.as_str()
    };
    let img = s
        .lightbox_image_key
        .as_deref()
        .and_then(|key| s.decoded_images.get(key));
    let dims = s
        .lightbox_image_key
        .as_deref()
        .and_then(|key| s.image_display_size(key))
        .map(|[w, h]| format!("{w} x {h} px"));

    let header = parity_modal_header(&icons::EYE, t.brand, title, dims.as_deref(), k);

    let viewport = if let Some(image) = img {
        el().key("lightbox-canvas")
            .w_full()
            .h(520.0)
            .padding(16.0)
            .fill(t.well)
            .child(
                el().key("lightbox-image")
                    .w_full()
                    .h_full()
                    .pixels_fit(image.pixels(), SurfaceFit::Fit),
            )
    } else {
        col()
            .w_full()
            .h(360.0)
            .fill(t.well)
            .center()
            .child(empty_state_box(
                "Loading image…",
                "Image pixels are decoding or unavailable for this key.",
                k,
                t,
            ))
    };

    let footer = row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .justify_end()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(secondary_button("Close", k, t, close_parity_overlay));

    let card = col()
        .w_full()
        .child(header)
        .child(viewport)
        .child(footer);

    push_modal(
        overlays,
        "image-lightbox",
        860.0,
        660.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

