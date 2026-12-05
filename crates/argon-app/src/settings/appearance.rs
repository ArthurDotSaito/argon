use argon_core::{
    CHAT_ZOOM_MAX, CHAT_ZOOM_MIN, CHAT_ZOOM_STEP, ChatCfg, ChatDockSide, ChatLayout,
    ChatLineHeight, ChatSendKey, ChatSide, Config, Density, ThemeChoice,
};
use gpui_kit::component::button::{Button, ButtonGroup};
use gpui_kit::component::radio::{Radio, RadioGroup};
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, px, relative,
};

use super::labels;
use super::ui::{card, field, section};
use crate::agents::Choice;
use crate::agents::chat_layout::{self, ChatPosition};
use crate::agents::chat_style::{self, BODY_TEXT, BODY_TEXT_PX};
use crate::config_watch;
use crate::ui::rem_scope;

const THEMES: [(ThemeChoice, &str); 3] = [
    (ThemeChoice::OneDark, labels::ONE_DARK),
    (ThemeChoice::OneLight, labels::ONE_LIGHT),
    (ThemeChoice::System, labels::SYSTEM),
];

const DENSITIES: [(Density, &str); 2] = [
    (Density::Compact, labels::COMPACT),
    (Density::Comfortable, labels::COMFORTABLE),
];

const LINE_HEIGHTS: [(ChatLineHeight, &str); 3] = [
    (ChatLineHeight::Compact, labels::COMPACT),
    (ChatLineHeight::Normal, labels::LINE_NORMAL),
    (ChatLineHeight::Relaxed, labels::LINE_RELAXED),
];

const SIDES: [(ChatSide, &str); 3] = [
    (ChatSide::Right, labels::SIDE_RIGHT),
    (ChatSide::Bottom, labels::SIDE_BOTTOM),
    (ChatSide::Tab, labels::SIDE_TAB),
];

const DOCK_SIDES: [(ChatDockSide, &str); 3] = [
    (ChatDockSide::Left, labels::SIDE_LEFT),
    (ChatDockSide::Bottom, labels::SIDE_BOTTOM),
    (ChatDockSide::Right, labels::SIDE_RIGHT),
];

const SEND_KEYS: [(ChatSendKey, &str); 2] = [
    (ChatSendKey::Enter, labels::SEND_ENTER),
    (ChatSendKey::CtrlEnter, labels::SEND_CTRL_ENTER),
];

const FONT_SELECT_WIDTH: f32 = 280.;
const SLIDER_WIDTH: f32 = 220.;

type FontSelect = Entity<SelectState<SearchableVec<Choice>>>;
type LayoutSelect = Entity<SelectState<Vec<Choice>>>;

fn choice_group<T: Copy + PartialEq + 'static>(
    id: &'static str,
    options: &'static [(T, &'static str)],
    current: T,
    apply: fn(&mut argon_core::Config, T),
) -> RadioGroup {
    RadioGroup::horizontal(id)
        .selected_index(options.iter().position(|(value, _)| *value == current))
        .children(
            options
                .iter()
                .enumerate()
                .map(|(ix, (_, label))| Radio::new((id, ix)).label(*label)),
        )
        .on_click(move |ix, _, cx| {
            if let Some((value, _)) = options.get(*ix) {
                let value = *value;
                config_watch::update(cx, |config| apply(config, value));
            }
        })
}

fn segmented<T: Copy + PartialEq + 'static>(
    id: &'static str,
    options: &'static [(T, &'static str)],
    current: T,
    apply: fn(&mut argon_core::Config, T),
) -> ButtonGroup {
    ButtonGroup::new(id)
        .small()
        .outline()
        .children(options.iter().enumerate().map(|(ix, (value, label))| {
            Button::new((id, ix))
                .label(*label)
                .selected(*value == current)
        }))
        .on_click(move |selected: &Vec<usize>, _, cx| {
            let value = selected.first().and_then(|ix| options.get(*ix));
            if let Some((value, _)) = value {
                let value = *value;
                config_watch::update(cx, |config| apply(config, value));
            }
        })
}

fn layout_select(
    chat: &ChatCfg,
    window: &mut Window,
    cx: &mut Context<AppearanceSection>,
) -> LayoutSelect {
    let choices: Vec<Choice> = chat_layout::available()
        .iter()
        .map(|layout| {
            Choice::new(
                chat_layout::layout_key(*layout),
                labels::chat_layout(*layout),
            )
        })
        .collect();
    let selected = chat_layout::layout_key(chat_layout::effective(chat)).to_owned();
    cx.new(|cx| {
        let mut state = SelectState::new(choices, None, window, cx);
        state.set_selected_value(&selected, window, cx);
        state
    })
}

fn font_select(
    default_label: String,
    fonts: &[String],
    selected: &str,
    window: &mut Window,
    cx: &mut Context<AppearanceSection>,
) -> FontSelect {
    let choices: Vec<Choice> = std::iter::once(Choice::new(String::new(), default_label))
        .chain(
            fonts
                .iter()
                .map(|font| Choice::new(font.clone(), font.clone())),
        )
        .collect();
    let selected = selected.to_owned();
    cx.new(|cx| {
        let mut state =
            SelectState::new(SearchableVec::new(choices), None, window, cx).searchable(true);
        state.set_selected_value(&selected, window, cx);
        state
    })
}

fn persist_zoom(zoom: u16, cx: &mut App) {
    if config_watch::current(cx).chat.zoom != zoom {
        config_watch::update(cx, |config| config.chat.zoom = zoom);
    }
}

fn zoom_value(value: f32) -> u16 {
    value
        .round()
        .clamp(f32::from(CHAT_ZOOM_MIN), f32::from(CHAT_ZOOM_MAX)) as u16
}

pub struct AppearanceSection {
    font: FontSelect,
    mono_font: FontSelect,
    zoom: Entity<SliderState>,
    live_zoom: Option<u16>,
    layout: LayoutSelect,
    _subscriptions: Vec<Subscription>,
}

impl AppearanceSection {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let chat = config_watch::current(cx).chat;
        let fonts = chat_style::font_choices(cx);
        let (sans, mono) = {
            let theme = cx.theme();
            (theme.font_family.clone(), theme.mono_font_family.clone())
        };
        let font = font_select(
            labels::default_font(&sans),
            &fonts,
            &chat.font_family,
            window,
            cx,
        );
        let mono_font = font_select(
            labels::default_font(&mono),
            &fonts,
            &chat.mono_font_family,
            window,
            cx,
        );
        let zoom = cx.new(|_| {
            SliderState::new()
                .min(f32::from(CHAT_ZOOM_MIN))
                .max(f32::from(CHAT_ZOOM_MAX))
                .step(f32::from(CHAT_ZOOM_STEP))
                .default_value(f32::from(chat.zoom()))
        });
        let layout = layout_select(&chat, window, cx);
        let subscriptions = vec![
            cx.subscribe(&layout, |_, _, event: &SelectEvent<Vec<Choice>>, cx| {
                let SelectEvent::Confirm(key) = event;
                let layout = key.as_deref().and_then(chat_layout::layout_from_key);
                if let Some(layout) = layout
                    && config_watch::current(cx).chat.layout != layout
                {
                    config_watch::update(cx, |config| config.chat.layout = layout);
                }
            }),
            cx.subscribe(
                &font,
                |_, _, event: &SelectEvent<SearchableVec<Choice>>, cx| {
                    let SelectEvent::Confirm(family) = event;
                    let family = family.clone().unwrap_or_default();
                    config_watch::update(cx, |config| config.chat.font_family = family);
                },
            ),
            cx.subscribe(
                &mono_font,
                |_, _, event: &SelectEvent<SearchableVec<Choice>>, cx| {
                    let SelectEvent::Confirm(family) = event;
                    let family = family.clone().unwrap_or_default();
                    config_watch::update(cx, |config| config.chat.mono_font_family = family);
                },
            ),
            cx.subscribe(&zoom, |this, _, event: &SliderEvent, cx| {
                match event {
                    SliderEvent::Change(value) => this.live_zoom = Some(zoom_value(value.end())),
                    SliderEvent::Release(value) => {
                        this.live_zoom = None;
                        persist_zoom(zoom_value(value.end()), cx);
                    }
                }
                cx.notify();
            }),
            cx.observe(&zoom, |this, slider, cx| {
                let zoom = zoom_value(slider.read(cx).value().end());
                let shown = this
                    .live_zoom
                    .unwrap_or_else(|| config_watch::current(cx).chat.zoom());
                if zoom != shown {
                    this.live_zoom = None;
                    persist_zoom(zoom, cx);
                    cx.notify();
                }
            }),
        ];
        Self {
            font,
            mono_font,
            zoom,
            live_zoom: None,
            layout,
            _subscriptions: subscriptions,
        }
    }

    pub fn config_changed(&mut self, config: &Config, window: &mut Window, cx: &mut Context<Self>) {
        let chat = &config.chat;
        for (select, family) in [
            (&self.font, &chat.font_family),
            (&self.mono_font, &chat.mono_font_family),
        ] {
            if select.read(cx).selected_value() != Some(family) {
                select.update(cx, |select, cx| {
                    select.set_selected_value(family, window, cx)
                });
            }
        }
        let layout = chat_layout::layout_key(chat_layout::effective(chat)).to_owned();
        if self.layout.read(cx).selected_value() != Some(&layout) {
            self.layout.update(cx, |select, cx| {
                select.set_selected_value(&layout, window, cx)
            });
        }
        let zoom = f32::from(chat.zoom());
        if self.zoom.read(cx).value().end() != zoom {
            self.zoom
                .update(cx, |slider, cx| slider.set_value(zoom, window, cx));
        }
        cx.notify();
    }

    fn chat_card(&self, chat: &ChatCfg, cx: &App) -> Div {
        let zoom = self.live_zoom.unwrap_or_else(|| chat.zoom());
        let style = chat_style::current(cx).with_zoom(zoom);
        let theme = cx.theme();
        let font_control = |select: &FontSelect| {
            div().w(px(FONT_SELECT_WIDTH)).child(
                Select::new(select)
                    .small()
                    .search_placeholder(labels::SEARCH_FONT),
            )
        };
        let size = h_flex()
            .gap_3()
            .items_center()
            .child(div().w(px(SLIDER_WIDTH)).child(Slider::new(&self.zoom)))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(labels::chat_size(zoom, BODY_TEXT_PX)),
            );
        let line_height = choice_group(
            "settings-chat-line-height",
            &LINE_HEIGHTS,
            chat.line_height,
            |config, value| config.chat.line_height = value,
        );
        let send_key = choice_group(
            "settings-chat-send-key",
            &SEND_KEYS,
            chat.send_key,
            |config, value| config.chat.send_key = value,
        );
        let position = ChatPosition::of(chat);
        let layout = div()
            .w(px(FONT_SELECT_WIDTH))
            .child(Select::new(&self.layout).small());
        let side = match position.layout {
            ChatLayout::Dock => Some(field(
                labels::CHAT_DOCK_SIDE,
                segmented(
                    "settings-chat-dock-side",
                    &DOCK_SIDES,
                    position.dock_side,
                    |config, value| config.chat.dock_side = value,
                ),
                cx,
            )),
            ChatLayout::Focus => None,
            ChatLayout::Side | ChatLayout::Drawer | ChatLayout::PrTab => Some(field(
                labels::CHAT_SIDE,
                segmented(
                    "settings-chat-side",
                    &SIDES,
                    position.side,
                    |config, value| config.chat.side = value,
                ),
                cx,
            )),
        };
        let preview = div()
            .p_3()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .child(rem_scope(
                style.rem_size,
                div()
                    .font_family(style.font_family.clone())
                    .line_height(relative(style.line_height))
                    .text_size(BODY_TEXT)
                    .child(chat_style::markdown(
                        SharedString::from("settings-chat-preview"),
                        labels::CHAT_PREVIEW_TEXT,
                        &style,
                    )),
            ));
        let restore = Button::new("settings-chat-restore")
            .label(labels::RESTORE)
            .small()
            .outline()
            .on_click(|_, _, cx| {
                config_watch::update(cx, |config| config.chat = ChatCfg::default());
            });
        card(cx)
            .child(field(labels::CHAT_FONT, font_control(&self.font), cx))
            .child(field(
                labels::CHAT_MONO_FONT,
                font_control(&self.mono_font),
                cx,
            ))
            .child(field(labels::CHAT_SIZE, size, cx))
            .child(field(labels::CHAT_LINE_HEIGHT, line_height, cx))
            .child(field(labels::CHAT_POSITION, layout, cx))
            .children(side)
            .child(field(labels::CHAT_SEND_KEY, send_key, cx))
            .child(field(labels::CHAT_PREVIEW, preview, cx))
            .child(h_flex().child(div().flex_1()).child(restore))
    }
}

impl Render for AppearanceSection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let config = config_watch::current(cx);
        let current = config.appearance;
        let theme = choice_group("settings-theme", &THEMES, current.theme, |config, value| {
            config.appearance.theme = value
        });
        let density = choice_group(
            "settings-density",
            &DENSITIES,
            current.density,
            |config, value| config.appearance.density = value,
        );
        let chat = self.chat_card(&config.chat, cx);
        v_flex()
            .w_full()
            .gap_5()
            .child(
                section(labels::APPEARANCE, labels::APPEARANCE_HINT, cx).child(
                    card(cx).child(field(labels::THEME, theme, cx)).child(field(
                        labels::DENSITY,
                        density,
                        cx,
                    )),
                ),
            )
            .child(section(labels::CHAT, labels::CHAT_HINT, cx).child(chat))
    }
}

pub fn notifications(cx: &App) -> Div {
    let current = config_watch::current(cx).notifications;
    let needs_you = Switch::new("settings-notify-needs-you")
        .checked(current.needs_you)
        .small()
        .label(labels::NOTIFY_NEEDS_YOU)
        .on_click(|on, _, cx| {
            let on = *on;
            config_watch::update(cx, |config| config.notifications.needs_you = on);
        });
    let agents = Switch::new("settings-notify-agents")
        .checked(current.agent_events)
        .small()
        .label(labels::NOTIFY_AGENTS)
        .on_click(|on, _, cx| {
            let on = *on;
            config_watch::update(cx, |config| config.notifications.agent_events = on);
        });
    section(labels::NOTIFICATIONS, labels::NOTIFICATIONS_HINT, cx)
        .child(card(cx).child(v_flex().gap_2().child(needs_you).child(agents)))
}
