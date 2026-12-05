use gpui_kit::{App, Context, EntityId, Window};

use super::Workspace;
use super::agents::subject_item;
use crate::agents::SessionCatalog;
use crate::agents::chat_layout::SessionSpot;
use crate::center::CenterItem;
use crate::issue::IssueView;
use crate::pr::PrView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HostedMove {
    Host,
    Drop,
    Panel,
}

fn is_subject(item: &CenterItem) -> bool {
    matches!(item, CenterItem::Pr(_) | CenterItem::Issue(_))
}

pub(super) fn hosted_target(spot: SessionSpot, subject: Option<CenterItem>) -> Option<CenterItem> {
    subject.filter(|subject| spot == SessionSpot::Hosted && is_subject(subject))
}

pub(super) fn releases_hosted(previous: SessionSpot, next: SessionSpot) -> bool {
    previous == SessionSpot::Hosted && next != SessionSpot::Hosted
}

pub(super) fn hosted_moves<S: PartialEq>(subjects: &[(Option<S>, bool)]) -> Vec<HostedMove> {
    subjects
        .iter()
        .enumerate()
        .map(|(ix, (subject, open))| match subject {
            Some(subject) if *open => {
                let seen = subjects[..ix]
                    .iter()
                    .any(|(earlier, _)| earlier.as_ref() == Some(subject));
                if seen {
                    HostedMove::Drop
                } else {
                    HostedMove::Host
                }
            }
            _ => HostedMove::Panel,
        })
        .collect()
}

impl Workspace {
    pub(super) fn hosted_subject(
        &self,
        session_id: &str,
        beside: Option<&CenterItem>,
        cx: &App,
    ) -> Option<CenterItem> {
        let subject = SessionCatalog::global(cx)
            .and_then(|catalog| catalog.read(cx).subject_of(session_id, cx))
            .map(|(key, kind)| subject_item(key, kind))
            .or_else(|| beside.cloned());
        hosted_target(self.session_spot(), subject)
    }

    pub(super) fn subject_open(&self, subject: &CenterItem, cx: &App) -> bool {
        match subject {
            CenterItem::Pr(key) => self.pr_view(key, cx).is_some(),
            CenterItem::Issue(key) => self.issue_view(key, cx).is_some(),
            _ => false,
        }
    }

    pub(super) fn host_session(
        &mut self,
        session_id: String,
        subject: CenterItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_item(&CenterItem::AgentSession(session_id.clone()), window, cx);
        self.open_item(subject.clone(), false, window, cx);
        self.show_in_subject(&subject, &session_id, true, window, cx);
        window.refresh();
    }

    pub(super) fn show_in_subject(
        &mut self,
        subject: &CenterItem,
        session_id: &str,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match subject {
            CenterItem::Pr(key) => {
                if let Some(view) = self.pr_view(key, cx) {
                    view.update(cx, |view, cx| {
                        if focus {
                            view.show_session(session_id, window, cx)
                        } else {
                            view.reveal_session(session_id, false, window, cx)
                        }
                    });
                }
            }
            CenterItem::Issue(key) => {
                if let Some(view) = self.issue_view(key, cx) {
                    view.update(cx, |view, cx| {
                        if focus {
                            view.show_session(session_id, window, cx)
                        } else {
                            view.reveal_session(session_id, false, window, cx)
                        }
                    });
                }
            }
            _ => {}
        }
    }

    pub(super) fn release_hosted(&mut self, cx: &mut Context<Self>) -> Vec<(String, CenterItem)> {
        let mut released = Vec::new();
        for panel in self.center_panels(cx) {
            let item = panel.read(cx).item().clone();
            let view = panel.read(cx).view().clone();
            let session = match &item {
                CenterItem::Pr(_) => view
                    .downcast::<PrView>()
                    .ok()
                    .and_then(|view| view.update(cx, |view, cx| view.release_session(cx))),
                CenterItem::Issue(_) => view
                    .downcast::<IssueView>()
                    .ok()
                    .and_then(|view| view.update(cx, |view, cx| view.release_session(cx))),
                _ => None,
            };
            released.extend(session.map(|session| (session, item)));
        }
        released
    }

    pub(super) fn hosts_session(
        &self,
        session_id: &str,
        except: Option<EntityId>,
        cx: &App,
    ) -> bool {
        self.center_panels(cx).iter().any(|panel| {
            let view = panel.read(cx).view().clone();
            if Some(view.entity_id()) == except {
                return false;
            }
            match view.clone().downcast::<PrView>() {
                Ok(view) => view.read(cx).is_showing_session(session_id, cx),
                Err(_) => view
                    .downcast::<IssueView>()
                    .is_ok_and(|view| view.read(cx).is_showing_session(session_id, cx)),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use argon_core::PrKey;

    use super::*;
    use crate::workspace::DockPosition;

    fn pr(id: &str) -> CenterItem {
        CenterItem::Pr(PrKey::new("github.com", id))
    }

    #[test]
    fn only_the_hosted_spot_hosts_a_session_with_a_subject() {
        assert_eq!(
            hosted_target(SessionSpot::Hosted, Some(pr("PR_1"))),
            Some(pr("PR_1"))
        );
        let issue = CenterItem::Issue(PrKey::new("github.com", "I_1"));
        assert_eq!(
            hosted_target(SessionSpot::Hosted, Some(issue.clone())),
            Some(issue)
        );
        assert_eq!(hosted_target(SessionSpot::Hosted, None), None);
        assert_eq!(
            hosted_target(SessionSpot::Hosted, Some(CenterItem::Agents)),
            None
        );
        for spot in [
            SessionSpot::SplitRight,
            SessionSpot::SplitBottom,
            SessionSpot::CenterTab,
            SessionSpot::Dock(DockPosition::Right),
            SessionSpot::Focus,
        ] {
            assert_eq!(hosted_target(spot, Some(pr("PR_1"))), None);
        }
    }

    #[test]
    fn hosted_sessions_are_handed_back_only_when_leaving_the_hosted_spot() {
        assert!(releases_hosted(SessionSpot::Hosted, SessionSpot::Focus));
        assert!(releases_hosted(
            SessionSpot::Hosted,
            SessionSpot::Dock(DockPosition::Left)
        ));
        assert!(!releases_hosted(SessionSpot::Hosted, SessionSpot::Hosted));
        assert!(!releases_hosted(
            SessionSpot::SplitRight,
            SessionSpot::Focus
        ));
        assert!(!releases_hosted(SessionSpot::Focus, SessionSpot::Hosted));
    }

    #[test]
    fn first_session_of_each_open_subject_is_hosted_and_the_rest_dropped() {
        let subjects = [
            (Some("a"), true),
            (Some("b"), true),
            (None, false),
            (Some("a"), true),
            (Some("b"), true),
            (Some("c"), true),
        ];
        assert_eq!(
            hosted_moves(&subjects),
            vec![
                HostedMove::Host,
                HostedMove::Host,
                HostedMove::Panel,
                HostedMove::Drop,
                HostedMove::Drop,
                HostedMove::Host,
            ]
        );
        assert!(hosted_moves::<&str>(&[]).is_empty());
    }

    #[test]
    fn sessions_of_a_closed_subject_keep_their_panel() {
        let subjects = [(Some("a"), false), (Some("a"), false), (Some("b"), true)];
        assert_eq!(
            hosted_moves(&subjects),
            vec![HostedMove::Panel, HostedMove::Panel, HostedMove::Host]
        );
    }
}
