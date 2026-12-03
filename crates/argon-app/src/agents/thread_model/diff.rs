use std::sync::Arc;

use argon_core::Finding;
use gpui_kit::Context;

use super::ThreadModel;
use crate::agents::diff_lines::DiffLines;
use crate::agents::finding_set::DraftDestination;
use crate::inbox::InboxModel;

impl ThreadModel {
    pub fn finding_in_diff(
        &self,
        finding: &Finding,
        destination: &DraftDestination,
    ) -> Option<bool> {
        let lines = match destination {
            DraftDestination::Origin => self.diff_lines.as_ref(),
            DraftDestination::Member { pr, .. } => self.member_diffs.get(pr),
            DraftDestination::Unknown(_) => None,
        };
        lines.map(|lines| lines.contains(&finding.file, finding.line, finding.side))
    }

    pub(super) fn ensure_diff(&mut self, cx: &mut Context<Self>) {
        self.ensure_origin_diff(cx);
        self.ensure_member_diffs(cx);
    }

    fn ensure_member_diffs(&mut self, cx: &mut Context<Self>) {
        let Some(services) = self.services.clone() else {
            return;
        };
        let wanted: Vec<_> = self
            .members
            .iter()
            .filter(|member| {
                !self.member_diffs_requested.contains(&member.pr)
                    && self
                        .findings
                        .targets()
                        .any(|target| *target == member.pr_ref)
            })
            .map(|member| (member.pr.clone(), member.pr_ref.clone()))
            .collect();
        for (key, target) in wanted {
            self.member_diffs_requested.insert(key.clone());
            let (repo, number) = (target.repo, target.number);
            let files = services.spawn_github(cx, key.host.clone(), move |client| async move {
                client.pr_files(&repo, number).await
            });
            cx.spawn(async move |this, cx| {
                let files = match files.await {
                    Ok(files) => files,
                    Err(error) => {
                        tracing::warn!(%error, "failed to load joint review member files");
                        return;
                    }
                };
                let lines = DiffLines::from_patches(
                    files
                        .iter()
                        .map(|file| (file.path.as_str(), file.patch.as_deref())),
                );
                _ = this.update(cx, |this, cx| {
                    this.member_diffs.insert(key, Arc::new(lines));
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn ensure_origin_diff(&mut self, cx: &mut Context<Self>) {
        if self.diff_requested || self.findings.is_empty() {
            return;
        }
        let Some(services) = self.services.clone() else {
            return;
        };
        let Some(pr) =
            InboxModel::global(cx).and_then(|inbox| inbox.read(cx).pr(&self.info.pr).cloned())
        else {
            return;
        };
        self.diff_requested = true;
        let (repo, number) = (pr.repo.clone(), pr.number);
        let files = services.spawn_github(cx, pr.host.clone(), move |client| async move {
            client.pr_files(&repo, number).await
        });
        cx.spawn(async move |this, cx| {
            let files = match files.await {
                Ok(files) => files,
                Err(error) => {
                    tracing::warn!(%error, "failed to load PR files for agent findings");
                    return;
                }
            };
            let lines = DiffLines::from_patches(
                files
                    .iter()
                    .map(|file| (file.path.as_str(), file.patch.as_deref())),
            );
            _ = this.update(cx, |this, cx| {
                this.diff_lines = Some(Arc::new(lines));
                cx.notify();
            });
        })
        .detach();
    }
}
