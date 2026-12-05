use std::collections::HashMap;

use argon_core::{ChatLayout, PrKey, SessionKind};
use chrono::Utc;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::resizable::HandleEdge;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, resize_handle, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Axis, Canvas, Context, Div, DragMoveEvent, Empty, Entity,
    EventEmitter, Focusable as _, Global, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseUpEvent, ParentElement as _, Pixels, Render, Stateful, Styled as _,
    Subscription, Window, canvas, div, px, relative,
};

use super::agent_bar::AgentBar;
use super::card_status::CardStatus;
use super::catalog::SessionCatalog;
use super::chat_layout::current_layout;
use super::panel_labels as labels;
use super::session_tab::SessionTab;
use super::sessions::AgentSessions;
use super::sessions_list::SessionCard;
use crate::center::CenterItem;
use crate::keymap::AGENT_CHAT_CONTEXT;
use crate::pr::labels::session_kind;
use crate::ui::ago;
use crate::workspace::Workspace;

pub const PR_KINDS: [SessionKind; 2] = [SessionKind::Review, SessionKind::Summary];
pub const ISSUE_KINDS: [SessionKind; 1] = [SessionKind::Plan];

const DRAWER_SHARE: f32 = 0.6;
const DRAWER_MIN_HEIGHT: f32 = 240.;
const DRAWER_TOP_GAP: f32 = 120.;
const INITIAL_SCREEN_HEIGHT: f32 = 800.;
const EMPTY_MAX_WIDTH: f32 = 420.;

pub fn drawer_height(chosen: Option<f32>, screen: f32) -> f32 {
    let available = (screen - DRAWER_TOP_GAP).max(0.);
    chosen
        .unwrap_or(screen * DRAWER_SHARE)
        .max(DRAWER_MIN_HEIGHT)
        .min(available)
}

fn selection_after(current: Option<&str>, sessions: &[&str]) -> Option<String> {
    current
        .filter(|id| sessions.contains(id))
        .or_else(|| sessions.first().copied())
        .map(str::to_owned)
}

#[derive(Default)]
struct DrawerHeight(Option<f32>);

impl Global for DrawerHeight {}

fn chosen_height(cx: &App) -> Option<f32> {
    cx.try_global::<DrawerHeight>().and_then(|height| height.0)
}

#[derive(Clone)]
struct DrawerResize;

impl Render for DrawerResize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

pub enum SubjectAgentEvent {
    Expanded,
    Collapsed,
}

fn hands_back(visible: bool, live: bool) -> bool {
    visible || live
}

fn is_hosted(layout: ChatLayout) -> bool {
    matches!(layout, ChatLayout::Drawer | ChatLayout::PrTab)
}

#[derive(PartialEq)]
struct Snapshot {
    selected: Option<String>,
    active: bool,
    expanded: bool,
    sessions: Vec<(String, CardStatus)>,
}

pub struct SubjectAgent {
    subject: PrKey,
    kinds: &'static [SessionKind],
    catalog: Option<Entity<SessionCatalog>>,
    layout: ChatLayout,
    cards: Vec<SessionCard>,
    selected: Option<String>,
    active: bool,
    expanded: bool,
    tabs: HashMap<String, Entity<SessionTab>>,
    bar: Option<Entity<AgentBar>>,
    takeover: Option<String>,
    focus_pending: bool,
    screen_height: f32,
    resize_origin: Option<(Pixels, f32)>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SubjectAgentEvent> for SubjectAgent {}

impl SubjectAgent {
    pub fn new(subject: PrKey, kinds: &'static [SessionKind], cx: &mut Context<Self>) -> Self {
        let catalog = SessionCatalog::global(cx);
        let subscriptions = catalog
            .iter()
            .map(|catalog| cx.observe(catalog, |this, _, cx| this.sync(cx)))
            .collect();
        let mut this = Self {
            subject,
            kinds,
            catalog,
            layout: current_layout(cx),
            cards: Vec::new(),
            selected: None,
            active: false,
            expanded: false,
            tabs: HashMap::new(),
            bar: None,
            takeover: None,
            focus_pending: false,
            screen_height: INITIAL_SCREEN_HEIGHT,
            resize_origin: None,
            _subscriptions: subscriptions,
        };
        this.sync(cx);
        this
    }

    fn compute_cards(&self, cx: &App) -> Vec<SessionCard> {
        self.catalog
            .as_ref()
            .map(|catalog| {
                catalog
                    .read(cx)
                    .subject_sessions(&self.subject, self.kinds, Utc::now(), cx)
            })
            .unwrap_or_default()
    }

    pub fn cards(&self) -> &[SessionCard] {
        &self.cards
    }

    pub fn is_showing(&self, session_id: &str) -> bool {
        let selected = self.selected.as_deref() == Some(session_id);
        match self.layout {
            ChatLayout::Drawer => selected,
            ChatLayout::PrTab => selected && self.active,
            ChatLayout::Side | ChatLayout::Dock | ChatLayout::Focus => false,
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            selected: self.selected.clone(),
            active: self.active,
            expanded: self.expanded,
            sessions: self
                .cards
                .iter()
                .map(|card| (card.id.clone(), card.status))
                .collect(),
        }
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        let before = self.snapshot();
        self.cards = self.compute_cards(cx);
        let loaded = self
            .catalog
            .as_ref()
            .is_some_and(|catalog| catalog.read(cx).is_loaded());
        if loaded {
            let ids: Vec<&str> = self.cards.iter().map(|card| card.id.as_str()).collect();
            self.tabs.retain(|id, _| ids.contains(&id.as_str()));
            self.selected = selection_after(self.selected.as_deref(), &ids);
            if self.selected.is_none() {
                self.active = false;
                self.expanded = false;
            }
        }
        if self.snapshot() != before {
            cx.notify();
        }
    }

    pub fn set_layout(&mut self, layout: ChatLayout, cx: &mut Context<Self>) {
        self.layout = layout;
        if layout != ChatLayout::Drawer {
            self.bar = None;
            self.expanded = false;
        }
        if !is_hosted(layout) {
            self.tabs.clear();
        }
        cx.notify();
    }

    pub fn select(&mut self, session_id: &str, cx: &mut Context<Self>) {
        self.selected = Some(session_id.to_owned());
        self.active = true;
        cx.notify();
    }

    pub fn show(&mut self, session_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.select(session_id, cx);
        self.focus_chat(window, cx);
    }

    pub fn release(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let live = self.selected.as_deref().is_some_and(|id| {
            AgentSessions::global(cx)
                .and_then(|sessions| sessions.read(cx).thread(id))
                .is_some_and(|model| model.read(cx).card_status().is_active())
        });
        let handed = self
            .selected
            .clone()
            .filter(|_| hands_back(self.active, live));
        self.active = false;
        self.expanded = false;
        self.tabs.clear();
        self.bar = None;
        cx.notify();
        handed
    }

    pub fn focus_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected.as_deref()
            && Self::has_panel(id, cx)
        {
            self.focus_pending = true;
            self.active = true;
            cx.notify();
            return;
        }
        if let Some(tab) = self.selected_tab(window, cx) {
            self.active = true;
            tab.read(cx).focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    pub fn open_drawer(&mut self, cx: &mut Context<Self>) {
        if self.selected.is_some() {
            self.expanded = true;
            self.active = true;
            cx.notify();
        }
    }

    pub fn expand(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_drawer(cx);
        if self.expanded {
            self.focus_chat(window, cx);
        }
    }

    pub fn collapse(&mut self, cx: &mut Context<Self>) {
        if self.expanded {
            self.expanded = false;
            self.active = false;
            cx.notify();
        }
    }

    pub fn conceal(&mut self, cx: &mut Context<Self>) {
        if self.active {
            self.active = false;
            cx.notify();
        }
    }

    pub(super) fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.expanded {
            self.collapse(cx);
            cx.emit(SubjectAgentEvent::Collapsed);
        } else {
            self.expand(window, cx);
            if self.expanded {
                cx.emit(SubjectAgentEvent::Expanded);
            }
        }
    }

    fn selected_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<SessionTab>> {
        let id = self.selected.clone()?;
        self.tabs.retain(|tab_id, _| *tab_id == id);
        let tab = self
            .tabs
            .entry(id.clone())
            .or_insert_with(|| cx.new(|cx| SessionTab::new(id, window, cx)));
        Some(tab.clone())
    }

    fn has_panel(session_id: &str, cx: &App) -> bool {
        Workspace::global(cx)
            .and_then(|workspace| workspace.upgrade())
            .is_some_and(|workspace| workspace.read(cx).has_session_panel(session_id, cx))
    }

    fn take_over(&mut self, session_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.takeover.as_deref() == Some(session_id.as_str()) {
            return;
        }
        self.takeover = Some(session_id.clone());
        let host = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let Some(workspace) = Workspace::global(cx) else {
                return;
            };
            _ = workspace.update(cx, |workspace, cx| {
                workspace.close_item(&CenterItem::AgentSession(session_id), window, cx)
            });
            _ = host.update(cx, |this, cx| {
                cx.notify();
                if std::mem::take(&mut this.focus_pending) {
                    this.focus_chat(window, cx);
                }
            });
        });
    }

    fn chat(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.selected.clone()?;
        if Self::has_panel(&id, cx) {
            self.take_over(id, window, cx);
            return Some(
                div()
                    .p_3()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(labels::LOADING_TRANSCRIPT)
                    .into_any_element(),
            );
        }
        self.takeover = None;
        self.selected_tab(window, cx)
            .map(|tab| tab.into_any_element())
    }

    fn switcher_row(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.cards.len() < 2 {
            return None;
        }
        let now = Utc::now();
        let selected = self.selected.clone();
        let entries: Vec<(String, String, bool)> = self
            .cards
            .iter()
            .map(|card| {
                let label = labels::hosted_session(
                    session_kind(card.kind),
                    &ago(now, card.created_at),
                    card.status,
                );
                let checked = selected.as_deref() == Some(card.id.as_str());
                (card.id.clone(), label, checked)
            })
            .collect();
        let current = entries
            .iter()
            .find(|(_, _, checked)| *checked)
            .or_else(|| entries.first())
            .map(|(_, label, _)| label.clone())
            .unwrap_or_default();
        let agent = cx.weak_entity();
        let button = Button::new("subject-agent-switcher")
            .label(current)
            .icon(Icon::new(IconName::ChevronDown))
            .xsmall()
            .ghost()
            .tooltip(labels::SWITCH_SESSION)
            .dropdown_menu(move |menu, _, _| {
                entries.iter().fold(menu, |menu, (id, label, checked)| {
                    let id = id.clone();
                    let agent = agent.clone();
                    menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(*checked)
                            .on_click(move |_, window, cx| {
                                _ = agent.update(cx, |this, cx| this.show(&id, window, cx));
                            }),
                    )
                })
            });
        let theme = cx.theme();
        Some(
            h_flex()
                .flex_none()
                .px_3()
                .py_1()
                .gap_2()
                .items_center()
                .border_b_1()
                .border_color(theme.border)
                .child(button),
        )
    }

    pub fn tab_body(
        &mut self,
        empty: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let switcher = self.switcher_row(cx);
        let chat = if self.cards.is_empty() {
            None
        } else {
            self.chat(window, cx)
        };
        v_flex()
            .key_context(AGENT_CHAT_CONTEXT)
            .size_full()
            .children(switcher)
            .child(div().flex_1().min_h_0().child(chat.unwrap_or(empty)))
            .into_any_element()
    }

    pub fn drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let card = self
            .cards
            .iter()
            .find(|card| self.selected.as_deref() == Some(card.id.as_str()))
            .or_else(|| self.cards.first())?;
        let (id, agent, status) = (card.id.clone(), card.agent.clone(), card.status);
        let host = cx.weak_entity();
        let bar = self
            .bar
            .get_or_insert_with(|| cx.new(|_| AgentBar::new(host)))
            .clone();
        let expanded = self.expanded;
        bar.update(cx, |bar, cx| bar.track(&id, agent, status, expanded, cx));
        let panel = if self.expanded {
            Some(self.drawer_panel(window, cx))
        } else {
            None
        };
        Some(
            div()
                .key_context(AGENT_CHAT_CONTEXT)
                .relative()
                .flex_none()
                .w_full()
                .child(bar)
                .children(panel)
                .into_any_element(),
        )
    }

    fn drawer_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let height = drawer_height(chosen_height(cx), self.screen_height);
        let switcher = self.switcher_row(cx);
        let chat = self.chat(window, cx);
        let handle =
            resize_handle::<DrawerResize, DrawerResize>("subject-agent-resize", Axis::Vertical)
                .inside(HandleEdge::Leading)
                .on_drag(DrawerResize, |drag, _, _, cx| {
                    cx.stop_propagation();
                    cx.new(|_| drag.clone())
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| this.start_resize(event, cx)),
                );
        let theme = cx.theme();
        v_flex()
            .id("subject-agent-drawer")
            .occlude()
            .absolute()
            .left_0()
            .right_0()
            .bottom(relative(1.))
            .h(px(height))
            .bg(theme.background)
            .border_t_1()
            .border_color(theme.border)
            .shadow_lg()
            .on_drag_move(cx.listener(Self::on_resize_drag))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.resize_origin = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.resize_origin = None),
            )
            .children(switcher)
            .child(div().flex_1().min_h_0().children(chat))
            .child(handle)
    }

    fn start_resize(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if event.click_count >= 2 {
            self.resize_origin = None;
            cx.set_global(DrawerHeight(None));
            cx.notify();
            return;
        }
        let height = drawer_height(chosen_height(cx), self.screen_height);
        self.resize_origin = Some((event.position.y, height));
    }

    fn on_resize_drag(
        &mut self,
        event: &DragMoveEvent<DrawerResize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((origin_y, origin_height)) = self.resize_origin else {
            return;
        };
        let moved = f32::from(event.event.position.y - origin_y);
        let height = drawer_height(Some(origin_height - moved), self.screen_height);
        cx.set_global(DrawerHeight(Some(height)));
        cx.notify();
    }

    fn set_screen_height(&mut self, height: f32, cx: &mut Context<Self>) {
        if (self.screen_height - height).abs() > 0.5 {
            self.screen_height = height;
            cx.notify();
        }
    }

    pub fn height_probe(&self, cx: &Context<Self>) -> Canvas<()> {
        let agent = cx.weak_entity();
        let known = self.screen_height;
        canvas(
            move |bounds, window, cx| {
                let measured = f32::from(bounds.size.height);
                if (measured - known).abs() > 0.5 {
                    window.defer(cx, move |_, cx| {
                        _ = agent.update(cx, |this, cx| this.set_screen_height(measured, cx));
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }
}

pub fn empty_state(text: &'static str, action: Option<Button>, cx: &App) -> AnyElement {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_3()
        .child(
            div()
                .max_w(px(EMPTY_MAX_WIDTH))
                .text_sm()
                .text_center()
                .text_color(cx.theme().muted_foreground)
                .child(text),
        )
        .children(action)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawer_defaults_to_sixty_percent_of_the_screen() {
        assert_eq!(drawer_height(None, 1000.), 600.);
    }

    #[test]
    fn drawer_height_is_clamped_between_the_minimum_and_the_top_gap() {
        assert_eq!(drawer_height(Some(100.), 1000.), DRAWER_MIN_HEIGHT);
        assert_eq!(drawer_height(Some(950.), 1000.), 880.);
        assert_eq!(drawer_height(Some(500.), 1000.), 500.);
    }

    #[test]
    fn drawer_never_exceeds_the_available_height_on_a_short_screen() {
        assert_eq!(drawer_height(None, 300.), 180.);
        assert_eq!(drawer_height(Some(500.), 300.), 180.);
        assert_eq!(drawer_height(Some(100.), 300.), 180.);
        assert_eq!(drawer_height(None, 100.), 0.);
    }

    #[test]
    fn live_sessions_are_handed_back_even_when_hidden() {
        assert!(hands_back(true, false));
        assert!(hands_back(false, true));
        assert!(hands_back(true, true));
        assert!(!hands_back(false, false));
    }

    #[test]
    fn only_drawer_and_pr_tab_host_sessions() {
        assert!(is_hosted(ChatLayout::Drawer));
        assert!(is_hosted(ChatLayout::PrTab));
        for layout in [ChatLayout::Side, ChatLayout::Dock, ChatLayout::Focus] {
            assert!(!is_hosted(layout));
        }
    }

    #[test]
    fn default_selection_is_the_most_recent_session() {
        assert_eq!(selection_after(None, &["new", "old"]), Some("new".into()));
        assert_eq!(selection_after(None, &[]), None);
    }

    #[test]
    fn selection_survives_while_its_session_exists() {
        assert_eq!(
            selection_after(Some("old"), &["new", "old"]),
            Some("old".into())
        );
    }

    #[test]
    fn selection_moves_to_the_most_recent_when_its_session_disappears() {
        assert_eq!(
            selection_after(Some("gone"), &["new", "old"]),
            Some("new".into())
        );
        assert_eq!(selection_after(Some("gone"), &[]), None);
    }
}
