use argon_core::{PrRef, PullRequest};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div, px,
};

use super::RelatedPrs;
use crate::inbox::InboxModel;
use crate::pr::labels;
use crate::services::AppServices;
use crate::ui;

const DIALOG_WIDTH: f32 = 520.;
const SUGGESTIONS_MAX_HEIGHT: f32 = 240.;
const MAX_CANDIDATES: usize = 20;

#[derive(Debug, PartialEq, Eq)]
enum Query {
    Search,
    Url(PrRef),
    OtherHost,
    Invalid,
}

fn classify(text: &str, host: &str) -> Query {
    let text = text.trim();
    let lowered = text.to_ascii_lowercase();
    let host_prefix = format!("{}/", host.to_ascii_lowercase());
    if lowered.starts_with(&host_prefix) {
        return match PrRef::parse_url(&format!("https://{text}"), host) {
            Some(pr_ref) => Query::Url(pr_ref),
            None => Query::Invalid,
        };
    }
    let Some(rest) = lowered
        .strip_prefix("https://")
        .or_else(|| lowered.strip_prefix("http://"))
    else {
        return Query::Search;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    if authority != host.to_ascii_lowercase() {
        return Query::OtherHost;
    }
    let secure = text.replacen("http://", "https://", 1);
    match PrRef::parse_url(&secure, host) {
        Some(pr_ref) => Query::Url(pr_ref),
        None => Query::Invalid,
    }
}

pub(crate) fn link_candidates<'a>(
    query: &str,
    known: impl Iterator<Item = &'a PullRequest>,
    own: &PrRef,
    host: &str,
    taken: impl Fn(&PrRef) -> bool,
) -> Vec<&'a PullRequest> {
    let needle = query.trim().to_lowercase();
    known
        .filter(|pr| pr.host == host)
        .filter(|pr| {
            let pr_ref = PrRef::new(&pr.repo, pr.number);
            pr_ref != *own && !taken(&pr_ref)
        })
        .filter(|pr| {
            let haystack = format!("{} #{} {}", pr.repo, pr.number, pr.title).to_lowercase();
            haystack.contains(&needle)
                || format!("{}#{}", pr.repo, pr.number)
                    .to_lowercase()
                    .contains(&needle)
        })
        .take(MAX_CANDIDATES)
        .collect()
}

fn rejection(pr_ref: &PrRef, own: &PrRef, taken: bool) -> Option<&'static str> {
    if pr_ref == own {
        Some(labels::RELATED_LINK_SELF)
    } else if taken {
        Some(labels::RELATED_LINK_TAKEN)
    } else {
        None
    }
}

fn empty_list_message(query: &Query, host: &str, rejected: Option<&'static str>) -> SharedString {
    match query {
        Query::Search => labels::RELATED_LINK_NOT_FOUND.into(),
        Query::Url(_) => rejected.unwrap_or(labels::RELATED_LINK_LOOKUP_HINT).into(),
        Query::OtherHost => labels::related_other_host(host).into(),
        Query::Invalid => labels::RELATED_LINK_NOT_A_PR.into(),
    }
}

struct Suggestion {
    pr: PullRequest,
}

struct LinkDialog {
    related: Entity<RelatedPrs>,
    host: String,
    own: PrRef,
    input: Entity<InputState>,
    picked: Option<PullRequest>,
    error: Option<SharedString>,
    resolving: bool,
    task: Option<Task<()>>,
    _subscription: Subscription,
}

pub fn open_link_dialog(related: Entity<RelatedPrs>, window: &mut Window, cx: &mut App) {
    let Some((host, own)) = related.read(cx).subject() else {
        return;
    };
    let number = own.number;
    let dialog = cx.new(|cx| LinkDialog::new(related, host, own, window, cx));
    window.open_dialog(cx, move |modal, _, _| {
        modal
            .w(px(DIALOG_WIDTH))
            .title(labels::related_dialog_title(number))
            .child(dialog.clone())
    });
}

impl LinkDialog {
    fn new(
        related: Entity<RelatedPrs>,
        host: String,
        own: PrRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(labels::RELATED_LINK_PLACEHOLDER));
        input.update(cx, |input, cx| input.focus(window, cx));
        let subscription = cx.subscribe_in(&input, window, Self::on_input_event);
        Self {
            related,
            host,
            own,
            input,
            picked: None,
            error: None,
            resolving: false,
            task: None,
            _subscription: subscription,
        }
    }

    fn on_input_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                self.task = None;
                self.resolving = false;
                self.picked = None;
                self.error = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => self.submit(window, cx),
            _ => {}
        }
    }

    fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    fn query(&self, cx: &App) -> Query {
        classify(&self.text(cx), &self.host)
    }

    fn url_rejection(&self, query: &Query, cx: &App) -> Option<&'static str> {
        match query {
            Query::Url(pr_ref) => self.rejection(pr_ref, cx),
            _ => None,
        }
    }

    fn can_submit(&self, cx: &App) -> bool {
        let query = self.query(cx);
        !self.resolving
            && (self.picked.is_some()
                || matches!(query, Query::Url(_)) && self.url_rejection(&query, cx).is_none())
    }

    fn known(&self, cx: &App) -> Vec<PullRequest> {
        InboxModel::global(cx)
            .map(|inbox| {
                inbox
                    .read(cx)
                    .items()
                    .iter()
                    .filter_map(|item| item.subject.as_pr())
                    .filter(|pr| pr.host == self.host)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn suggestions(&self, cx: &App) -> Vec<Suggestion> {
        let text = self.text(cx);
        let known = self.known(cx);
        let related = self.related.read(cx);
        let wanted = match classify(&text, &self.host) {
            Query::Search => text,
            Query::Url(pr_ref) => format!("{}#{}", pr_ref.repo, pr_ref.number),
            Query::OtherHost | Query::Invalid => return Vec::new(),
        };
        link_candidates(&wanted, known.iter(), &self.own, &self.host, |pr_ref| {
            related.contains(pr_ref)
        })
        .into_iter()
        .map(|pr| Suggestion { pr: pr.clone() })
        .collect()
    }

    fn pick(&mut self, pr: PullRequest, cx: &mut Context<Self>) {
        self.picked = Some(pr);
        self.error = None;
        cx.notify();
    }

    fn fail(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.error = Some(message.into());
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.resolving {
            return;
        }
        if let Some(pr) = self.picked.clone() {
            self.finish(&pr.repo, pr.number, window, cx);
            return;
        }
        if !self.can_submit(cx) {
            return;
        }
        let Query::Url(pr_ref) = self.query(cx) else {
            return;
        };
        let known = self
            .known(cx)
            .into_iter()
            .find(|pr| PrRef::new(&pr.repo, pr.number) == pr_ref);
        match known {
            Some(pr) => self.finish(&pr.repo, pr.number, window, cx),
            None => self.resolve(pr_ref, window, cx),
        }
    }

    fn rejection(&self, pr_ref: &PrRef, cx: &App) -> Option<&'static str> {
        rejection(pr_ref, &self.own, self.related.read(cx).contains(pr_ref))
    }

    fn resolve(&mut self, pr_ref: PrRef, window: &mut Window, cx: &mut Context<Self>) {
        let Some(services) = cx
            .try_global::<AppServices>()
            .map(|global| global.0.clone())
        else {
            self.fail(labels::RELATED_LINK_LOOKUP_FAILED, cx);
            return;
        };
        self.resolving = true;
        self.error = None;
        let host = self.host.clone();
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let found = services
                .spawn_github_detached(host, move |client| async move {
                    client.prs_by_ref(&[pr_ref]).await
                })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                this.resolving = false;
                match found {
                    Ok(prs) => match prs.into_iter().next() {
                        Some(pr) => match this.rejection(&PrRef::new(&pr.repo, pr.number), cx) {
                            Some(message) => this.fail(message, cx),
                            None => this.finish(&pr.repo, pr.number, window, cx),
                        },
                        None => this.fail(labels::RELATED_LINK_NOT_A_PR, cx),
                    },
                    Err(error) => {
                        tracing::warn!(%error, "failed to resolve a pull request to link");
                        this.fail(labels::RELATED_LINK_LOOKUP_FAILED, cx);
                    }
                }
            });
        }));
        cx.notify();
    }

    fn finish(&mut self, repo: &str, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        let other = PrRef::new(repo, number);
        self.related
            .update(cx, |related, cx| related.link(other, cx));
        window.close_dialog(cx);
        window.push_notification(
            Notification::success(labels::related_linked(repo, number)),
            cx,
        );
    }

    fn suggestion_row(
        &self,
        ix: usize,
        suggestion: &Suggestion,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let pr = &suggestion.pr;
        let selected = self
            .picked
            .as_ref()
            .is_some_and(|picked| picked.key() == pr.key());
        let chosen = pr.clone();
        h_flex()
            .id(("related-suggestion", ix))
            .w_full()
            .px_2()
            .py_1p5()
            .gap_2()
            .items_center()
            .rounded(theme.radius)
            .cursor_pointer()
            .when(selected, |row| row.bg(theme.accent))
            .hover(|style| style.bg(theme.muted.opacity(0.5)))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.pick(chosen.clone(), cx);
            }))
            .child(div().flex_none().child(ui::state_icon(pr, cx)))
            .child(
                div()
                    .flex_none()
                    .font_family(theme.mono_font_family.clone())
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("{} #{}", pr.repo, pr.number)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(pr.title.clone()),
            )
            .into_any_element()
    }
}

impl Render for LinkDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let suggestions = self.suggestions(cx);
        let empty_message = suggestions.is_empty().then(|| {
            let query = self.query(cx);
            empty_list_message(&query, &self.host, self.url_rejection(&query, cx))
        });
        let rows: Vec<_> = suggestions
            .iter()
            .enumerate()
            .map(|(ix, suggestion)| self.suggestion_row(ix, suggestion, cx))
            .collect();
        let theme = cx.theme();
        let list = if let Some(message) = empty_message {
            div()
                .px_2()
                .py_2()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(message)
                .into_any_element()
        } else {
            v_flex()
                .id("related-suggestions")
                .max_h(px(SUGGESTIONS_MAX_HEIGHT))
                .overflow_y_scroll()
                .children(rows)
                .into_any_element()
        };
        let error = self.error.clone().map(|message| {
            h_flex()
                .gap_1p5()
                .items_center()
                .text_xs()
                .text_color(theme.danger)
                .child(Icon::new(IconName::TriangleAlert).xsmall())
                .child(message)
        });
        let footer = DialogFooter::new()
            .child(
                Button::new("related-link-cancel")
                    .label(labels::CANCEL)
                    .small()
                    .ghost()
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .child(
                Button::new("related-link-confirm")
                    .label(labels::RELATED_LINK_CONFIRM)
                    .small()
                    .primary()
                    .loading(self.resolving)
                    .disabled(!self.can_submit(cx))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.submit(window, cx);
                    })),
            );
        v_flex()
            .w_full()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(theme.muted_foreground)
                    .child(labels::RELATED_LINK_PROMPT),
            )
            .child(Input::new(&self.input).small())
            .child(list)
            .children(error)
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use argon_core::fixtures;

    use super::*;

    const HOST: &str = "github.com";

    fn pr(repo: &str, number: u64, title: &str) -> PullRequest {
        PullRequest {
            repo: repo.into(),
            number,
            title: title.into(),
            host: HOST.into(),
            ..fixtures::pr()
        }
    }

    fn own() -> PrRef {
        PrRef::new("acme/widgets", 1)
    }

    fn numbers(found: &[&PullRequest]) -> Vec<u64> {
        found.iter().map(|pr| pr.number).collect()
    }

    #[test]
    fn filters_by_title_ignoring_case() {
        let known = [
            pr("acme/api", 2, "Fix Slot Finder"),
            pr("acme/api", 3, "Docs"),
        ];
        let found = link_candidates("slot", known.iter(), &own(), HOST, |_| false);
        assert_eq!(numbers(&found), vec![2]);
    }

    #[test]
    fn filters_by_repo_and_number() {
        let known = [
            pr("acme/api", 2, "One"),
            pr("acme/api", 20, "Two"),
            pr("acme/web", 2, "Three"),
        ];
        let found = link_candidates("acme/api#2", known.iter(), &own(), HOST, |_| false);
        assert_eq!(numbers(&found), vec![2, 20]);
        let found = link_candidates("ACME/WEB #2", known.iter(), &own(), HOST, |_| false);
        assert_eq!(numbers(&found), vec![2]);
    }

    #[test]
    fn empty_query_lists_everything_eligible() {
        let known = [pr("acme/api", 2, "One"), pr("acme/api", 3, "Two")];
        let found = link_candidates("  ", known.iter(), &own(), HOST, |_| false);
        assert_eq!(numbers(&found), vec![2, 3]);
    }

    #[test]
    fn excludes_the_own_pr_the_taken_ones_and_other_hosts() {
        let mut elsewhere = pr("acme/api", 4, "Other host");
        elsewhere.host = "ghe.example.com".into();
        let known = [
            pr("Acme/Widgets", 1, "Own"),
            pr("acme/api", 2, "Taken"),
            pr("acme/api", 3, "Free"),
            elsewhere,
        ];
        let found = link_candidates("", known.iter(), &own(), HOST, |pr_ref| {
            *pr_ref == PrRef::new("acme/api", 2)
        });
        assert_eq!(numbers(&found), vec![3]);
    }

    #[test]
    fn caps_the_list_at_twenty() {
        let known: Vec<PullRequest> = (1..=30).map(|n| pr("acme/api", n + 100, "Same")).collect();
        let found = link_candidates("same", known.iter(), &own(), HOST, |_| false);
        assert_eq!(found.len(), MAX_CANDIDATES);
        assert_eq!(found[0].number, 101);
    }

    #[test]
    fn rejects_the_own_pr_and_the_already_related() {
        let other = PrRef::new("acme/api", 2);
        assert_eq!(
            rejection(&own(), &own(), false),
            Some("Esse é o próprio PR")
        );
        assert_eq!(
            rejection(&other, &own(), true),
            Some("Esse PR já está relacionado")
        );
        assert_eq!(rejection(&other, &own(), false), None);
    }

    #[test]
    fn classifies_urls_and_plain_text() {
        assert_eq!(classify("fix slot", HOST), Query::Search);
        assert_eq!(classify("", HOST), Query::Search);
        assert_eq!(
            classify(" https://github.com/acme/api/pull/7 ", HOST),
            Query::Url(PrRef::new("acme/api", 7))
        );
        assert_eq!(
            classify("github.com/Acme/api/pull/7", HOST),
            Query::Url(PrRef::new("acme/api", 7))
        );
        assert_eq!(
            classify("http://github.com/acme/api/pull/7", HOST),
            Query::Url(PrRef::new("acme/api", 7))
        );
    }

    #[test]
    fn explains_why_nothing_is_listed() {
        let message =
            |text: &str, rejected| empty_list_message(&classify(text, HOST), HOST, rejected);
        assert_eq!(message("slot", None), "Nada encontrado. Cole a URL do PR.");
        assert_eq!(
            message("https://github.com/acme/api/pull/7", None),
            "Enter para buscar esse PR no GitHub"
        );
        assert_eq!(
            message(
                "https://github.com/acme/api/pull/7",
                Some(labels::RELATED_LINK_TAKEN)
            ),
            "Esse PR já está relacionado"
        );
        assert_eq!(
            message("https://gitlab.com/acme/api/pull/7", None),
            "Só dá para vincular PRs de github.com"
        );
        assert_eq!(
            message("https://github.com/acme/api", None),
            "Isso não é um PR que eu consiga abrir"
        );
    }

    #[test]
    fn classifies_foreign_and_broken_urls() {
        assert_eq!(
            classify("https://gitlab.com/acme/api/pull/7", HOST),
            Query::OtherHost
        );
        assert_eq!(
            classify("https://github.com/acme/api", HOST),
            Query::Invalid
        );
        assert_eq!(classify("github.com/acme", HOST), Query::Invalid);
    }
}
