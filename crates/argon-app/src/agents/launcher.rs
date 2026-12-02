use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Instant;

use argon_agents::{
    AgentSessionHandle, AgentSpec, BaseRef, PreparedWorktree, SessionContext, WorktreeError,
    WorktreeManager, start_session,
};
use argon_core::{
    PermissionMode, PlanContext, PrKey, PromptTemplate, RelatedEntry, RelatedRepo, RenderedPrompt,
    SessionKind, SummaryContext, render_plan_prompt, render_summary_prompt,
};
use argon_github::PrFile;
use futures::channel::mpsc::UnboundedSender;
use tokio::sync::watch;

use super::context::{
    base_file_paths, before_dir_path, files_without_before, local_folders, merge_related,
    related_repos, write_diff_file,
};
use super::labels;
use super::sink::SessionStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchStage {
    PreparingWorktree,
    StartingAgent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchError {
    Cancelled,
    Failed(String),
}

pub enum LaunchPrompt {
    Review {
        prompt: RenderedPrompt,
        allowed_files: Vec<String>,
        files: Vec<PrFile>,
        base_sha: Option<String>,
        base_branch: String,
    },
    Plan {
        template: Box<PromptTemplate>,
        context: Box<PlanContext>,
    },
    Summary {
        template: Box<PromptTemplate>,
        context: Box<SummaryContext>,
        related: Vec<RelatedEntry>,
    },
}

pub struct LaunchRequest {
    pub spec: AgentSpec,
    pub session_id: String,
    pub pr: PrKey,
    pub repo: String,
    pub number: u64,
    pub template_id: String,
    pub prompt: LaunchPrompt,
    pub model: String,
    pub permission_mode: PermissionMode,
    pub store: SessionStore,
    pub worktrees: WorktreeManager,
}

impl LaunchRequest {
    pub fn kind(&self) -> SessionKind {
        match self.prompt {
            LaunchPrompt::Review { .. } => SessionKind::Review,
            LaunchPrompt::Plan { .. } => SessionKind::Plan,
            LaunchPrompt::Summary { .. } => SessionKind::Summary,
        }
    }

    fn planned_path(&self) -> Result<PathBuf, WorktreeError> {
        let (host, repo, number, session) =
            (&self.pr.host, &self.repo, self.number, &self.session_id);
        match self.prompt {
            LaunchPrompt::Review { .. } | LaunchPrompt::Summary { .. } => {
                self.worktrees.planned_path(host, repo, number, session)
            }
            LaunchPrompt::Plan { .. } => self
                .worktrees
                .planned_default_path(host, repo, number, session),
        }
    }

    fn planned_paths(&self) -> Result<Vec<PathBuf>, WorktreeError> {
        let mut paths = vec![self.planned_path()?];
        match &self.prompt {
            LaunchPrompt::Summary { related, .. } => {
                paths.extend(plannable_paths(&related_repos(related), |repo| {
                    self.worktrees
                        .planned_related_path(&self.pr.host, repo, &self.session_id)
                }));
            }
            LaunchPrompt::Review { .. } => {
                paths.push(self.worktrees.planned_context_dir(&self.session_id)?);
            }
            LaunchPrompt::Plan { .. } => {}
        }
        Ok(paths)
    }
}

fn plannable_paths<E>(
    repos: &[String],
    planned: impl Fn(&str) -> Result<PathBuf, E>,
) -> Vec<PathBuf> {
    repos.iter().filter_map(|repo| planned(repo).ok()).collect()
}

pub struct Launched {
    pub worktree: PathBuf,
    pub related_worktrees: Vec<PathBuf>,
    pub head: Option<String>,
    pub handle: AgentSessionHandle,
}

struct Checkout {
    path: PathBuf,
    related: Vec<PathBuf>,
    local: Vec<PathBuf>,
    base_sha: Option<String>,
    prompt: RenderedPrompt,
}

async fn cancelled(cancel: &mut watch::Receiver<bool>) {
    if cancel.wait_for(|cancelled| *cancelled).await.is_err() {
        std::future::pending::<()>().await;
    }
}

async fn unless_cancelled<T>(
    cancel: &mut watch::Receiver<bool>,
    step: impl Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        biased;
        () = cancelled(cancel) => None,
        value = step => Some(value),
    }
}

pub async fn discard_worktree(worktrees: &WorktreeManager, path: &Path) {
    if let Err(error) = worktrees.discard(path).await {
        tracing::warn!(%error, path = %path.display(), "failed to remove worktree after aborted launch");
    }
}

pub async fn discard_worktrees(worktrees: &WorktreeManager, paths: &[PathBuf]) {
    for path in paths {
        discard_worktree(worktrees, path).await;
    }
}

struct RelatedCheckout {
    repos: Vec<RelatedRepo>,
    paths: Vec<PathBuf>,
}

fn related_entry(
    repo: &str,
    prepared: Result<PreparedWorktree, String>,
) -> (RelatedRepo, Option<PathBuf>) {
    match prepared {
        Ok(prepared) => (
            RelatedRepo {
                repo: repo.to_owned(),
                path: Some(prepared.path.display().to_string()),
                branch: prepared.branch,
                error: None,
                local: false,
            },
            Some(prepared.path),
        ),
        Err(error) => (
            RelatedRepo {
                repo: repo.to_owned(),
                path: None,
                branch: labels::PLAN_BASE_PENDING.to_owned(),
                error: Some(error),
                local: false,
            },
            None,
        ),
    }
}

async fn prepare_related(
    worktrees: &WorktreeManager,
    host: &str,
    session: &str,
    repos: &[String],
) -> RelatedCheckout {
    let jobs = repos.iter().map(|repo| async move {
        let prepared = worktrees
            .prepare_related(host, repo, session)
            .await
            .map_err(|error| error.to_string());
        if prepared.is_err()
            && let Ok(planned) = worktrees.planned_related_path(host, repo, session)
        {
            discard_worktree(worktrees, &planned).await;
        }
        related_entry(repo, prepared)
    });
    let mut checkout = RelatedCheckout {
        repos: Vec::new(),
        paths: Vec::new(),
    };
    for (repo, path) in futures::future::join_all(jobs).await {
        checkout.repos.push(repo);
        checkout.paths.extend(path);
    }
    checkout
}

struct ReviewSource<'a> {
    files: &'a [PrFile],
    base_sha: Option<&'a str>,
    base_branch: &'a str,
}

async fn prepare_review_context(
    request: &LaunchRequest,
    source: ReviewSource<'_>,
) -> Result<PathBuf, String> {
    let worktrees = &request.worktrees;
    let context_dir = worktrees
        .planned_context_dir(&request.session_id)
        .map_err(|error| error.to_string())?;
    let unreadable = match source.base_sha {
        None => None,
        Some(base_sha) => {
            let before_dir = before_dir_path(&context_dir, &request.repo);
            let written = worktrees
                .write_base_files(
                    &request.pr.host,
                    &BaseRef {
                        repo: &request.repo,
                        number: request.number,
                        sha: base_sha,
                        branch: source.base_branch,
                    },
                    &base_file_paths(source.files),
                    &before_dir,
                )
                .await;
            match written {
                Ok(unreadable) => {
                    if !unreadable.is_empty() {
                        tracing::warn!(
                            files = unreadable.len(),
                            "some files could not be read at the base commit"
                        );
                    }
                    Some(unreadable)
                }
                Err(error) => {
                    tracing::warn!(%error, "failed to write the previous file versions");
                    None
                }
            }
        }
    };
    let without_before = files_without_before(source.files, unreadable.as_deref());
    let (dir, repo, number, files) = (
        context_dir.clone(),
        request.repo.clone(),
        request.number,
        source.files.to_vec(),
    );
    tokio::task::spawn_blocking(move || {
        write_diff_file(&dir, &repo, number, &files, &without_before)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    Ok(context_dir)
}

pub fn summary_prompt(
    template: &PromptTemplate,
    context: &SummaryContext,
    head_sha: &str,
    related: Vec<RelatedRepo>,
) -> Result<RenderedPrompt, String> {
    let context = SummaryContext {
        head_sha: head_sha.to_owned(),
        related,
        ..context.clone()
    };
    render_summary_prompt(template, &context)
        .map_err(|error| labels::render_failed(&error.to_string()))
}

pub fn plan_prompt(
    template: &PromptTemplate,
    context: &PlanContext,
    prepared: &PreparedWorktree,
) -> Result<RenderedPrompt, String> {
    let context = PlanContext {
        base: prepared.branch.clone(),
        base_sha: prepared.base_sha.clone(),
        ..context.clone()
    };
    render_plan_prompt(template, &context)
        .map_err(|error| labels::render_failed(&error.to_string()))
}

async fn checkout(request: &LaunchRequest) -> Result<Checkout, String> {
    let worktrees = &request.worktrees;
    let (host, repo, number, session) = (
        &request.pr.host,
        &request.repo,
        request.number,
        &request.session_id,
    );
    match &request.prompt {
        LaunchPrompt::Review {
            prompt,
            files,
            base_sha,
            base_branch,
            ..
        } => {
            let path = worktrees
                .prepare(host, repo, number, session)
                .await
                .map_err(|error| error.to_string())?;
            let source = ReviewSource {
                files,
                base_sha: base_sha.as_deref(),
                base_branch,
            };
            let context_dir = match prepare_review_context(request, source).await {
                Ok(context_dir) => context_dir,
                Err(error) => {
                    discard_worktree(worktrees, &path).await;
                    return Err(error);
                }
            };
            Ok(Checkout {
                path,
                related: vec![context_dir],
                local: Vec::new(),
                base_sha: None,
                prompt: prompt.clone(),
            })
        }
        LaunchPrompt::Summary {
            template,
            context,
            related,
        } => {
            let path = worktrees
                .prepare(host, repo, number, session)
                .await
                .map_err(|error| error.to_string())?;
            let head = match worktrees.head_oid(&path).await {
                Ok(head) => head,
                Err(error) => {
                    discard_worktree(worktrees, &path).await;
                    return Err(error.to_string());
                }
            };
            let prepared = prepare_related(worktrees, host, session, &related_repos(related)).await;
            let listed = merge_related(related, prepared.repos);
            match summary_prompt(template, context, &head, listed) {
                Ok(prompt) => Ok(Checkout {
                    path,
                    related: prepared.paths,
                    local: local_folders(related),
                    base_sha: Some(head),
                    prompt,
                }),
                Err(error) => {
                    discard_worktree(worktrees, &path).await;
                    discard_worktrees(worktrees, &prepared.paths).await;
                    Err(error)
                }
            }
        }
        LaunchPrompt::Plan { template, context } => {
            let prepared = worktrees
                .prepare_default(host, repo, number, session)
                .await
                .map_err(|error| error.to_string())?;
            match plan_prompt(template, context, &prepared) {
                Ok(prompt) => Ok(Checkout {
                    path: prepared.path,
                    related: Vec::new(),
                    local: Vec::new(),
                    base_sha: Some(prepared.base_sha),
                    prompt,
                }),
                Err(error) => {
                    discard_worktree(worktrees, &prepared.path).await;
                    Err(error)
                }
            }
        }
    }
}

async fn session_head(worktrees: &WorktreeManager, checkout: &Checkout) -> Option<String> {
    if let Some(base_sha) = &checkout.base_sha {
        return Some(base_sha.clone());
    }
    match worktrees.head_oid(&checkout.path).await {
        Ok(head) => Some(head),
        Err(error) => {
            tracing::warn!(%error, "failed to read worktree head at session start");
            None
        }
    }
}

pub async fn launch(
    request: LaunchRequest,
    progress: UnboundedSender<LaunchStage>,
    mut cancel: watch::Receiver<bool>,
) -> Result<Launched, LaunchError> {
    let worktrees = request.worktrees.clone();
    let planned = request
        .planned_paths()
        .map_err(|error| LaunchError::Failed(error.to_string()))?;
    _ = progress.unbounded_send(LaunchStage::PreparingWorktree);
    let prepare_started = Instant::now();
    let checkout = match unless_cancelled(&mut cancel, checkout(&request)).await {
        None => {
            discard_worktrees(&worktrees, &planned).await;
            return Err(LaunchError::Cancelled);
        }
        Some(Err(error)) => {
            discard_worktrees(&worktrees, &planned).await;
            return Err(LaunchError::Failed(error));
        }
        Some(Ok(checkout)) => checkout,
    };
    tracing::info!(
        elapsed_ms = prepare_started.elapsed().as_millis(),
        "launch stage finished: worktree"
    );
    let head = session_head(&worktrees, &checkout).await;
    _ = progress.unbounded_send(LaunchStage::StartingAgent);
    let start_started = Instant::now();
    let started = unless_cancelled(&mut cancel, start(&request, &checkout)).await;
    tracing::info!(
        agent = request.spec.label,
        elapsed_ms = start_started.elapsed().as_millis(),
        ok = matches!(started, Some(Ok(_))),
        "launch stage finished: agent session"
    );
    let outcome = match started {
        None => Err(LaunchError::Cancelled),
        Some(Err(error)) => Err(LaunchError::Failed(error)),
        Some(Ok(handle)) if *cancel.borrow() => {
            handle.shutdown().await;
            Err(LaunchError::Cancelled)
        }
        Some(Ok(handle)) => match handle.prompt(checkout.prompt.text.clone()) {
            Ok(()) => {
                return Ok(Launched {
                    worktree: checkout.path,
                    related_worktrees: checkout.related,
                    head,
                    handle,
                });
            }
            Err(error) => {
                handle.shutdown().await;
                Err(LaunchError::Failed(error.to_string()))
            }
        },
    };
    discard_worktree(&worktrees, &checkout.path).await;
    discard_worktrees(&worktrees, &checkout.related).await;
    outcome
}

async fn start(request: &LaunchRequest, checkout: &Checkout) -> Result<AgentSessionHandle, String> {
    let store = request.store.clone();
    let writer = tokio::task::spawn_blocking(move || store.writer())
        .await
        .map_err(|error| error.to_string())??;
    let allowed_files = match &request.prompt {
        LaunchPrompt::Review { allowed_files, .. } => allowed_files.clone(),
        LaunchPrompt::Plan { .. } | LaunchPrompt::Summary { .. } => Vec::new(),
    };
    let refresh_project = match &request.prompt {
        LaunchPrompt::Summary { context, .. } => context.refresh_project,
        LaunchPrompt::Review { .. } | LaunchPrompt::Plan { .. } => false,
    };
    let ctx = SessionContext {
        id: request.session_id.clone(),
        pr: request.pr.clone(),
        template_id: request.template_id.clone(),
        nonce: checkout.prompt.nonce.clone(),
        allowed_files,
        cwd: checkout.path.clone(),
        read_roots: checkout.related.clone(),
        local_roots: checkout.local.clone(),
        repo: request.repo.clone(),
        number: request.number,
        refresh_project,
        model: request.model.clone(),
        permission_mode: request.permission_mode,
        kind: request.kind(),
        base_sha: checkout.base_sha.clone(),
    };
    start_session(&request.spec, ctx, writer)
        .await
        .map(|(_, handle)| handle)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use argon_core::TemplateKind;

    use super::*;

    fn template(body: &str) -> PromptTemplate {
        PromptTemplate {
            id: "plano".into(),
            name: "Plano".into(),
            kind: TemplateKind::Plan,
            body: body.into(),
            ..PromptTemplate::default()
        }
    }

    fn context() -> PlanContext {
        PlanContext {
            issue_title: "Slot".into(),
            issue_number: 7,
            issue_url: "https://github.com/acme/api/issues/7".into(),
            issue_body: String::new(),
            repo: "acme/api".into(),
            labels: Vec::new(),
            assignees: Vec::new(),
            milestone: None,
            comments: Vec::new(),
            base: "branch padrão".into(),
            base_sha: "definido ao iniciar".into(),
        }
    }

    #[test]
    fn plan_prompt_uses_the_prepared_branch_and_sha() {
        let prepared = PreparedWorktree {
            path: PathBuf::from("wt"),
            base_sha: "abc123".into(),
            branch: "develop".into(),
        };
        let prompt = plan_prompt(
            &template("#{{issue.number}} em {{base}} @ {{base_sha}} ({{nonce}})"),
            &context(),
            &prepared,
        )
        .unwrap();
        assert!(prompt.text.starts_with("#7 em develop @ abc123 ("));
        assert!(prompt.text.contains(&prompt.nonce));
    }

    fn summary_template(body: &str) -> PromptTemplate {
        PromptTemplate {
            id: "resumo".into(),
            name: "Resumo".into(),
            kind: TemplateKind::Summary,
            body: body.into(),
            ..PromptTemplate::default()
        }
    }

    fn summary_context() -> SummaryContext {
        SummaryContext {
            pr_title: "Slot".into(),
            pr_number: 7,
            pr_url: "https://github.com/acme/api/pull/7".into(),
            pr_body: String::new(),
            repo: "acme/api".into(),
            base: "main".into(),
            base_sha: "base1".into(),
            head: "fix/slot".into(),
            head_sha: "definido ao iniciar".into(),
            related: Vec::new(),
            project_overview: None,
            project_nodes: Vec::new(),
            refresh_project: true,
        }
    }

    fn prepared(path: &str) -> PreparedWorktree {
        PreparedWorktree {
            path: PathBuf::from(path),
            base_sha: "feed".into(),
            branch: "develop".into(),
        }
    }

    #[test]
    fn prepared_related_repo_carries_its_path_and_branch() {
        let (repo, path) = related_entry("acme/fila", Ok(prepared("wt-fila")));
        assert_eq!(repo.repo, "acme/fila");
        assert_eq!(repo.path.as_deref(), Some("wt-fila"));
        assert_eq!(repo.branch, "develop");
        assert_eq!(repo.error, None);
        assert_eq!(path, Some(PathBuf::from("wt-fila")));
    }

    #[test]
    fn a_related_repo_whose_planned_path_fails_does_not_block_the_others() {
        let repos = ["acme/a".to_owned(), "acme".to_owned(), "acme/c".to_owned()];

        let paths = plannable_paths(&repos, |repo| match repo {
            "acme" => Err("invalid repo"),
            other => Ok(PathBuf::from(format!("wt-{other}"))),
        });

        assert_eq!(
            paths,
            [PathBuf::from("wt-acme/a"), PathBuf::from("wt-acme/c")]
        );
    }

    #[test]
    fn failed_related_repo_keeps_the_error_and_has_no_path() {
        let (repo, path) = related_entry("acme/fila", Err("repo não encontrado".into()));
        assert_eq!(repo.path, None);
        assert_eq!(repo.error.as_deref(), Some("repo não encontrado"));
        assert_eq!(path, None);
    }

    #[test]
    fn summary_prompt_uses_the_real_commit_and_marks_the_failed_related_repo() {
        let (ok, _) = related_entry("acme/fila", Ok(prepared("wt-fila")));
        let (failed, _) = related_entry("acme/pacientes", Err("repo não encontrado".into()));
        let prompt = summary_prompt(
            &summary_template("@ {{head_sha}} ({{nonce}})\n{{related}}"),
            &summary_context(),
            "abc123",
            vec![ok, failed],
        )
        .unwrap();
        assert!(prompt.text.starts_with("@ abc123 ("));
        assert!(
            prompt
                .text
                .contains("`acme/fila` (branch `develop`): `wt-fila`")
        );
        assert!(
            prompt
                .text
                .contains("`acme/pacientes`: indisponível (repo não encontrado)")
        );
    }

    #[test]
    fn summary_prompt_lists_a_local_folder_in_its_configured_place() {
        let folder = std::env::temp_dir();
        let entries = vec![
            RelatedEntry::Local(folder.clone()),
            RelatedEntry::Repo("acme/fila".into()),
        ];
        let (prepared_fila, _) = related_entry("acme/fila", Ok(prepared("wt-fila")));

        let prompt = summary_prompt(
            &summary_template("{{related}}"),
            &summary_context(),
            "abc123",
            merge_related(&entries, [prepared_fila]),
        )
        .unwrap();

        let name = argon_core::local_folder_name(&folder);
        assert_eq!(
            prompt.text,
            format!(
                "- `{name}` (pasta local, pode ter mudanças não commitadas): `{}`\n- `acme/fila` (branch `develop`): `wt-fila`",
                folder.display()
            )
        );
        assert_eq!(related_repos(&entries), ["acme/fila"]);
        assert_eq!(local_folders(&entries), [folder]);
    }

    #[test]
    fn summary_prompt_reports_a_broken_template() {
        let error = summary_prompt(
            &summary_template("{{ issue.title }}"),
            &summary_context(),
            "abc123",
            Vec::new(),
        )
        .unwrap_err();
        assert!(error.starts_with("Falha ao renderizar o prompt"));
    }

    #[test]
    fn plan_prompt_reports_a_broken_template() {
        let prepared = PreparedWorktree {
            path: PathBuf::from("wt"),
            base_sha: "abc123".into(),
            branch: "main".into(),
        };
        let error = plan_prompt(&template("{{ pr.title }}"), &context(), &prepared).unwrap_err();
        assert!(error.starts_with("Falha ao renderizar o prompt"));
    }
}
