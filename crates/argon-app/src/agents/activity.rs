use std::time::Duration;

use argon_agents::ToolStatus;

use super::card_status::CardStatus;
use super::panel_labels as labels;
use super::transcript::Item;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ActivitySummary {
    pub actions: usize,
    pub by_kind: Vec<(String, usize)>,
    pub failed: usize,
    pub thinking: Option<Duration>,
    pub thoughts: usize,
}

pub fn summarize(items: &[Item]) -> ActivitySummary {
    let mut summary = ActivitySummary::default();
    for item in items {
        match item {
            Item::Tool(tool) => {
                summary.actions += 1;
                if tool.status == ToolStatus::Failed {
                    summary.failed += 1;
                }
                match summary
                    .by_kind
                    .iter_mut()
                    .find(|(kind, _)| *kind == tool.kind)
                {
                    Some((_, count)) => *count += 1,
                    None => summary.by_kind.push((tool.kind.clone(), 1)),
                }
            }
            Item::Thought(thought) => {
                summary.thoughts += 1;
                if let Some(duration) = thought.duration() {
                    summary.thinking = Some(summary.thinking.unwrap_or_default() + duration);
                }
            }
            _ => {}
        }
    }
    summary.by_kind.sort_by_key(|(_, count)| usize::MAX - count);
    summary
}

pub fn activity_label(running_subagents: usize, thinking: bool) -> Option<String> {
    if running_subagents > 0 {
        Some(labels::waiting_subagents(running_subagents))
    } else {
        thinking.then(|| labels::THINKING.to_owned())
    }
}

pub fn current_tool(items: &[Item]) -> Option<&str> {
    items.iter().rev().find_map(|item| match item {
        Item::Tool(tool) if tool.is_running() => Some(tool.title.as_str()),
        _ => None,
    })
}

pub fn bar_note(status: CardStatus, now: String, findings: usize) -> String {
    if status.is_active() {
        now
    } else if findings > 0 {
        labels::findings_heading(findings)
    } else {
        String::new()
    }
}

pub fn now_label(
    status: CardStatus,
    tool: Option<&str>,
    running_subagents: usize,
    thinking: bool,
) -> String {
    if !status.is_active() {
        return labels::status_label(status).to_owned();
    }
    if running_subagents > 0 {
        return labels::waiting_subagents(running_subagents);
    }
    tool.filter(|title| !title.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| activity_label(0, thinking))
        .unwrap_or_else(|| labels::status_label(status).to_owned())
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::agents::transcript::{ThoughtItem, ToolItem};

    fn tool(kind: &str, status: ToolStatus) -> Item {
        Item::Tool(ToolItem {
            id: String::new(),
            title: String::new(),
            kind: kind.into(),
            status,
            output: None,
            started: None,
            finished: None,
            subagent: None,
            stopped: false,
        })
    }

    fn thought(seconds: Option<u64>) -> Item {
        let started = Instant::now();
        Item::Thought(ThoughtItem {
            text: String::new(),
            started: seconds.map(|_| started),
            finished: seconds.map(|seconds| started + Duration::from_secs(seconds)),
        })
    }

    #[test]
    fn counts_actions_by_kind_most_frequent_first() {
        let items = [
            tool("search", ToolStatus::Completed),
            tool("execute", ToolStatus::Completed),
            tool("read", ToolStatus::Completed),
            tool("execute", ToolStatus::Completed),
            tool("read", ToolStatus::Completed),
            tool("execute", ToolStatus::Completed),
        ];
        let summary = summarize(&items);
        assert_eq!(summary.actions, 6);
        assert_eq!(
            summary.by_kind,
            vec![
                ("execute".to_owned(), 3),
                ("read".to_owned(), 2),
                ("search".to_owned(), 1)
            ]
        );
    }

    #[test]
    fn ties_keep_the_order_of_first_appearance() {
        let items = [
            tool("read", ToolStatus::Completed),
            tool("edit", ToolStatus::Completed),
            tool("search", ToolStatus::Completed),
        ];
        let kinds: Vec<_> = summarize(&items)
            .by_kind
            .into_iter()
            .map(|(kind, _)| kind)
            .collect();
        assert_eq!(kinds, ["read", "edit", "search"]);
    }

    #[test]
    fn counts_failed_tools() {
        let items = [
            tool("read", ToolStatus::Failed),
            tool("read", ToolStatus::Completed),
            tool("execute", ToolStatus::Failed),
            tool("execute", ToolStatus::InProgress),
        ];
        assert_eq!(summarize(&items).failed, 2);
    }

    #[test]
    fn sums_known_thought_durations_only() {
        let items = [
            thought(Some(10)),
            thought(None),
            thought(Some(38)),
            tool("read", ToolStatus::Completed),
        ];
        let summary = summarize(&items);
        assert_eq!(summary.thinking, Some(Duration::from_secs(48)));
        assert_eq!(summary.thoughts, 3);
        assert_eq!(summary.actions, 1);
    }

    #[test]
    fn waiting_subagents_shows_even_when_not_thinking_and_replaces_thinking() {
        assert_eq!(activity_label(2, false), Some(labels::waiting_subagents(2)));
        assert_eq!(activity_label(1, true), Some(labels::waiting_subagents(1)));
        assert_eq!(activity_label(0, true), Some(labels::THINKING.to_owned()));
        assert_eq!(activity_label(0, false), None);
    }

    fn titled(title: &str, status: ToolStatus) -> Item {
        let Item::Tool(mut tool) = tool("read", status) else {
            unreachable!()
        };
        tool.title = title.into();
        Item::Tool(tool)
    }

    #[test]
    fn current_tool_is_the_last_one_in_progress() {
        let items = [
            titled("first", ToolStatus::InProgress),
            titled("done", ToolStatus::Completed),
            titled("second", ToolStatus::InProgress),
            titled("after", ToolStatus::Failed),
        ];
        assert_eq!(current_tool(&items), Some("second"));
        assert_eq!(current_tool(&items[1..2]), None);
    }

    #[test]
    fn current_tool_skips_tools_stopped_by_an_earlier_turn() {
        let Item::Tool(mut stopped) = titled("old", ToolStatus::InProgress) else {
            unreachable!()
        };
        stopped.stopped = true;
        let items = [titled("live", ToolStatus::InProgress), Item::Tool(stopped)];
        assert_eq!(current_tool(&items), Some("live"));
        assert_eq!(current_tool(&items[1..]), None);
    }

    #[test]
    fn bar_note_never_repeats_the_status_of_a_finished_session() {
        let running = CardStatus::Running;
        assert_eq!(bar_note(running, "Read a.rs".into(), 3), "Read a.rs");
        assert_eq!(
            bar_note(CardStatus::Completed, "x".into(), 3),
            labels::findings_heading(3)
        );
        assert_eq!(bar_note(CardStatus::Completed, "x".into(), 0), "");
        assert_eq!(bar_note(CardStatus::Failed, "x".into(), 0), "");
    }

    #[test]
    fn now_label_prefers_subagents_then_the_tool_then_thinking() {
        let running = CardStatus::Running;
        assert_eq!(
            now_label(running, Some("Read a.rs"), 2, true),
            labels::waiting_subagents(2)
        );
        assert_eq!(now_label(running, Some("Read a.rs"), 0, true), "Read a.rs");
        assert_eq!(now_label(running, Some("  "), 0, true), labels::THINKING);
        assert_eq!(now_label(running, None, 0, true), labels::THINKING);
        assert_eq!(
            now_label(running, None, 0, false),
            labels::status_label(running)
        );
        assert_eq!(
            now_label(CardStatus::Awaiting, Some("Edit"), 0, false),
            "Edit"
        );
    }

    #[test]
    fn finished_sessions_show_their_final_state() {
        for status in [
            CardStatus::Completed,
            CardStatus::Failed,
            CardStatus::Archived,
        ] {
            assert_eq!(
                now_label(status, Some("Read a.rs"), 1, true),
                labels::status_label(status)
            );
        }
    }

    #[test]
    fn unknown_durations_leave_thinking_empty() {
        let summary = summarize(&[thought(None), thought(None)]);
        assert_eq!(summary.thinking, None);
        assert_eq!(summary.thoughts, 2);
        assert_eq!(summary.actions, 0);
        assert!(summary.by_kind.is_empty());
    }
}
