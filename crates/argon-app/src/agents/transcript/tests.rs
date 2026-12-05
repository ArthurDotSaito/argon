use std::time::{Duration, Instant};

use argon_agents::{
    AgentEvent, Attachment, PermissionOption, SUBAGENT_KIND, SavedFinding, ToolStatus,
};
use argon_core::{Finding, PermissionMode, ReviewEvent, Severity, Side};
use argon_store::SessionStatus;

use super::*;

fn message(text: &str) -> AgentEvent {
    AgentEvent::MessageChunk(text.into())
}

fn thought(text: &str) -> AgentEvent {
    AgentEvent::ThoughtChunk(text.into())
}

fn user(text: &str) -> AgentEvent {
    AgentEvent::UserMessage(text.into())
}

fn ended(reason: &str) -> AgentEvent {
    AgentEvent::TurnEnded {
        stop_reason: reason.into(),
    }
}

fn permission(id: &str) -> AgentEvent {
    AgentEvent::PermissionRequest {
        request_id: id.into(),
        title: "Rodar pnpm test".into(),
        kind: "execute".into(),
        options: vec![PermissionOption {
            id: "allow".into(),
            label: "Allow".into(),
            kind: "allow_once".into(),
        }],
    }
}

fn replay(events: &[AgentEvent]) -> Transcript {
    let mut transcript = Transcript::default();
    for event in events {
        transcript.apply(event, None);
    }
    transcript
}

#[test]
fn consecutive_message_chunks_form_one_message() {
    let transcript = replay(&[
        user("revise"),
        message("Encontrei "),
        message("2 pontos."),
        thought("hmm"),
        message("Fim."),
    ]);
    assert_eq!(
        transcript.items(),
        [
            Item::User("revise".into()),
            Item::Agent("Encontrei 2 pontos.".into()),
            Item::Thought(ThoughtItem {
                text: "hmm".into(),
                started: None,
                finished: None,
            }),
            Item::Agent("Fim.".into()),
        ]
    );
    assert!(transcript.is_streaming());
}

#[test]
fn thought_records_its_duration_when_something_else_arrives() {
    let start = Instant::now();
    let mut transcript = Transcript::default();
    transcript.apply(&user("go"), Some(start));
    transcript.apply(&thought("a"), Some(start));
    transcript.apply(&thought("b"), Some(start + Duration::from_secs(1)));
    transcript.apply(&message("ok"), Some(start + Duration::from_secs(4)));
    let Item::Thought(item) = &transcript.items()[1] else {
        panic!("expected thought");
    };
    assert_eq!(item.text, "ab");
    assert_eq!(item.duration(), Some(Duration::from_secs(4)));
}

#[test]
fn tool_updates_change_status_and_output_in_place() {
    let transcript = replay(&[
        user("go"),
        AgentEvent::ToolCall {
            id: "t1".into(),
            title: "Read src/a.rs".into(),
            kind: "read".into(),
            status: ToolStatus::Pending,
        },
        message("lendo"),
        AgentEvent::ToolCallUpdate {
            id: "t1".into(),
            status: Some(ToolStatus::Completed),
            output: Some("fn main() {}".into()),
            title: None,
        },
        AgentEvent::ToolCallUpdate {
            id: "t1".into(),
            status: None,
            output: None,
            title: Some("cat src/a.rs".into()),
        },
        AgentEvent::ToolCallUpdate {
            id: "unknown".into(),
            status: Some(ToolStatus::Failed),
            output: None,
            title: None,
        },
    ]);
    assert_eq!(transcript.items().len(), 3);
    assert_eq!(
        transcript.items()[1],
        Item::Tool(ToolItem {
            id: "t1".into(),
            title: "cat src/a.rs".into(),
            kind: "read".into(),
            status: ToolStatus::Completed,
            output: Some("fn main() {}".into()),
            started: None,
            finished: None,
            subagent: None,
            stopped: false,
        })
    );
}

#[test]
fn plan_updates_replace_the_plan_of_the_current_turn() {
    let transcript = replay(&[
        user("go"),
        AgentEvent::Plan(vec!["ler".into()]),
        message("x"),
        AgentEvent::Plan(vec!["ler".into(), "testar".into()]),
        ended("end_turn"),
        user("de novo"),
        AgentEvent::Plan(vec!["outro".into()]),
    ]);
    let plans: Vec<_> = transcript
        .items()
        .iter()
        .filter_map(|item| match item {
            Item::Plan(entries) => Some(entries.len()),
            _ => None,
        })
        .collect();
    assert_eq!(plans, [2, 1]);
}

fn plan_draft(id: i64) -> AgentEvent {
    AgentEvent::PlanDraft {
        draft_id: id,
        markdown: "## Plano".into(),
    }
}

#[test]
fn a_redrafted_plan_moves_to_the_latest_turn() {
    let transcript = replay(&[
        user("planeje"),
        message("a"),
        plan_draft(1),
        ended("end_turn"),
        user("ajuste"),
        AgentEvent::Plan(vec!["ler".into()]),
        message("b"),
        plan_draft(1),
        AgentEvent::Plan(vec!["ler".into(), "testar".into()]),
        ended("end_turn"),
    ]);
    assert_eq!(
        transcript.items(),
        [
            Item::User("planeje".into()),
            Item::Agent("a".into()),
            Item::User("ajuste".into()),
            Item::Plan(vec!["ler".into(), "testar".into()]),
            Item::Agent("b".into()),
            Item::PlanDraft(1),
        ]
    );
}

#[test]
fn a_new_draft_after_publishing_gets_its_own_card() {
    let transcript = replay(&[user("planeje"), plan_draft(1), plan_draft(2)]);
    assert_eq!(
        transcript.items(),
        [
            Item::User("planeje".into()),
            Item::PlanDraft(1),
            Item::PlanDraft(2),
        ]
    );
}

#[test]
fn status_follows_turn_and_pending_permissions() {
    let mut transcript = replay(&[user("go"), permission("perm-1")]);
    assert_eq!(transcript.status(), SessionStatus::AwaitingUser);
    assert_eq!(transcript.pending_count(), 1);
    assert!(!transcript.is_thinking());
    transcript.resolve(
        "perm-1",
        PermissionState::Answered("Permitir uma vez".into()),
    );
    assert_eq!(transcript.status(), SessionStatus::Running);
    assert!(transcript.is_thinking());
    transcript.apply(&ended("end_turn"), None);
    assert_eq!(transcript.status(), SessionStatus::Completed);
    transcript.apply(&user("mais"), None);
    transcript.mark_failed();
    assert_eq!(transcript.status(), SessionStatus::Failed);
}

#[test]
fn turn_end_expires_unanswered_permissions_and_notes_interruptions() {
    let transcript = replay(&[user("go"), permission("perm-1"), ended("cancelled")]);
    assert!(matches!(
        &transcript.items()[1],
        Item::Permission(item) if item.state == PermissionState::Expired
    ));
    assert_eq!(
        transcript.items().last(),
        Some(&Item::Interrupted("cancelled".into()))
    );
    assert_eq!(transcript.pending_count(), 0);
}

#[test]
fn settle_keeps_only_permissions_still_pending_in_the_agent() {
    let mut transcript = replay(&[user("go"), permission("perm-1"), permission("perm-2")]);
    transcript.settle(SessionStatus::AwaitingUser, &["perm-2".to_owned()]);
    let states: Vec<_> = transcript
        .items()
        .iter()
        .filter_map(|item| match item {
            Item::Permission(item) => Some(item.state.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(states, [PermissionState::Expired, PermissionState::Pending]);
    assert_eq!(transcript.status(), SessionStatus::AwaitingUser);
}

#[test]
fn settle_does_not_reopen_a_finished_turn() {
    let mut fresh = Transcript::default();
    fresh.settle(SessionStatus::Running, &[]);
    assert!(fresh.in_turn());
    let mut finished = replay(&[user("go"), ended("end_turn")]);
    finished.settle(SessionStatus::Running, &[]);
    assert!(!finished.in_turn());
    finished.settle(SessionStatus::Failed, &[]);
    assert_eq!(finished.status(), SessionStatus::Failed);
}

#[test]
fn findings_event_keeps_ids_and_skipped_count() {
    let finding = Finding {
        severity: Severity::High,
        file: "src/a.rs".into(),
        line: 3,
        side: Side::Right,
        title: "t".into(),
        body: "b".into(),
        suggestion: None,
        target: None,
    };
    let transcript = replay(&[
        user("go"),
        ended("end_turn"),
        AgentEvent::Findings {
            findings: vec![SavedFinding { id: 7, finding }],
            skipped: vec![
                "finding `a`: file `vendor/x.rs` is not part of the PR".into(),
                "item 2: missing field `line`".into(),
                "finding `b`: file `y` is not part of the PR".into(),
            ],
        },
        AgentEvent::Error("aviso".into()),
    ]);
    assert_eq!(
        &transcript.items()[1..],
        [
            Item::Findings {
                ids: vec![7],
                outside: 2,
                unreadable: 1,
            },
            Item::Error("aviso".into()),
        ]
    );
    assert_eq!(transcript.status(), SessionStatus::Completed);
}

#[test]
fn empty_findings_only_show_for_the_review_turn() {
    let empty = || AgentEvent::Findings {
        findings: Vec::new(),
        skipped: Vec::new(),
    };
    let transcript = replay(&[
        user("revise"),
        ended("end_turn"),
        empty(),
        user("e isso?"),
        ended("end_turn"),
        empty(),
    ]);
    let blocks = transcript
        .items()
        .iter()
        .filter(|item| matches!(item, Item::Findings { .. }))
        .count();
    assert_eq!(blocks, 1);
}

#[test]
fn long_tool_output_is_clipped_when_applied() {
    let transcript = replay(&[
        user("go"),
        AgentEvent::ToolCall {
            id: "t".into(),
            title: "cat".into(),
            kind: "read".into(),
            status: ToolStatus::InProgress,
        },
        AgentEvent::ToolCallUpdate {
            id: "t".into(),
            status: None,
            output: Some("é".repeat(20_000)),
            title: None,
        },
    ]);
    let Item::Tool(tool) = &transcript.items()[1] else {
        panic!("expected tool");
    };
    let output = tool.output.as_deref().unwrap();
    assert!(output.len() <= 16 * 1024 + 32);
    assert!(output.ends_with("… saída truncada"));
}

fn resolved(id: &str) -> AgentEvent {
    AgentEvent::PermissionResolved {
        request_id: id.into(),
    }
}

#[test]
fn permission_resolved_closes_only_the_matching_pending_card() {
    let mut transcript = replay(&[
        user("go"),
        permission("perm-1"),
        permission("perm-2"),
        resolved("perm-1"),
    ]);
    let states: Vec<_> = transcript
        .items()
        .iter()
        .filter_map(|item| match item {
            Item::Permission(item) => Some(item.state.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(states, [PermissionState::Expired, PermissionState::Pending]);
    assert_eq!(transcript.pending_count(), 1);
    transcript.apply(&resolved("perm-2"), None);
    assert_eq!(transcript.pending_count(), 0);
    assert_eq!(transcript.status(), SessionStatus::Running);
}

#[test]
fn permission_resolved_keeps_the_answer_given_by_the_user() {
    let mut transcript = replay(&[user("go"), permission("perm-1")]);
    transcript.resolve("perm-1", PermissionState::Answered("Recusar".into()));
    transcript.apply(&resolved("perm-1"), None);
    transcript.apply(&resolved("unknown"), None);
    assert!(matches!(
        &transcript.items()[1],
        Item::Permission(item) if item.state == PermissionState::Answered("Recusar".into())
    ));
}

#[test]
fn replaying_stored_permission_events_leaves_no_pending_card() {
    let transcript = replay(&[
        user("go"),
        permission("perm-1"),
        AgentEvent::PermissionModeChanged(PermissionMode::AcceptEdits),
        resolved("perm-1"),
        ended("end_turn"),
    ]);
    assert_eq!(transcript.pending_count(), 0);
    assert_eq!(transcript.items().len(), 2);
    assert_eq!(
        transcript.permission_mode(),
        Some(PermissionMode::AcceptEdits)
    );
}

#[test]
fn permission_mode_changes_follow_the_latest_event() {
    let mut transcript = Transcript::default();
    assert_eq!(transcript.permission_mode(), None);
    transcript.apply(
        &AgentEvent::PermissionModeChanged(PermissionMode::FullAccess),
        None,
    );
    assert_eq!(
        transcript.permission_mode(),
        Some(PermissionMode::FullAccess)
    );
    transcript.apply(
        &AgentEvent::PermissionModeChanged(PermissionMode::Supervised),
        None,
    );
    assert_eq!(
        transcript.permission_mode(),
        Some(PermissionMode::Supervised)
    );
    transcript.set_permission_mode(PermissionMode::AcceptEdits);
    assert_eq!(
        transcript.permission_mode(),
        Some(PermissionMode::AcceptEdits)
    );
}

fn summary(id: i64, project_updated: bool) -> AgentEvent {
    AgentEvent::Summary {
        id,
        body: "## Este PR".into(),
        project_updated,
    }
}

#[test]
fn a_summary_event_becomes_a_card_where_it_happened() {
    let transcript = replay(&[
        user("resuma"),
        message("pronto"),
        summary(4, true),
        ended("end_turn"),
    ]);
    assert_eq!(
        transcript.items(),
        [
            Item::User("resuma".into()),
            Item::Agent("pronto".into()),
            Item::Summary {
                id: 4,
                project_updated: true,
            },
        ]
    );
}

#[test]
fn each_summary_keeps_its_own_card() {
    let transcript = replay(&[
        user("resuma"),
        summary(1, true),
        ended("end_turn"),
        user("de novo"),
        summary(2, false),
        ended("end_turn"),
    ]);
    let cards: Vec<&Item> = transcript
        .items()
        .iter()
        .filter(|item| matches!(item, Item::Summary { .. }))
        .collect();
    assert_eq!(
        cards,
        [
            &Item::Summary {
                id: 1,
                project_updated: true,
            },
            &Item::Summary {
                id: 2,
                project_updated: false,
            },
        ]
    );
}

fn dispatch(id: &str) -> AgentEvent {
    AgentEvent::ToolCall {
        id: id.into(),
        title: "Explore · Find usages".into(),
        kind: SUBAGENT_KIND.into(),
        status: ToolStatus::InProgress,
    }
}

fn progress(id: &str, title: &str, steps: u32) -> AgentEvent {
    AgentEvent::SubagentProgress {
        parent_id: id.into(),
        title: title.into(),
        steps,
    }
}

fn finish_tool(id: &str, status: ToolStatus) -> AgentEvent {
    AgentEvent::ToolCallUpdate {
        id: id.into(),
        status: Some(status),
        output: None,
        title: None,
    }
}

fn tool_at(transcript: &Transcript, index: usize) -> &ToolItem {
    let Item::Tool(tool) = &transcript.items()[index] else {
        panic!("expected tool");
    };
    tool
}

#[test]
fn a_subagent_tool_starts_with_empty_progress() {
    let transcript = replay(&[user("go"), dispatch("a1")]);
    assert_eq!(
        tool_at(&transcript, 1).subagent,
        Some(SubagentState {
            steps: 0,
            current: String::new()
        })
    );
    let plain = replay(&[
        user("go"),
        AgentEvent::ToolCall {
            id: "t1".into(),
            title: "Read".into(),
            kind: "read".into(),
            status: ToolStatus::Pending,
        },
    ]);
    assert_eq!(tool_at(&plain, 1).subagent, None);
}

#[test]
fn subagent_progress_updates_the_parent_tool_and_ignores_unknown_ids() {
    let transcript = replay(&[
        user("go"),
        dispatch("a1"),
        progress("a1", "Bash: ls", 1),
        progress("a1", "Read src/a.rs", 2),
        progress("other", "Bash: pwd", 9),
    ]);
    assert_eq!(transcript.items().len(), 2);
    assert_eq!(
        tool_at(&transcript, 1).subagent,
        Some(SubagentState {
            steps: 2,
            current: "Read src/a.rs".into()
        })
    );
}

#[test]
fn tool_timestamps_follow_the_call_and_its_completion() {
    let start = Instant::now();
    let mut transcript = Transcript::default();
    transcript.apply(&user("go"), Some(start));
    transcript.apply(&dispatch("a1"), Some(start + Duration::from_secs(1)));
    let running = tool_at(&transcript, 1);
    assert_eq!(running.finished, None);
    assert_eq!(
        running.elapsed(start + Duration::from_secs(49)),
        Some(Duration::from_secs(48))
    );

    transcript.apply(
        &finish_tool("a1", ToolStatus::Completed),
        Some(start + Duration::from_secs(11)),
    );
    let done = tool_at(&transcript, 1);
    assert_eq!(
        done.elapsed(start + Duration::from_secs(500)),
        Some(Duration::from_secs(10))
    );
}

#[test]
fn elapsed_is_unknown_without_a_start() {
    let transcript = replay(&[
        user("go"),
        dispatch("a1"),
        finish_tool("a1", ToolStatus::Failed),
    ]);
    let tool = tool_at(&transcript, 1);
    assert_eq!(tool.started, None);
    assert_eq!(tool.elapsed(Instant::now()), None);
}

#[test]
fn only_updates_to_a_final_status_stamp_the_finish() {
    let start = Instant::now();
    let mut transcript = Transcript::default();
    transcript.apply(&user("go"), Some(start));
    transcript.apply(&dispatch("a1"), Some(start));
    transcript.apply(&finish_tool("a1", ToolStatus::InProgress), Some(start));
    assert_eq!(tool_at(&transcript, 1).finished, None);
    transcript.apply(&finish_tool("a1", ToolStatus::Failed), Some(start));
    assert_eq!(tool_at(&transcript, 1).finished, Some(start));
}

#[test]
fn running_subagents_counts_unfinished_ones_during_the_turn() {
    let mut transcript = replay(&[user("go"), dispatch("a1"), dispatch("a2")]);
    assert_eq!(transcript.running_subagents(), 2);
    transcript.apply(&finish_tool("a1", ToolStatus::Completed), None);
    assert_eq!(transcript.running_subagents(), 1);
}

#[test]
fn running_subagents_ignores_other_tools() {
    let transcript = replay(&[
        user("go"),
        AgentEvent::ToolCall {
            id: "t1".into(),
            title: "Read".into(),
            kind: "read".into(),
            status: ToolStatus::InProgress,
        },
    ]);
    assert_eq!(transcript.running_subagents(), 0);
}

#[test]
fn ending_the_turn_stops_counting_subagents_that_never_finished() {
    for closing in [
        ended("end_turn"),
        ended("cancelled"),
        AgentEvent::Error("x".into()),
    ] {
        let mut transcript = replay(&[user("go"), dispatch("a1")]);
        transcript.apply(&closing, None);
        if matches!(closing, AgentEvent::Error(_)) {
            transcript.mark_failed();
        }
        assert_eq!(transcript.running_subagents(), 0);
        let tool = tool_at(&transcript, 1);
        assert!(tool.stopped);
        assert!(!tool.is_running());
        assert_eq!(tool.status, ToolStatus::InProgress);
    }

    let mut settled = replay(&[user("go"), dispatch("a1")]);
    settled.settle(SessionStatus::Completed, &[]);
    assert_eq!(settled.running_subagents(), 0);
    assert!(tool_at(&settled, 1).stopped);
}

#[test]
fn a_cancelled_subagent_stays_stopped_when_the_next_turn_starts() {
    let start = Instant::now();
    let mut transcript = Transcript::default();
    transcript.apply(&user("go"), Some(start));
    transcript.apply(&dispatch("a1"), Some(start));
    transcript.apply(&ended("cancelled"), Some(start + Duration::from_secs(5)));
    transcript.apply(&user("de novo"), Some(start + Duration::from_secs(60)));

    assert!(transcript.in_turn());
    assert_eq!(transcript.running_subagents(), 0);
    let old = tool_at(&transcript, 1);
    assert!(old.stopped);
    assert!(!old.is_running());
    assert_eq!(
        old.elapsed(start + Duration::from_secs(600)),
        Some(Duration::from_secs(5))
    );

    transcript.apply(&dispatch("a2"), Some(start + Duration::from_secs(61)));
    assert_eq!(transcript.running_subagents(), 1);
    let fresh = tool_at(&transcript, 4);
    assert!(!fresh.stopped);
    assert!(fresh.is_running());
}

#[test]
fn a_turn_that_never_ended_stops_its_subagents_when_the_next_prompt_arrives() {
    let transcript = replay(&[user("go"), dispatch("a1"), user("de novo")]);
    assert_eq!(transcript.running_subagents(), 0);
    assert!(tool_at(&transcript, 1).stopped);
}

#[test]
fn a_late_final_status_clears_the_stopped_marker() {
    let mut transcript = replay(&[user("go"), dispatch("a1"), ended("cancelled")]);
    transcript.apply(&finish_tool("a1", ToolStatus::Completed), None);
    let tool = tool_at(&transcript, 1);
    assert!(!tool.stopped);
    assert_eq!(tool.status, ToolStatus::Completed);
}

fn attachment(name: &str) -> Attachment {
    Attachment {
        path: name.into(),
        media_type: "image/png".into(),
    }
}

#[test]
fn user_attachments_follow_the_user_message_as_their_own_item() {
    let transcript = replay(&[
        user("veja"),
        AgentEvent::UserAttachments {
            attachments: vec![attachment("1-a.png"), attachment("2-b.png")],
        },
        message("ok"),
    ]);
    assert_eq!(
        transcript.items(),
        [
            Item::User("veja".into()),
            Item::UserImages(vec![attachment("1-a.png"), attachment("2-b.png")]),
            Item::Agent("ok".into()),
        ]
    );
    assert!(transcript.in_turn());
}

#[test]
fn old_logs_replay_a_subagent_dispatch_as_a_plain_tool() {
    let transcript = replay(&[
        user("go"),
        AgentEvent::ToolCall {
            id: "t1".into(),
            title: "Task".into(),
            kind: "other".into(),
            status: ToolStatus::InProgress,
        },
        finish_tool("t1", ToolStatus::Completed),
    ]);
    let tool = tool_at(&transcript, 1);
    assert_eq!(tool.subagent, None);
    assert_eq!(tool.title, "Task");
    assert_eq!(transcript.running_subagents(), 0);
}

fn review_comment(verdict: Option<ReviewEvent>, body: &str) -> AgentEvent {
    AgentEvent::ReviewComment {
        verdict,
        body: body.into(),
    }
}

#[test]
fn a_review_comment_becomes_its_own_item_after_the_turn_text() {
    let transcript = replay(&[
        user("revise"),
        message("pronto"),
        ended("end_turn"),
        review_comment(Some(ReviewEvent::Approve), "Pode seguir."),
    ]);
    assert_eq!(
        transcript.items(),
        [
            Item::User("revise".into()),
            Item::Agent("pronto".into()),
            Item::ReviewComment {
                verdict: Some(ReviewEvent::Approve),
                body: "Pode seguir.".into(),
            },
        ]
    );
}

#[test]
fn each_turn_comment_adds_a_new_item() {
    let transcript = replay(&[
        user("revise"),
        ended("end_turn"),
        review_comment(Some(ReviewEvent::RequestChanges), "Primeiro."),
        user("de novo"),
        ended("end_turn"),
        review_comment(None, "Segundo."),
    ]);
    let comments: Vec<&Item> = transcript
        .items()
        .iter()
        .filter(|item| matches!(item, Item::ReviewComment { .. }))
        .collect();
    assert_eq!(
        comments,
        [
            &Item::ReviewComment {
                verdict: Some(ReviewEvent::RequestChanges),
                body: "Primeiro.".into(),
            },
            &Item::ReviewComment {
                verdict: None,
                body: "Segundo.".into(),
            },
        ]
    );
}
