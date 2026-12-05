use std::ops::Range;

use argon_agents::SUBAGENT_KIND;
use gpui_kit::assets::IconName;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{
    CONTENT_PADDING_X, ITEM_GAP, RADIUS, TRANSCRIPT_MAX_WIDTH, TRANSCRIPT_PADDING_Y, ThreadView,
};
use crate::agents::activity::activity_label;
use crate::agents::card_status::login_hint;
use crate::agents::chat_style::{self, BODY_TEXT, ChatStyle};
use crate::agents::finding_card::findings_block;
use crate::agents::message_text::hide_output_blocks;
use crate::agents::panel_labels as labels;
use crate::agents::permission_card::permission_card;
use crate::agents::transcript::Item;

const USER_PREVIEW_CHARS: usize = 480;
const CURSOR: &str = " ▍";
const USER_INDENT: f32 = 48.;
const USER_PADDING_X: f32 = 12.;
const USER_PADDING_Y: f32 = 8.;
const USER_LABEL_GAP: f32 = 2.;

fn preview(text: &str, limit: usize) -> (String, bool) {
    match text.char_indices().nth(limit) {
        Some((cut, _)) => (format!("{}…", &text[..cut]), true),
        None => (text.to_owned(), false),
    }
}

pub(super) fn is_activity(item: &Item) -> bool {
    match item {
        Item::Thought(_) => true,
        Item::Tool(tool) => tool.kind != SUBAGENT_KIND,
        _ => false,
    }
}

fn is_hidden(item: &Item) -> bool {
    matches!(item, Item::User(text) if text.is_empty())
}

pub(super) fn group_rows(items: &[Item]) -> Vec<Range<usize>> {
    let mut rows: Vec<Range<usize>> = Vec::new();
    for (ix, item) in items.iter().enumerate() {
        if is_hidden(item) {
            continue;
        }
        match rows.last_mut() {
            Some(row) if row.end == ix && is_activity(item) && is_activity(&items[row.start]) => {
                row.end = ix + 1;
            }
            _ => rows.push(ix..ix + 1),
        }
    }
    rows
}

impl ThreadView {
    pub(super) fn render_row(&self, row: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(range) = self.rows.get(row).cloned() else {
            return self.status_row(cx);
        };
        let model = self.model.read(cx);
        let transcript = model.transcript();
        let last = transcript.items().len().saturating_sub(1);
        let ix = range.start;
        let streaming = ix == last && transcript.is_streaming();
        let in_turn = transcript.in_turn();
        let Some(first) = transcript.items().get(ix) else {
            return div().into_any_element();
        };
        if is_activity(first) {
            return transcript_row(self.activity_row(row, range, cx));
        }
        let item = first.clone();
        let weak = self.model.downgrade();
        let element = match item {
            Item::User(text) => self.user_message(ix, row, &text, cx),
            Item::UserImages(attachments) => self.user_images(ix, &attachments, cx),
            Item::Agent(text) => agent_message(ix, &text, streaming, &self.chat_style),
            Item::Tool(tool) => self.subagent_card(row, &tool, in_turn, cx),
            Item::Thought(_) => div().into_any_element(),
            Item::Plan(entries) => self.plan(&entries, cx),
            Item::Permission(permission) => {
                permission_card(weak, &permission, cx).into_any_element()
            }
            Item::Findings {
                ids,
                outside,
                unreadable,
            } => findings_block(weak, &ids, (outside, unreadable), self.model.read(cx), cx)
                .into_any_element(),
            Item::ReviewComment { verdict, body } => {
                self.review_comment_card(ix, verdict, &body, cx)
            }
            Item::PlanDraft(id) => self.plan_card(id, cx),
            Item::Summary {
                id,
                project_updated,
            } => self.summary_card(id, project_updated, cx),
            Item::Interrupted(reason) => self.notice(labels::interrupted(&reason), cx),
            Item::Error(message) => self.error(ix, &message, cx),
        };
        transcript_row(element)
    }

    fn status_row(&self, cx: &Context<Self>) -> AnyElement {
        let model = self.model.read(cx);
        let theme = cx.theme();
        let mut row = v_flex()
            .px(px(CONTENT_PADDING_X))
            .pb(px(TRANSCRIPT_PADDING_Y - ITEM_GAP))
            .gap_1();
        if model.is_loading() {
            row = row.child(status_line(
                labels::LOADING_TRANSCRIPT.into(),
                theme.muted_foreground,
            ));
        }
        if let Some(error) = model.load_error().cloned() {
            row = row.child(status_line(error, theme.danger));
        }
        let transcript = model.transcript();
        if let Some(label) =
            activity_label(transcript.running_subagents(), transcript.is_thinking())
        {
            row = row.child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(Spinner::new().xsmall().color(theme.muted_foreground))
                    .child(label),
            );
        }
        row.into_any_element()
    }

    fn user_message(
        &self,
        ix: usize,
        row: usize,
        text: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key: SharedString = format!("user:{ix}").into();
        let expanded = self.is_expanded(&key);
        if ix == 0 && !expanded && text.chars().nth(USER_PREVIEW_CHARS).is_some() {
            return self.prompt_chip(ix, row, key, text.chars().count(), cx);
        }
        let (shown, truncated) = if expanded {
            (text.to_owned(), true)
        } else {
            preview(text, USER_PREVIEW_CHARS)
        };
        let theme = cx.theme();
        let toggle = truncated.then(|| {
            div()
                .id(SharedString::from(format!("user-toggle-{ix}")))
                .text_xs()
                .text_color(theme.link)
                .cursor_pointer()
                .child(if expanded {
                    labels::SHOW_LESS
                } else {
                    labels::SHOW_ALL
                })
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(key.clone(), row, cx)))
        });
        v_flex()
            .ml(px(USER_INDENT))
            .px(px(USER_PADDING_X))
            .py(px(USER_PADDING_Y))
            .gap(px(USER_LABEL_GAP))
            .rounded(px(RADIUS))
            .bg(theme.secondary)
            .text_size(BODY_TEXT)
            .child(div().child(shown))
            .child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(labels::YOU)
                    .children(toggle),
            )
            .into_any_element()
    }

    fn prompt_chip(
        &self,
        ix: usize,
        row: usize,
        key: SharedString,
        chars: usize,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        h_flex()
            .justify_end()
            .child(
                h_flex()
                    .id(SharedString::from(format!("user-prompt-{ix}")))
                    .gap_1p5()
                    .items_center()
                    .px_2p5()
                    .py_1()
                    .rounded(px(RADIUS))
                    .bg(theme.secondary)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .cursor_pointer()
                    .child(Icon::new(IconName::ChevronRight).xsmall())
                    .child(labels::initial_prompt(chars))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(key.clone(), row, cx))),
            )
            .into_any_element()
    }

    fn notice(&self, text: String, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        h_flex()
            .gap_1p5()
            .items_center()
            .text_xs()
            .italic()
            .text_color(theme.muted_foreground)
            .child(Icon::new(IconName::Square).xsmall())
            .child(text)
            .into_any_element()
    }

    fn error(&self, ix: usize, message: &str, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        if let Some(hint) = login_hint(message) {
            return v_flex()
                .px_3()
                .py_2p5()
                .gap_1p5()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.warning)
                .bg(theme.warning.opacity(0.08))
                .text_sm()
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .font_semibold()
                        .text_color(theme.warning)
                        .child(Icon::new(IconName::Lock).xsmall())
                        .child(labels::LOGIN_TITLE),
                )
                .child(div().child(hint.hint))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .px_1p5()
                                .rounded(theme.radius)
                                .bg(theme.secondary)
                                .font_family(self.chat_style.mono_font_family.clone())
                                .text_xs()
                                .child(hint.command.clone()),
                        )
                        .child(
                            Clipboard::new(SharedString::from(format!("agent-login-copy-{ix}")))
                                .value(SharedString::from(hint.command))
                                .tooltip(labels::COPY_COMMAND)
                                .xsmall(),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(labels::COPY_COMMAND),
                        ),
                )
                .into_any_element();
        }
        h_flex()
            .px_3()
            .py_2p5()
            .gap_1p5()
            .items_start()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.danger.opacity(0.6))
            .bg(theme.danger.opacity(0.08))
            .text_xs()
            .text_color(theme.danger)
            .child(Icon::new(IconName::CircleX).xsmall())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(self.chat_style.mono_font_family.clone())
                    .child(message.to_owned()),
            )
            .into_any_element()
    }
}

fn transcript_row(element: AnyElement) -> AnyElement {
    div()
        .px(px(CONTENT_PADDING_X))
        .pb(px(ITEM_GAP))
        .child(
            div()
                .w_full()
                .max_w(chat_style::transcript_width(TRANSCRIPT_MAX_WIDTH))
                .mx_auto()
                .child(element),
        )
        .into_any_element()
}

fn agent_message(ix: usize, text: &str, streaming: bool, style: &ChatStyle) -> AnyElement {
    let text = hide_output_blocks(text);
    let body = if streaming {
        format!("{text}{CURSOR}")
    } else {
        text
    };
    div()
        .text_size(BODY_TEXT)
        .child(chat_style::markdown(
            SharedString::from(format!("agent-msg-{ix}")),
            &body,
            style,
        ))
        .into_any_element()
}

fn status_line(text: SharedString, color: gpui_kit::Hsla) -> AnyElement {
    div()
        .text_xs()
        .text_color(color)
        .child(text)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use argon_agents::{Attachment, ToolStatus};

    use super::*;
    use crate::agents::transcript::{PermissionItem, PermissionState, ThoughtItem, ToolItem};

    fn tool(n: usize) -> Item {
        Item::Tool(ToolItem {
            id: format!("tool-{n}"),
            title: String::new(),
            kind: "read".into(),
            status: ToolStatus::Completed,
            output: None,
            started: None,
            finished: None,
            subagent: None,
            stopped: false,
        })
    }

    fn subagent(n: usize) -> Item {
        let Item::Tool(mut tool) = tool(n) else {
            unreachable!()
        };
        tool.kind = SUBAGENT_KIND.into();
        Item::Tool(tool)
    }

    fn thought() -> Item {
        Item::Thought(ThoughtItem {
            text: String::new(),
            started: None,
            finished: None,
        })
    }

    fn permission(id: &str) -> Item {
        Item::Permission(PermissionItem {
            request_id: id.into(),
            title: String::new(),
            kind: String::new(),
            options: Vec::new(),
            state: PermissionState::Pending,
        })
    }

    #[test]
    fn a_review_comment_is_its_own_row() {
        let items = [
            Item::Agent("ok".into()),
            Item::ReviewComment {
                verdict: None,
                body: "b".into(),
            },
            tool(0),
        ];
        assert!(!is_activity(&items[1]));
        assert_eq!(group_rows(&items), vec![0..1, 1..2, 2..3]);
    }

    #[test]
    fn no_items_make_no_rows() {
        assert!(group_rows(&[]).is_empty());
    }

    #[test]
    fn consecutive_tools_share_a_row() {
        let items = [
            Item::User("hi".into()),
            tool(0),
            tool(1),
            Item::Agent("done".into()),
            tool(2),
        ];
        assert_eq!(group_rows(&items), vec![0..1, 1..3, 3..4, 4..5]);
    }

    #[test]
    fn only_tools_are_grouped() {
        let items = [permission("a"), permission("b")];
        assert_eq!(group_rows(&items), vec![0..1, 1..2]);
    }

    #[test]
    fn thoughts_and_tools_share_a_row() {
        let items = [
            Item::User("hi".into()),
            thought(),
            tool(0),
            thought(),
            tool(1),
            Item::Agent("done".into()),
            thought(),
        ];
        assert_eq!(group_rows(&items), vec![0..1, 1..5, 5..6, 6..7]);
    }

    #[test]
    fn each_subagent_is_its_own_row() {
        let items = [
            Item::User("go".into()),
            tool(0),
            subagent(1),
            subagent(2),
            tool(3),
            thought(),
        ];
        assert!(!is_activity(&items[2]));
        assert_eq!(group_rows(&items), vec![0..1, 1..2, 2..3, 3..4, 4..6]);
    }

    #[test]
    fn user_images_are_their_own_row_between_the_message_and_the_activity() {
        let images = Item::UserImages(vec![Attachment {
            path: "1-a.png".into(),
            media_type: "image/png".into(),
        }]);
        let items = [
            Item::User("veja".into()),
            images.clone(),
            tool(0),
            thought(),
            images,
            tool(1),
        ];
        assert!(!is_activity(&items[1]));
        assert_eq!(group_rows(&items), vec![0..1, 1..2, 2..4, 4..5, 5..6]);
    }

    #[test]
    fn an_image_only_message_has_no_row_of_its_own() {
        let images = Item::UserImages(vec![Attachment {
            path: "1-a.png".into(),
            media_type: "image/png".into(),
        }]);
        let items = [
            Item::Agent("ok".into()),
            Item::User(String::new()),
            images,
            tool(0),
        ];
        assert_eq!(group_rows(&items), vec![0..1, 2..3, 3..4]);
    }

    #[test]
    fn activity_never_merges_across_a_hidden_message() {
        let items = [tool(0), Item::User(String::new()), tool(1)];
        assert_eq!(group_rows(&items), vec![0..1, 2..3]);
    }

    #[test]
    fn activity_runs_are_not_capped() {
        let items: Vec<Item> = (0..60).map(tool).collect();
        assert_eq!(group_rows(&items), vec![0..60]);
    }

    #[test]
    fn appending_items_only_touches_the_last_row() {
        let mut items: Vec<Item> = vec![Item::User("go".into())];
        items.extend((0..27).map(tool));
        items.push(thought());
        items.push(Item::Agent("ok".into()));
        items.push(permission("p"));
        items.extend((27..30).map(tool));
        let all = group_rows(&items);
        for len in 0..items.len() {
            let rows = group_rows(&items[..len]);
            let settled = &rows[..rows.len().saturating_sub(1)];
            assert_eq!(settled, &all[..settled.len()], "prefix of {len} items");
            assert!(rows.len() <= group_rows(&items[..len + 1]).len());
        }
    }
}
