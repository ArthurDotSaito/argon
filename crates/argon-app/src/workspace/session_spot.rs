use gpui_kit::component::Placement;
use gpui_kit::component::dock::{DockPlacement, InsertTarget, NodeId, PaneRef, PaneTree, PanelId};
use gpui_kit::{App, Context, Entity, Focusable as _, Window, px};

use super::agents::subject_item;
use super::docks::dock_panel;
use super::hosted::{HostedMove, hosted_moves, releases_hosted};
use super::{DockPosition, Workspace};
use crate::agents::SessionCatalog;
use crate::agents::chat_layout::{ChatPosition, SessionSpot, panel_spot};
use crate::center::{CenterItem, CenterPanel};
use crate::config_watch::{ConfigChanged, ConfigWatch};
use crate::dock_items;
use crate::placeholders::{DockPlaceholder, DockSlot};

const SPLIT_RIGHT_WIDTH: f32 = 420.;
const SPLIT_BOTTOM_HEIGHT: f32 = 320.;
const DOCK_MIN_WIDTH: f32 = 380.;
const DOCK_MIN_HEIGHT: f32 = 260.;
const DOCK_WIDTH: f32 = 420.;
const DOCK_HEIGHT: f32 = 320.;

fn split_target(node: NodeId, spot: SessionSpot) -> InsertTarget {
    match spot {
        SessionSpot::SplitBottom => InsertTarget::Split {
            node,
            placement: Placement::Bottom,
            size: Some(px(SPLIT_BOTTOM_HEIGHT)),
        },
        SessionSpot::CenterTab | SessionSpot::Focus | SessionSpot::Hosted => tabs(node),
        SessionSpot::SplitRight | SessionSpot::Dock(_) => InsertTarget::Split {
            node,
            placement: Placement::Right,
            size: Some(px(SPLIT_RIGHT_WIDTH)),
        },
    }
}

fn tabs(node: NodeId) -> InsertTarget {
    InsertTarget::Tabs {
        node,
        ix: None,
        activate: true,
    }
}

fn region_entry(tree: Option<&PaneTree>, beside: Placement) -> Option<InsertTarget> {
    let tree = tree?;
    let root = tree.root();
    let empty_tabs = matches!(root.kind(), PaneRef::Tabs { .. }) && tree.panels().next().is_none();
    Some(if empty_tabs {
        tabs(root.id())
    } else {
        InsertTarget::Split {
            node: root.id(),
            placement: beside,
            size: None,
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SessionMove<N> {
    Join(N),
    SplitFrom(N),
    Stay,
}

fn new_session_move<N: Copy + PartialEq>(
    spot: SessionSpot,
    own_group: Option<N>,
    session_groups: &[N],
    subject_group: Option<N>,
) -> SessionMove<N> {
    match spot {
        SessionSpot::SplitRight | SessionSpot::SplitBottom => {
            if own_group.is_some_and(|own| session_groups.contains(&own)) {
                return SessionMove::Stay;
            }
            match (session_groups.first(), subject_group) {
                (Some(group), _) => SessionMove::Join(*group),
                (None, Some(subject)) => SessionMove::SplitFrom(subject),
                (None, None) => SessionMove::Stay,
            }
        }
        SessionSpot::CenterTab | SessionSpot::Hosted => {
            subject_group.map_or(SessionMove::Stay, SessionMove::Join)
        }
        SessionSpot::Dock(_) | SessionSpot::Focus => SessionMove::Stay,
    }
}

fn focus_session_move<N>(subject_group: Option<N>, main_group: Option<N>) -> SessionMove<N> {
    subject_group
        .or(main_group)
        .map_or(SessionMove::Stay, SessionMove::Join)
}

fn selects_subject(spot: SessionSpot) -> bool {
    !matches!(
        spot,
        SessionSpot::CenterTab | SessionSpot::Focus | SessionSpot::Hosted
    )
}

fn relocation_order<T: Copy + PartialEq>(reference: T, sessions: &[T]) -> Vec<T> {
    std::iter::once(reference)
        .chain(sessions.iter().copied().filter(|id| *id != reference))
        .collect()
}

fn split_relocation_move<N>(group: Option<N>, anchor: Option<N>) -> SessionMove<N> {
    match (group, anchor) {
        (Some(group), _) => SessionMove::Join(group),
        (None, Some(anchor)) => SessionMove::SplitFrom(anchor),
        (None, None) => SessionMove::Stay,
    }
}

fn move_target(step: SessionMove<NodeId>, spot: SessionSpot) -> Option<InsertTarget> {
    match step {
        SessionMove::Join(node) => Some(tabs(node)),
        SessionMove::SplitFrom(node) => Some(split_target(node, spot)),
        SessionMove::Stay => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AsideState {
    exists: bool,
    session_in_right: bool,
    right_empty: bool,
}

fn aside_decision(owed: bool, state: AsideState) -> (bool, bool) {
    let owed = owed || (state.session_in_right && !state.exists);
    if owed && !state.exists && state.right_empty {
        (false, true)
    } else {
        (owed && !state.exists, false)
    }
}

fn dock_minimum(dock: DockPosition) -> (f32, f32) {
    match dock {
        DockPosition::Bottom => (DOCK_MIN_HEIGHT, DOCK_HEIGHT),
        DockPosition::Left | DockPosition::Right => (DOCK_MIN_WIDTH, DOCK_WIDTH),
    }
}

impl Workspace {
    pub(super) fn session_spot(&self) -> SessionSpot {
        self.chat_position.spot()
    }

    fn session_ids(&self, cx: &App) -> Vec<PanelId> {
        self.center_panels(cx)
            .iter()
            .filter(|panel| matches!(panel.read(cx).item(), CenterItem::AgentSession(_)))
            .map(|panel| PanelId::from(panel.entity_id()))
            .collect()
    }

    fn panel_by_id(&self, id: PanelId, cx: &App) -> Option<Entity<CenterPanel>> {
        self.center_panels(cx)
            .into_iter()
            .find(|panel| PanelId::from(panel.entity_id()) == id)
    }

    fn panel_of_item(&self, item: &CenterItem, cx: &App) -> Option<PanelId> {
        self.center_panels(cx)
            .iter()
            .find(|panel| panel.read(cx).item() == item)
            .map(|panel| PanelId::from(panel.entity_id()))
    }

    fn center_group_of(&self, item: &CenterItem, cx: &App) -> Option<NodeId> {
        let panel = self.panel_of_item(item, cx)?;
        match dock_items::locate(self.dock_area.read(cx), panel)? {
            (DockPlacement::Center, node) => Some(node),
            _ => None,
        }
    }

    fn group_of(&self, item: &CenterItem, cx: &App) -> Option<NodeId> {
        let panel = self.panel_of_item(item, cx)?;
        dock_items::locate(self.dock_area.read(cx), panel).map(|(_, node)| node)
    }

    fn session_groups(&self, cx: &App) -> Vec<NodeId> {
        let area = self.dock_area.read(cx);
        let mut groups: Vec<NodeId> = Vec::new();
        for (_, node) in self
            .session_ids(cx)
            .into_iter()
            .filter_map(|id| dock_items::locate(area, id))
        {
            if !groups.contains(&node) && self.is_session_group(node, cx) {
                groups.push(node);
            }
        }
        groups
    }

    fn panel_session_id(&self, id: PanelId, cx: &App) -> Option<String> {
        let panel = self.panel_by_id(id, cx)?;
        match panel.read(cx).item() {
            CenterItem::AgentSession(session_id) => Some(session_id.clone()),
            _ => None,
        }
    }

    fn session_subject(&self, id: PanelId, cx: &App) -> Option<CenterItem> {
        let session_id = self.panel_session_id(id, cx)?;
        let (key, kind) = SessionCatalog::global(cx)?
            .read(cx)
            .subject_of(&session_id, cx)?;
        Some(subject_item(key, kind))
    }

    fn session_group_in(
        &self,
        placement: DockPlacement,
        except: Option<PanelId>,
        cx: &App,
    ) -> Option<NodeId> {
        let area = self.dock_area.read(cx);
        self.session_ids(cx)
            .into_iter()
            .filter(|id| Some(*id) != except)
            .filter_map(|id| dock_items::locate(area, id))
            .filter(|(found, _)| *found == placement)
            .map(|(_, node)| node)
            .find(|node| self.is_session_group(*node, cx))
    }

    pub(super) fn recent_session(&self, cx: &App) -> Option<PanelId> {
        let sessions = self.session_ids(cx);
        self.last_session
            .filter(|id| sessions.contains(id))
            .or_else(|| sessions.first().copied())
    }

    pub fn session_dock(&self, session_id: &str, cx: &App) -> Option<DockPosition> {
        let item = CenterItem::AgentSession(session_id.to_owned());
        let panel = self.panel_of_item(&item, cx)?;
        let (placement, _) = dock_items::locate(self.dock_area.read(cx), panel)?;
        DockPosition::of_placement(placement)
    }

    pub(super) fn docked_chat(&self, cx: &App) -> Option<(Entity<CenterPanel>, DockPosition)> {
        if !matches!(self.session_spot(), SessionSpot::Dock(_)) {
            return None;
        }
        let area = self.dock_area.read(cx);
        let docked: Vec<(PanelId, DockPosition)> = self
            .session_ids(cx)
            .into_iter()
            .filter_map(|id| {
                let (placement, _) = dock_items::locate(area, id)?;
                Some((id, DockPosition::of_placement(placement)?))
            })
            .collect();
        let (id, dock) = self
            .last_session
            .and_then(|last| docked.iter().find(|(id, _)| *id == last))
            .or_else(|| docked.first())
            .copied()?;
        Some((self.panel_by_id(id, cx)?, dock))
    }

    pub(super) fn place_new_session(
        &mut self,
        panel: &Entity<CenterPanel>,
        subject: Option<&CenterItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = PanelId::from(panel.entity_id());
        let spot = panel_spot(self.session_spot());
        if let SessionSpot::Dock(dock) = spot {
            self.dock_session(id, dock, window, cx);
        } else if spot == SessionSpot::Focus {
            let subject_group = subject.and_then(|subject| self.center_group_of(subject, cx));
            let step = focus_session_move(subject_group, self.first_non_session_group(cx));
            self.move_session(id, move_target(step, spot), window, cx);
        } else {
            let own_group = dock_items::locate(self.dock_area.read(cx), id).map(|(_, node)| node);
            let subject_group = subject.and_then(|subject| self.group_of(subject, cx));
            let session_groups: Vec<NodeId> = self
                .session_groups(cx)
                .into_iter()
                .filter(|node| Some(*node) != subject_group)
                .collect();
            let step = new_session_move(spot, own_group, &session_groups, subject_group);
            self.move_session(id, move_target(step, spot), window, cx);
        }
        if selects_subject(spot) {
            self.select_item(subject, window, cx);
        }
    }

    fn select_item(
        &mut self,
        item: Option<&CenterItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = item.and_then(|item| self.panel_of_item(item, cx)) else {
            return;
        };
        self.dock_area
            .update(cx, |area, cx| area.select_panel(panel, window, cx));
    }

    fn move_session(
        &mut self,
        id: PanelId,
        target: Option<InsertTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = target else {
            return;
        };
        let current = dock_items::locate(self.dock_area.read(cx), id).map(|(_, node)| node);
        if let InsertTarget::Tabs { node, .. } = target
            && current == Some(node)
        {
            return;
        }
        self.dock_area
            .update(cx, |area, cx| area.move_panel(id, target, window, cx));
    }

    fn dock_session(
        &mut self,
        id: PanelId,
        dock: DockPosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let placement = dock.placement();
        let area = self.dock_area.read(cx);
        if !area.has_dock(placement) {
            return;
        }
        let current = dock_items::locate(area, id);
        let settled = current
            .is_some_and(|(found, node)| found == placement && self.is_session_group(node, cx));
        if !settled {
            let target = self
                .session_group_in(placement, Some(id), cx)
                .map(tabs)
                .or_else(|| self.dock_entry(dock, cx));
            self.move_session(id, target, window, cx);
        }
        if dock == DockPosition::Right {
            self.remove_aside(window, cx);
        }
        self.show_dock(dock, window, cx);
    }

    fn dock_entry(&self, dock: DockPosition, cx: &App) -> Option<InsertTarget> {
        let area = self.dock_area.read(cx);
        let placement = dock.placement();
        let anchor = dock_items::named_panel(area, placement, dock.slot().panel_name(), cx)
            .and_then(|panel| dock_items::locate(area, panel))
            .map(|(_, node)| node);
        let beside = match dock {
            DockPosition::Bottom => Placement::Right,
            DockPosition::Left | DockPosition::Right => Placement::Bottom,
        };
        match (dock, anchor) {
            (DockPosition::Right, Some(node))
                if dock_items::group_panels(area, node).len() == 1 =>
            {
                Some(tabs(node))
            }
            (_, Some(node)) => Some(InsertTarget::Split {
                node,
                placement: beside,
                size: None,
            }),
            (_, None) => region_entry(area.layout(placement), beside),
        }
    }

    fn remove_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let area = self.dock_area.read(cx);
        let placement = DockPosition::Right.placement();
        let has_session = self
            .session_ids(cx)
            .into_iter()
            .any(|id| dock_items::locate(area, id).is_some_and(|(found, _)| found == placement));
        let aside = dock_items::named_panel(area, placement, DockSlot::Aside.panel_name(), cx)
            .and_then(|id| area.panel(id))
            .and_then(|panel| panel.view().downcast::<DockPlaceholder>().ok());
        if let (true, Some(aside)) = (has_session, aside) {
            self.aside_owed = true;
            self.dock_area
                .update(cx, |area, cx| area.remove_panel(aside, window, cx));
        }
    }

    pub(super) fn restore_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let area = self.dock_area.read(cx);
        let placement = DockPosition::Right.placement();
        let name = DockSlot::Aside.panel_name();
        let state = AsideState {
            exists: dock_items::any_named_panel(area, name, cx),
            session_in_right: self.session_ids(cx).into_iter().any(|id| {
                dock_items::locate(area, id).is_some_and(|(found, _)| found == placement)
            }),
            right_empty: dock_items::is_region_empty(area, placement),
        };
        let (owed, restore) = aside_decision(self.aside_owed, state);
        self.aside_owed = owed;
        if !restore {
            return;
        }
        let panel = dock_panel(DockSlot::Aside, &self.inbox, window, cx);
        self.dock_area.update(cx, |area, cx| {
            area.add_panel_view(panel, placement, None, window, cx)
        });
    }

    fn show_dock(&mut self, dock: DockPosition, window: &mut Window, cx: &mut Context<Self>) {
        let placement = dock.placement();
        let (minimum, preferred) = dock_minimum(dock);
        self.dock_area.update(cx, |area, cx| {
            if !area.is_dock_open(placement) {
                area.toggle_dock(placement, window, cx);
            }
            if area
                .dock_size(placement)
                .is_some_and(|size| size < px(minimum))
            {
                area.set_dock_size(placement, px(preferred), window, cx);
            }
        });
    }

    pub(super) fn reveal_session_dock(
        &mut self,
        item: &CenterItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let CenterItem::AgentSession(session_id) = item else {
            return;
        };
        if let Some(dock) = self.session_dock(session_id, cx) {
            self.show_dock(dock, window, cx);
        }
    }

    pub(super) fn on_config_changed(
        &mut self,
        _: &Entity<ConfigWatch>,
        event: &ConfigChanged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = ChatPosition::of(&event.0.chat);
        if position == self.chat_position {
            return;
        }
        let previous = self.chat_position.spot();
        let moved = position.spot() != previous;
        self.chat_position = position;
        if moved {
            self.relocate_sessions(previous, window, cx);
        }
        self.sync_chat_pill(cx);
        cx.notify();
    }

    fn relocate_sessions(
        &mut self,
        previous: SessionSpot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let released = if releases_hosted(previous, self.session_spot()) {
            self.release_hosted(cx)
        } else {
            Vec::new()
        };
        self.relocate_panels(window, cx);
        for (session_id, subject) in released {
            self.open_session_for(session_id, Some(subject), window, cx);
        }
    }

    fn relocate_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reference) = self.recent_session(cx) else {
            return;
        };
        let sessions = relocation_order(reference, &self.session_ids(cx));
        let focused = self
            .center_panels(cx)
            .into_iter()
            .find(|panel| panel.read(cx).focus_handle(cx).contains_focused(window, cx));
        let reference_subject = self.session_subject(reference, cx);
        let spot = self.session_spot();
        match spot {
            SessionSpot::Dock(dock) => {
                for id in sessions {
                    self.dock_session(id, dock, window, cx);
                }
            }
            SessionSpot::CenterTab | SessionSpot::Focus => {
                for id in sessions {
                    self.move_to_center_tab(id, window, cx);
                }
            }
            SessionSpot::Hosted => {
                let subjects: Vec<(Option<CenterItem>, bool)> = sessions
                    .iter()
                    .map(|id| {
                        let subject = self.session_subject(*id, cx);
                        let open = subject
                            .as_ref()
                            .is_some_and(|subject| self.subject_open(subject, cx));
                        (subject, open)
                    })
                    .collect();
                let moves = hosted_moves(&subjects);
                for ((id, (subject, _)), step) in sessions.into_iter().zip(subjects).zip(moves) {
                    let target = subject.zip(self.panel_session_id(id, cx));
                    match (step, target) {
                        (HostedMove::Panel, _) | (_, None) => {
                            self.move_to_center_tab(id, window, cx)
                        }
                        (step, Some((subject, session_id))) => {
                            let was_focused = focused
                                .as_ref()
                                .is_some_and(|panel| PanelId::from(panel.entity_id()) == id);
                            let item = CenterItem::AgentSession(session_id.clone());
                            self.close_item(&item, window, cx);
                            if step == HostedMove::Host {
                                self.show_in_subject(
                                    &subject,
                                    &session_id,
                                    was_focused,
                                    window,
                                    cx,
                                );
                            }
                        }
                    }
                }
            }
            SessionSpot::SplitRight | SessionSpot::SplitBottom => {
                let anchor = reference_subject
                    .as_ref()
                    .and_then(|subject| self.center_group_of(subject, cx))
                    .or_else(|| self.first_non_session_group(cx));
                let mut group = None;
                for id in sessions {
                    let target = match split_relocation_move(group, anchor) {
                        SessionMove::Stay => self.center_fallback(id, cx),
                        step => move_target(step, spot),
                    };
                    self.move_session(id, target, window, cx);
                    group = dock_items::locate(self.dock_area.read(cx), id)
                        .filter(|(found, node)| {
                            *found == DockPlacement::Center && self.is_session_group(*node, cx)
                        })
                        .map(|(_, node)| node);
                }
            }
        }
        if selects_subject(spot) {
            self.select_item(reference_subject.as_ref(), window, cx);
        }
        if self.panel_by_id(reference, cx).is_some() {
            self.dock_area
                .update(cx, |area, cx| area.select_panel(reference, window, cx));
        }
        let focused = focused.filter(|panel| {
            self.panel_by_id(PanelId::from(panel.entity_id()), cx)
                .is_some()
        });
        if let Some(panel) = focused {
            self.reveal_center_panel(&panel, window, cx);
            panel.read(cx).focus_handle(cx).focus(window, cx);
        }
        self.schedule_save(cx);
        window.refresh();
    }

    fn move_to_center_tab(&mut self, id: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        let anchor = self
            .session_subject(id, cx)
            .and_then(|subject| self.center_group_of(&subject, cx))
            .or_else(|| self.first_non_session_group(cx));
        let target = match anchor {
            Some(node) => Some(tabs(node)),
            None => self.center_fallback(id, cx),
        };
        self.move_session(id, target, window, cx);
    }

    fn center_fallback(&self, id: PanelId, cx: &App) -> Option<InsertTarget> {
        if let Some(node) = self.session_group_in(DockPlacement::Center, Some(id), cx) {
            return Some(tabs(node));
        }
        let area = self.dock_area.read(cx);
        if dock_items::locate(area, id).is_some_and(|(found, _)| found == DockPlacement::Center) {
            return None;
        }
        region_entry(area.layout(DockPlacement::Center), Placement::Right)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::dock::RootKind;

    use super::*;

    fn panel(n: u64) -> PanelId {
        PanelId::from_u64(n)
    }

    fn tree_with_group() -> (PaneTree, NodeId) {
        let mut tree = PaneTree::new(RootKind::Any);
        let root = tree.root().id();
        let entry = region_entry(Some(&tree), Placement::Bottom).unwrap();
        assert!(matches!(
            entry,
            InsertTarget::Tabs { node, .. } | InsertTarget::Split { node, .. } if node == root
        ));
        tree.insert_panel(panel(1), entry);
        let group = tree.find_panel_node(panel(1)).unwrap();
        (tree, group)
    }

    #[test]
    fn split_target_matches_each_spot() {
        let (_, node) = tree_with_group();
        assert_eq!(
            split_target(node, SessionSpot::SplitRight),
            InsertTarget::Split {
                node,
                placement: Placement::Right,
                size: Some(px(SPLIT_RIGHT_WIDTH)),
            }
        );
        assert_eq!(
            split_target(node, SessionSpot::SplitBottom),
            InsertTarget::Split {
                node,
                placement: Placement::Bottom,
                size: Some(px(SPLIT_BOTTOM_HEIGHT)),
            }
        );
        assert_eq!(split_target(node, SessionSpot::CenterTab), tabs(node));
    }

    #[test]
    fn region_entry_needs_a_region() {
        assert_eq!(region_entry(None, Placement::Right), None);
    }

    #[test]
    fn region_entry_splits_beside_a_filled_region() {
        let (tree, _) = tree_with_group();
        let root = tree.root().id();
        let entry = region_entry(Some(&tree), Placement::Right).unwrap();
        match tree.root().kind() {
            PaneRef::Tabs { .. } => assert_eq!(
                entry,
                InsertTarget::Split {
                    node: root,
                    placement: Placement::Right,
                    size: None,
                }
            ),
            PaneRef::Split { .. } => assert!(matches!(
                entry,
                InsertTarget::Split { node, placement: Placement::Right, size: None } if node == root
            )),
        }
    }

    #[test]
    fn region_entry_reuses_an_empty_tab_root() {
        let (mut tree, _) = tree_with_group();
        tree.remove_panel(panel(1));
        if matches!(tree.root().kind(), PaneRef::Tabs { .. }) {
            assert_eq!(
                region_entry(Some(&tree), Placement::Right),
                Some(tabs(tree.root().id()))
            );
        }
    }

    #[test]
    fn dock_minimum_grows_narrow_side_docks_to_420_and_bottom_to_320() {
        assert_eq!(dock_minimum(DockPosition::Left), (380., 420.));
        assert_eq!(dock_minimum(DockPosition::Right), (380., 420.));
        assert_eq!(dock_minimum(DockPosition::Bottom), (260., 320.));
    }

    #[test]
    fn split_spots_join_a_session_group_in_any_region() {
        let docked_group = 7;
        let subject = 1;
        let own = Some(docked_group);
        for spot in [SessionSpot::SplitRight, SessionSpot::SplitBottom] {
            assert_eq!(
                new_session_move(spot, own, &[docked_group], Some(subject)),
                SessionMove::Stay
            );
            assert_eq!(
                new_session_move(spot, Some(subject), &[docked_group], Some(subject)),
                SessionMove::Join(docked_group)
            );
        }
    }

    #[test]
    fn split_spots_split_from_the_subject_when_no_session_group_exists() {
        for spot in [SessionSpot::SplitRight, SessionSpot::SplitBottom] {
            assert_eq!(
                new_session_move(spot, Some(1), &[], Some(1)),
                SessionMove::SplitFrom(1)
            );
            assert_eq!(
                new_session_move::<u32>(spot, Some(1), &[], None),
                SessionMove::Stay
            );
        }
    }

    #[test]
    fn center_tab_joins_the_subject_group_wherever_it_is() {
        assert_eq!(
            new_session_move(SessionSpot::CenterTab, Some(4), &[9], Some(2)),
            SessionMove::Join(2)
        );
        assert_eq!(
            new_session_move::<u32>(SessionSpot::CenterTab, Some(4), &[9], None),
            SessionMove::Stay
        );
    }

    #[test]
    fn focus_joins_the_open_subject_group_or_the_main_group() {
        assert_eq!(focus_session_move(Some(2), Some(5)), SessionMove::Join(2));
        assert_eq!(focus_session_move(None, Some(5)), SessionMove::Join(5));
        assert_eq!(focus_session_move::<u32>(None, None), SessionMove::Stay);
    }

    #[test]
    fn focus_is_a_center_tab_that_never_splits() {
        let (_, node) = tree_with_group();
        assert_eq!(split_target(node, SessionSpot::Focus), tabs(node));
        assert_eq!(
            new_session_move(SessionSpot::Focus, Some(1), &[2], Some(3)),
            SessionMove::Stay
        );
    }

    #[test]
    fn only_split_and_dock_spots_select_the_subject() {
        assert!(selects_subject(SessionSpot::SplitRight));
        assert!(selects_subject(SessionSpot::SplitBottom));
        assert!(selects_subject(SessionSpot::Dock(DockPosition::Left)));
        assert!(!selects_subject(SessionSpot::CenterTab));
        assert!(!selects_subject(SessionSpot::Focus));
        assert!(!selects_subject(SessionSpot::Hosted));
    }

    #[test]
    fn dock_spot_is_not_decided_here() {
        assert_eq!(
            new_session_move(
                SessionSpot::Dock(DockPosition::Right),
                Some(1),
                &[2],
                Some(3)
            ),
            SessionMove::Stay
        );
    }

    #[test]
    fn relocation_starts_with_the_reference_session() {
        assert_eq!(relocation_order(3, &[1, 2, 3, 4]), vec![3, 1, 2, 4]);
        assert_eq!(relocation_order(9, &[1, 2]), vec![9, 1, 2]);
    }

    #[test]
    fn split_relocation_splits_once_then_joins_the_new_group() {
        assert_eq!(
            split_relocation_move(None, Some(1)),
            SessionMove::SplitFrom(1)
        );
        assert_eq!(
            split_relocation_move(Some(5), Some(1)),
            SessionMove::Join(5)
        );
        assert_eq!(split_relocation_move::<u32>(None, None), SessionMove::Stay);
    }

    #[test]
    fn move_target_maps_each_step() {
        let (_, node) = tree_with_group();
        let spot = SessionSpot::SplitBottom;
        assert_eq!(move_target(SessionMove::Join(node), spot), Some(tabs(node)));
        assert_eq!(
            move_target(SessionMove::SplitFrom(node), spot),
            Some(split_target(node, spot))
        );
        assert_eq!(move_target(SessionMove::Stay, spot), None);
    }

    fn state(exists: bool, session_in_right: bool, right_empty: bool) -> AsideState {
        AsideState {
            exists,
            session_in_right,
            right_empty,
        }
    }

    #[test]
    fn dragging_the_aside_away_never_creates_another() {
        assert_eq!(
            aside_decision(false, state(true, false, true)),
            (false, false)
        );
        assert_eq!(
            aside_decision(true, state(true, false, true)),
            (false, false)
        );
    }

    #[test]
    fn untouched_default_layout_never_creates_an_aside() {
        assert_eq!(
            aside_decision(false, state(false, false, true)),
            (false, false)
        );
        assert_eq!(
            aside_decision(false, state(false, false, false)),
            (false, false)
        );
    }

    #[test]
    fn aside_comes_back_when_the_last_docked_session_leaves() {
        let (owed, restore) = aside_decision(false, state(false, true, false));
        assert_eq!((owed, restore), (true, false));
        assert_eq!(
            aside_decision(owed, state(false, false, false)),
            (true, false)
        );
        assert_eq!(
            aside_decision(owed, state(false, false, true)),
            (false, true)
        );
    }
}
