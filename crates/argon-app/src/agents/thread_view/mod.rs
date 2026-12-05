mod activity;
mod comment;
mod context;
mod images;
mod items;
mod peek;
mod plan;
mod properties;
mod subagent;
mod summary;
mod tools;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use argon_core::{CHAT_ZOOM_MAX, CHAT_ZOOM_MIN, ChatDockSide, ChatLayout, ChatSide, SessionKind};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Canvas, Context, DispatchPhase, Div, Entity, FocusHandle, Focusable,
    FollowMode, Hitbox, HitboxBehavior, InteractiveElement as _, IntoElement, ListAlignment,
    ListState, MouseButton, ParentElement as _, Render, ScrollEvent, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, UniformListScrollHandle,
    Window, canvas, div, list, px, relative,
};

use super::activity::ActivitySummary;
use super::badges::status_chip;
use super::chat_layout::{self, ChatPosition};
use super::chat_style::{self, ChatStyle};
use super::composer::Composer;
use super::panel_labels as labels;
use super::session_actions::{SessionControls, resume_error, row_actions};
use super::sessions_list::subject_labels;
use super::thread_model::ThreadModel;
use crate::actions::{ChatZoomIn, ChatZoomOut, ChatZoomReset, ClosePeek};
use crate::config_watch::{self, ConfigChanged};
use crate::keymap::THREAD_VIEW_CONTEXT;
use crate::theme::density;
use crate::ui::rem_scope;
use crate::workspace::{DockPosition, Workspace};

const NARROW_WIDTH: f32 = 640.;
const TITLE_ERROR_MAX_WIDTH: f32 = 160.;
const TITLE_MIN_WIDTH: f32 = 72.;
const LIST_OVERDRAW: f32 = 600.;
const TITLE_BAR_HEIGHT: f32 = 44.;
const TITLE_BAR_GAP: f32 = 12.;
const CONTENT_PADDING_X: f32 = 16.;
const TRANSCRIPT_PADDING_Y: f32 = 14.;
const TRANSCRIPT_MAX_WIDTH: f32 = 690.;
const ITEM_GAP: f32 = 12.;
const RADIUS: f32 = 4.;
const CLOCK_TICK: Duration = Duration::from_secs(1);
const WHEEL_LINE_HEIGHT: f32 = 20.;
const WHEEL_STEP: f32 = WHEEL_LINE_HEIGHT;

pub struct ThreadView {
    model: Entity<ThreadModel>,
    composer: Option<Entity<Composer>>,
    expanded: HashSet<SharedString>,
    plan_editor: Option<plan::PlanEditor>,
    list: ListState,
    rows: Vec<Range<usize>>,
    image_presence: RefCell<HashMap<PathBuf, bool>>,
    activity_summaries: RefCell<HashMap<Range<usize>, ActivitySummary>>,
    clock: Option<Task<()>>,
    narrow: bool,
    panel_override: Option<bool>,
    chat_style: ChatStyle,
    chat_position: ChatPosition,
    focus_handle: FocusHandle,
    wheel_remainder: Rc<Cell<f32>>,
    comment_feedback: Option<(usize, comment::CommentFeedback)>,
    comment_feedback_reset: Option<Task<()>>,
    peek: Option<peek::Peek>,
    peek_rows: Option<peek::PeekRows>,
    peek_scroll: UniformListScrollHandle,
    files_read: context::FilesRead,
    _subscriptions: Vec<Subscription>,
}

impl ThreadView {
    pub fn new(model: Entity<ThreadModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let composer = model
            .read(cx)
            .is_live()
            .then(|| cx.new(|cx| Composer::new(model.clone(), window, cx)));
        let watch = config_watch::entity(cx);
        let subscriptions = vec![
            cx.observe(&model, |this, _, cx| this.sync_rows(cx)),
            cx.subscribe(&watch, |this, _, event: &ConfigChanged, cx| {
                this.refresh_chat_style(cx);
                this.refresh_chat_position(ChatPosition::of(&event.0.chat), cx);
            }),
        ];
        let list = ListState::new(0, ListAlignment::Top, px(LIST_OVERDRAW));
        list.set_follow_mode(FollowMode::Tail);
        let mut this = Self {
            model,
            composer,
            expanded: HashSet::new(),
            plan_editor: None,
            list,
            rows: Vec::new(),
            image_presence: RefCell::default(),
            activity_summaries: RefCell::default(),
            clock: None,
            narrow: false,
            panel_override: None,
            chat_style: chat_style::current(cx),
            chat_position: ChatPosition::of(&config_watch::current(cx).chat),
            focus_handle: cx.focus_handle(),
            wheel_remainder: Rc::new(Cell::new(0.)),
            comment_feedback: None,
            comment_feedback_reset: None,
            peek: None,
            peek_rows: None,
            peek_scroll: UniformListScrollHandle::new(),
            files_read: context::FilesRead::default(),
            _subscriptions: subscriptions,
        };
        this.sync_rows(cx);
        this
    }

    fn refresh_chat_style(&mut self, cx: &mut Context<Self>) {
        let style = chat_style::current(cx);
        if style != self.chat_style {
            self.chat_style = style;
            self.sync_rows(cx);
        }
    }

    fn refresh_chat_position(&mut self, position: ChatPosition, cx: &mut Context<Self>) {
        if position != self.chat_position {
            self.chat_position = position;
            if position.layout == ChatLayout::Focus {
                self.refresh_files_read(cx);
            } else {
                self.peek = None;
                self.peek_rows = None;
            }
            cx.notify();
        }
    }

    fn refresh_files_read(&mut self, cx: &App) {
        let model = self.model.read(cx);
        self.files_read.refresh(
            model.transcript().items(),
            model.info().worktree.as_deref(),
            cfg!(windows),
        );
    }

    fn sync_rows(&mut self, cx: &mut Context<Self>) {
        if self.chat_position.layout == ChatLayout::Focus {
            self.refresh_files_read(cx);
        }
        self.activity_summaries.get_mut().clear();
        let rows = items::group_rows(self.model.read(cx).transcript().items());
        let count = rows.len() + 1;
        let shown = self.list.item_count();
        if count > shown {
            self.list.splice(shown..shown, count - shown);
        } else if count < shown {
            self.list.reset(count);
            self.image_presence.get_mut().clear();
        }
        self.rows = rows;
        self.list.remeasure_items(0..count);
        self.sync_clock(cx);
        cx.notify();
    }

    fn sync_clock(&mut self, cx: &mut Context<Self>) {
        let running = self.model.read(cx).transcript().running_subagents() > 0;
        match (running, self.clock.is_some()) {
            (true, false) => {
                self.clock = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(CLOCK_TICK).await;
                        let ticking = this.update(cx, |this, cx| {
                            let running = this.model.read(cx).transcript().running_subagents() > 0;
                            if running {
                                cx.notify();
                            } else {
                                this.clock = None;
                            }
                            running
                        });
                        if !matches!(ticking, Ok(true)) {
                            return;
                        }
                    }
                }));
            }
            (false, true) => self.clock = None,
            _ => {}
        }
    }

    pub fn initial_focus_handle(&self, cx: &App) -> FocusHandle {
        self.live_composer(cx).map_or_else(
            || self.focus_handle.clone(),
            |composer| composer.read(cx).input_focus_handle(cx),
        )
    }

    pub(super) fn is_expanded(&self, key: &str) -> bool {
        self.expanded.contains(key)
    }

    pub(super) fn toggle(&mut self, key: SharedString, row: usize, cx: &mut Context<Self>) {
        self.list.pause_following_tail();
        if !self.expanded.remove(&key) {
            self.expanded.insert(key);
        }
        self.list.remeasure_items(row..row + 1);
        cx.notify();
    }

    fn live_composer(&self, cx: &App) -> Option<&Entity<Composer>> {
        self.composer
            .as_ref()
            .filter(|_| self.model.read(cx).is_live())
    }

    fn panel_visible(&self) -> bool {
        self.panel_override.unwrap_or(!self.narrow)
    }

    fn set_narrow(&mut self, narrow: bool, cx: &mut Context<Self>) {
        if self.narrow == narrow {
            return;
        }
        self.narrow = narrow;
        self.panel_override = None;
        self.sync_composer(cx);
        cx.notify();
    }

    fn toggle_panel(&mut self, cx: &mut Context<Self>) {
        self.panel_override = Some(!self.panel_visible());
        self.sync_composer(cx);
        cx.notify();
    }

    fn sync_composer(&self, cx: &mut Context<Self>) {
        let inline = !self.panel_visible();
        if let Some(composer) = &self.composer {
            composer.update(cx, |composer, cx| composer.set_inline_selects(inline, cx));
        }
    }

    fn width_probe(&self, cx: &Context<Self>) -> Canvas<()> {
        let view = cx.weak_entity();
        let narrow = self.narrow;
        canvas(
            move |bounds, window, cx| {
                let measured = bounds.size.width < px(NARROW_WIDTH);
                if measured != narrow {
                    window.defer(cx, move |_, cx| {
                        let _ = view.update(cx, |this, cx| this.set_narrow(measured, cx));
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    fn zoom_wheel(&self) -> Canvas<Hitbox> {
        let remainder = self.wheel_remainder.clone();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                let remainder = remainder.clone();
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture
                        || !event.modifiers.control
                        || !hitbox.is_hovered(window)
                    {
                        return;
                    }
                    cx.stop_propagation();
                    let delta = f32::from(event.delta.pixel_delta(px(WHEEL_LINE_HEIGHT)).y);
                    let (steps, rest) = wheel_steps(remainder.get(), delta);
                    remainder.set(rest);
                    if steps != 0 {
                        chat_style::zoom_by(steps, cx);
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    fn zoom_control(&self, cx: &App) -> Div {
        let zoom = self.chat_style.zoom;
        let theme = cx.theme();
        h_flex()
            .flex_none()
            .gap_0p5()
            .items_center()
            .child(
                Button::new("agent-thread-zoom-out")
                    .label(labels::CHAT_ZOOM_OUT_LABEL)
                    .xsmall()
                    .ghost()
                    .disabled(zoom <= CHAT_ZOOM_MIN)
                    .tooltip(labels::CHAT_ZOOM_OUT)
                    .on_click(|_, _, cx| chat_style::zoom_by(-1, cx)),
            )
            .child(
                div()
                    .id("agent-thread-zoom-reset")
                    .px_1()
                    .text_xs()
                    .font_family(theme.mono_font_family.clone())
                    .text_color(theme.muted_foreground)
                    .cursor_pointer()
                    .on_click(|_, _, cx| chat_style::reset_zoom(cx))
                    .child(labels::zoom_percent(zoom)),
            )
            .child(
                Button::new("agent-thread-zoom-in")
                    .label(labels::CHAT_ZOOM_IN_LABEL)
                    .xsmall()
                    .ghost()
                    .disabled(zoom >= CHAT_ZOOM_MAX)
                    .tooltip(labels::CHAT_ZOOM_IN)
                    .on_click(|_, _, cx| chat_style::zoom_by(1, cx)),
            )
    }

    fn position_control(&self, cx: &App) -> Option<Div> {
        let position = self.chat_position;
        Some(match position.layout {
            ChatLayout::Dock => {
                let options = DOCK_OPTIONS.map(|(side, icon, label)| PositionOption {
                    id: "agent-thread-dock",
                    icon,
                    label,
                    selected: side == position.dock_side,
                    apply: Rc::new(move |cx: &mut App| set_dock_side(side, cx)),
                });
                let dock = chat_layout::dock_position(position.dock_side);
                let session_id = self.model.read(cx).info().session_id.clone();
                let collapse = Button::new("agent-thread-collapse-dock")
                    .icon(Icon::new(IconName::Minimize))
                    .xsmall()
                    .ghost()
                    .when(!self.narrow, |button| button.label(labels::COLLAPSE_DOCK))
                    .tooltip(labels::collapse_dock_tooltip(dock.shortcut()))
                    .on_click(move |_, window, cx| collapse_dock(&session_id, dock, window, cx));
                position_options(&options, self.narrow).child(collapse)
            }
            ChatLayout::Focus | ChatLayout::Drawer | ChatLayout::PrTab => return None,
            ChatLayout::Side => {
                let options = SIDE_OPTIONS.map(|(side, icon, label)| PositionOption {
                    id: "agent-thread-side",
                    icon,
                    label,
                    selected: side == position.side,
                    apply: Rc::new(move |cx: &mut App| set_side(side, cx)),
                });
                position_options(&options, self.narrow)
            }
        })
    }

    fn session_controls(&self, cx: &App) -> SessionControls {
        let model = self.model.read(cx);
        let info = model.info();
        SessionControls {
            id: info.session_id.clone(),
            status: model.card_status(),
            resume: model.resume_action(),
            worktree: info.worktree.clone(),
        }
    }

    fn title_bar(&self, title: SharedString, panel_visible: bool, cx: &mut Context<Self>) -> Div {
        let toggle = Button::new("agent-thread-toggle-panel")
            .icon(Icon::new(IconName::PanelRight))
            .xsmall()
            .ghost()
            .selected(panel_visible)
            .tooltip(labels::SESSION_DETAILS)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_panel(cx)));
        let controls = (!panel_visible && !self.narrow).then(|| {
            let controls = self.session_controls(cx);
            let error = resume_error(&controls, cx).map(|error| {
                div()
                    .min_w_0()
                    .max_w(px(TITLE_ERROR_MAX_WIDTH))
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(error)
            });
            h_flex()
                .flex_none()
                .gap_1p5()
                .items_center()
                .children(error)
                .child(row_actions(&controls, "thread-bar", cx))
        });
        let status = self.model.read(cx).card_status();
        let running_subagents = self.model.read(cx).transcript().running_subagents();
        let subagents = (running_subagents > 0).then(|| {
            div()
                .flex_none()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "· {}",
                    labels::running_with_subagents(running_subagents)
                ))
        });
        let zoom = self.zoom_control(cx);
        let position = self.position_control(cx);
        h_flex()
            .flex_none()
            .h(px(density::scaled(TITLE_BAR_HEIGHT, cx)))
            .px(px(CONTENT_PADDING_X))
            .gap(px(TITLE_BAR_GAP))
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(status_chip(status, cx))
            .children(subagents)
            .child(
                div()
                    .flex_1()
                    .min_w(px(TITLE_MIN_WIDTH))
                    .truncate()
                    .font_semibold()
                    .child(title),
            )
            .children(controls)
            .child(zoom)
            .children(position)
            .child(toggle)
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let error = self.model.read(cx).action_error().cloned().map(|error| {
            h_flex()
                .px(px(CONTENT_PADDING_X))
                .py_1()
                .gap_2()
                .items_center()
                .text_xs()
                .text_color(theme.danger)
                .child(div().flex_1().min_w_0().child(error))
                .child(
                    Button::new("agent-thread-dismiss-error")
                        .icon(Icon::new(IconName::X))
                        .xsmall()
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.model.update(cx, |model, cx| model.dismiss_error(cx))
                        })),
                )
        });
        let body = match self.live_composer(cx) {
            Some(composer) => composer.clone().into_any_element(),
            None => div()
                .px(px(CONTENT_PADDING_X))
                .py_2p5()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(labels::SESSION_ENDED)
                .into_any_element(),
        };
        v_flex()
            .flex_none()
            .border_t_1()
            .border_color(theme.border)
            .children(error)
            .child(
                div()
                    .w_full()
                    .max_w(chat_style::transcript_width(
                        TRANSCRIPT_MAX_WIDTH + 2. * CONTENT_PADDING_X,
                    ))
                    .mx_auto()
                    .child(body),
            )
    }
}

const SIDE_OPTIONS: [(ChatSide, IconName, &str); 3] = [
    (
        ChatSide::Right,
        IconName::PanelRight,
        labels::CHAT_SIDE_RIGHT,
    ),
    (
        ChatSide::Bottom,
        IconName::PanelBottom,
        labels::CHAT_SIDE_BOTTOM,
    ),
    (ChatSide::Tab, IconName::Maximize, labels::CHAT_SIDE_TAB),
];

const DOCK_OPTIONS: [(ChatDockSide, IconName, &str); 3] = [
    (
        ChatDockSide::Left,
        IconName::PanelLeft,
        labels::CHAT_DOCK_LEFT,
    ),
    (
        ChatDockSide::Bottom,
        IconName::PanelBottom,
        labels::CHAT_DOCK_BOTTOM,
    ),
    (
        ChatDockSide::Right,
        IconName::PanelRight,
        labels::CHAT_DOCK_RIGHT,
    ),
];

#[derive(Clone)]
struct PositionOption {
    id: &'static str,
    icon: IconName,
    label: &'static str,
    selected: bool,
    apply: Rc<dyn Fn(&mut App)>,
}

fn position_options(options: &[PositionOption], narrow: bool) -> Div {
    let row = h_flex().flex_none().gap_0p5().items_center();
    if narrow {
        return row.child(position_menu(options));
    }
    row.children(options.iter().enumerate().map(|(ix, option)| {
        let apply = option.apply.clone();
        Button::new((option.id, ix))
            .icon(Icon::new(option.icon))
            .xsmall()
            .ghost()
            .selected(option.selected)
            .tooltip(option.label)
            .on_click(move |_, _, cx| apply(cx))
    }))
}

fn position_menu(options: &[PositionOption]) -> impl IntoElement {
    let current = options
        .iter()
        .find(|option| option.selected)
        .or_else(|| options.first());
    let icon = current.map_or(IconName::PanelRight, |option| option.icon);
    let id = current.map_or("agent-thread-position", |option| option.id);
    let items = options.to_vec();
    Button::new((id, options.len()))
        .icon(Icon::new(icon))
        .xsmall()
        .ghost()
        .tooltip(labels::CHAT_POSITION)
        .dropdown_menu(move |menu, _, _| {
            items.iter().fold(menu, |menu, option| {
                let apply = option.apply.clone();
                menu.item(
                    PopupMenuItem::new(option.label)
                        .icon(Icon::new(option.icon))
                        .checked(option.selected)
                        .on_click(move |_, _, cx| apply(cx)),
                )
            })
        })
}

fn set_side(side: ChatSide, cx: &mut App) {
    if config_watch::current(cx).chat.side != side {
        config_watch::update(cx, |config| config.chat.side = side);
    }
}

fn set_dock_side(side: ChatDockSide, cx: &mut App) {
    if config_watch::current(cx).chat.dock_side != side {
        config_watch::update(cx, |config| config.chat.dock_side = side);
    }
}

fn collapse_dock(session_id: &str, fallback: DockPosition, window: &mut Window, cx: &mut App) {
    let Some(workspace) = Workspace::global(cx) else {
        return;
    };
    _ = workspace.update(cx, |workspace, cx| {
        let dock = workspace.session_dock(session_id, cx).unwrap_or(fallback);
        workspace.toggle_dock(dock, window, cx);
    });
}

fn wheel_steps(remainder: f32, delta: f32) -> (i16, f32) {
    let carried = if remainder * delta < 0. {
        0.
    } else {
        remainder
    };
    let total = carried + delta;
    let steps = (total / WHEEL_STEP).trunc();
    (steps as i16, total - steps * WHEEL_STEP)
}

impl Focusable for ThreadView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ThreadView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let info = self.model.read(cx).info();
        let kind = info.kind;
        let (title, reference) = subject_labels(&info.pr, kind, info.number, cx);
        let panel_visible = self.panel_visible();
        let focus = self.chat_position.layout == ChatLayout::Focus;
        let context = (focus && panel_visible)
            .then(|| self.context_block(title.clone(), reference.clone(), cx));
        let peek = (focus && kind == SessionKind::Review)
            .then(|| self.peek_overlay(cx))
            .flatten();
        let title_bar = self.title_bar(title, panel_visible, cx);
        let properties = panel_visible.then(|| self.properties(reference, context, cx));
        let footer = self.footer(cx);
        let probe = self.width_probe(cx);
        let wheel = self.zoom_wheel();
        let view = cx.weak_entity();
        let rows = list(self.list.clone(), move |ix, _, cx| {
            view.update(cx, |this, cx| this.render_row(ix, cx))
                .unwrap_or_else(|_| div().into_any_element())
        })
        .size_full();
        let style = &self.chat_style;
        let conversation = rem_scope(
            style.rem_size,
            v_flex()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .pt(px(TRANSCRIPT_PADDING_Y))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                if !this.focus_handle.contains_focused(window, cx) {
                                    this.focus_handle.focus(window, cx);
                                }
                            }),
                        )
                        .font_family(style.font_family.clone())
                        .line_height(relative(style.line_height))
                        .child(wheel)
                        .child(rows),
                )
                .child(footer),
        );
        let conversation = v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .child(conversation)
            .children(peek);
        h_flex()
            .track_focus(&self.focus_handle)
            .key_context(THREAD_VIEW_CONTEXT)
            .on_action(cx.listener(|_, _: &ChatZoomIn, _, cx| chat_style::zoom_by(1, cx)))
            .on_action(cx.listener(|_, _: &ChatZoomOut, _, cx| chat_style::zoom_by(-1, cx)))
            .on_action(cx.listener(|_, _: &ChatZoomReset, _, cx| chat_style::reset_zoom(cx)))
            .on_action(cx.listener(|this, _: &ClosePeek, _, cx| {
                if !this.close_peek(cx) {
                    cx.propagate();
                }
            }))
            .relative()
            .size_full()
            .child(probe)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(title_bar)
                    .child(conversation),
            )
            .children(properties)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_accumulates_small_deltas_into_steps() {
        let (steps, rest) = wheel_steps(0., WHEEL_STEP * 0.6);
        assert_eq!(steps, 0);
        let (steps, rest) = wheel_steps(rest, WHEEL_STEP * 0.6);
        assert_eq!(steps, 1);
        assert!((rest - WHEEL_STEP * 0.2).abs() < 1e-4);
    }

    #[test]
    fn wheel_remainder_resets_when_the_direction_changes() {
        let (_, rest) = wheel_steps(0., WHEEL_STEP * 0.9);
        let (steps, rest) = wheel_steps(rest, -WHEEL_STEP * 0.5);
        assert_eq!(steps, 0);
        assert!((rest + WHEEL_STEP * 0.5).abs() < 1e-4);
        let (steps, _) = wheel_steps(rest, -WHEEL_STEP * 0.6);
        assert_eq!(steps, -1);
    }

    #[test]
    fn wheel_emits_several_steps_for_a_large_delta() {
        let (steps, rest) = wheel_steps(0., -WHEEL_STEP * 3.5);
        assert_eq!(steps, -3);
        assert!((rest + WHEEL_STEP * 0.5).abs() < 1e-4);
    }
}
