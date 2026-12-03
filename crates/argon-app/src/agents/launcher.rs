use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use argon_agents::{
    AgentSessionHandle, AgentSpec, BaseRef, PreparedWorktree, RepoSnapshot, SessionContext,
    SnapshotRefs, WorktreeError, WorktreeManager, start_session,
};
use argon_core::{
    PermissionMode, PlanContext, PrKey, PrRef, PromptContext, PromptTemplate, RelatedEntry,
    RelatedRepo, RenderedPrompt, ReviewMember, SessionKind, SummaryContext, render_plan_prompt,
    render_prompt, render_summary_prompt,
};
use argon_github::PrFile;
use futures::channel::mpsc::UnboundedSender;
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinSet;

use super::context::{
    ContextOptions, Gathered, GatheredMember, JointCheckout, JointMember, MemberCheckout,
    ReviewPaths, admitted_members, base_file_paths, before_dir_path, diff_file_path,
    files_without_before, joint_checkout, local_folders, member_entry, merge_related,
    prompt_context, related_repos, snapshot_related, unavailable_related, unreadable_entry,
    without_member_repos, write_diff_file,
};
use super::labels;
use super::sink::SessionStore;
use crate::services::{StoreHandle, flatten};

const SNAPSHOT_CONCURRENCY: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchStage {
    ReadingMembers,
    PreparingWorktree,
    FetchingRelated { done: usize, total: usize },
    StartingAgent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchError {
    Cancelled,
    Failed(String),
}

pub enum LaunchPrompt {
    Review {
        template: Box<PromptTemplate>,
        gathered: Arc<Gathered>,
        ci: Option<String>,
        options: ContextOptions,
        paths: ReviewPaths,
        max_diff_chars: usize,
        related: Vec<String>,
        allowed_files: Vec<String>,
        members: Vec<GatheredMember>,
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
    pub db: StoreHandle,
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
                paths.extend(
                    self.joint_members()
                        .into_iter()
                        .filter_map(|member| member.as_ref().ok())
                        .filter_map(|member| {
                            self.worktrees
                                .planned_member_path(
                                    &self.pr.host,
                                    &member.pr.repo,
                                    member.pr.number,
                                    &self.session_id,
                                )
                                .ok()
                        }),
                );
            }
            LaunchPrompt::Plan { .. } => {}
        }
        Ok(paths)
    }

    fn joint_members(&self) -> Vec<&GatheredMember> {
        match &self.prompt {
            LaunchPrompt::Review {
                template, members, ..
            } => admitted_members(
                members,
                &self.pr.host,
                &PrRef::new(&self.repo, self.number),
                template.supports_joint(),
            ),
            LaunchPrompt::Plan { .. } | LaunchPrompt::Summary { .. } => Vec::new(),
        }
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
    members: Vec<ReviewMember>,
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
                sha: None,
                fetched_at: None,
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
                sha: None,
                fetched_at: None,
            },
            None,
        ),
    }
}

struct SnapshotCheckout {
    repos: Vec<RelatedRepo>,
    snapshots: Vec<(String, RepoSnapshot)>,
}

async fn snapshot_within_timeout(
    worktrees: &WorktreeManager,
    host: &str,
    repo: &str,
) -> Result<RepoSnapshot, String> {
    let limit = worktrees.snapshot_timeout(host, repo);
    match tokio::time::timeout(limit, worktrees.prepare_snapshot(host, repo)).await {
        Ok(result) => result.map_err(|error| error.to_string()),
        Err(_) => Err(labels::SNAPSHOT_TIMED_OUT.to_owned()),
    }
}

async fn prepare_snapshots(
    worktrees: &WorktreeManager,
    host: &str,
    repos: &[String],
    progress: &UnboundedSender<LaunchStage>,
) -> SnapshotCheckout {
    let total = repos.len();
    let mut checkout = SnapshotCheckout {
        repos: Vec::new(),
        snapshots: Vec::new(),
    };
    if total == 0 {
        return checkout;
    }
    _ = progress.unbounded_send(LaunchStage::FetchingRelated { done: 0, total });
    let permits = Arc::new(Semaphore::new(SNAPSHOT_CONCURRENCY));
    let mut jobs = JoinSet::new();
    for (index, repo) in repos.iter().cloned().enumerate() {
        let (worktrees, host, permits) = (worktrees.clone(), host.to_owned(), permits.clone());
        jobs.spawn(async move {
            let _permit = permits.acquire_owned().await;
            (
                index,
                snapshot_within_timeout(&worktrees, &host, &repo).await,
            )
        });
    }
    let mut results: Vec<Option<Result<RepoSnapshot, String>>> =
        repos.iter().map(|_| None).collect();
    let mut done = 0;
    while let Some(joined) = jobs.join_next().await {
        done += 1;
        match joined {
            Ok((index, result)) => results[index] = Some(result),
            Err(error) => tracing::warn!(%error, "snapshot task failed"),
        }
        _ = progress.unbounded_send(LaunchStage::FetchingRelated { done, total });
    }
    for (repo, result) in repos.iter().zip(results) {
        match result.unwrap_or_else(|| Err(labels::SNAPSHOT_FAILED.to_owned())) {
            Ok(snapshot) => {
                checkout.repos.push(snapshot_related(repo, &snapshot));
                checkout.snapshots.push((repo.clone(), snapshot));
            }
            Err(error) => {
                tracing::warn!(%repo, %error, "related repository unavailable for the review");
                checkout.repos.push(unavailable_related(repo, error));
            }
        }
    }
    checkout
}

async fn unarchived_related(db: &StoreHandle) -> Option<Vec<PathBuf>> {
    match flatten(db.call(|store| store.unarchived_related_worktrees()).await) {
        Ok(paths) => Some(paths),
        Err(error) => {
            tracing::warn!(%error, "could not list referenced snapshots; keeping them all");
            None
        }
    }
}

async fn prune_snapshots(
    worktrees: &WorktreeManager,
    db: &StoreHandle,
    host: &str,
    snapshots: &[(String, RepoSnapshot)],
) {
    if snapshots.is_empty() {
        return;
    }
    let Some(paths) = unarchived_related(db).await else {
        return;
    };
    let Ok(referenced) = tokio::task::spawn_blocking(move || SnapshotRefs::new(&paths)).await
    else {
        return;
    };
    for (repo, snapshot) in snapshots {
        if let Err(error) = worktrees
            .prune_snapshots(host, repo, &snapshot.path, &referenced)
            .await
        {
            tracing::warn!(%repo, %error, "failed to prune old snapshots");
        }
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
    repo: &'a str,
    number: u64,
    files: &'a [PrFile],
    base_sha: Option<&'a str>,
    base_branch: &'a str,
}

impl<'a> ReviewSource<'a> {
    fn of(gathered: &'a Gathered, repo: &'a str, number: u64) -> Self {
        Self {
            repo,
            number,
            files: &gathered.files,
            base_sha: gathered.detail.base_oid.as_deref(),
            base_branch: &gathered.detail.pr.base,
        }
    }

    fn of_member(member: &'a JointMember) -> Self {
        Self {
            repo: &member.pr.repo,
            number: member.pr.number,
            files: &member.files,
            base_sha: member.detail.base_oid.as_deref(),
            base_branch: &member.detail.pr.base,
        }
    }
}

async fn write_review_context(
    worktrees: &WorktreeManager,
    host: &str,
    context_dir: &Path,
    source: ReviewSource<'_>,
) -> Result<PathBuf, String> {
    let unreadable = match source.base_sha {
        None => None,
        Some(base_sha) => {
            let before_dir = before_dir_path(context_dir, source.repo, source.number);
            let written = worktrees
                .write_base_files(
                    host,
                    &BaseRef {
                        repo: source.repo,
                        number: source.number,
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
        context_dir.to_path_buf(),
        source.repo.to_owned(),
        source.number,
        source.files.to_vec(),
    );
    tokio::task::spawn_blocking(move || {
        write_diff_file(&dir, &repo, number, &files, &without_before)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

async fn discard_member_context(context_dir: &Path, repo: &str, number: u64) {
    let before = before_dir_path(context_dir, repo, number);
    let diff = diff_file_path(context_dir, repo, number);
    for removed in [
        tokio::fs::remove_dir_all(&before).await,
        tokio::fs::remove_file(&diff).await,
    ] {
        if let Err(error) = removed
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%error, %repo, number, "failed to remove the context of a dropped member");
        }
    }
}

async fn prepare_member(
    worktrees: &WorktreeManager,
    host: &str,
    session: &str,
    context_dir: &Path,
    member: &JointMember,
) -> Result<MemberCheckout, String> {
    let (repo, number) = (member.pr.repo.as_str(), member.pr.number);
    let worktree = match worktrees.prepare_member(host, repo, number, session).await {
        Ok(worktree) => worktree,
        Err(error) => {
            if let Ok(planned) = worktrees.planned_member_path(host, repo, number, session) {
                discard_worktree(worktrees, &planned).await;
            }
            return Err(error.to_string());
        }
    };
    let prepared = async {
        let head = worktrees
            .head_oid(&worktree)
            .await
            .map_err(|error| error.to_string())?;
        let diff_file = write_review_context(
            worktrees,
            host,
            context_dir,
            ReviewSource::of_member(member),
        )
        .await?;
        Ok(MemberCheckout {
            worktree: worktree.clone(),
            head,
            diff_file,
        })
    }
    .await;
    if let Err(error) = &prepared {
        tracing::warn!(%repo, number, %error, "joint review member unavailable");
        discard_worktree(worktrees, &worktree).await;
        discard_member_context(context_dir, repo, number).await;
    }
    prepared
}

async fn prepare_members(
    worktrees: &WorktreeManager,
    host: &str,
    session: &str,
    context_dir: &Path,
    members: &[&GatheredMember],
) -> JointCheckout {
    let jobs = members.iter().map(|member| async move {
        match member {
            Ok(member) => {
                let checkout = prepare_member(worktrees, host, session, context_dir, member).await;
                member_entry(member, context_dir, checkout)
            }
            Err(unreadable) => unreadable_entry(unreadable),
        }
    });
    joint_checkout(futures::future::join_all(jobs).await)
}

async fn prepare_origin(
    request: &LaunchRequest,
    gathered: &Gathered,
    context_dir: &Path,
) -> Result<PathBuf, String> {
    let worktrees = &request.worktrees;
    let (host, repo, number) = (&request.pr.host, &request.repo, request.number);
    let path = worktrees
        .prepare(host, repo, number, &request.session_id)
        .await
        .map_err(|error| error.to_string())?;
    let source = ReviewSource::of(gathered, repo, number);
    match write_review_context(worktrees, host, context_dir, source).await {
        Ok(_) => Ok(path),
        Err(error) => {
            discard_worktree(worktrees, &path).await;
            Err(error)
        }
    }
}

fn warn_dropped_members(chosen: usize, admitted: usize, supports_joint: bool) {
    if chosen == 0 {
        return;
    }
    if !supports_joint {
        tracing::warn!(
            chosen,
            "the review template does not support a joint review; reviewing the PR alone"
        );
    } else if admitted < chosen {
        tracing::warn!(
            chosen,
            admitted,
            "left related PRs out of the joint review (limit, other host or repeated)"
        );
    }
}

async fn save_members(
    db: &StoreHandle,
    session: &str,
    members: &[ReviewMember],
) -> Result<(), String> {
    if members.is_empty() {
        return Ok(());
    }
    let (session, members) = (session.to_owned(), members.to_vec());
    flatten(
        db.call(move |store| store.save_session_members(&session, &members))
            .await,
    )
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

pub fn review_prompt(
    template: &PromptTemplate,
    context: &PromptContext,
    max_diff_chars: usize,
    related: Vec<RelatedRepo>,
) -> Result<RenderedPrompt, String> {
    let context = PromptContext {
        related,
        ..context.clone()
    };
    render_prompt(template, &context, max_diff_chars)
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

async fn checkout(
    request: &LaunchRequest,
    progress: &UnboundedSender<LaunchStage>,
) -> Result<Checkout, String> {
    let worktrees = &request.worktrees;
    let (host, repo, number, session) = (
        &request.pr.host,
        &request.repo,
        request.number,
        &request.session_id,
    );
    match &request.prompt {
        LaunchPrompt::Review {
            template,
            gathered,
            ci,
            options,
            paths,
            max_diff_chars,
            related,
            members,
            ..
        } => {
            let context_dir = worktrees
                .planned_context_dir(session)
                .map_err(|error| error.to_string())?;
            let admitted = request.joint_members();
            warn_dropped_members(members.len(), admitted.len(), template.supports_joint());
            let (origin, joint) = tokio::join!(
                prepare_origin(request, gathered, &context_dir),
                prepare_members(worktrees, host, session, &context_dir, &admitted),
            );
            let path = match origin {
                Ok(path) => path,
                Err(error) => {
                    discard_worktrees(worktrees, &joint.worktrees()).await;
                    return Err(error);
                }
            };
            let member_worktrees = joint.worktrees();
            let related = without_member_repos(related, &joint.members);
            let snapshots = prepare_snapshots(worktrees, host, &related, progress).await;
            let context = PromptContext {
                members: joint.contexts,
                ..prompt_context(gathered, ci.as_deref(), *options, *max_diff_chars, paths)
            };
            match review_prompt(template, &context, *max_diff_chars, snapshots.repos) {
                Ok(prompt) => {
                    prune_snapshots(worktrees, &request.db, host, &snapshots.snapshots).await;
                    let roots = std::iter::once(context_dir)
                        .chain(member_worktrees)
                        .chain(
                            snapshots
                                .snapshots
                                .into_iter()
                                .map(|(_, snapshot)| snapshot.path),
                        )
                        .collect();
                    Ok(Checkout {
                        path,
                        related: roots,
                        local: Vec::new(),
                        base_sha: None,
                        prompt,
                        members: joint.members,
                    })
                }
                Err(error) => {
                    discard_worktree(worktrees, &path).await;
                    discard_worktree(worktrees, &context_dir).await;
                    discard_worktrees(worktrees, &member_worktrees).await;
                    Err(error)
                }
            }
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
                    members: Vec::new(),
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
                    members: Vec::new(),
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
    let checkout = match unless_cancelled(&mut cancel, checkout(&request, &progress)).await {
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
        Some(Ok(handle)) => match send_prompt(&request, &checkout, &handle).await {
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
                Err(LaunchError::Failed(error))
            }
        },
    };
    discard_worktree(&worktrees, &checkout.path).await;
    discard_worktrees(&worktrees, &checkout.related).await;
    outcome
}

async fn send_prompt(
    request: &LaunchRequest,
    checkout: &Checkout,
    handle: &AgentSessionHandle,
) -> Result<(), String> {
    save_members(&request.db, &request.session_id, &checkout.members).await?;
    handle
        .prompt(checkout.prompt.text.clone())
        .map_err(|error| error.to_string())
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
        members: checkout.members.clone(),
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

    fn review_template(body: &str) -> PromptTemplate {
        PromptTemplate {
            id: "review".into(),
            name: "Review".into(),
            kind: TemplateKind::Review,
            body: body.into(),
            ..PromptTemplate::default()
        }
    }

    fn review_context() -> PromptContext {
        PromptContext {
            pr_title: "Slot".into(),
            pr_number: 7,
            pr_url: "https://github.com/acme/api/pull/7".into(),
            pr_body: String::new(),
            repo: "acme/api".into(),
            base: "main".into(),
            base_sha: None,
            head: "fix/slot".into(),
            head_sha: "abc".into(),
            diff: String::new(),
            diff_file: "diff".into(),
            before_dir: "antes".into(),
            related: Vec::new(),
            files: Vec::new(),
            file_stats: Vec::new(),
            previous_reviews: String::new(),
            ci_failures: String::new(),
            members: Vec::new(),
        }
    }

    #[test]
    fn review_prompt_lists_the_ready_snapshot_with_commit_and_time_and_the_unavailable_repo() {
        let snapshot = RepoSnapshot {
            path: PathBuf::from("wt/rel-sha-ef2d37d3a1b2"),
            sha: "ef2d37d3a1b2c3d4e5f60718293a4b5c6d7e8f90".into(),
            branch: "main".into(),
            fetched_at: chrono::DateTime::from_timestamp(1_764_684_120, 0).unwrap(),
        };
        let ready = snapshot_related("acme/fila", &snapshot);
        let failed = unavailable_related("acme/pacientes", "tempo esgotado".into());

        let prompt = review_prompt(
            &review_template("{{related}}"),
            &review_context(),
            0,
            vec![ready, failed],
        )
        .unwrap();

        let time = snapshot
            .fetched_at
            .with_timezone(&chrono::Local)
            .format("%H:%M");
        assert_eq!(
            prompt.text,
            format!(
                "- `acme/fila` (branch `main` @ `ef2d37d` · buscado {time}): `wt/rel-sha-ef2d37d3a1b2`
- `acme/pacientes`: indisponível (tempo esgotado)"
            )
        );
    }

    #[test]
    fn review_prompt_carries_the_members_and_the_one_that_failed() {
        let member = |repo: &str, number: u64, error: Option<&str>| argon_core::MemberContext {
            repo: repo.into(),
            number,
            url: String::new(),
            title: String::new(),
            body: String::new(),
            base: "main".into(),
            head: "feat/x".into(),
            head_sha: "abc".into(),
            worktree: String::new(),
            diff_file: String::new(),
            before_dir: String::new(),
            error: error.map(Into::into),
        };
        let context = PromptContext {
            members: vec![
                member("acme/web", 7, None),
                member("acme/fila", 8, Some("checkout\nfalhou")),
            ],
            ..review_context()
        };

        let prompt = review_prompt(
            &review_template(
                "{% for m in members %}{{m.repo}}#{{m.number}}[{{m.error}}];{% endfor %}",
            ),
            &context,
            0,
            Vec::new(),
        )
        .unwrap();

        assert_eq!(prompt.text, "acme/web#7[];acme/fila#8[checkout falhou];");
    }

    #[test]
    fn review_prompt_without_related_repos_leaves_the_variable_empty() {
        let prompt = review_prompt(
            &review_template("[{{related}}]"),
            &review_context(),
            0,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(prompt.text, "[]");
    }

    #[test]
    fn review_prompt_reports_a_broken_template() {
        let error = review_prompt(
            &review_template("{{ summary.title }}"),
            &review_context(),
            0,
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
