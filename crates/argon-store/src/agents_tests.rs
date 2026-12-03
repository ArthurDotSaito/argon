use super::*;

pub(crate) fn new_session(id: &str) -> NewAgentSession {
    NewAgentSession {
        id: id.to_owned(),
        pr: PrKey::new("github.com", "PR_kw1"),
        agent: AgentKind::OpenCode,
        model: "opencode-go/glm-5.2".to_owned(),
        template: "review-padrao".to_owned(),
        worktree_path: Some(PathBuf::from(r"C:\work\pr-1")),
        acp_session_id: Some("ses_1".to_owned()),
        transport: "acp".to_owned(),
        permission_mode: "supervised".to_owned(),
        nonce: "abcd".to_owned(),
        allowed_files: vec!["src/a.rs".to_owned(), "README.md".to_owned()],
        kind: argon_core::SessionKind::Review,
        base_sha: None,
        related_worktrees: Vec::new(),
        repo: None,
        pr_number: None,
        refresh_project: false,
        local_roots: Vec::new(),
    }
}

#[test]
fn session_row_is_archived_when_status_or_pending_archive() {
    let mut store = Store::open_in_memory().unwrap();
    store.create_session(&new_session("s1")).unwrap();
    let mut row = store.session("s1").unwrap().unwrap();

    row.status = SessionStatus::Archived;
    assert!(row.is_archived());

    row.status = SessionStatus::Completed;
    row.failure_reason = Some(crate::ARCHIVE_PENDING.to_owned());
    assert!(row.is_archived());

    row.failure_reason = None;
    assert!(!row.is_archived());

    row.status = SessionStatus::Failed;
    row.failure_reason = Some("boom".to_owned());
    assert!(!row.is_archived());
}

#[test]
fn local_roots_round_trip_and_never_feed_worktree_cleanup() {
    let mut store = Store::open_in_memory().unwrap();
    let mut session = new_session("s1");
    session.related_worktrees = vec![PathBuf::from(r"C:\wt\rel-a")];
    session.local_roots = vec![
        PathBuf::from(r"D:\src\pacientes-api"),
        PathBuf::from(r"D:\src\fila"),
    ];
    store.create_session(&session).unwrap();
    store.create_session(&new_session("s2")).unwrap();
    store
        .set_session_status("s1", SessionStatus::Completed)
        .unwrap();

    let row = store.session("s1").unwrap().unwrap();
    assert_eq!(row.local_roots, session.local_roots);
    assert!(store.session("s2").unwrap().unwrap().local_roots.is_empty());
    let known = store.worktree_paths().unwrap();
    let stale = store
        .stale_worktrees(chrono::Utc::now() + chrono::TimeDelta::days(1))
        .unwrap();
    for local in &session.local_roots {
        assert!(!known.contains(local));
        assert!(stale.iter().all(|stale| &stale.path != local));
    }
}

#[test]
fn summary_target_round_trips() {
    let mut store = Store::open_in_memory().unwrap();
    let mut session = new_session("s1");
    session.kind = argon_core::SessionKind::Summary;
    session.repo = Some("acme/api".to_owned());
    session.pr_number = Some(42);
    session.refresh_project = true;
    store.create_session(&session).unwrap();
    store.create_session(&new_session("s2")).unwrap();

    let row = store.session("s1").unwrap().unwrap();
    let plain = store.session("s2").unwrap().unwrap();

    assert_eq!(row.repo.as_deref(), Some("acme/api"));
    assert_eq!(row.pr_number, Some(42));
    assert!(row.refresh_project);
    assert_eq!(plain.repo, None);
    assert_eq!(plain.pr_number, None);
    assert!(!plain.refresh_project);
}

#[test]
fn related_worktrees_round_trip_and_feed_worktree_paths() {
    let mut store = Store::open_in_memory().unwrap();
    let mut session = new_session("s1");
    session.related_worktrees = vec![PathBuf::from(r"C:\wt\rel-a"), PathBuf::from(r"C:\wt\rel-b")];
    store.create_session(&session).unwrap();
    store.create_session(&new_session("s2")).unwrap();

    let row = store.session("s1").unwrap().unwrap();
    assert_eq!(row.related_worktrees, session.related_worktrees);
    assert!(
        store
            .session("s2")
            .unwrap()
            .unwrap()
            .related_worktrees
            .is_empty()
    );
    let paths = store.worktree_paths().unwrap();
    assert!(paths.contains(&PathBuf::from(r"C:\wt\rel-a")));
    assert!(paths.contains(&PathBuf::from(r"C:\wt\rel-b")));
    assert_eq!(paths.len(), 4);
}

#[test]
fn creates_and_lists_sessions_with_context() {
    let mut store = Store::open_in_memory().unwrap();
    store.create_session(&new_session("s1")).unwrap();
    let rows = store.sessions().unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.id, "s1");
    assert_eq!(row.pr, PrKey::new("github.com", "PR_kw1"));
    assert_eq!(row.agent, AgentKind::OpenCode);
    assert_eq!(row.status, SessionStatus::Running);
    assert_eq!(row.acp_session_id.as_deref(), Some("ses_1"));
    assert_eq!(row.nonce, "abcd");
    assert_eq!(row.allowed_files, ["src/a.rs", "README.md"]);
    assert_eq!(row.worktree_path, Some(PathBuf::from(r"C:\work\pr-1")));
    assert_eq!(store.session("s1").unwrap().as_ref(), Some(row));
    assert!(store.session("missing").unwrap().is_none());
}

#[test]
fn updates_status_and_model() {
    let mut store = Store::open_in_memory().unwrap();
    store.create_session(&new_session("s1")).unwrap();
    for status in [
        SessionStatus::AwaitingUser,
        SessionStatus::Completed,
        SessionStatus::Failed,
        SessionStatus::Running,
    ] {
        store.set_session_status("s1", status).unwrap();
        assert_eq!(store.session("s1").unwrap().unwrap().status, status);
    }
    store.set_session_model("s1", "opus").unwrap();
    assert_eq!(store.session("s1").unwrap().unwrap().model, "opus");
}

#[test]
fn updates_the_agent_session_id() {
    let mut store = Store::open_in_memory().unwrap();
    store.create_session(&new_session("s1")).unwrap();
    store.set_session_acp_id("s1", "ses_2").unwrap();
    assert_eq!(
        store
            .session("s1")
            .unwrap()
            .unwrap()
            .acp_session_id
            .as_deref(),
        Some("ses_2")
    );
}

#[test]
fn duplicate_session_id_is_an_error() {
    let mut store = Store::open_in_memory().unwrap();
    store.create_session(&new_session("s1")).unwrap();
    assert!(store.create_session(&new_session("s1")).is_err());
}

#[test]
fn transport_round_trips() {
    let mut store = Store::open_in_memory().unwrap();
    let mut session = new_session("s1");
    session.transport = "claude-stream".to_owned();
    store.create_session(&session).unwrap();
    assert_eq!(
        store.session("s1").unwrap().unwrap().transport,
        "claude-stream"
    );
    assert_eq!(store.sessions().unwrap()[0].transport, "claude-stream");
}

#[test]
fn permission_mode_round_trips_and_updates() {
    let mut store = Store::open_in_memory().unwrap();
    let mut session = new_session("s1");
    session.permission_mode = "accept-edits".to_owned();
    store.create_session(&session).unwrap();
    assert_eq!(
        store.session("s1").unwrap().unwrap().permission_mode,
        "accept-edits"
    );
    assert_eq!(store.sessions().unwrap()[0].permission_mode, "accept-edits");
    store
        .set_session_permission_mode("s1", "full-access")
        .unwrap();
    assert_eq!(
        store.session("s1").unwrap().unwrap().permission_mode,
        "full-access"
    );
}

#[test]
fn status_and_state_strings_round_trip() {
    for status in [
        SessionStatus::Running,
        SessionStatus::AwaitingUser,
        SessionStatus::Completed,
        SessionStatus::Failed,
        SessionStatus::Archived,
    ] {
        assert_eq!(SessionStatus::parse(status.as_str()), Some(status));
    }
    for state in [
        FindingState::New,
        FindingState::Added,
        FindingState::Ignored,
    ] {
        assert_eq!(FindingState::parse(state.as_str()), Some(state));
    }
    assert_eq!(SessionStatus::parse("bogus"), None);
}

fn member(id: &str, number: u64, files: &[&str]) -> ReviewMember {
    ReviewMember {
        pr: PrKey::new("github.com", id),
        pr_ref: PrRef::new("Acme/Api", number),
        allowed_files: files.iter().map(|file| (*file).to_owned()).collect(),
        head_oid: Some(format!("oid-{number}")),
        worktree: PathBuf::from(format!(r"C:\work\pr-{number}")),
    }
}

#[test]
fn session_members_round_trip_in_insertion_order() {
    let mut store = Store::open_in_memory().unwrap();
    store.create_session(&new_session("s1")).unwrap();
    let mut headless = member("PR_b", 9, &[]);
    headless.head_oid = None;
    let members = [member("PR_z", 7, &["src/a.rs", "b.md"]), headless];
    store.save_session_members("s1", &members).unwrap();
    assert_eq!(store.session_members("s1").unwrap(), members);
    assert!(store.session_members("other").unwrap().is_empty());
}

#[test]
fn all_session_members_groups_every_session_in_one_query() {
    let mut store = Store::open_in_memory().unwrap();
    store.create_session(&new_session("s1")).unwrap();
    store.create_session(&new_session("s2")).unwrap();
    store.create_session(&new_session("s3")).unwrap();
    store
        .save_session_members("s1", &[member("PR_a", 1, &[]), member("PR_b", 2, &[])])
        .unwrap();
    store
        .save_session_members("s2", &[member("PR_b", 2, &[])])
        .unwrap();
    let all = store.all_session_members().unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(
        all["s1"],
        vec![
            PrKey::new("github.com", "PR_a"),
            PrKey::new("github.com", "PR_b")
        ]
    );
    assert_eq!(all["s2"], vec![PrKey::new("github.com", "PR_b")]);
    assert!(!all.contains_key("s3"));
}

fn pr(id: &str) -> PrKey {
    PrKey::new("github.com", id)
}

#[test]
fn saving_members_replaces_the_previous_set() {
    let mut store = Store::open_in_memory().unwrap();
    store.create_session(&new_session("s1")).unwrap();
    store
        .save_session_members("s1", &[member("PR_a", 1, &[]), member("PR_b", 2, &[])])
        .unwrap();
    let kept = [member("PR_b", 2, &["x"])];
    store.save_session_members("s1", &kept).unwrap();
    assert_eq!(store.session_members("s1").unwrap(), kept);
    assert!(store.sessions_for_member(&pr("PR_a")).unwrap().is_empty());
}

#[test]
fn member_repo_is_stored_lowercase() {
    let mut store = Store::open_in_memory().unwrap();
    store.create_session(&new_session("s1")).unwrap();
    let mut mixed = member("PR_a", 1, &[]);
    mixed.pr_ref.repo = "Acme/Api".to_owned();
    store.save_session_members("s1", &[mixed]).unwrap();
    assert_eq!(
        store.session_members("s1").unwrap()[0].pr_ref.repo,
        "acme/api"
    );
}

#[test]
fn sessions_for_member_filters_by_host_and_orders_by_creation() {
    let mut store = Store::open_in_memory().unwrap();
    for (id, created) in [("s1", 30), ("s2", 10), ("s3", 20)] {
        store.create_session(&new_session(id)).unwrap();
        store
            .conn
            .execute(
                "UPDATE agent_sessions SET created_at = ?1 WHERE id = ?2",
                params![created, id],
            )
            .unwrap();
    }
    store
        .save_session_members("s1", &[member("PR_a", 1, &[])])
        .unwrap();
    store
        .save_session_members("s2", &[member("PR_a", 1, &[]), member("PR_b", 2, &[])])
        .unwrap();
    let mut elsewhere = member("PR_a", 1, &[]);
    elsewhere.pr = PrKey::new("ghe.acme.io", "PR_a");
    store.save_session_members("s3", &[elsewhere]).unwrap();
    assert_eq!(
        store.sessions_for_member(&pr("PR_a")).unwrap(),
        ["s2", "s1"]
    );
    assert_eq!(store.sessions_for_member(&pr("PR_b")).unwrap(), ["s2"]);
    assert_eq!(
        store
            .sessions_for_member(&PrKey::new("ghe.acme.io", "PR_a"))
            .unwrap(),
        ["s3"]
    );
    assert!(store.sessions_for_member(&pr("PR_c")).unwrap().is_empty());
}

#[test]
fn deleting_a_session_cascades_to_its_members() {
    let mut store = Store::open_in_memory().unwrap();
    store.create_session(&new_session("s1")).unwrap();
    store.create_session(&new_session("s2")).unwrap();
    store
        .save_session_members("s1", &[member("PR_a", 1, &[])])
        .unwrap();
    store
        .save_session_members("s2", &[member("PR_a", 1, &[])])
        .unwrap();
    store
        .conn
        .execute("DELETE FROM agent_sessions WHERE id = 's1'", [])
        .unwrap();
    assert!(store.session_members("s1").unwrap().is_empty());
    assert_eq!(store.sessions_for_member(&pr("PR_a")).unwrap(), ["s2"]);
}
