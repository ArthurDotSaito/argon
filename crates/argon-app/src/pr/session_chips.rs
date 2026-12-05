use argon_core::{PrKey, SessionKind};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _, h_flex,
};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, ParentElement as _, Styled as _, Window, div,
};

use super::labels;
use super::pr_view::PrView;
use crate::agents::SessionCard;
use crate::workspace::{SessionPlacement, Workspace, subject_item};

const MAX_SESSION_CHIPS: usize = 3;

pub(crate) fn split_overflow(total: usize) -> (usize, usize) {
    let visible = total.min(MAX_SESSION_CHIPS);
    (visible, total - visible)
}

pub(crate) fn chip_label(card: &SessionCard) -> String {
    let label = format!(
        "{} · {} · {}",
        labels::session_kind(card.kind),
        card.agent,
        labels::session_status(card.status)
    );
    match card.joint_mark() {
        Some(mark) => format!("{label} · {mark}"),
        None => label,
    }
}

pub(crate) fn open_session_beside(session_id: String, window: &mut Window, cx: &mut App) {
    if let Some(workspace) = Workspace::global(cx) {
        _ = workspace.update(cx, |workspace, cx| {
            workspace.open_session(session_id, SessionPlacement::BesideSubject, window, cx)
        });
    }
}

pub(crate) fn open_session_beside_pr(
    session_id: String,
    pr: PrKey,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(workspace) = Workspace::global(cx) {
        _ = workspace.update(cx, |workspace, cx| {
            let subject = subject_item(pr, SessionKind::Review);
            workspace.open_session_beside(session_id, subject, window, cx)
        });
    }
}

pub fn session_chips(
    pr: &PrKey,
    cards: &[SessionCard],
    is_open: &dyn Fn(&str) -> bool,
    extras: Vec<AnyElement>,
    cx: &mut Context<PrView>,
) -> Option<Div> {
    if cards.is_empty() && extras.is_empty() {
        return None;
    }
    let (visible, hidden) = split_overflow(cards.len());
    let theme = cx.theme();
    let label = (!cards.is_empty()).then(|| {
        div()
            .text_xs()
            .font_semibold()
            .text_color(theme.muted_foreground)
            .child(labels::SESSIONS)
    });
    let chips = cards.iter().take(visible).enumerate().map(|(ix, card)| {
        let id = card.id.clone();
        let pr = pr.clone();
        Button::new(("session-chip", ix))
            .label(chip_label(card))
            .xsmall()
            .outline()
            .selected(is_open(&card.id))
            .tooltip(labels::OPEN_SESSION_BESIDE)
            .on_click(move |_: &ClickEvent, window, cx| {
                open_session_beside_pr(id.clone(), pr.clone(), window, cx)
            })
    });
    let overflow = (hidden > 0).then(|| {
        let pr = pr.clone();
        let rest: Vec<(String, String)> = cards[visible..]
            .iter()
            .map(|card| (card.id.clone(), chip_label(card)))
            .collect();
        Button::new("session-chips-overflow")
            .label(format!("+{hidden}"))
            .xsmall()
            .ghost()
            .dropdown_menu(move |menu, _, _| {
                rest.iter().fold(menu, |menu, (id, label)| {
                    let id = id.clone();
                    let pr = pr.clone();
                    menu.item(
                        PopupMenuItem::new(label.clone()).on_click(move |_, window, cx| {
                            open_session_beside_pr(id.clone(), pr.clone(), window, cx)
                        }),
                    )
                })
            })
    });
    Some(
        h_flex()
            .flex_wrap()
            .gap_1p5()
            .items_center()
            .children(label)
            .children(chips)
            .children(overflow)
            .children(extras),
    )
}

#[cfg(test)]
mod tests {
    use argon_core::{PrKey, SessionKind};
    use chrono::{TimeZone, Utc};
    use gpui_kit::SharedString;

    use super::*;
    use crate::agents::CardStatus;
    use crate::agents::finding_set::SeverityCounts;
    use crate::agents::session_actions::SessionControls;

    fn card(kind: SessionKind, status: CardStatus) -> SessionCard {
        SessionCard {
            id: "s1".into(),
            pr: PrKey::new("github.com", "PR_1"),
            kind,
            number: None,
            agent: SharedString::from("Claude Code"),
            model: SharedString::default(),
            status,
            running_subagents: 0,
            counts: SeverityCounts::default(),
            elapsed: SharedString::default(),
            created_at: Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
            note: None,
            joint: false,
            controls: SessionControls {
                id: "s1".into(),
                status,
                resume: None,
                worktree: None,
            },
        }
    }

    #[test]
    fn label_joins_kind_agent_and_status() {
        assert_eq!(
            chip_label(&card(SessionKind::Review, CardStatus::Running)),
            "Review · Claude Code · rodando"
        );
        assert_eq!(
            chip_label(&card(SessionKind::Summary, CardStatus::Completed)),
            "Summary · Claude Code · concluída"
        );
        assert_eq!(
            chip_label(&card(SessionKind::Review, CardStatus::Awaiting)),
            "Review · Claude Code · aguardando você"
        );
        assert_eq!(
            chip_label(&card(SessionKind::Summary, CardStatus::Failed)),
            "Summary · Claude Code · falhou"
        );
    }

    #[test]
    fn joint_session_chip_carries_the_joint_mark() {
        let mut joint = card(SessionKind::Review, CardStatus::Running);
        joint.joint = true;
        assert_eq!(
            chip_label(&joint),
            "Review · Claude Code · rodando · conjunto"
        );
    }

    #[test]
    fn overflow_keeps_three_chips() {
        assert_eq!(split_overflow(0), (0, 0));
        assert_eq!(split_overflow(2), (2, 0));
        assert_eq!(split_overflow(3), (3, 0));
        assert_eq!(split_overflow(5), (3, 2));
    }
}
