use argon_core::{AgentKind, Config, PrKey, SessionKind};
use argon_store::{NewAgentSession, SessionStatus, Store};
use serde_json::json;

use super::*;
use crate::Transport;
use crate::registry::agent_spec;
use crate::session::{SessionContext, SessionOptions, SessionWriter, native_options_for};

const ID: &str = "0f8e4d2c-1b3a-4c5d-9e6f-7a8b9c0d1e2f";
const SESSION: &str = "s1";
const FORKED_ID: &str = "11111111-2222-4333-8444-555555555555";

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn stream_args() -> Vec<String> {
    strings(&[
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--permission-prompt-tool",
        "stdio",
        "--permission-mode",
        "default",
        "--setting-sources",
        "user",
        "--strict-mcp-config",
    ])
}

fn cwd() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(r"C:\work\repo")
    } else {
        PathBuf::from("/work/repo")
    }
}

fn inside(name: &str) -> String {
    cwd().join(name).to_string_lossy().into_owned()
}

fn outside() -> String {
    if cfg!(windows) {
        r"C:\Users\me\.ssh\id_rsa".to_owned()
    } else {
        "/home/me/.ssh/id_rsa".to_owned()
    }
}

fn native_ask(kind: &str, paths: &[String]) -> PermissionAsk {
    PermissionAsk {
        tool_call_id: None,
        kind: kind.to_owned(),
        title: "Tool".to_owned(),
        paths: paths.to_vec(),
        options: native_options_for(kind),
        subagent: None,
    }
}

fn granted(tools: &[&str]) -> HashSet<String> {
    tools.iter().map(|tool| (*tool).to_owned()).collect()
}

fn related(name: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(format!(r"C:\work\{name}"))
    } else {
        PathBuf::from(format!("/work/{name}"))
    }
}

fn scope(mode: PermissionMode, kind: SessionKind) -> Scope<'static> {
    static CWD: std::sync::LazyLock<PathBuf> = std::sync::LazyLock::new(cwd);
    Scope {
        cwd: &CWD,
        read_roots: &[],
        mode,
        kind,
    }
}

#[test]
fn new_session_args_pin_the_session_id_and_model() {
    let args = launch_args(
        &strings(&["--debug"]),
        Start::New(ID),
        "sonnet",
        SessionKind::Review,
        &[],
    );

    let mut expected = strings(&["--debug"]);
    expected.extend(stream_args());
    expected.extend(strings(&["--session-id", ID, "--model", "sonnet"]));
    assert_eq!(args, expected);
}

#[test]
fn resume_args_use_the_resume_flag() {
    let args = launch_args(&[], Start::Resume(ID), "opus", SessionKind::Review, &[]);

    let mut expected = stream_args();
    expected.extend(strings(&["--resume", ID, "--model", "opus"]));
    assert_eq!(args, expected);
}

#[test]
fn read_only_args_forbid_the_write_tools_and_review_args_do_not() {
    let review = launch_args(&[], Start::New(ID), "", SessionKind::Review, &[]);
    let mut expected = stream_args();
    expected.extend(strings(&[
        "--disallowedTools",
        "Edit,Write,MultiEdit,NotebookEdit",
        "--session-id",
        ID,
    ]));
    for kind in [SessionKind::Plan, SessionKind::Summary] {
        let started = launch_args(&[], Start::New(ID), "", kind, &[]);
        assert_eq!(started, expected, "{kind:?}");
        let resumed = launch_args(&[], Start::Resume(ID), "", kind, &[]);
        assert!(
            resumed.contains(&"--disallowedTools".to_owned()),
            "{kind:?}"
        );
    }
    assert!(!review.contains(&"--disallowedTools".to_owned()));
}

#[test]
fn summary_args_add_one_dir_per_read_root_on_start_and_resume() {
    let roots = [related("rel-abc"), related("rel-def")];
    let (first, second) = (
        roots[0].to_string_lossy().into_owned(),
        roots[1].to_string_lossy().into_owned(),
    );

    let started = launch_args(&[], Start::New(ID), "", SessionKind::Summary, &roots);
    let resumed = launch_args(&[], Start::Resume(ID), "opus", SessionKind::Summary, &roots);

    let mut expected = stream_args();
    expected.extend(strings(&[
        "--disallowedTools",
        "Edit,Write,MultiEdit,NotebookEdit",
        "--add-dir",
        &first,
        "--add-dir",
        &second,
        "--session-id",
        ID,
    ]));
    assert_eq!(started, expected);
    let mut expected_resume = stream_args();
    expected_resume.extend(strings(&[
        "--disallowedTools",
        "Edit,Write,MultiEdit,NotebookEdit",
        "--add-dir",
        &first,
        "--add-dir",
        &second,
        "--resume",
        ID,
        "--model",
        "opus",
    ]));
    assert_eq!(resumed, expected_resume);
}

#[test]
fn review_args_add_read_roots_without_the_read_only_tool_ban() {
    let roots = [related("rel-ctx-abc")];

    let args = launch_args(&[], Start::New(ID), "", SessionKind::Review, &roots);

    let add_dir = args.iter().position(|arg| arg == "--add-dir").unwrap();
    assert_eq!(args[add_dir + 1], roots[0].to_string_lossy());
    assert!(!args.contains(&"--disallowedTools".to_owned()));
}

#[test]
fn only_existing_read_roots_become_add_dirs() {
    let base = std::env::temp_dir().join(format!("argon-claude-add-dir-{}", std::process::id()));
    let present = base.join("rel-abc");
    std::fs::create_dir_all(&present).unwrap();
    let gone = base.join("rel-gone");

    let kept = existing_dirs(&[present.clone(), gone]);

    std::fs::remove_dir_all(&base).unwrap();
    assert_eq!(kept, [present]);
}

#[tokio::test]
async fn local_roots_become_add_dirs_after_the_read_roots() {
    let dir = std::env::temp_dir().join(format!("argon-claude-local-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let related = dir.join("rel-abc");
    let local = dir.join("pacientes-api");
    for path in [&related, &local] {
        std::fs::create_dir_all(path).unwrap();
    }
    let writer = SessionWriter::from_store(Store::open(&dir.join("argon.db")).unwrap()).unwrap();
    let tail = Arc::new(StderrTail::default());
    let shared = Arc::new(Shared::for_tests(
        SESSION,
        dir.clone(),
        writer,
        Arc::clone(&tail),
    ));
    let mut run = fake_run(&dir, "ok", &shared, tail);
    run.ctx.kind = SessionKind::Summary;
    run.ctx.read_roots = vec![related.clone()];
    run.ctx.local_roots = vec![local.clone()];
    let (answers, _answered) = mpsc::unbounded_channel();
    let (outputs, _received) = mpsc::unbounded_channel();

    let session = open(&run, answers, outputs).unwrap();
    let args = launch_args(
        &[],
        Start::New(ID),
        "",
        SessionKind::Summary,
        &existing_dirs(&session.read_roots),
    );

    assert_eq!(session.read_roots, [related.clone(), local.clone()]);
    let add_dirs: Vec<String> = args
        .windows(2)
        .filter(|pair| pair[0] == "--add-dir")
        .map(|pair| pair[1].clone())
        .collect();
    assert_eq!(
        add_dirs,
        [
            related.to_string_lossy().into_owned(),
            local.to_string_lossy().into_owned()
        ]
    );
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_automatic_read_only_denials_use_the_read_only_refusal_message() {
    let edit = native_ask("edit", &[inside("src/a.rs")]);
    let command = native_ask("execute", &[]);
    let refusal =
        |ask: &PermissionAsk, kind| denial_message(ask, &scope(PermissionMode::Supervised, kind));

    assert_eq!(
        refusal(&edit, SessionKind::Plan),
        "Agent Plan é somente leitura: não edite arquivos."
    );
    assert_eq!(
        refusal(&edit, SessionKind::Summary),
        "Summarize é somente leitura: não edite arquivos."
    );
    assert_eq!(refusal(&command, SessionKind::Plan), "Negado no Argon.");
    assert_eq!(refusal(&command, SessionKind::Summary), "Negado no Argon.");
    assert_eq!(refusal(&edit, SessionKind::Review), "Negado no Argon.");
    assert_eq!(refusal(&command, SessionKind::Review), "Negado no Argon.");
}

#[test]
fn summary_reads_in_a_read_root_are_allowed_but_grants_stay_in_the_worktree() {
    let roots = [related("rel-abc")];
    let file = roots[0]
        .join("src")
        .join("lib.rs")
        .to_string_lossy()
        .into_owned();
    let cwd = cwd();
    let scope = Scope {
        cwd: &cwd,
        read_roots: &roots,
        mode: PermissionMode::Supervised,
        kind: SessionKind::Summary,
    };

    assert!(auto_allowed(
        &native_ask("read", std::slice::from_ref(&file)),
        "Read",
        &scope,
        &granted(&[])
    ));
    assert!(!auto_allowed(
        &native_ask("edit", std::slice::from_ref(&file)),
        "Edit",
        &scope,
        &granted(&["Edit"])
    ));
    assert!(!auto_allowed(
        &native_ask("read", &[outside()]),
        "Read",
        &scope,
        &granted(&["Read"])
    ));
}

#[test]
fn args_ignore_worktree_settings_and_mcp_config() {
    let args = launch_args(&[], Start::New(ID), "", SessionKind::Review, &[]);

    let sources = args.iter().position(|arg| arg == "--setting-sources");
    assert_eq!(sources.map(|index| args[index + 1].as_str()), Some("user"));
    assert!(args.contains(&"--strict-mcp-config".to_owned()));
}

#[test]
fn args_pin_the_default_permission_mode() {
    let args = launch_args(&[], Start::Resume(ID), "", SessionKind::Review, &[]);

    let mode = args.iter().position(|arg| arg == "--permission-mode");
    assert_eq!(mode.map(|index| args[index + 1].as_str()), Some("default"));
}

#[test]
fn default_or_empty_model_omits_the_model_flag() {
    for model in ["default", ""] {
        let args = launch_args(&[], Start::New(ID), model, SessionKind::Review, &[]);

        assert!(!args.contains(&"--model".to_owned()), "{model}");
        assert_eq!(args.last().map(String::as_str), Some(ID));
    }
}

#[test]
fn uuid_sets_version_and_variant_bits() {
    assert_eq!(
        format_uuid([0xff; UUID_BYTES]),
        "ffffffff-ffff-4fff-bfff-ffffffffffff"
    );
    assert_eq!(
        format_uuid([0x00; UUID_BYTES]),
        "00000000-0000-4000-8000-000000000000"
    );
}

#[test]
fn random_uuids_are_hyphenated_lowercase_v4() {
    let first = new_uuid().unwrap();
    let second = new_uuid().unwrap();

    assert_ne!(first, second);
    let groups: Vec<&str> = first.split('-').collect();
    assert_eq!(
        groups.iter().map(|group| group.len()).collect::<Vec<_>>(),
        [8, 4, 4, 4, 12]
    );
    assert!(
        first
            .chars()
            .all(|c| c == '-' || c.is_ascii_digit() || ('a'..='f').contains(&c))
    );
    assert!(groups[2].starts_with('4'));
    assert!(matches!(
        groups[3].chars().next(),
        Some('8' | '9' | 'a' | 'b')
    ));
}

#[test]
fn exit_message_carries_the_exit_code() {
    assert_eq!(exit_message(Some(1)), "processo do Claude saiu (código 1)");
    assert_eq!(exit_message(None), "processo do Claude saiu");
}

#[test]
fn mode_rules_still_auto_allow_without_a_session_grant() {
    let read = native_ask("read", &[inside("src/a.rs")]);

    assert!(auto_allowed(
        &read,
        "Read",
        &scope(PermissionMode::Supervised, SessionKind::Review),
        &granted(&[])
    ));
}

#[test]
fn session_grant_allows_contained_local_tools() {
    let edit = native_ask("edit", &[inside("src/a.rs")]);

    assert!(!auto_allowed(
        &edit,
        "Edit",
        &scope(PermissionMode::Supervised, SessionKind::Review),
        &granted(&[])
    ));
    assert!(auto_allowed(
        &edit,
        "Edit",
        &scope(PermissionMode::Supervised, SessionKind::Review),
        &granted(&["Edit"])
    ));
}

#[test]
fn read_only_sessions_never_auto_allow_edits_even_with_a_grant() {
    let edit = native_ask("edit", &[inside("src/a.rs")]);

    for kind in [SessionKind::Plan, SessionKind::Summary] {
        assert!(
            !auto_allowed(
                &edit,
                "Edit",
                &scope(PermissionMode::FullAccess, kind),
                &granted(&["Edit"])
            ),
            "{kind:?}"
        );
    }
}

#[test]
fn session_grant_never_covers_commands() {
    let bash = native_ask("execute", &[]);

    assert!(!auto_allowed(
        &bash,
        "Bash",
        &scope(PermissionMode::AcceptEdits, SessionKind::Review),
        &granted(&["Bash"])
    ));
}

#[test]
fn session_grant_never_covers_edits_outside_the_worktree() {
    let escaping = native_ask("edit", &[outside()]);
    let unresolvable = native_ask("edit", &["~/x".to_owned()]);
    let pathless = native_ask("edit", &[]);

    for ask in [escaping, unresolvable, pathless] {
        assert!(
            !auto_allowed(
                &ask,
                "Edit",
                &scope(PermissionMode::AcceptEdits, SessionKind::Review),
                &granted(&["Edit"])
            ),
            "{:?}",
            ask.paths
        );
    }
}

#[test]
fn successful_result_completes_the_turn() {
    let mut turns = Turns::default();
    turns.start();

    assert!(turns.in_turn());
    assert_eq!(turns.finish("end_turn", None), Some(Close::Completed));
    assert!(!turns.in_turn());
}

#[test]
fn api_error_fails_an_otherwise_successful_turn() {
    let mut turns = Turns::default();
    turns.start();
    turns.api_error("session limit".to_owned());

    assert_eq!(
        turns.finish("end_turn", None),
        Some(Close::Failed("session limit".to_owned()))
    );
}

#[test]
fn error_result_prefers_its_own_text() {
    let mut turns = Turns::default();
    turns.start();
    turns.api_error("api".to_owned());

    assert_eq!(
        turns.finish("error", Some("result".to_owned())),
        Some(Close::Failed("result".to_owned()))
    );
}

#[test]
fn error_result_without_text_reports_the_stop_reason() {
    let mut turns = Turns::default();
    turns.start();

    assert_eq!(
        turns.finish("max_turns", None),
        Some(Close::Failed("max_turns".to_owned()))
    );
}

#[test]
fn result_without_a_turn_is_ignored() {
    let mut turns = Turns::default();

    assert_eq!(turns.finish("end_turn", None), None);
}

#[test]
fn cancelled_turn_closes_as_cancelled_when_its_result_arrives() {
    let mut turns = Turns::default();
    turns.start();

    assert!(!turns.is_cancelled());
    assert!(turns.cancel());
    assert!(turns.is_cancelled());
    assert!(!turns.cancel());
    assert_eq!(
        turns.finish("error", Some("interrupted".to_owned())),
        Some(Close::Cancelled)
    );
    assert!(!turns.in_turn());
}

#[test]
fn cancel_without_a_turn_does_nothing() {
    let mut turns = Turns::default();

    assert!(!turns.cancel());
    assert!(!turns.is_cancelled());
    assert_eq!(turns.expire(), None);
}

#[test]
fn expire_only_closes_a_cancelled_turn() {
    let mut turns = Turns::default();
    turns.start();

    assert_eq!(turns.expire(), None);
    assert!(turns.in_turn());
    turns.cancel();
    assert_eq!(turns.expire(), Some(Close::Cancelled));
    assert!(!turns.in_turn());
}

const FAKE_WINDOWS: &str = r#"@echo off
>>"%~dp0args.txt" echo %*
if "%1"=="early" goto early
if not "%1"=="expired" goto checkinuse
echo %*| findstr /C:"--resume" >nul
if not errorlevel 1 goto expired
:checkinuse
if not "%1"=="inuse" goto start
echo %*| findstr /C:"--session-id" >nul
if not errorlevel 1 goto inuse
:start
if "%1"=="fork" goto fork
echo {"type":"system","subtype":"init"}
goto prompt
:fork
echo {"type":"system","subtype":"init","session_id":"11111111-2222-4333-8444-555555555555"}
:prompt
set /p line=
if "%1"=="crash" goto crash
if "%1"=="auth" goto auth
echo {"type":"result","subtype":"success","is_error":false}
exit /b 0
:auth
echo {"type":"result","subtype":"success","is_error":true,"result":"Invalid API key - Please run /login"}
exit /b 0
:crash
>&2 echo boom
exit /b 3
:early
>&2 echo boom
exit /b 1
:expired
>&2 echo No conversation found with session ID: gone
exit /b 1
:inuse
>&2 echo Error: Session ID taken is already in use.
exit /b 1
"#;

const FAKE_UNIX: &str = r#"#!/bin/sh
echo "$*" >> "$(dirname "$0")/args.txt"
if [ "$1" = early ]; then echo boom >&2; exit 1; fi
case "$1 $*" in
  expired*--resume*) echo "No conversation found with session ID: gone" >&2; exit 1 ;;
  inuse*--session-id*) echo "Error: Session ID taken is already in use." >&2; exit 1 ;;
esac
if [ "$1" = fork ]; then
  echo '{"type":"system","subtype":"init","session_id":"11111111-2222-4333-8444-555555555555"}'
else
  echo '{"type":"system","subtype":"init"}'
fi
read line
if [ "$1" = crash ]; then echo boom >&2; exit 3; fi
if [ "$1" = auth ]; then
  echo '{"type":"result","subtype":"success","is_error":true,"result":"Invalid API key - Please run /login"}'
  exit 0
fi
echo '{"type":"result","subtype":"success","is_error":false}'
"#;

const SETTLE_TIMEOUT: Duration = Duration::from_secs(20);
static FAKES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

struct Fake {
    dir: PathBuf,
    writer: SessionWriter,
    session: Session,
    outputs: mpsc::UnboundedReceiver<Tagged>,
    _answers: mpsc::UnboundedReceiver<Answer>,
}

fn write_fake(dir: &Path) -> PathBuf {
    let (script, body) = if cfg!(windows) {
        (dir.join("claude.cmd"), FAKE_WINDOWS)
    } else {
        (dir.join("claude"), FAKE_UNIX)
    };
    std::fs::write(&script, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    script
}

fn fake_run(dir: &Path, mode: &str, shared: &Arc<Shared>, tail: Arc<StderrTail>) -> DriverRun {
    let mut spec = agent_spec(AgentKind::ClaudeCode, &Config::default());
    spec.transport = Transport::ClaudeStream;
    spec.command = write_fake(dir);
    spec.args = vec![mode.to_owned()];
    spec.env.clear();
    let (_, commands) = mpsc::unbounded_channel();
    let (ready, _) = oneshot::channel();
    DriverRun {
        shared: Arc::clone(shared),
        spec,
        ctx: SessionContext {
            id: SESSION.to_owned(),
            pr: PrKey::new("github.com", "PR_1"),
            template_id: "review-padrao".to_owned(),
            nonce: String::new(),
            allowed_files: Vec::new(),
            cwd: dir.to_path_buf(),
            read_roots: Vec::new(),
            local_roots: Vec::new(),
            repo: "acme/api".to_owned(),
            number: 1,
            refresh_project: false,
            model: String::new(),
            permission_mode: PermissionMode::Supervised,
            kind: SessionKind::Review,
            base_sha: None,
            members: Vec::new(),
        },
        load: None,
        options: SessionOptions::default(),
        commands,
        ready,
        stderr: tail,
    }
}

async fn fake(mode: &str) -> Fake {
    let unique = FAKES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "argon-claude-{mode}-{}-{unique}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let writer = SessionWriter::from_store(Store::open(&dir.join("argon.db")).unwrap()).unwrap();
    let tail = Arc::new(StderrTail::default());
    let shared = Arc::new(Shared::for_tests(
        SESSION,
        dir.clone(),
        writer.clone(),
        Arc::clone(&tail),
    ));
    let run = fake_run(&dir, mode, &shared, tail);
    let (answers, answered) = mpsc::unbounded_channel();
    let (outputs_tx, outputs) = mpsc::unbounded_channel();
    let session = open(&run, answers, outputs_tx).unwrap();
    writer
        .create_session(NewAgentSession {
            id: SESSION.to_owned(),
            pr: run.ctx.pr.clone(),
            agent: AgentKind::ClaudeCode,
            model: session.model.clone(),
            template: run.ctx.template_id.clone(),
            worktree_path: Some(dir.clone()),
            acp_session_id: Some(session.id.clone()),
            transport: Transport::ClaudeStream.as_str().to_owned(),
            permission_mode: PermissionMode::Supervised.as_str().to_owned(),
            nonce: String::new(),
            allowed_files: Vec::new(),
            kind: argon_core::SessionKind::Review,
            base_sha: None,
            related_worktrees: Vec::new(),
            repo: None,
            pr_number: None,
            refresh_project: false,
            local_roots: Vec::new(),
        })
        .await
        .unwrap();
    shared.activate(SessionStatus::Running, 0, session.model.clone(), Vec::new());
    Fake {
        dir,
        writer,
        session,
        outputs,
        _answers: answered,
    }
}

impl Fake {
    async fn turn(&mut self, text: &str) {
        self.session
            .prompt(text.to_owned(), Vec::new(), false)
            .await;
        while self.session.claude.is_some() {
            self.next_output().await;
        }
    }

    async fn next_output(&mut self) {
        let (generation, output) = tokio::time::timeout(SETTLE_TIMEOUT, self.outputs.recv())
            .await
            .expect("the fake Claude went silent")
            .expect("output channel closed");
        if self.session.is_current(generation) {
            self.session.on_output(output).await;
        }
    }

    async fn wait_for_exit(&mut self) {
        let deadline = Instant::now() + SETTLE_TIMEOUT;
        while !self.session.process_exited() {
            assert!(Instant::now() < deadline, "the fake Claude never exited");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn launches(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("args.txt"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn status(&self) -> SessionStatus {
        self.session.shared.status()
    }

    async fn errors(&self) -> Vec<String> {
        self.writer
            .events_since(SESSION, 0)
            .await
            .unwrap()
            .into_iter()
            .filter_map(|(_, event)| match event {
                AgentEvent::Error(message) => Some(message),
                _ => None,
            })
            .collect()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn started_with(launch: &str, flag: &str, id: &str) -> bool {
    launch.ends_with(&format!("{flag} {id}"))
}

fn subagent_line(tools: &[(&str, &str)]) -> String {
    let blocks: Vec<Value> = tools
        .iter()
        .map(|(name, command)| {
            json!({"type": "tool_use", "id": "inner", "name": name, "input": {"command": command}})
        })
        .collect();
    json!({
        "type": "assistant",
        "message": {"content": blocks},
        "parent_tool_use_id": "toolu_agent",
    })
    .to_string()
}

async fn progress_steps(fake: &Fake) -> Vec<u32> {
    fake.writer
        .events_since(SESSION, 0)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|(_, event)| match event {
            AgentEvent::SubagentProgress { steps, .. } => Some(steps),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn subagent_stream_emits_call_progress_and_completion_in_order() {
    let mut fake = fake("idle").await;
    fake.session.turns.start();
    let dispatch = json!({
        "type": "assistant",
        "message": {"content": [{
            "type": "tool_use", "id": "toolu_agent", "name": "Agent",
            "input": {"subagent_type": "Explore", "description": "Find usages"},
        }]},
        "parent_tool_use_id": null,
    });
    let finished = json!({
        "type": "user",
        "message": {"content": [
            {"type": "tool_result", "tool_use_id": "toolu_agent", "content": "done"}
        ]},
        "parent_tool_use_id": null,
    });
    let inner_result = json!({
        "type": "user",
        "message": {"content": [
            {"type": "tool_result", "tool_use_id": "inner", "content": "x"}
        ]},
        "parent_tool_use_id": "toolu_agent",
    });

    for line in [
        dispatch.to_string(),
        subagent_line(&[("Bash", "ls"), ("Bash", "pwd")]),
        inner_result.to_string(),
        subagent_line(&[("Bash", "date")]),
        finished.to_string(),
    ] {
        fake.session.on_line(&line).await;
    }

    let events: Vec<AgentEvent> = fake
        .writer
        .events_since(SESSION, 0)
        .await
        .unwrap()
        .into_iter()
        .map(|(_, event)| event)
        .collect();
    let shape: Vec<String> = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::ToolCall { kind, title, .. } => Some(format!("call {kind} {title}")),
            AgentEvent::SubagentProgress { steps, title, .. } => {
                Some(format!("progress {steps} {title}"))
            }
            AgentEvent::ToolCallUpdate { id, status, .. } => {
                Some(format!("update {id} {status:?}"))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        shape,
        vec![
            "call subagent Explore \u{b7} Find usages",
            "progress 1 Bash: ls",
            "progress 2 Bash: pwd",
            "progress 3 Bash: date",
            "update toolu_agent Some(Completed)",
        ]
    );
}

#[tokio::test]
async fn subagent_steps_restart_after_the_turn_closes() {
    let mut fake = fake("idle").await;
    fake.session.turns.start();
    fake.session.on_line(&subagent_line(&[("Bash", "a")])).await;
    fake.session.on_line(&subagent_line(&[("Bash", "b")])).await;
    fake.session
        .on_line(r#"{"type":"result","subtype":"success","is_error":false}"#)
        .await;
    assert!(fake.session.subagent_steps.is_empty());

    fake.session.turns.start();
    fake.session.on_line(&subagent_line(&[("Bash", "c")])).await;

    assert_eq!(progress_steps(&fake).await, vec![1, 2, 1]);
}

#[tokio::test]
async fn exit_between_turns_keeps_the_session_and_resumes_on_the_next_prompt() {
    let mut fake = fake("idle").await;
    let id = fake.session.id.clone();

    fake.turn("primeiro").await;
    assert_eq!(fake.status(), SessionStatus::Completed);
    assert!(fake.session.transcript);

    fake.turn("segundo").await;
    assert_eq!(fake.status(), SessionStatus::Completed);
    let launches = fake.launches();
    assert_eq!(launches.len(), 2, "{launches:?}");
    assert!(
        started_with(&launches[0], SESSION_ID_FLAG, &id),
        "{launches:?}"
    );
    assert!(started_with(&launches[1], RESUME_FLAG, &id), "{launches:?}");
    assert!(fake.errors().await.is_empty());
}

#[tokio::test]
async fn prompt_after_an_unnoticed_exit_starts_a_new_process() {
    let mut fake = fake("unnoticed").await;
    let id = fake.session.id.clone();

    fake.session
        .prompt("primeiro".to_owned(), Vec::new(), false)
        .await;
    while fake.session.turns.in_turn() {
        fake.next_output().await;
    }
    fake.wait_for_exit().await;
    fake.turn("segundo").await;

    assert_eq!(fake.status(), SessionStatus::Completed);
    let launches = fake.launches();
    assert_eq!(launches.len(), 2, "{launches:?}");
    assert!(started_with(&launches[1], RESUME_FLAG, &id), "{launches:?}");
    assert!(fake.errors().await.is_empty());
}

#[tokio::test]
async fn exit_during_a_turn_fails_the_turn_and_the_next_prompt_resumes() {
    let mut fake = fake("crash").await;
    let id = fake.session.id.clone();

    fake.turn("primeiro").await;
    assert_eq!(fake.status(), SessionStatus::Failed);
    assert!(!fake.session.turns.in_turn());
    let crashed = "processo do Claude saiu (código 3)
--- stderr do agente ---
boom";
    assert_eq!(fake.errors().await, [crashed]);

    fake.turn("segundo").await;
    let launches = fake.launches();
    assert_eq!(launches.len(), 2, "{launches:?}");
    assert!(started_with(&launches[1], RESUME_FLAG, &id), "{launches:?}");
    assert_eq!(fake.errors().await, [crashed, crashed]);
}

#[tokio::test]
async fn death_before_init_respawns_with_the_same_session_id() {
    let mut fake = fake("early").await;
    let id = fake.session.id.clone();

    fake.turn("primeiro").await;
    assert_eq!(fake.status(), SessionStatus::Failed);
    assert!(!fake.session.transcript);

    fake.turn("segundo").await;
    let launches = fake.launches();
    assert_eq!(launches.len(), 2, "{launches:?}");
    for launch in &launches {
        assert!(started_with(launch, SESSION_ID_FLAG, &id), "{launches:?}");
        assert!(!launch.contains(RESUME_FLAG), "{launches:?}");
    }
}

#[tokio::test]
async fn reported_session_id_is_followed_on_resume_and_persisted() {
    let mut fake = fake("fork").await;
    let id = fake.session.id.clone();

    fake.turn("primeiro").await;
    fake.turn("segundo").await;
    let launches = fake.launches();
    assert_eq!(launches.len(), 2, "{launches:?}");
    assert!(
        started_with(&launches[0], SESSION_ID_FLAG, &id),
        "{launches:?}"
    );
    assert!(
        started_with(&launches[1], RESUME_FLAG, FORKED_ID),
        "{launches:?}"
    );
    fake.writer.flush().await;
    let row = Store::open(&fake.dir.join("argon.db"))
        .unwrap()
        .session(SESSION)
        .unwrap()
        .unwrap();
    assert_eq!(row.acp_session_id.as_deref(), Some(FORKED_ID));
}

#[tokio::test]
async fn reported_session_id_that_is_not_a_uuid_is_ignored() {
    let mut fake = fake("not-uuid").await;
    let id = fake.session.id.clone();

    fake.session.on_init("forked-id".to_owned(), String::new());

    assert_eq!(fake.session.id, id);
    assert!(fake.session.transcript);
}

#[test]
fn uuid_check_accepts_only_hyphenated_hex() {
    assert!(is_uuid(ID));
    assert!(is_uuid(FORKED_ID));
    assert!(is_uuid(&new_uuid().unwrap()));
    for invalid in [
        "",
        "forked-id",
        "0f8e4d2c1b3a4c5d9e6f7a8b9c0d1e2f",
        "0f8e4d2c-1b3a-4c5d-9e6f-7a8b9c0d1e2",
        "0f8e4d2c-1b3a-4c5d-9e6f-7a8b9c0d1e2g",
        "0f8e4d2c-1b3a-4c5d-9e6f_7a8b9c0d1e2f",
    ] {
        assert!(!is_uuid(invalid), "{invalid}");
    }
}

#[tokio::test]
async fn missing_conversation_on_resume_starts_a_new_one() {
    let mut fake = fake("expired").await;
    let old = fake.session.id.clone();
    fake.session.transcript = true;

    fake.turn("primeiro").await;
    assert_eq!(fake.status(), SessionStatus::Failed);
    let errors = fake.errors().await;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with(CONVERSATION_LOST), "{errors:?}");
    let new = fake.session.id.clone();
    assert_ne!(new, old);
    assert!(is_uuid(&new));
    assert!(!fake.session.transcript);

    fake.turn("segundo").await;
    assert_eq!(fake.status(), SessionStatus::Completed);
    let launches = fake.launches();
    assert_eq!(launches.len(), 2, "{launches:?}");
    assert!(
        started_with(&launches[0], RESUME_FLAG, &old),
        "{launches:?}"
    );
    assert!(
        started_with(&launches[1], SESSION_ID_FLAG, &new),
        "{launches:?}"
    );
    fake.writer.flush().await;
    let row = Store::open(&fake.dir.join("argon.db"))
        .unwrap()
        .session(SESSION)
        .unwrap()
        .unwrap();
    assert_eq!(row.acp_session_id.as_deref(), Some(new.as_str()));
}

#[tokio::test]
async fn session_id_already_in_use_falls_back_to_resume() {
    let mut fake = fake("inuse").await;
    let id = fake.session.id.clone();

    fake.turn("primeiro").await;
    assert_eq!(fake.status(), SessionStatus::Failed);
    let errors = fake.errors().await;
    assert!(errors[0].starts_with(CONVERSATION_EXISTS), "{errors:?}");
    assert!(fake.session.transcript);

    fake.turn("segundo").await;
    assert_eq!(fake.status(), SessionStatus::Completed);
    assert_eq!(fake.session.id, id);
    let launches = fake.launches();
    assert_eq!(launches.len(), 2, "{launches:?}");
    assert!(
        started_with(&launches[0], SESSION_ID_FLAG, &id),
        "{launches:?}"
    );
    assert!(started_with(&launches[1], RESUME_FLAG, &id), "{launches:?}");
}

#[tokio::test]
async fn other_deaths_before_init_keep_resuming() {
    let mut fake = fake("early").await;
    let id = fake.session.id.clone();
    fake.session.transcript = true;

    fake.turn("primeiro").await;
    fake.turn("segundo").await;

    assert_eq!(fake.session.id, id);
    let launches = fake.launches();
    assert_eq!(launches.len(), 2, "{launches:?}");
    for launch in &launches {
        assert!(started_with(launch, RESUME_FLAG, &id), "{launches:?}");
    }
}

#[tokio::test]
async fn first_turn_failing_on_auth_shows_the_claude_login_hint() {
    let mut fake = fake("auth").await;

    fake.turn("primeiro").await;
    assert_eq!(fake.status(), SessionStatus::Failed);
    assert_eq!(
        fake.errors().await,
        [
            "Invalid API key - Please run /login\nrequer login: Execute `claude auth login` no terminal para entrar."
        ]
    );
}

#[test]
fn abort_fails_a_live_turn_and_cancels_a_cancelled_one() {
    let mut turns = Turns::default();
    assert_eq!(turns.abort("gone".to_owned()), None);

    turns.start();
    assert_eq!(
        turns.abort("gone".to_owned()),
        Some(Close::Failed("gone".to_owned()))
    );
    turns.start();
    turns.cancel();
    assert_eq!(turns.abort("gone".to_owned()), Some(Close::Cancelled));
    assert!(!turns.in_turn());
}

#[test]
fn abort_reports_the_api_error_seen_in_the_turn() {
    let mut turns = Turns::default();
    turns.start();
    turns.api_error("session limit".to_owned());

    assert_eq!(
        turns.abort("gone".to_owned()),
        Some(Close::Failed("session limit".to_owned()))
    );
}

#[tokio::test]
async fn an_unreadable_image_never_starts_the_turn() {
    let mut fake = fake("unnoticed").await;
    let missing = fake.dir.join("sumiu.png");
    assert!(fake.session.shared.try_acquire());

    let attachment = Attachment {
        path: missing.clone(),
        media_type: "image/png".to_owned(),
    };
    fake.session
        .prompt("veja".to_owned(), vec![attachment], false)
        .await;

    assert!(fake.session.claude.is_none());
    assert!(!fake.session.turns.in_turn());
    assert!(fake.launches().is_empty());
    assert!(fake.session.shared.try_acquire());
    let errors = fake.errors().await;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains(&missing.display().to_string()));
}
