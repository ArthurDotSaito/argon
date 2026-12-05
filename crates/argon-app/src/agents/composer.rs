use std::path::PathBuf;

use argon_agents::{Attachment, MAX_ATTACHMENTS};
use argon_core::{ChatSendKey, PermissionMode, SessionKind};
use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClipboardEntry, ClipboardItem, ExternalPaths, FocusHandle, Focusable as _,
    Image, InteractiveElement as _, ObjectFit, PathPromptOptions, SharedString, StyledImage as _,
    img,
};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    Subscription, Window, div, px,
};

use super::attachments::{
    AttachError, attachments_dir, check_room, clipboard_picture, discard, store_clipboard,
    store_file,
};
use super::choice::{Choice, permission_choices};
use super::labels::FULL_ACCESS_RISK;
use super::panel_labels as labels;
use super::thread_model::ThreadModel;
use crate::config_watch::{self, ConfigChanged};
use crate::review::{Confirm, confirm};
use crate::workspace::Workspace;

const MIN_ROWS: usize = 2;
const MAX_ROWS: usize = 8;
const PADDING_X: f32 = 16.;
const PADDING_Y: f32 = 10.;
const THUMB_WIDTH: f32 = 38.;
const THUMB_HEIGHT: f32 = 28.;
const THUMB_RADIUS: f32 = 3.;
const CHIP_NAME_WIDTH: f32 = 140.;
const DROP_HIGHLIGHT_OPACITY: f32 = 0.06;

type Stored = Vec<Result<Attachment, AttachError>>;

fn clipboard_image(item: &ClipboardItem) -> Option<&Image> {
    item.entries().iter().find_map(|entry| match entry {
        ClipboardEntry::Image(image) => Some(image),
        _ => None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PasteAction {
    Text,
    Attach,
    Refuse,
}

fn paste_action(has_text: bool, has_image: bool, supports_images: bool) -> PasteAction {
    match (has_text, has_image, supports_images) {
        (true, _, _) | (false, false, _) => PasteAction::Text,
        (false, true, true) => PasteAction::Attach,
        (false, true, false) => PasteAction::Refuse,
    }
}

fn sends(key: ChatSendKey, secondary: bool, shift: bool) -> bool {
    secondary || (key == ChatSendKey::Enter && !shift)
}

pub struct Composer {
    model: Entity<ThreadModel>,
    input: Entity<TextareaState>,
    model_select: Entity<SelectState<Vec<Choice>>>,
    mode_select: Entity<SelectState<Vec<Choice>>>,
    shown: (Vec<String>, String),
    shown_mode: Option<PermissionMode>,
    was_changing: bool,
    was_changing_mode: bool,
    inline_selects: bool,
    attachments: Vec<Attachment>,
    send_key: ChatSendKey,
    _subscriptions: Vec<Subscription>,
}

impl Composer {
    pub fn input_focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }

    pub fn set_inline_selects(&mut self, inline: bool, cx: &mut Context<Self>) {
        if self.inline_selects != inline {
            self.inline_selects = inline;
            cx.notify();
        }
    }

    pub fn model_select(&self, cx: &App) -> Select<Vec<Choice>> {
        let model = self.model.read(cx);
        let locked =
            model.transcript().in_turn() || model.is_changing_model() || model.models().is_empty();
        Select::new(&self.model_select)
            .xsmall()
            .placeholder(model.info().model_label.clone())
            .disabled(locked)
    }

    pub fn permission_select(&self, cx: &App) -> Select<Vec<Choice>> {
        let model = self.model.read(cx);
        let busy = model.permission_mode().is_none()
            || model.is_changing_permission_mode()
            || model.is_permission_mode_locked();
        Select::new(&self.mode_select)
            .xsmall()
            .placeholder(labels::PERMISSION_MODE_TOOLTIP)
            .disabled(busy)
    }

    pub fn new(model: Entity<ThreadModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let send_key = config_watch::current(cx).chat.send_key;
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(labels::composer_placeholder(send_key))
                .submit_on_enter(send_key == ChatSendKey::Enter)
                .auto_grow(MIN_ROWS, MAX_ROWS)
        });
        let watch = config_watch::entity(cx);
        let model_select = cx.new(|cx| SelectState::new(Vec::<Choice>::new(), None, window, cx));
        let mode_select = cx.new(|cx| SelectState::new(permission_choices(), None, window, cx));
        let subscriptions = vec![
            cx.observe(&input, |_, _, cx| cx.notify()),
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { secondary, shift } = event
                    && sends(this.send_key, *secondary, *shift)
                {
                    this.send(window, cx);
                }
            }),
            cx.subscribe_in(
                &watch,
                window,
                |this, _, event: &ConfigChanged, window, cx| {
                    this.set_send_key(event.0.chat.send_key, window, cx);
                },
            ),
            cx.subscribe_in(
                &model_select,
                window,
                |this, _, event: &SelectEvent<Vec<Choice>>, _, cx| {
                    if let SelectEvent::Confirm(Some(id)) = event {
                        let id = id.clone();
                        this.model
                            .update(cx, |model, cx| model.change_model(id, cx));
                    }
                },
            ),
            cx.subscribe_in(
                &mode_select,
                window,
                |this, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
                    if let SelectEvent::Confirm(Some(id)) = event
                        && let Some(mode) = PermissionMode::parse(id)
                    {
                        this.request_mode(mode, window, cx);
                    }
                },
            ),
            cx.observe_in(&model, window, |this, _, window, cx| {
                this.sync_models(window, cx);
                this.sync_mode(false, window, cx);
            }),
        ];
        let mut this = Self {
            model,
            input,
            model_select,
            mode_select,
            shown: (Vec::new(), String::new()),
            shown_mode: None,
            was_changing: false,
            was_changing_mode: false,
            inline_selects: false,
            attachments: Vec::new(),
            send_key,
            _subscriptions: subscriptions,
        };
        this.sync_models(window, cx);
        this.sync_mode(true, window, cx);
        this
    }

    fn set_send_key(&mut self, key: ChatSendKey, window: &mut Window, cx: &mut Context<Self>) {
        if self.send_key == key {
            return;
        }
        self.send_key = key;
        self.input.update(cx, |input, cx| {
            input.set_submit_on_enter(key == ChatSendKey::Enter, cx);
            input.set_placeholder(labels::composer_placeholder(key), window, cx);
        });
        cx.notify();
    }

    fn sync_mode(&mut self, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        let current = model.permission_mode();
        let changing = model.is_changing_permission_mode();
        let settled = std::mem::replace(&mut self.was_changing_mode, changing) && !changing;
        if !force && !settled && self.shown_mode == current {
            return;
        }
        self.shown_mode = current;
        if let Some(mode) = current {
            self.mode_select.update(cx, |select, cx| {
                select.set_selected_value(&mode.as_str().to_owned(), window, cx)
            });
        }
    }

    fn request_mode(&mut self, mode: PermissionMode, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.model.clone();
        let widening_to_full =
            mode == PermissionMode::FullAccess && model.read(cx).permission_mode() != Some(mode);
        if widening_to_full {
            let request = Confirm {
                title: labels::FULL_ACCESS_TITLE,
                message: FULL_ACCESS_RISK.to_owned(),
                confirm: labels::FULL_ACCESS_CONFIRM,
            };
            confirm(request, window, cx, move |_, cx| {
                model.update(cx, |model, cx| model.change_permission_mode(mode, cx));
            });
        } else {
            model.update(cx, |model, cx| model.change_permission_mode(mode, cx));
        }
        self.sync_mode(true, window, cx);
    }

    fn sync_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        let ids: Vec<String> = model.models().iter().map(|info| info.id.clone()).collect();
        let current = model.info().model.clone();
        let changing = model.is_changing_model();
        let settled = std::mem::replace(&mut self.was_changing, changing) && !changing;
        if !settled && self.shown.0 == ids && self.shown.1 == current {
            return;
        }
        let mut choices: Vec<Choice> = model
            .models()
            .iter()
            .map(|info| Choice::new(info.id.clone(), info.label.clone()))
            .collect();
        if !current.is_empty() && !ids.contains(&current) {
            choices.insert(
                0,
                Choice::new(current.clone(), model.info().model_label.clone()),
            );
        }
        self.model_select.update(cx, |select, cx| {
            select.set_items(choices, window, cx);
            if !current.is_empty() {
                select.set_selected_value(&current, window, cx);
            }
        });
        self.shown = (ids, current);
    }

    fn text(&self, cx: &Context<Self>) -> String {
        self.input.read(cx).value().trim().to_owned()
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text(cx);
        if (text.is_empty() && self.attachments.is_empty())
            || self.model.read(cx).transcript().in_turn()
        {
            return;
        }
        let attachments = self.attachments.clone();
        let sent = self
            .model
            .update(cx, |model, cx| model.send(text, attachments, cx));
        if sent {
            self.attachments.clear();
            self.input
                .update(cx, |input, cx| input.set_value("", window, cx));
            cx.notify();
        }
    }

    fn warn(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        window.push_notification(Notification::warning(message.into()), cx);
    }

    fn images_allowed(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.model.read(cx).supports_images() {
            return true;
        }
        Self::warn(labels::IMAGES_UNSUPPORTED, window, cx);
        false
    }

    fn attachments_dir(&self, cx: &App) -> PathBuf {
        attachments_dir(&self.model.read(cx).info().session_id)
    }

    fn room(&self) -> usize {
        MAX_ATTACHMENTS.saturating_sub(self.attachments.len())
    }

    fn add_paths(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if paths.is_empty() || !self.images_allowed(window, cx) {
            return;
        }
        if let Err(error) = check_room(self.attachments.len()) {
            Self::warn(error.message(), window, cx);
            return;
        }
        let dir = self.attachments_dir(cx);
        let room = self.room();
        let job = cx.background_spawn(async move {
            let mut stored: Stored = Vec::new();
            let mut taken = 0;
            for path in paths {
                if taken == room {
                    stored.push(Err(AttachError::TooMany));
                    break;
                }
                let result = store_file(&dir, &path);
                taken += usize::from(result.is_ok());
                stored.push(result);
            }
            stored
        });
        self.accept_later(job, window, cx);
    }

    fn add_clipboard(&mut self, image: &Image, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = check_room(self.attachments.len()) {
            Self::warn(error.message(), window, cx);
            return;
        }
        let dir = self.attachments_dir(cx);
        let format = image.format;
        let bytes = image.bytes.clone();
        let job = cx.background_spawn(async move {
            let stored = clipboard_picture(format, &bytes)
                .and_then(|picture| store_clipboard(&dir, &picture));
            vec![stored]
        });
        self.accept_later(job, window, cx);
    }

    fn accept_later(
        &mut self,
        job: gpui_kit::Task<Stored>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let stored = job.await;
            _ = this.update_in(cx, |this, window, cx| this.accept(stored, window, cx));
        })
        .detach();
    }

    fn accept(&mut self, stored: Stored, window: &mut Window, cx: &mut Context<Self>) {
        let mut errors: Vec<String> = Vec::new();
        for result in stored {
            let outcome = result.and_then(|attachment| match check_room(self.attachments.len()) {
                Ok(()) => Ok(attachment),
                Err(error) => {
                    discard(&attachment);
                    Err(error)
                }
            });
            match outcome {
                Ok(attachment) => self.attachments.push(attachment),
                Err(error) => {
                    let message = error.message();
                    if !errors.contains(&message) {
                        errors.push(message);
                    }
                }
            }
        }
        for message in errors {
            Self::warn(message, window, cx);
        }
        cx.notify();
    }

    fn remove_attachment(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.attachments.len() {
            discard(&self.attachments.remove(ix));
            cx.notify();
        }
    }

    fn pick_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.images_allowed(window, cx) {
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(labels::PICK_IMAGES.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match picked.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Err(error)) => {
                    tracing::warn!(%error, "failed to open the image picker");
                    return;
                }
                Ok(Ok(None)) | Err(_) => return,
            };
            _ = this.update_in(cx, |this, window, cx| this.add_paths(paths, window, cx));
        })
        .detach();
    }

    fn paste(&mut self, item: &ClipboardItem, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let image = clipboard_image(item);
        let supports = self.model.read(cx).supports_images();
        match paste_action(item.text().is_some(), image.is_some(), supports) {
            PasteAction::Text => false,
            PasteAction::Refuse => {
                Self::warn(labels::IMAGES_UNSUPPORTED, window, cx);
                true
            }
            PasteAction::Attach => {
                if let Some(image) = image {
                    self.add_clipboard(image, window, cx);
                }
                true
            }
        }
    }

    fn attachment_chip(
        &self,
        ix: usize,
        attachment: &Attachment,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        h_flex()
            .id(SharedString::from(format!("composer-attachment-{ix}")))
            .gap_1p5()
            .items_center()
            .pl_1()
            .pr_0p5()
            .py_0p5()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .child(
                img(attachment.path.clone())
                    .flex_none()
                    .w(px(THUMB_WIDTH))
                    .h(px(THUMB_HEIGHT))
                    .rounded(px(THUMB_RADIUS))
                    .object_fit(ObjectFit::Cover)
                    .with_fallback(move || {
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(IconName::ImageOff).xsmall().text_color(muted))
                            .into_any_element()
                    }),
            )
            .child(
                div()
                    .max_w(px(CHIP_NAME_WIDTH))
                    .truncate()
                    .text_xs()
                    .child(attachment.file_name()),
            )
            .child(
                Button::new(SharedString::from(format!(
                    "composer-attachment-remove-{ix}"
                )))
                .icon(Icon::new(IconName::X))
                .xsmall()
                .ghost()
                .tooltip(labels::REMOVE_ATTACHMENT)
                .on_click(cx.listener(move |this, _, _, cx| this.remove_attachment(ix, cx))),
            )
            .into_any_element()
    }

    fn insert_reference(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pr = self.model.read(cx).info().pr.clone();
        let line = Workspace::global(cx)
            .and_then(|workspace| workspace.upgrade())
            .and_then(|workspace| workspace.read(cx).selected_diff_line(&pr, cx));
        let Some((path, line)) = line else {
            window.push_notification(Notification::info(labels::NO_LINE_SELECTED), cx);
            return;
        };
        self.input.update(cx, |input, cx| {
            input.insert(labels::reference(&path, line), window, cx);
            input.focus(window, cx);
        });
    }
}

impl Render for Composer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let in_turn = self.model.read(cx).transcript().in_turn();
        let empty = self.text(cx).is_empty() && self.attachments.is_empty();
        let images = self.model.read(cx).supports_images();
        let chips = (!self.attachments.is_empty()).then(|| {
            h_flex().flex_wrap().gap_1p5().children(
                self.attachments
                    .iter()
                    .enumerate()
                    .map(|(ix, attachment)| self.attachment_chip(ix, attachment, cx)),
            )
        });
        let attach = Button::new("composer-attach")
            .icon(Icon::new(IconName::Paperclip))
            .xsmall()
            .ghost()
            .disabled(!images)
            .tooltip(if images {
                labels::ATTACH_IMAGE
            } else {
                labels::IMAGES_UNSUPPORTED
            })
            .on_click(cx.listener(|this, _, window, cx| this.pick_images(window, cx)));
        let composer = cx.entity().downgrade();
        let textarea = Textarea::new(&self.input).on_paste(move |item, window, cx| {
            composer
                .update(cx, |this, cx| this.paste(item, window, cx))
                .unwrap_or(false)
        });
        let selects = self.inline_selects.then(|| {
            [self.model_select(cx), self.permission_select(cx)]
                .map(|select| div().w_40().min_w_0().child(select))
        });
        let theme = cx.theme();
        let reference = (self.model.read(cx).info().kind != SessionKind::Plan).then(|| {
            Button::new("composer-reference")
                .icon(Icon::new(IconName::AtSign))
                .xsmall()
                .ghost()
                .tooltip(labels::REFERENCE)
                .on_click(cx.listener(|this, _, window, cx| this.insert_reference(window, cx)))
        });
        let primary = if in_turn {
            Button::new("composer-stop")
                .icon(Icon::new(IconName::Square))
                .label(labels::STOP)
                .xsmall()
                .danger()
                .on_click(
                    cx.listener(|this, _, _, cx| this.model.update(cx, |model, cx| model.stop(cx))),
                )
        } else {
            Button::new("composer-send")
                .icon(Icon::new(IconName::ArrowUp))
                .label(labels::SEND)
                .xsmall()
                .primary()
                .disabled(empty)
                .tooltip(labels::send_shortcut(self.send_key))
                .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
        };
        let drop_highlight = theme.primary.opacity(DROP_HIGHLIGHT_OPACITY);
        v_flex()
            .id("composer")
            .px(px(PADDING_X))
            .py(px(PADDING_Y))
            .gap_2()
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_highlight))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.add_paths(paths.paths().to_vec(), window, cx)
            }))
            .children(chips)
            .child(textarea)
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .children(selects.into_iter().flatten())
                    .child(attach)
                    .children(reference)
                    .child(div().flex_1())
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(Icon::new(IconName::Lock).xsmall())
                            .child(labels::DRAFTS_ONLY),
                    )
                    .child(primary),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_sends_only_in_enter_mode_and_never_with_shift() {
        assert!(sends(ChatSendKey::Enter, false, false));
        assert!(!sends(ChatSendKey::Enter, false, true));
        assert!(!sends(ChatSendKey::CtrlEnter, false, false));
        assert!(!sends(ChatSendKey::CtrlEnter, false, true));
    }

    #[test]
    fn ctrl_enter_sends_in_both_modes() {
        assert!(sends(ChatSendKey::Enter, true, false));
        assert!(sends(ChatSendKey::CtrlEnter, true, false));
    }

    #[test]
    fn text_always_pastes_as_text_even_beside_an_image() {
        assert_eq!(paste_action(true, true, true), PasteAction::Text);
        assert_eq!(paste_action(true, true, false), PasteAction::Text);
        assert_eq!(paste_action(true, false, true), PasteAction::Text);
        assert_eq!(paste_action(false, false, true), PasteAction::Text);
    }

    #[test]
    fn an_image_alone_is_attached_or_refused() {
        assert_eq!(paste_action(false, true, true), PasteAction::Attach);
        assert_eq!(paste_action(false, true, false), PasteAction::Refuse);
    }
}
