use std::future::Future;

use argon_core::PullRequest;
use argon_github::{PrDetail, PrFile};
use gpui_kit::{App, Task};

use super::{ci_failures, failed_jobs};
use crate::services::{ServiceError, Services};

#[derive(Debug, Clone)]
pub struct Gathered {
    pub detail: PrDetail,
    pub files: Vec<PrFile>,
}

#[derive(Debug, Clone)]
pub struct JointMember {
    pub pr: PullRequest,
    pub detail: PrDetail,
    pub files: Vec<PrFile>,
}

#[derive(Debug, Clone)]
pub struct UnreadableMember {
    pub pr: PullRequest,
    pub error: String,
}

pub type GatheredMember = Result<JointMember, Box<UnreadableMember>>;

pub fn gathered_pr(member: &GatheredMember) -> &PullRequest {
    match member {
        Ok(joint) => &joint.pr,
        Err(unreadable) => &unreadable.pr,
    }
}

pub fn gather(
    services: &Services,
    pr: &PullRequest,
    detail: Option<PrDetail>,
    cx: &App,
) -> Task<Result<Gathered, ServiceError>> {
    let (id, repo, number) = (pr.id.clone(), pr.repo.clone(), pr.number);
    services.spawn_github(cx, pr.host.clone(), move |client| async move {
        let detail = match detail {
            Some(detail) => detail,
            None => client.pr_detail(&id).await?,
        };
        let files = client.pr_files(&repo, number).await?;
        Ok(Gathered { detail, files })
    })
}

pub fn gather_members(
    services: &Services,
    prs: &[PullRequest],
    cx: &App,
) -> impl Future<Output = Vec<GatheredMember>> + 'static {
    let jobs: Vec<(PullRequest, Task<Result<Gathered, ServiceError>>)> = prs
        .iter()
        .map(|pr| (pr.clone(), gather(services, pr, None, cx)))
        .collect();
    async move {
        let mut members = Vec::with_capacity(jobs.len());
        for (pr, job) in jobs {
            members.push(match job.await {
                Ok(gathered) => Ok(JointMember {
                    pr,
                    detail: gathered.detail,
                    files: gathered.files,
                }),
                Err(error) => {
                    tracing::warn!(
                        repo = %pr.repo,
                        number = pr.number,
                        %error,
                        "could not read a related PR of the joint review"
                    );
                    Err(Box::new(UnreadableMember {
                        pr,
                        error: error.to_string(),
                    }))
                }
            });
        }
        members
    }
}

pub fn gather_ci(
    services: &Services,
    detail: &PrDetail,
    cx: &App,
) -> Task<Result<String, ServiceError>> {
    let repo = detail.pr.repo.clone();
    let head = detail.head_oid.clone();
    services.spawn_github(cx, detail.pr.host.clone(), move |client| async move {
        let runs = client.workflow_runs(&repo, &head).await?;
        let jobs = failed_jobs(&runs);
        let log = match jobs.first() {
            Some(job) => Some(
                client
                    .job_log(&repo, job.id)
                    .await
                    .map(|log| log.text)
                    .map_err(|error| error.to_string()),
            ),
            None => None,
        };
        Ok(ci_failures(&jobs, log))
    })
}
