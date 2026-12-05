use std::path::Path;

use argon_agents::Attachment;
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, div, img, px,
};

use super::{RADIUS, ThreadView};

const IMAGE_HEIGHT: f32 = 120.;
const IMAGE_MAX_WIDTH: f32 = 360.;

fn open_image(path: &Path) {
    if let Err(error) = open::that_detached(path) {
        tracing::warn!(%error, path = %path.display(), "failed to open an attached image");
    }
}

fn missing_image(name: String, muted: Hsla, border: Hsla, cx: &App) -> AnyElement {
    h_flex()
        .gap_1p5()
        .items_center()
        .px_2()
        .py_1()
        .rounded(px(RADIUS))
        .border_1()
        .border_color(border)
        .text_xs()
        .text_color(muted)
        .child(Icon::new(IconName::ImageOff).xsmall())
        .child(div().max_w(px(IMAGE_MAX_WIDTH)).truncate().child(name))
        .bg(cx.theme().secondary)
        .into_any_element()
}

impl ThreadView {
    fn image_exists(&self, path: &Path) -> bool {
        *self
            .image_presence
            .borrow_mut()
            .entry(path.to_path_buf())
            .or_insert_with(|| path.exists())
    }

    pub(super) fn user_images(
        &self,
        ix: usize,
        attachments: &[Attachment],
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let thumbnails = attachments.iter().enumerate().map(|(n, attachment)| {
            let name = attachment.file_name();
            if !self.image_exists(&attachment.path) {
                return missing_image(name, muted, border, cx);
            }
            let path = attachment.path.clone();
            let tooltip: SharedString = name.clone().into();
            div()
                .id(SharedString::from(format!("user-image-{ix}-{n}")))
                .flex_none()
                .rounded(px(RADIUS))
                .border_1()
                .border_color(border)
                .overflow_hidden()
                .cursor_pointer()
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                .on_click({
                    let path = path.clone();
                    move |_, _, _| open_image(&path)
                })
                .child(
                    img(path)
                        .h(px(IMAGE_HEIGHT))
                        .max_w(px(IMAGE_MAX_WIDTH))
                        .object_fit(ObjectFit::Contain)
                        .with_fallback(move || {
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .px_2()
                                .text_xs()
                                .text_color(muted)
                                .child(Icon::new(IconName::ImageOff).xsmall())
                                .into_any_element()
                        }),
                )
                .into_any_element()
        });
        h_flex()
            .justify_end()
            .flex_wrap()
            .gap_1p5()
            .children(thumbnails.collect::<Vec<_>>())
            .into_any_element()
    }
}
