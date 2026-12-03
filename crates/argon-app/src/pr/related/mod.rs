mod link_dialog;
mod model;
mod section;

use argon_core::{PrId, PrKey, PrRef, PullRequest, body_pr_refs};
use argon_store::Store;
use gpui_kit::{Context, EventEmitter, Task};

use crate::pr::labels;
use crate::services::{AppServices, Services, flatten};
pub use link_dialog::open_link_dialog;
pub use model::{RelatedOrigin, RelatedPr, RelatedState};
use model::{merge_related, requested_refs, resolved_and_cited};
pub(crate) use section::origin_label;
pub use section::{related_chip, related_section};

struct Source {
    pr: PullRequest,
    body: String,
}

impl Source {
    fn own(&self) -> PrRef {
        PrRef::new(&self.pr.repo, self.pr.number)
    }
}

pub enum RelatedEvent {
    WriteFailed,
}

pub struct RelatedPrs {
    key: PrKey,
    source: Option<Source>,
    state: RelatedState,
    load_task: Option<Task<()>>,
}

impl RelatedPrs {
    pub fn new(key: PrKey) -> Self {
        Self {
            key,
            source: None,
            state: RelatedState::Loading,
            load_task: None,
        }
    }

    pub fn reload(&mut self, pr: &PullRequest, body: &str, cx: &mut Context<Self>) {
        self.source = Some(Source {
            pr: pr.clone(),
            body: body.to_string(),
        });
        self.load(cx);
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.source.as_ref() else {
            return;
        };
        let Some(services) = services(cx) else {
            self.fail(labels::SERVICES_UNAVAILABLE.to_string(), cx);
            return;
        };
        let host = source.pr.host.clone();
        let own = source.own();
        let id = source.pr.id.clone();
        let body = body_pr_refs(&source.body, &host, &own);
        if !matches!(self.state, RelatedState::Ready(_)) {
            self.state = RelatedState::Loading;
        }
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let result = fetch(services, host, own, id, body).await;
            _ = this.update(cx, |this, cx| match result {
                Ok(related) => {
                    this.state = RelatedState::Ready(related);
                    cx.notify();
                }
                Err(error) => this.fail(error, cx),
            });
        }));
        cx.notify();
    }

    pub fn state(&self) -> &RelatedState {
        &self.state
    }

    pub fn retry(&mut self, cx: &mut Context<Self>) {
        self.load(cx);
    }

    pub fn link(&mut self, other: PrRef, cx: &mut Context<Self>) {
        self.write(cx, move |store, host, own| {
            store.link_prs(host, own, &other)
        });
    }

    pub fn unlink(&mut self, other: &PrRef, cx: &mut Context<Self>) {
        let other = other.clone();
        self.write(cx, move |store, host, own| {
            store.unlink_prs(host, own, &other)
        });
    }

    pub fn contains(&self, pr_ref: &PrRef) -> bool {
        let wanted = PrRef::new(&pr_ref.repo, pr_ref.number);
        let RelatedState::Ready(related) = &self.state else {
            return false;
        };
        related
            .iter()
            .any(|row| PrRef::new(&row.pr.repo, row.pr.number) == wanted)
    }

    fn subject(&self) -> Option<(String, PrRef)> {
        let source = self.source.as_ref()?;
        Some((source.pr.host.clone(), source.own()))
    }

    fn write(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Store, &str, &PrRef) -> argon_store::Result<()> + Send + 'static,
    ) {
        let Some(source) = self.source.as_ref() else {
            tracing::warn!(pr = ?self.key, "related pr change before the pr loaded");
            return;
        };
        let Some(services) = services(cx) else {
            tracing::warn!(pr = ?self.key, "related pr change without background services");
            cx.emit(RelatedEvent::WriteFailed);
            return;
        };
        let host = source.pr.host.clone();
        let own = source.own();
        cx.spawn(async move |this, cx| {
            let written = flatten(
                services
                    .store()
                    .call(move |store| change(store, &host, &own))
                    .await,
            );
            _ = this.update(cx, |this, cx| match written {
                Ok(()) => this.load(cx),
                Err(error) => {
                    tracing::warn!(%error, pr = ?this.key, "failed to change a related pr link");
                    cx.emit(RelatedEvent::WriteFailed);
                }
            });
        })
        .detach();
    }

    fn fail(&mut self, error: String, cx: &mut Context<Self>) {
        tracing::warn!(%error, pr = ?self.key, "related pull requests unavailable");
        self.state = RelatedState::Failed;
        cx.notify();
    }
}

impl EventEmitter<RelatedEvent> for RelatedPrs {}

fn services(cx: &Context<RelatedPrs>) -> Option<Services> {
    cx.try_global::<AppServices>()
        .map(|global| global.0.clone())
}

async fn fetch(
    services: Services,
    host: String,
    own: PrRef,
    id: PrId,
    body: Vec<PrRef>,
) -> Result<Vec<RelatedPr>, String> {
    let links_host = host.clone();
    let links_own = own.clone();
    let manual = flatten(
        services
            .store()
            .call(move |store| store.pr_links(&links_host, &links_own))
            .await,
    )
    .inspect_err(|error| tracing::warn!(%error, "failed to read related pr links"))?;
    let requested = requested_refs(&manual, &body);
    let (resolved, cited) = services
        .spawn_github_detached(host, move |client| async move {
            let (resolved, cited) = futures::join!(
                client.prs_by_ref(&requested),
                client.cross_referencing_prs(&id)
            );
            resolved_and_cited(resolved, cited)
        })
        .await
        .map_err(|error| {
            tracing::warn!(%error, "failed to load related prs");
            error.to_string()
        })?;
    Ok(merge_related(&own, &manual, &body, resolved, cited))
}
