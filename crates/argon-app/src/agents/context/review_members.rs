use std::path::{Path, PathBuf};

use argon_core::{MAX_JOINT_PRS, MemberContext, PrRef, PullRequest, ReviewMember};

use super::gather::{GatheredMember, JointMember, UnreadableMember, gathered_pr};
use super::review_files::before_dir_path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberCheckout {
    pub worktree: PathBuf,
    pub head: String,
    pub diff_file: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JointCheckout {
    pub contexts: Vec<MemberContext>,
    pub members: Vec<ReviewMember>,
}

impl JointCheckout {
    pub fn worktrees(&self) -> Vec<PathBuf> {
        self.members
            .iter()
            .map(|member| member.worktree.clone())
            .collect()
    }
}

fn pr_ref_of(pr: &PullRequest) -> PrRef {
    PrRef::new(&pr.repo, pr.number)
}

pub fn admitted_members<'a>(
    members: &'a [GatheredMember],
    host: &str,
    own: &PrRef,
    supports_joint: bool,
) -> Vec<&'a GatheredMember> {
    if !supports_joint {
        return Vec::new();
    }
    let mut admitted: Vec<&GatheredMember> = Vec::new();
    for member in members {
        let pr = gathered_pr(member);
        let target = pr_ref_of(pr);
        let accepted = pr.host.eq_ignore_ascii_case(host)
            && target != *own
            && !admitted
                .iter()
                .any(|kept| pr_ref_of(gathered_pr(kept)) == target);
        if accepted && admitted.len() < MAX_JOINT_PRS - 1 {
            admitted.push(member);
        }
    }
    admitted
}

pub fn unreadable_entry(member: &UnreadableMember) -> (MemberContext, Option<ReviewMember>) {
    let pr = &member.pr;
    (
        MemberContext {
            repo: pr.repo.clone(),
            number: pr.number,
            url: pr.url.clone(),
            title: pr.title.clone(),
            body: String::new(),
            base: pr.base.clone(),
            head: pr.head.clone(),
            head_sha: String::new(),
            worktree: String::new(),
            diff_file: String::new(),
            before_dir: String::new(),
            error: Some(member.error.clone()),
        },
        None,
    )
}

pub fn member_entry(
    member: &JointMember,
    context_dir: &Path,
    checkout: Result<MemberCheckout, String>,
) -> (MemberContext, Option<ReviewMember>) {
    let pr = &member.detail.pr;
    let (repo, number) = (member.pr.repo.as_str(), member.pr.number);
    let base = MemberContext {
        repo: repo.to_owned(),
        number,
        url: pr.url.clone(),
        title: pr.title.clone(),
        body: member.detail.body.clone(),
        base: pr.base.clone(),
        head: pr.head.clone(),
        head_sha: member.detail.head_oid.clone(),
        worktree: String::new(),
        diff_file: String::new(),
        before_dir: String::new(),
        error: None,
    };
    match checkout {
        Ok(checkout) => (
            MemberContext {
                head_sha: checkout.head.clone(),
                worktree: checkout.worktree.display().to_string(),
                diff_file: checkout.diff_file.display().to_string(),
                before_dir: before_dir_path(context_dir, repo, number)
                    .display()
                    .to_string(),
                ..base
            },
            Some(ReviewMember {
                pr: member.pr.key(),
                pr_ref: PrRef::new(repo, number),
                allowed_files: member.files.iter().map(|file| file.path.clone()).collect(),
                head_oid: Some(checkout.head),
                worktree: checkout.worktree,
            }),
        ),
        Err(error) => (
            MemberContext {
                error: Some(error),
                ..base
            },
            None,
        ),
    }
}

pub fn joint_checkout(
    entries: impl IntoIterator<Item = (MemberContext, Option<ReviewMember>)>,
) -> JointCheckout {
    let mut joint = JointCheckout::default();
    for (context, member) in entries {
        joint.contexts.push(context);
        joint.members.extend(member);
    }
    joint
}

pub fn without_member_repos(related: &[String], members: &[ReviewMember]) -> Vec<String> {
    related
        .iter()
        .filter(|repo| {
            !members
                .iter()
                .any(|member| member.pr_ref.repo.eq_ignore_ascii_case(repo))
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use argon_core::{PrId, PrKey, fixtures};
    use argon_github::{FileStatus, PrDetail, PrFile};

    use super::*;

    fn file(path: &str) -> PrFile {
        PrFile {
            path: path.into(),
            previous_path: None,
            status: FileStatus::Modified,
            additions: 1,
            deletions: 0,
            patch: Some("+x".into()),
            sha: None,
        }
    }

    fn joint(repo: &str, number: u64) -> JointMember {
        let pr = argon_core::PullRequest {
            id: PrId(format!("PR_{number}")),
            repo: repo.into(),
            number,
            title: format!("Lado {number}"),
            url: format!("https://github.com/{repo}/pull/{number}"),
            head: format!("feat/{number}"),
            ..fixtures::pr()
        };
        JointMember {
            detail: PrDetail {
                pr: pr.clone(),
                body: "Descrição do membro".into(),
                head_oid: "remote-head".into(),
                base_oid: Some("base1".into()),
                labels: Vec::new(),
                reviewers: Vec::new(),
                timeline: Vec::new(),
                truncated_timeline: false,
                threads: Vec::new(),
                truncated_threads: false,
                commits: Vec::new(),
            },
            files: vec![file("src/a.rs"), file("src/b.rs")],
            pr,
        }
    }

    fn own() -> PrRef {
        PrRef::new("acme/api", 1)
    }

    fn checked_out(number: u64) -> MemberCheckout {
        MemberCheckout {
            worktree: PathBuf::from(format!("wt/rel-pr-{number}-abc")),
            head: format!("head{number}"),
            diff_file: PathBuf::from(format!("ctx/acme__web__{number}.diff")),
        }
    }

    #[test]
    fn a_checked_out_member_becomes_a_prompt_section_and_a_session_member() {
        let member = joint("Acme/Web", 7);
        let context_dir = Path::new("ctx");

        let (context, review) = member_entry(&member, context_dir, Ok(checked_out(7)));

        assert_eq!(
            context,
            MemberContext {
                repo: "Acme/Web".into(),
                number: 7,
                url: "https://github.com/Acme/Web/pull/7".into(),
                title: "Lado 7".into(),
                body: "Descrição do membro".into(),
                base: "main".into(),
                head: "feat/7".into(),
                head_sha: "head7".into(),
                worktree: PathBuf::from("wt/rel-pr-7-abc").display().to_string(),
                diff_file: PathBuf::from("ctx/acme__web__7.diff").display().to_string(),
                before_dir: before_dir_path(context_dir, "Acme/Web", 7)
                    .display()
                    .to_string(),
                error: None,
            }
        );
        assert_eq!(
            review,
            Some(ReviewMember {
                pr: PrKey::new("github.com", "PR_7"),
                pr_ref: PrRef::new("acme/web", 7),
                allowed_files: vec!["src/a.rs".into(), "src/b.rs".into()],
                head_oid: Some("head7".into()),
                worktree: PathBuf::from("wt/rel-pr-7-abc"),
            })
        );
    }

    #[test]
    fn a_member_that_failed_stays_in_the_prompt_with_its_error_and_out_of_the_session() {
        let member = joint("acme/web", 7);

        let (context, review) =
            member_entry(&member, Path::new("ctx"), Err("checkout falhou".into()));

        assert_eq!(context.error.as_deref(), Some("checkout falhou"));
        assert_eq!(context.head_sha, "remote-head");
        assert!(context.worktree.is_empty() && context.diff_file.is_empty());
        assert!(context.before_dir.is_empty());
        assert_eq!(review, None);
    }

    #[test]
    fn only_checked_out_members_reach_the_session_and_its_read_roots() {
        let (ok_member, failed_member) = (joint("acme/web", 7), joint("acme/fila", 8));

        let joint = joint_checkout([
            member_entry(&ok_member, Path::new("ctx"), Ok(checked_out(7))),
            member_entry(&failed_member, Path::new("ctx"), Err("diff".into())),
        ]);

        assert_eq!(joint.contexts.len(), 2);
        assert_eq!(joint.contexts[1].error.as_deref(), Some("diff"));
        assert_eq!(joint.members.len(), 1);
        assert_eq!(joint.members[0].pr_ref, PrRef::new("acme/web", 7));
        assert_eq!(joint.worktrees(), [PathBuf::from("wt/rel-pr-7-abc")]);
    }

    #[test]
    fn a_related_repo_that_is_already_a_member_gets_no_snapshot() {
        let (_, member) = member_entry(&joint("acme/web", 7), Path::new("ctx"), Ok(checked_out(7)));
        let members: Vec<ReviewMember> = member.into_iter().collect();
        let related = vec!["Acme/WEB".to_owned(), "acme/fila".to_owned()];

        assert_eq!(without_member_repos(&related, &members), ["acme/fila"]);
        assert_eq!(without_member_repos(&related, &[]), related);
    }

    fn unreadable(repo: &str, number: u64) -> UnreadableMember {
        UnreadableMember {
            pr: joint(repo, number).pr,
            error: "HTTP 502".into(),
        }
    }

    #[test]
    fn a_member_that_could_not_be_read_is_listed_as_unavailable_from_its_pr() {
        let (context, review) = unreadable_entry(&unreadable("acme/web", 7));

        assert_eq!(
            context,
            MemberContext {
                repo: "acme/web".into(),
                number: 7,
                url: "https://github.com/acme/web/pull/7".into(),
                title: "Lado 7".into(),
                body: String::new(),
                base: "main".into(),
                head: "feat/7".into(),
                head_sha: String::new(),
                worktree: String::new(),
                diff_file: String::new(),
                before_dir: String::new(),
                error: Some("HTTP 502".into()),
            }
        );
        assert_eq!(review, None);
    }

    #[test]
    fn a_joint_review_whose_members_all_failed_stays_joint_with_every_member_unavailable() {
        let checked = joint("acme/fila", 8);

        let joint = joint_checkout([
            unreadable_entry(&unreadable("acme/web", 7)),
            member_entry(&checked, Path::new("ctx"), Err("checkout falhou".into())),
        ]);

        assert_eq!(joint.contexts.len(), 2);
        assert!(joint.contexts.iter().all(|member| member.error.is_some()));
        assert!(joint.members.is_empty());
        assert!(joint.worktrees().is_empty());
    }

    #[test]
    fn members_are_capped_to_the_joint_limit_without_the_origin_or_repeats() {
        let members: Vec<GatheredMember> = [
            ("acme/api", 1),
            ("acme/web", 2),
            ("ACME/web", 2),
            ("acme/fila", 3),
            ("acme/pacientes", 4),
            ("acme/agenda", 5),
            ("acme/extra", 6),
        ]
        .into_iter()
        .map(|(repo, number)| match number {
            4 => Err(Box::new(unreadable(repo, number))),
            _ => Ok(joint(repo, number)),
        })
        .collect();

        let admitted = admitted_members(&members, "github.com", &own(), true);

        let kept: Vec<u64> = admitted
            .iter()
            .map(|member| gathered_pr(member).number)
            .collect();
        assert_eq!(kept, [2, 3, 4, 5]);
        assert!(admitted[2].is_err());
        assert_eq!(admitted.len(), MAX_JOINT_PRS - 1);
    }

    #[test]
    fn members_from_another_host_or_without_joint_support_are_ignored() {
        let mut other_host = joint("acme/web", 2);
        other_host.pr.host = "ghe.acme.io".into();
        let members: Vec<GatheredMember> = vec![Ok(other_host), Ok(joint("acme/fila", 3))];

        let admitted = admitted_members(&members, "GitHub.com", &own(), true);
        assert_eq!(admitted.len(), 1);
        assert_eq!(gathered_pr(admitted[0]).repo, "acme/fila");
        assert!(admitted_members(&members, "github.com", &own(), false).is_empty());
    }
}
