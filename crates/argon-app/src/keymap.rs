use gpui_kit::base::actions::{SelectDown, SelectUp};
use gpui_kit::{App, KeyBinding};

use crate::actions::{
    ArchiveSelected, CancelComment, ChatZoomIn, ChatZoomOut, ChatZoomReset, ClearFilter,
    CloseActiveItem, ClosePeek, CollapseReview, FocusFilter, OpenPalette, OpenSelected,
    PlanWithAgent, ReviewWithAi, SelectNext, SelectPrevious, SummarizePr, ToggleBottomDock,
    ToggleDiffMode, ToggleLeftDock, ToggleRead, ToggleRightDock,
};
use crate::palette::PALETTE_CONTEXT;

pub const WORKSPACE_CONTEXT: &str = "Workspace";
pub const INBOX_CONTEXT: &str = "Inbox";
pub const INBOX_LIST_CONTEXT: &str = "InboxList";
pub const DIFF_VIEW_CONTEXT: &str = "DiffView";
pub const COMMENT_EDITOR_CONTEXT: &str = "CommentEditor";
pub const REVIEW_COMPOSER_CONTEXT: &str = "ReviewComposer";
const DIFF_VIEW_SHORTCUT_CONTEXT: &str = "DiffView && !Input";
pub const PR_VIEW_CONTEXT: &str = "PrView";
const PR_VIEW_SHORTCUT_CONTEXT: &str = "PrView && !Input && !AgentChat";
pub const ISSUE_VIEW_CONTEXT: &str = "IssueView";
const ISSUE_VIEW_SHORTCUT_CONTEXT: &str = "IssueView && !Input && !AgentChat";
pub const THREAD_VIEW_CONTEXT: &str = "ThreadView";
pub const AGENT_CHAT_CONTEXT: &str = "AgentChat";

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-b", ToggleLeftDock, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new("ctrl-alt-b", ToggleRightDock, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new("ctrl-j", ToggleBottomDock, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new("ctrl-w", CloseActiveItem, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new("ctrl-k", OpenPalette, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new("ctrl-n", SelectDown, Some(PALETTE_CONTEXT)),
        KeyBinding::new("ctrl-p", SelectUp, Some(PALETTE_CONTEXT)),
        KeyBinding::new("j", SelectNext, Some(INBOX_LIST_CONTEXT)),
        KeyBinding::new("down", SelectNext, Some(INBOX_LIST_CONTEXT)),
        KeyBinding::new("k", SelectPrevious, Some(INBOX_LIST_CONTEXT)),
        KeyBinding::new("up", SelectPrevious, Some(INBOX_LIST_CONTEXT)),
        KeyBinding::new("enter", OpenSelected, Some(INBOX_LIST_CONTEXT)),
        KeyBinding::new("e", ArchiveSelected, Some(INBOX_LIST_CONTEXT)),
        KeyBinding::new("u", ToggleRead, Some(INBOX_LIST_CONTEXT)),
        KeyBinding::new("/", FocusFilter, Some(INBOX_LIST_CONTEXT)),
        KeyBinding::new("escape", ClearFilter, Some(INBOX_CONTEXT)),
        KeyBinding::new("s", ToggleDiffMode, Some(DIFF_VIEW_SHORTCUT_CONTEXT)),
        KeyBinding::new("escape", CancelComment, Some(COMMENT_EDITOR_CONTEXT)),
        KeyBinding::new("escape", CollapseReview, Some(REVIEW_COMPOSER_CONTEXT)),
        KeyBinding::new("a", ReviewWithAi, Some(PR_VIEW_SHORTCUT_CONTEXT)),
        KeyBinding::new("m", SummarizePr, Some(PR_VIEW_SHORTCUT_CONTEXT)),
        KeyBinding::new("a", PlanWithAgent, Some(ISSUE_VIEW_SHORTCUT_CONTEXT)),
        KeyBinding::new("ctrl-=", ChatZoomIn, Some(THREAD_VIEW_CONTEXT)),
        KeyBinding::new("ctrl-+", ChatZoomIn, Some(THREAD_VIEW_CONTEXT)),
        KeyBinding::new("ctrl--", ChatZoomOut, Some(THREAD_VIEW_CONTEXT)),
        KeyBinding::new("ctrl-0", ChatZoomReset, Some(THREAD_VIEW_CONTEXT)),
        KeyBinding::new("escape", ClosePeek, Some(THREAD_VIEW_CONTEXT)),
    ]);
}

#[cfg(test)]
mod tests {
    use gpui_kit::{KeyBindingContextPredicate, KeyContext};

    use super::*;

    fn stack(names: &[&str]) -> Vec<KeyContext> {
        names
            .iter()
            .map(|name| KeyContext::parse(name).unwrap())
            .collect()
    }

    fn matches(predicate: &str, names: &[&str]) -> bool {
        KeyBindingContextPredicate::parse(predicate)
            .unwrap()
            .depth_of(&stack(names))
            .is_some()
    }

    #[test]
    fn screen_shortcuts_fire_on_the_screen_itself() {
        assert!(matches(
            PR_VIEW_SHORTCUT_CONTEXT,
            &[WORKSPACE_CONTEXT, PR_VIEW_CONTEXT]
        ));
        assert!(matches(
            ISSUE_VIEW_SHORTCUT_CONTEXT,
            &[WORKSPACE_CONTEXT, ISSUE_VIEW_CONTEXT]
        ));
    }

    #[test]
    fn screen_shortcuts_skip_the_hosted_chat_and_inputs() {
        for (screen, predicate) in [
            (PR_VIEW_CONTEXT, PR_VIEW_SHORTCUT_CONTEXT),
            (ISSUE_VIEW_CONTEXT, ISSUE_VIEW_SHORTCUT_CONTEXT),
        ] {
            assert!(!matches(
                predicate,
                &[WORKSPACE_CONTEXT, screen, AGENT_CHAT_CONTEXT]
            ));
            assert!(!matches(
                predicate,
                &[
                    WORKSPACE_CONTEXT,
                    screen,
                    AGENT_CHAT_CONTEXT,
                    THREAD_VIEW_CONTEXT
                ]
            ));
            assert!(!matches(predicate, &[WORKSPACE_CONTEXT, screen, "Input"]));
        }
    }
}
