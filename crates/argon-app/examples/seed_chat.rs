use std::path::{Path, PathBuf};

use argon_agents::{AgentEvent, Attachment, SUBAGENT_KIND, SavedFinding, ToolStatus};
use argon_core::{
    AgentKind, DEFAULT_HOST, Finding, Issue, IssueState, Paths, PrKey, PrRef, PrState, PullRequest,
    ReviewEvent, ReviewMember, SessionKind, Severity, Side,
};
use argon_store::{NewAgentSession, SessionStatus, SessionWrite, Store};

const DATA_DIR_ENV: &str = "ARGON_DATA_DIR";
const USAGE: &str = "usage: ARGON_DATA_DIR=<scratch dir> cargo run -p argon-app --example seed_chat

Adds three finished fake agent sessions (two reviews on the first open PR, one plan on the
first open issue) with a rich transcript to a scratch database already filled by seed_store.";
const RICH_REVIEW_ID: &str = "seed-chat-review-rich";
const FAILED_REVIEW_ID: &str = "seed-chat-review-failed";
const PLAN_ID: &str = "seed-chat-plan";
const ATTACHMENT_NAME: &str = "1-tela.png";
const ATTACHMENT_SIDE: u32 = 96;
const PERMISSION_MODE: &str = "supervised";
const TRANSPORT: &str = "claude-stream";
const MODEL: &str = "claude-sonnet-4-6";
const BASE_SHA: &str = "5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed";
const HEAD_SHA: &str = "c0ffee00c0ffee00c0ffee00c0ffee00c0ffee00";

type Failure = Box<dyn std::error::Error>;

struct Transcript {
    events: Vec<AgentEvent>,
    next_tool: u32,
}

impl Transcript {
    fn new() -> Transcript {
        Transcript {
            events: Vec::new(),
            next_tool: 0,
        }
    }

    fn push(&mut self, event: AgentEvent) -> &mut Self {
        self.events.push(event);
        self
    }

    fn user(&mut self, text: &str) -> &mut Self {
        self.push(AgentEvent::UserMessage(text.into()))
    }

    fn thought(&mut self, text: &str) -> &mut Self {
        self.push(AgentEvent::ThoughtChunk(text.into()))
    }

    fn message(&mut self, text: &str) -> &mut Self {
        self.push(AgentEvent::MessageChunk(text.into()))
    }

    fn tool(&mut self, kind: &str, title: &str, status: ToolStatus, output: &str) -> &mut Self {
        self.next_tool += 1;
        let id = format!("toolu_seed_{:02}", self.next_tool);
        self.push(AgentEvent::ToolCall {
            id: id.clone(),
            title: title.into(),
            kind: kind.into(),
            status: ToolStatus::InProgress,
        });
        self.push(AgentEvent::ToolCallUpdate {
            id,
            status: Some(status),
            output: (!output.is_empty()).then(|| output.into()),
            title: None,
        })
    }

    fn subagent(&mut self, title: &str, steps: &[&str], output: &str) -> &mut Self {
        self.next_tool += 1;
        let id = format!("toolu_seed_{:02}", self.next_tool);
        self.push(AgentEvent::ToolCall {
            id: id.clone(),
            title: title.into(),
            kind: SUBAGENT_KIND.into(),
            status: ToolStatus::InProgress,
        });
        for (index, step) in steps.iter().enumerate() {
            self.push(AgentEvent::SubagentProgress {
                parent_id: id.clone(),
                title: (*step).into(),
                steps: u32::try_from(index + 1).unwrap_or(u32::MAX),
            });
        }
        self.push(AgentEvent::ToolCallUpdate {
            id,
            status: Some(ToolStatus::Completed),
            output: Some(output.into()),
            title: None,
        })
    }

    fn end_turn(&mut self) -> &mut Self {
        self.push(AgentEvent::TurnEnded {
            stop_reason: "end_turn".into(),
        })
    }
}

fn main() -> Result<(), Failure> {
    if std::env::args()
        .skip(1)
        .any(|arg| arg == "--help" || arg == "-h")
    {
        println!("{USAGE}");
        return Ok(());
    }
    if std::env::var_os(DATA_DIR_ENV).is_none_or(|dir| dir.is_empty()) {
        eprintln!(
            "{DATA_DIR_ENV} is not set; refusing to seed the real data directory

{USAGE}"
        );
        std::process::exit(2);
    }
    let paths = Paths::resolve();
    std::fs::create_dir_all(&paths.data_dir)?;
    let mut store = Store::open(&paths.db_file())?;
    let Some(pr) = first_open_pr(&store)? else {
        eprintln!("no open pull request in the store; run the seed_store example first");
        std::process::exit(1);
    };
    let Some(issue) = first_open_issue(&store)? else {
        eprintln!("no open issue in the store; run the seed_store example first");
        std::process::exit(1);
    };
    seed_rich_review(&mut store, &paths, &pr)?;
    seed_failed_review(&mut store, &paths, &pr)?;
    seed_plan(&mut store, &paths, &issue)?;
    verify(&store, &[RICH_REVIEW_ID, FAILED_REVIEW_ID, PLAN_ID])?;
    println!(
        "reviews {RICH_REVIEW_ID} and {FAILED_REVIEW_ID} belong to {}#{} ({})",
        pr.repo, pr.number, pr.id.0
    );
    println!(
        "plan {PLAN_ID} belongs to {}#{} ({})",
        issue.repo, issue.number, issue.id.0
    );
    Ok(())
}

fn first_open_pr(store: &Store) -> Result<Option<PullRequest>, Failure> {
    let mut prs: Vec<PullRequest> = store
        .list_prs()?
        .into_iter()
        .map(|(pr, _)| pr)
        .filter(|pr| pr.state == PrState::Open && pr.host == DEFAULT_HOST)
        .collect();
    prs.sort_by(|a, b| a.number.cmp(&b.number).then_with(|| a.id.0.cmp(&b.id.0)));
    Ok(prs.into_iter().next())
}

fn first_open_issue(store: &Store) -> Result<Option<Issue>, Failure> {
    let mut issues: Vec<Issue> = store
        .list_issues()?
        .into_iter()
        .map(|(issue, _)| issue)
        .filter(|issue| issue.state == IssueState::Open && issue.host == DEFAULT_HOST)
        .collect();
    issues.sort_by(|a, b| a.number.cmp(&b.number).then_with(|| a.id.0.cmp(&b.id.0)));
    Ok(issues.into_iter().next())
}

fn new_session(
    id: &str,
    key: PrKey,
    kind: SessionKind,
    template: &str,
    repo: &str,
    number: u64,
    worktree: PathBuf,
) -> NewAgentSession {
    NewAgentSession {
        id: id.into(),
        pr: key,
        agent: AgentKind::ClaudeCode,
        model: MODEL.into(),
        template: template.into(),
        worktree_path: Some(worktree),
        acp_session_id: Some(format!("{id}-agent")),
        transport: TRANSPORT.into(),
        permission_mode: PERMISSION_MODE.into(),
        nonce: format!("{id}-nonce"),
        allowed_files: Vec::new(),
        kind,
        base_sha: Some(BASE_SHA.into()),
        related_worktrees: Vec::new(),
        repo: Some(repo.into()),
        pr_number: Some(number),
        refresh_project: false,
        local_roots: Vec::new(),
    }
}

fn already_seeded(store: &Store, id: &str) -> Result<bool, Failure> {
    let exists = store.session(id)?.is_some();
    if exists {
        println!("session {id} already exists; skipping");
    }
    Ok(exists)
}

fn write_events(store: &mut Store, id: &str, events: &[AgentEvent]) -> Result<(), Failure> {
    let mut encoded = Vec::with_capacity(events.len());
    for (index, event) in events.iter().enumerate() {
        encoded.push((i64::try_from(index + 1)?, serde_json::to_string(event)?));
    }
    store.append_batch(&[SessionWrite {
        session_id: id.into(),
        events: encoded,
        ..SessionWrite::default()
    }])?;
    Ok(())
}

fn write_attachment(paths: &Paths, session_id: &str) -> Result<PathBuf, Failure> {
    let dir = paths.sessions_dir().join(session_id).join("attachments");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(ATTACHMENT_NAME);
    let image = image::RgbaImage::from_fn(ATTACHMENT_SIDE, ATTACHMENT_SIDE, |x, y| {
        let band = ((x / 12) + (y / 12)) % 2 == 0;
        let shade = u8::try_from(40 + (x + y) * 2).unwrap_or(u8::MAX);
        if band {
            image::Rgba([shade, 110, 220, 255])
        } else {
            image::Rgba([30, shade, 120, 255])
        }
    });
    image.save_with_format(&path, image::ImageFormat::Png)?;
    Ok(path)
}

fn worktree(paths: &Paths, name: &str) -> PathBuf {
    paths.worktrees_dir().join(name)
}

fn review_prompt(pr: &PullRequest) -> String {
    format!(
        "Você é um revisor de código sênior da equipe. Revise o pull request #{number} do repositório \
         {repo} (\"{title}\"), de autoria de {author}, branch `{head}`.\n\n\
         ## Contexto\n\
         O worktree já está no commit {head_sha} e o diff contra a base {base_sha} está disponível \
         com `git diff {base_sha}...HEAD`. Você tem acesso de leitura ao repositório inteiro, mas só \
         pode comentar arquivos que aparecem no diff.\n\n\
         ## O que revisar\n\
         - Corretude: condições de corrida, limites, nulos, fusos horários, idempotência.\n\
         - Segurança e privacidade: dados de paciente, logs com PII, consentimento (LGPD).\n\
         - Desempenho: consultas N+1, índices, trabalho repetido dentro de laços.\n\
         - Testes: o comportamento novo tem teste? Os testes quebram por motivo certo?\n\n\
         ## Formato da resposta\n\
         Explique o que encontrou em prosa curta. Ao final, devolva um bloco `argon-findings-<nonce>` \
         com um JSON contendo a lista de achados (severidade `high`, `medium` ou `low`, arquivo, linha, \
         lado, título, corpo e sugestão opcional) e depois o comentário geral do review.\n\n\
         ## Regras\n\
         Não edite arquivos. Não rode comandos que alterem estado fora do worktree. Seja específico: \
         cite arquivo e linha, e prefira uma sugestão concreta a um comentário vago.",
        number = pr.number,
        repo = pr.repo,
        title = pr.title,
        author = pr.author,
        head = pr.head,
        head_sha = HEAD_SHA,
        base_sha = BASE_SHA,
    )
}

const REVIEW_MESSAGE: &str = "## Visão geral

Li o diff e os arquivos ao redor. Pontos principais:

- O cancelamento agora dispara o reagendamento dentro da mesma transação
- `RescheduleService.apply` recalcula o horário usando o fuso da clínica
- Falta cobertura para o caso de **dois cancelamentos** seguidos

```rust
let slot = clinic_tz.from_utc_datetime(&requested_at);
if slot.hour() < OPENING_HOUR {
    return Err(RescheduleError::OutsideBusinessHours);
}
```

Vou mapear os usos de reserva antes de concluir.";

const FINAL_MESSAGE: &str = "Obrigado pelo print. Confirmei no código que o aviso de conflito aparece \
só quando `reservation.status == Pending`; para reservas confirmadas o fluxo pula a validação. \
Isso reforça o primeiro achado abaixo, e o terceiro é de estilo.";

const REVIEW_COMMENT: &str = "## Resumo do review

Boa direção, mas há um risco de **dupla reserva** que precisa ser tratado antes do merge.

- Bloquear o horário na mesma transação que cancela a consulta original
- Cobrir o segundo cancelamento com teste e remover o `unwrap()` do serviço

Detalhe técnico: a chave de idempotência deve incluir `appointment_id` e `attempt`.";

fn rich_findings() -> Vec<Finding> {
    vec![
        Finding {
            severity: Severity::High,
            file: "src/scheduling/reschedule.rs".into(),
            line: 48,
            side: Side::Right,
            title: "Dupla reserva quando dois cancelamentos chegam juntos".into(),
            body: "O horário liberado é lido fora da transação, então dois cancelamentos \
                   concorrentes podem reservar o mesmo slot. Use `SELECT ... FOR UPDATE` ou \
                   uma constraint única em `(doctor_id, starts_at)`."
                .into(),
            suggestion: Some(
                "let slot = tx.lock_slot(doctor_id, starts_at)?;\ntx.reserve(slot, patient_id)?;"
                    .into(),
            ),
            target: None,
        },
        Finding {
            severity: Severity::Medium,
            file: "src/scheduling/notify.rs".into(),
            line: 112,
            side: Side::Right,
            title: "Lembrete usa o fuso do servidor".into(),
            body: "`format_reminder` formata em UTC; o paciente vê o horário errado em \
                   clínicas fora de Brasília. Receba o fuso da clínica como parâmetro."
                .into(),
            suggestion: None,
            target: None,
        },
        Finding {
            severity: Severity::Low,
            file: "src/scheduling/mod.rs".into(),
            line: 21,
            side: Side::Left,
            title: "Constante sem uso depois do refactor".into(),
            body: "`LEGACY_RETRY_LIMIT` não é mais lida em lugar nenhum e pode ser removida."
                .into(),
            suggestion: None,
            target: None,
        },
    ]
}

fn seed_rich_review(store: &mut Store, paths: &Paths, pr: &PullRequest) -> Result<(), Failure> {
    if already_seeded(store, RICH_REVIEW_ID)? {
        return Ok(());
    }
    let cwd = worktree(paths, "seed-review-rich");
    let wt = cwd.display().to_string();
    let key = PrKey::new(DEFAULT_HOST, pr.id.0.clone());
    store.create_session(&new_session(
        RICH_REVIEW_ID,
        key.clone(),
        SessionKind::Review,
        "review-padrao",
        &pr.repo,
        pr.number,
        cwd.clone(),
    ))?;
    store.save_session_members(
        RICH_REVIEW_ID,
        &[ReviewMember {
            pr: key,
            pr_ref: PrRef::new(&pr.repo, pr.number),
            allowed_files: Vec::new(),
            head_oid: Some(HEAD_SHA.into()),
            worktree: cwd.clone(),
        }],
    )?;
    let attachment = write_attachment(paths, RICH_REVIEW_ID)?;
    let saved = store.save_findings(RICH_REVIEW_ID, &rich_findings())?;

    let mut log = Transcript::new();
    log.user(&review_prompt(pr))
        .thought(
            "Preciso entender o fluxo de cancelamento antes de olhar o diff: quem chama o \
             serviço de reagendamento e dentro de qual transação.",
        )
        .thought(
            "O fuso horário é o ponto mais frágil; vou checar como o lembrete formata a data \
             e se existe teste para clínicas fora de Brasília.",
        )
        .tool(
            "read",
            &format!("Read {wt}/src/scheduling/reschedule.rs"),
            ToolStatus::Completed,
            "pub fn apply(&self, cancelled: &Appointment) -> Result<Appointment, RescheduleError> {\n    let slot = self.slots.next_free(cancelled.doctor_id)?;\n    ...",
        )
        .tool(
            "read",
            &format!("Read {wt}/src/scheduling/notify.rs"),
            ToolStatus::Completed,
            "pub fn format_reminder(at: DateTime<Utc>) -> String {\n    at.format(\"%d/%m %H:%M\").to_string()\n}",
        )
        .tool(
            "read",
            &format!("Read {wt}/src/scheduling/mod.rs"),
            ToolStatus::Completed,
            "pub mod notify;\npub mod reschedule;\nconst LEGACY_RETRY_LIMIT: u32 = 3;",
        )
        .tool(
            "search",
            "Grep reserve_slot",
            ToolStatus::Completed,
            "src/scheduling/reschedule.rs:48\nsrc/api/appointments.rs:93\ntests/reschedule.rs:17",
        )
        .tool(
            "execute",
            &format!("cd \"{wt}\" && git diff --stat {BASE_SHA}...HEAD"),
            ToolStatus::Completed,
            " src/scheduling/notify.rs     | 14 ++++++---\n src/scheduling/reschedule.rs | 61 +++++++++++++++++\n 2 files changed, 70 insertions(+), 5 deletions(-)",
        )
        .tool(
            "execute",
            &format!("cd \"{wt}\" && cargo test --package scheduling reschedule"),
            ToolStatus::Failed,
            &format!("error: could not find `Cargo.toml` in `{wt}` or any parent directory"),
        )
        .message(REVIEW_MESSAGE)
        .subagent(
            "Explore · Mapear usos de reserva",
            &[
                "Buscando chamadas de reserve_slot",
                "Lendo os testes de reagendamento",
                "Comparando com o fluxo de confirmação",
            ],
            "reserve_slot é chamado em 3 lugares; só reschedule.rs roda dentro de transação.",
        )
        .user("Olha esse print do aviso de conflito: ele aparece pra reserva confirmada também?")
        .push(AgentEvent::UserAttachments {
            attachments: vec![Attachment {
                path: attachment,
                media_type: "image/png".into(),
            }],
        })
        .tool(
            "read",
            &format!("Read {wt}/src/api/appointments.rs"),
            ToolStatus::Completed,
            "if reservation.status == Status::Pending {\n    warn_conflict(&reservation)?;\n}",
        )
        .tool(
            "search",
            "Grep warn_conflict",
            ToolStatus::Completed,
            "src/api/appointments.rs:91\nsrc/api/conflicts.rs:12",
        )
        .tool(
            "execute",
            &format!("cd \"{wt}\" && git log --oneline -5 -- src/api/appointments.rs"),
            ToolStatus::Completed,
            "a1b2c3d fix: valida conflito ao reservar\n9f8e7d6 feat: reserva pendente",
        )
        .message(FINAL_MESSAGE)
        .push(AgentEvent::Findings {
            findings: saved
                .into_iter()
                .map(|stored| SavedFinding {
                    id: stored.id,
                    finding: stored.finding,
                })
                .collect(),
            skipped: Vec::new(),
        })
        .push(AgentEvent::ReviewComment {
            verdict: Some(ReviewEvent::RequestChanges),
            body: REVIEW_COMMENT.into(),
        })
        .end_turn();
    write_events(store, RICH_REVIEW_ID, &log.events)?;
    store.set_session_status(RICH_REVIEW_ID, SessionStatus::Completed)?;
    println!(
        "seeded {RICH_REVIEW_ID}: {} events, 3 findings",
        log.events.len()
    );
    Ok(())
}

fn seed_failed_review(store: &mut Store, paths: &Paths, pr: &PullRequest) -> Result<(), Failure> {
    if already_seeded(store, FAILED_REVIEW_ID)? {
        return Ok(());
    }
    let cwd = worktree(paths, "seed-review-failed");
    let wt = cwd.display().to_string();
    let key = PrKey::new(DEFAULT_HOST, pr.id.0.clone());
    store.create_session(&new_session(
        FAILED_REVIEW_ID,
        key,
        SessionKind::Review,
        "review-padrao",
        &pr.repo,
        pr.number,
        cwd,
    ))?;
    let mut log = Transcript::new();
    log.user("Revise este PR com foco em segurança e privacidade dos dados do paciente.")
        .thought("Vou começar pelos pontos de entrada da API e pelo que é logado.")
        .tool(
            "read",
            &format!("Read {wt}/src/api/appointments.rs"),
            ToolStatus::Completed,
            "pub async fn create(body: Json<NewAppointment>) -> Result<Json<Appointment>> {",
        )
        .message("Encontrei o handler. Agora preciso ver o que o middleware de log grava.")
        .push(AgentEvent::Error(
            "o agente encerrou antes de terminar: 529 overloaded_error (a API está sobrecarregada)"
                .into(),
        ));
    write_events(store, FAILED_REVIEW_ID, &log.events)?;
    store.set_session_status(FAILED_REVIEW_ID, SessionStatus::Failed)?;
    println!("seeded {FAILED_REVIEW_ID}: {} events", log.events.len());
    Ok(())
}

const PLAN_MARKDOWN: &str = "## Plano

1. Criar a tabela `consent_records` com índice em `(patient_id, purpose)`
2. Expor `POST /consents` e `DELETE /consents/{id}` com auditoria
3. Bloquear o envio de lembretes quando não houver consentimento ativo

**Risco:** migração em tabela grande; rodar fora do horário de pico.";

fn seed_plan(store: &mut Store, paths: &Paths, issue: &Issue) -> Result<(), Failure> {
    if already_seeded(store, PLAN_ID)? {
        return Ok(());
    }
    let cwd = worktree(paths, "seed-plan");
    let wt = cwd.display().to_string();
    store.create_session(&new_session(
        PLAN_ID,
        PrKey::new(DEFAULT_HOST, issue.id.0.clone()),
        SessionKind::Plan,
        "plan-padrao",
        &issue.repo,
        issue.number,
        cwd,
    ))?;
    let draft = store.record_plan(DEFAULT_HOST, &issue.id.0, PLAN_ID, PLAN_MARKDOWN, BASE_SHA)?;
    let mut log = Transcript::new();
    log.user(&format!(
        "Planeje a implementação da issue #{} do repositório {} (\"{}\"). Leia o código antes \
         de propor e entregue um plano em markdown.",
        issue.number, issue.repo, issue.title
    ))
    .tool(
        "search",
        "Grep consent",
        ToolStatus::Completed,
        "src/portal/consent.rs:7\nsrc/portal/reminders.rs:31",
    )
    .tool(
        "read",
        &format!("Read {wt}/src/portal/consent.rs"),
        ToolStatus::Completed,
        "pub struct Consent { pub patient_id: Uuid, pub purpose: Purpose }",
    )
    .message(
        "Mapeei onde o consentimento é lido hoje. O plano abaixo cobre dados, API e lembretes.",
    )
    .push(AgentEvent::PlanDraft {
        draft_id: draft.id,
        markdown: PLAN_MARKDOWN.into(),
    })
    .end_turn();
    write_events(store, PLAN_ID, &log.events)?;
    store.set_session_status(PLAN_ID, SessionStatus::Completed)?;
    println!(
        "seeded {PLAN_ID}: {} events, plan draft {}",
        log.events.len(),
        draft.id
    );
    Ok(())
}

fn verify(store: &Store, ids: &[&str]) -> Result<(), Failure> {
    for id in ids {
        let row = store
            .session(id)?
            .ok_or_else(|| format!("session {id} missing after seeding"))?;
        let events = store.events::<AgentEvent>(id)?;
        let findings = store.findings(id)?;
        println!(
            "verified {id}: kind={} status={} events={} findings={} worktree={}",
            row.kind.as_str(),
            row.status.as_str(),
            events.len(),
            findings.len(),
            row.worktree_path
                .as_deref()
                .map_or_else(String::new, |path: &Path| path.display().to_string())
        );
    }
    Ok(())
}
