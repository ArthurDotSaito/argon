use std::rc::Rc;

use argon_core::ReviewEvent;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _};
use gpui_kit::{App, Context, ParentElement as _, Styled as _, Window, div, px};

use super::ReviewTab;
use crate::review::drafts::EventOptions;
use crate::review::labels;

const DIALOG_WIDTH: f32 = 420.;

pub type OnCommentApplied = Rc<dyn Fn(&mut App)>;

pub(super) struct PendingComment {
    body: String,
    verdict: Option<ReviewEvent>,
    on_applied: OnCommentApplied,
}

#[derive(Clone, Copy)]
enum CommentUse {
    Replace,
    Append,
}

fn direct_body(current: &str, comment: &str) -> Option<String> {
    let current = current.trim();
    (current.is_empty() || current == comment.trim()).then(|| comment.to_owned())
}

fn appended(current: &str, comment: &str) -> String {
    format!("{}\n\n{}", current.trim_end(), comment)
}

fn comment_event(
    author: &str,
    viewer: Option<&str>,
    verdict: Option<ReviewEvent>,
    current: ReviewEvent,
) -> ReviewEvent {
    let requested = verdict.unwrap_or(current);
    match viewer {
        Some(viewer) => EventOptions::for_viewer(author, Some(viewer)).coerce(requested),
        None => ReviewEvent::Comment,
    }
}

impl ReviewTab {
    pub fn use_comment(
        &mut self,
        body: String,
        verdict: Option<ReviewEvent>,
        on_applied: OnCommentApplied,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_comment = Some(PendingComment {
            body,
            verdict,
            on_applied,
        });
        self.settle_pending_comment(window, cx);
    }

    pub fn discard_pending_comment(&mut self) -> bool {
        self.pending_comment.take().is_some()
    }

    pub(super) fn settle_pending_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_comment.is_none() {
            return;
        }
        let Some(author) = self.detail.as_ref().map(|detail| detail.pr.author.clone()) else {
            return;
        };
        if !self.drafts.read(cx).is_loaded() {
            return;
        }
        let Some(pending) = self.pending_comment.take() else {
            return;
        };
        if self.drafts.read(cx).is_sending() {
            window.push_notification(Notification::warning(labels::WAIT_FOR_REVIEW_SEND), cx);
            return;
        }
        let current = self.drafts.read(cx).review().clone();
        let event = comment_event(
            &author,
            self.viewer_login.as_deref(),
            pending.verdict,
            current.event,
        );
        match direct_body(&current.body, &pending.body) {
            Some(body) => self.write_comment(body, event, &pending.on_applied, window, cx),
            None => self.ask_comment_use(current.body, pending, event, window, cx),
        }
    }

    fn write_comment(
        &mut self,
        body: String,
        event: ReviewEvent,
        on_applied: &OnCommentApplied,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drafts
            .update(cx, |drafts, cx| drafts.save_review(body, event, cx));
        if let Some((composer, _)) = &self.composer {
            composer.update(cx, |composer, cx| composer.reload_review(window, cx));
        }
        self.open_composer(true, window, cx);
        on_applied(cx);
    }

    fn ask_comment_use(
        &mut self,
        current: String,
        pending: PendingComment,
        event: ReviewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        let PendingComment {
            body, on_applied, ..
        } = pending;
        let choose = Rc::new(
            move |choice: CommentUse, window: &mut Window, cx: &mut App| {
                let next = match choice {
                    CommentUse::Replace => body.clone(),
                    CommentUse::Append => appended(&current, &body),
                };
                _ = this.update(cx, |tab, cx| {
                    tab.write_comment(next, event, &on_applied, window, cx)
                });
            },
        );
        window.open_dialog(cx, move |dialog, _, cx| {
            let theme = cx.theme();
            let (replace, append) = (choose.clone(), choose.clone());
            let footer = DialogFooter::new()
                .child(
                    Button::new("use-comment-cancel")
                        .label(labels::CANCEL)
                        .small()
                        .ghost()
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    Button::new("use-comment-append")
                        .label(labels::APPEND_COMMENT)
                        .small()
                        .outline()
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            append(CommentUse::Append, window, cx);
                        }),
                )
                .child(
                    Button::new("use-comment-replace")
                        .label(labels::REPLACE_COMMENT)
                        .small()
                        .primary()
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            replace(CommentUse::Replace, window, cx);
                        }),
                );
            dialog
                .w(px(DIALOG_WIDTH))
                .title(labels::USE_COMMENT_TITLE)
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(labels::USE_COMMENT_MESSAGE),
                )
                .footer(footer)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_draft_body_takes_the_comment() {
        assert_eq!(direct_body("", "Novo.").as_deref(), Some("Novo."));
        assert_eq!(direct_body("  \n ", "Novo.").as_deref(), Some("Novo."));
    }

    #[test]
    fn same_text_takes_the_comment_without_asking() {
        assert_eq!(direct_body("Novo.\n", "Novo.").as_deref(), Some("Novo."));
    }

    #[test]
    fn different_text_asks_first() {
        assert_eq!(direct_body("Meu texto.", "Novo."), None);
    }

    #[test]
    fn comment_verdict_is_coerced_for_the_author() {
        let own = |verdict| comment_event("ana", Some("Ana"), verdict, ReviewEvent::Comment);
        assert_eq!(own(Some(ReviewEvent::Approve)), ReviewEvent::Comment);
        assert_eq!(own(Some(ReviewEvent::RequestChanges)), ReviewEvent::Comment);
        assert_eq!(own(Some(ReviewEvent::Comment)), ReviewEvent::Comment);
    }

    #[test]
    fn other_viewers_keep_the_comment_verdict() {
        for verdict in [
            ReviewEvent::Approve,
            ReviewEvent::RequestChanges,
            ReviewEvent::Comment,
        ] {
            assert_eq!(
                comment_event("ana", Some("bia"), Some(verdict), ReviewEvent::Comment),
                verdict
            );
        }
    }

    #[test]
    fn kept_draft_event_is_coerced_too() {
        assert_eq!(
            comment_event("ana", Some("ana"), None, ReviewEvent::Approve),
            ReviewEvent::Comment
        );
        assert_eq!(
            comment_event("ana", Some("bia"), None, ReviewEvent::RequestChanges),
            ReviewEvent::RequestChanges
        );
    }

    #[test]
    fn unknown_viewer_never_judges() {
        for verdict in [
            Some(ReviewEvent::Approve),
            Some(ReviewEvent::RequestChanges),
            Some(ReviewEvent::Comment),
            None,
        ] {
            for current in [ReviewEvent::Approve, ReviewEvent::RequestChanges] {
                assert_eq!(
                    comment_event("ana", None, verdict, current),
                    ReviewEvent::Comment
                );
            }
        }
    }

    #[test]
    fn appending_separates_with_a_blank_line() {
        assert_eq!(appended("Meu texto.\n\n", "Novo."), "Meu texto.\n\nNovo.");
    }
}
