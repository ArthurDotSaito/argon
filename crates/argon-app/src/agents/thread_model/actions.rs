use argon_agents::{AgentSessionHandle, Attachment, SessionError};
use argon_core::{PermissionMode, PrKey, PrRef, SessionKind};
use argon_store::FindingState;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{AnyWindowHandle, App, AsyncApp, Context, SharedString};

use super::{ThreadEvent, ThreadModel};
use crate::agents::SessionCatalog;
use crate::agents::finding_set::{DraftDestination, draft_for, resolve_destination};
use crate::agents::panel_labels as labels;
use crate::agents::sessions::AgentSessions;
use crate::agents::transcript::PermissionState;
use crate::review::DraftsBus;
use crate::services::flatten;
use crate::workspace::{Workspace, subject_item};

fn draft_created_toast(target: &PrRef, pr: PrKey) -> Notification {
    Notification::success(labels::draft_created_in(target)).on_click(
        move |_, window, cx: &mut App| {
            let Some(workspace) = Workspace::global(cx) else {
                return;
            };
            let item = subject_item(pr.clone(), SessionKind::Review);
            _ = workspace.update(cx, |workspace, cx| {
                workspace.open_item(item, false, window, cx)
            });
        },
    )
}

fn push_toast(window: AnyWindowHandle, note: Notification, cx: &mut AsyncApp) {
    _ = window.update(cx, |_, window, cx| window.push_notification(note, cx));
}

impl ThreadModel {
    fn fail_action(&mut self, error: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.action_error = Some(error.into());
        cx.notify();
    }

    pub fn respond(
        &mut self,
        request_id: &str,
        option_id: &str,
        label: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let before = self.activity();
        match handle.respond_permission(request_id, option_id) {
            Ok(()) => self
                .transcript
                .resolve(request_id, PermissionState::Answered(label.to_owned())),
            Err(SessionError::UnknownPermission(_)) => self
                .transcript
                .resolve(request_id, PermissionState::Expired),
            Err(error) => {
                self.fail_action(labels::action_failed(&error.to_string()), cx);
                return;
            }
        }
        self.action_error = None;
        self.notify_activity(before, cx);
    }

    pub fn supports_images(&self) -> bool {
        self.handle
            .as_ref()
            .is_some_and(AgentSessionHandle::supports_images)
    }

    pub fn send(
        &mut self,
        text: String,
        attachments: Vec<Attachment>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(handle) = self.handle.clone() else {
            return false;
        };
        match handle.prompt_with(text, attachments) {
            Ok(()) => {
                self.action_error = None;
                cx.notify();
                true
            }
            Err(SessionError::Busy) => {
                self.fail_action(labels::BUSY, cx);
                false
            }
            Err(error) => {
                self.fail_action(labels::action_failed(&error.to_string()), cx);
                false
            }
        }
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        if let Err(error) = handle.cancel() {
            self.fail_action(labels::action_failed(&error.to_string()), cx);
        }
    }

    pub fn change_model(&mut self, model: String, cx: &mut Context<Self>) {
        let (Some(handle), Some(services)) = (self.handle.clone(), self.services.clone()) else {
            return;
        };
        if self.changing_model || model == self.info.model {
            return;
        }
        self.changing_model = true;
        cx.notify();
        let target = model.clone();
        let job = services.spawn_runtime(async move { handle.set_model(&target).await });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            _ = this.update(cx, |this, cx| {
                this.changing_model = false;
                match result {
                    Ok(Ok(())) => {
                        this.action_error = None;
                        this.set_model_id(model);
                    }
                    Ok(Err(SessionError::Busy)) => this.action_error = Some(labels::BUSY.into()),
                    Ok(Err(error)) => {
                        this.action_error = Some(labels::action_failed(&error.to_string()).into())
                    }
                    Err(error) => {
                        this.action_error = Some(labels::action_failed(&error.to_string()).into())
                    }
                }
                cx.emit(ThreadEvent::Activity);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn change_permission_mode(&mut self, mode: PermissionMode, cx: &mut Context<Self>) {
        let (Some(handle), Some(services)) = (self.handle.clone(), self.services.clone()) else {
            return;
        };
        if self.is_permission_mode_locked()
            || self.changing_permission_mode
            || self.permission_mode() == Some(mode)
        {
            return;
        }
        self.changing_permission_mode = true;
        cx.notify();
        let job = services.spawn_runtime(async move { handle.set_permission_mode(mode).await });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            _ = this.update(cx, |this, cx| {
                this.changing_permission_mode = false;
                this.action_error = match result {
                    Ok(Ok(())) => None,
                    Ok(Err(error)) => Some(labels::action_failed(&error.to_string()).into()),
                    Err(error) => Some(labels::action_failed(&error.to_string()).into()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub fn add_finding(&mut self, id: i64, window: AnyWindowHandle, cx: &mut Context<Self>) {
        let Some(entry) = self.findings.get(id).cloned() else {
            return;
        };
        let origin = self.origin_ref(cx);
        let destination = resolve_destination(
            entry.finding.target.as_ref(),
            origin.as_ref(),
            &self.members,
        );
        if matches!(destination, DraftDestination::Unknown(_)) && !self.members_loaded {
            return;
        }
        if self.finding_in_diff(&entry.finding, &destination) == Some(false) {
            return;
        }
        let (pr, known_head, worktree, toast_target) = match destination {
            DraftDestination::Origin => (
                self.info.pr.clone(),
                self.info.head_oid.clone(),
                self.info.worktree.clone(),
                None,
            ),
            DraftDestination::Member {
                pr,
                pr_ref,
                head_oid,
                worktree,
            } => (pr, head_oid, Some(worktree), Some(pr_ref)),
            DraftDestination::Unknown(target) => {
                let note = Notification::error(labels::unknown_finding_target(&target));
                cx.spawn(async move |_, cx| push_toast(window, note, cx))
                    .detach();
                return;
            }
        };
        let toast = toast_target.map(|target| draft_created_toast(&target, pr.clone()));
        let Some(services) = self.services.clone() else {
            self.fail_action(labels::SERVICES_UNAVAILABLE, cx);
            return;
        };
        if !self.busy_findings.insert(id) {
            return;
        }
        cx.notify();
        let worktrees = AgentSessions::global(cx).map(|sessions| sessions.read(cx).worktrees());
        let head = worktree
            .zip(worktrees)
            .filter(|_| known_head.is_none())
            .map(|(path, worktrees)| {
                services.spawn_runtime(async move { worktrees.head_oid(&path).await })
            });
        let session = self.info.session_id.clone();
        let store = services.store();
        cx.spawn(async move |this, cx| {
            let head_oid = match head {
                Some(job) => match job.await {
                    Ok(Ok(oid)) => Some(oid),
                    Ok(Err(error)) => {
                        tracing::warn!(%error, "failed to read session worktree head");
                        None
                    }
                    Err(error) => {
                        tracing::warn!(%error, "failed to read session worktree head");
                        None
                    }
                },
                None => known_head,
            };
            let draft = draft_for(&entry.finding, pr.clone(), &session, head_oid);
            let result = flatten(
                store
                    .call(move |store| store.add_agent_draft(&draft, id).map(drop))
                    .await,
            );
            let created = result.is_ok();
            _ = this.update(cx, |this, cx| {
                this.busy_findings.remove(&id);
                this.finish_finding(id, FindingState::Added, result, cx);
                DraftsBus::notify(pr, cx);
            });
            if let Some(note) = toast.filter(|_| created) {
                push_toast(window, note, cx);
            }
        })
        .detach();
    }

    pub fn ignore_finding(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(services) = self.services.clone() else {
            self.fail_action(labels::SERVICES_UNAVAILABLE, cx);
            return;
        };
        if !self.busy_findings.insert(id) {
            return;
        }
        cx.notify();
        let store = services.store();
        cx.spawn(async move |this, cx| {
            let result = flatten(
                store
                    .call(move |store| store.set_finding_state(id, FindingState::Ignored))
                    .await,
            );
            _ = this.update(cx, |this, cx| {
                this.busy_findings.remove(&id);
                this.finish_finding(id, FindingState::Ignored, result, cx);
            });
        })
        .detach();
    }

    fn finish_finding(
        &mut self,
        id: i64,
        state: FindingState,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        let before = self.activity();
        match result {
            Ok(()) => {
                self.findings.set_state(id, state);
                self.action_error = None;
                if let Some(catalog) = SessionCatalog::global(cx) {
                    catalog.update(cx, |catalog, cx| catalog.reload(cx));
                }
            }
            Err(error) => {
                tracing::warn!(%error, "failed to update agent finding");
                self.action_error = Some(labels::action_failed(&error).into());
            }
        }
        self.notify_activity(before, cx);
    }
}
