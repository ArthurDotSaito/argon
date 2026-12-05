use argon_core::{ChatCfg, ChatDockSide, ChatLayout, ChatSide};
use gpui_kit::App;

use crate::config_watch;
use crate::workspace::DockPosition;

pub const ALL_LAYOUTS: [ChatLayout; 5] = [
    ChatLayout::Side,
    ChatLayout::Dock,
    ChatLayout::Focus,
    ChatLayout::Drawer,
    ChatLayout::PrTab,
];

const AVAILABLE: [ChatLayout; 5] = ALL_LAYOUTS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionSpot {
    SplitRight,
    SplitBottom,
    CenterTab,
    Dock(DockPosition),
    Focus,
    Hosted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatPosition {
    pub layout: ChatLayout,
    pub side: ChatSide,
    pub dock_side: ChatDockSide,
}

impl ChatPosition {
    pub fn of(cfg: &ChatCfg) -> Self {
        Self {
            layout: effective(cfg),
            side: cfg.side,
            dock_side: cfg.dock_side,
        }
    }

    pub fn spot(self) -> SessionSpot {
        spot(self.layout, self.side, self.dock_side)
    }
}

pub fn available() -> &'static [ChatLayout] {
    &AVAILABLE
}

pub fn effective(cfg: &ChatCfg) -> ChatLayout {
    if available().contains(&cfg.layout) {
        cfg.layout
    } else {
        ChatLayout::Side
    }
}

pub fn current_layout(cx: &App) -> ChatLayout {
    effective(&config_watch::current(cx).chat)
}

pub fn spot(layout: ChatLayout, side: ChatSide, dock_side: ChatDockSide) -> SessionSpot {
    match layout {
        ChatLayout::Dock => SessionSpot::Dock(dock_position(dock_side)),
        ChatLayout::Focus => SessionSpot::Focus,
        ChatLayout::Drawer | ChatLayout::PrTab => SessionSpot::Hosted,
        ChatLayout::Side => side_spot(side),
    }
}

pub fn panel_spot(spot: SessionSpot) -> SessionSpot {
    match spot {
        SessionSpot::Hosted => SessionSpot::CenterTab,
        other => other,
    }
}

fn side_spot(side: ChatSide) -> SessionSpot {
    match side {
        ChatSide::Right => SessionSpot::SplitRight,
        ChatSide::Bottom => SessionSpot::SplitBottom,
        ChatSide::Tab => SessionSpot::CenterTab,
    }
}

pub fn dock_position(side: ChatDockSide) -> DockPosition {
    match side {
        ChatDockSide::Left => DockPosition::Left,
        ChatDockSide::Bottom => DockPosition::Bottom,
        ChatDockSide::Right => DockPosition::Right,
    }
}

pub fn layout_key(layout: ChatLayout) -> &'static str {
    match layout {
        ChatLayout::Side => "side",
        ChatLayout::Dock => "dock",
        ChatLayout::Focus => "focus",
        ChatLayout::Drawer => "drawer",
        ChatLayout::PrTab => "pr_tab",
    }
}

pub fn layout_from_key(key: &str) -> Option<ChatLayout> {
    ALL_LAYOUTS
        .into_iter()
        .find(|layout| layout_key(*layout) == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDES: [ChatSide; 3] = [ChatSide::Right, ChatSide::Bottom, ChatSide::Tab];

    const DOCK_SIDES: [ChatDockSide; 3] = [
        ChatDockSide::Left,
        ChatDockSide::Bottom,
        ChatDockSide::Right,
    ];

    fn cfg(layout: ChatLayout) -> ChatCfg {
        ChatCfg {
            layout,
            ..ChatCfg::default()
        }
    }

    #[test]
    fn every_layout_is_available_in_settings_order() {
        assert_eq!(
            available(),
            &[
                ChatLayout::Side,
                ChatLayout::Dock,
                ChatLayout::Focus,
                ChatLayout::Drawer,
                ChatLayout::PrTab,
            ]
        );
    }

    #[test]
    fn effective_keeps_every_available_layout() {
        for layout in ALL_LAYOUTS {
            assert_eq!(effective(&cfg(layout)), layout);
        }
    }

    #[test]
    fn default_configuration_splits_to_the_right() {
        assert_eq!(
            ChatPosition::of(&ChatCfg::default()).spot(),
            SessionSpot::SplitRight
        );
    }

    #[test]
    fn side_layout_follows_the_side_and_ignores_the_dock_side() {
        let expected = [
            (ChatSide::Right, SessionSpot::SplitRight),
            (ChatSide::Bottom, SessionSpot::SplitBottom),
            (ChatSide::Tab, SessionSpot::CenterTab),
        ];
        for (side, spot_for_side) in expected {
            for dock_side in DOCK_SIDES {
                assert_eq!(spot(ChatLayout::Side, side, dock_side), spot_for_side);
            }
        }
    }

    #[test]
    fn dock_layout_follows_the_dock_side_and_ignores_the_side() {
        let expected = [
            (ChatDockSide::Left, DockPosition::Left),
            (ChatDockSide::Bottom, DockPosition::Bottom),
            (ChatDockSide::Right, DockPosition::Right),
        ];
        for (dock_side, dock) in expected {
            for side in SIDES {
                assert_eq!(
                    spot(ChatLayout::Dock, side, dock_side),
                    SessionSpot::Dock(dock)
                );
            }
        }
    }

    #[test]
    fn focus_layout_has_its_own_spot_whatever_the_sides() {
        for side in SIDES {
            for dock_side in DOCK_SIDES {
                assert_eq!(spot(ChatLayout::Focus, side, dock_side), SessionSpot::Focus);
            }
        }
    }

    #[test]
    fn drawer_and_pr_tab_host_the_session_whatever_the_sides() {
        for layout in [ChatLayout::Drawer, ChatLayout::PrTab] {
            for side in SIDES {
                for dock_side in DOCK_SIDES {
                    assert_eq!(spot(layout, side, dock_side), SessionSpot::Hosted);
                }
            }
        }
    }

    #[test]
    fn hosted_mode_places_its_panels_as_center_tabs() {
        assert_eq!(panel_spot(SessionSpot::Hosted), SessionSpot::CenterTab);
        for spot in [
            SessionSpot::SplitRight,
            SessionSpot::SplitBottom,
            SessionSpot::CenterTab,
            SessionSpot::Dock(DockPosition::Left),
            SessionSpot::Focus,
        ] {
            assert_eq!(panel_spot(spot), spot);
        }
    }

    #[test]
    fn position_uses_the_effective_layout() {
        let position = ChatPosition::of(&ChatCfg {
            layout: ChatLayout::Drawer,
            side: ChatSide::Bottom,
            dock_side: ChatDockSide::Left,
            ..ChatCfg::default()
        });
        assert_eq!(position.layout, ChatLayout::Drawer);
        assert_eq!(position.spot(), SessionSpot::Hosted);
    }

    #[test]
    fn layout_keys_round_trip() {
        for layout in ALL_LAYOUTS {
            assert_eq!(layout_from_key(layout_key(layout)), Some(layout));
        }
        assert_eq!(layout_from_key("floating"), None);
    }
}
