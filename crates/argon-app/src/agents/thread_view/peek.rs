use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use argon_core::{DiffLine, Hunk, LineKind, PrKey, Side};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement as _,
    ListHorizontalSizingBehavior, ParentElement as _, ScrollStrategy, SharedString, Stateful,
    Styled as _, div, px, relative, uniform_list,
};

use super::ThreadView;
use crate::agents::panel_labels as labels;
use crate::agents::thread_model::{DiffSource, DiffState, FileDiff, PrFiles};
use crate::workspace::Workspace;

const PEEK_WIDTH: f32 = 640.;
const HEADER_HEIGHT: f32 = 36.;
const GUTTER_WIDTH: f32 = 40.;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Peek {
    pub path: String,
    pub line: Option<u32>,
    pub side: Side,
    pub source: DiffSource,
    pub pr: PrKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PeekRow {
    Header(SharedString),
    Line {
        kind: LineKind,
        old_no: Option<u32>,
        new_no: Option<u32>,
        text: SharedString,
        target: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DiffRows {
    pub rows: Vec<PeekRow>,
    pub target: Option<usize>,
    pub widest: usize,
}

pub(super) struct PeekRows {
    peek: Peek,
    files: Arc<PrFiles>,
    rows: Rc<Vec<PeekRow>>,
    widest: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PeekBody {
    Loading,
    Failed,
    Note(&'static str),
    Rows,
}

pub(super) fn pr_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    let mut rest = path.as_str();
    while let Some(stripped) = rest.strip_prefix("./") {
        rest = stripped;
    }
    rest.to_owned()
}

fn hunk_contains(hunk: &Hunk, line: u32, side: Side) -> bool {
    hunk.lines.iter().any(|diff_line| match side {
        Side::Right => diff_line.new_no == Some(line),
        Side::Left => diff_line.old_no == Some(line),
    })
}

pub(super) fn select_hunks(hunks: &[Hunk], line: Option<u32>, side: Side) -> &[Hunk] {
    let Some(line) = line else {
        return hunks;
    };
    hunks
        .iter()
        .position(|hunk| hunk_contains(hunk, line, side))
        .map_or(hunks, |ix| &hunks[ix..=ix])
}

fn is_target(diff_line: &DiffLine, line: Option<u32>, side: Side) -> bool {
    let Some(line) = line else {
        return false;
    };
    match side {
        Side::Right => diff_line.new_no == Some(line),
        Side::Left => diff_line.old_no == Some(line) && diff_line.kind != LineKind::Added,
    }
}

fn hunk_header(hunk: &Hunk) -> String {
    format!(
        "@@ -{},{} +{},{} @@ {}",
        hunk.old_start, hunk.old_len, hunk.new_start, hunk.new_len, hunk.header
    )
    .trim_end()
    .to_owned()
}

fn line_text(line: &DiffLine) -> String {
    let prefix = match line.kind {
        LineKind::Added => '+',
        LineKind::Removed => '-',
        LineKind::Context => ' ',
    };
    format!("{prefix}{}", line.text.replace('\t', "    "))
}

pub(super) fn diff_rows(hunks: &[Hunk], line: Option<u32>, side: Side) -> DiffRows {
    let mut rows = Vec::new();
    let mut target = None;
    let mut widest = (0, 0);
    let mut push = |rows: &mut Vec<PeekRow>, row: PeekRow, width: usize| {
        if width > widest.1 {
            widest = (rows.len(), width);
        }
        rows.push(row);
    };
    for hunk in select_hunks(hunks, line, side) {
        let header = hunk_header(hunk);
        let width = header.chars().count();
        push(&mut rows, PeekRow::Header(header.into()), width);
        for diff_line in &hunk.lines {
            let hit = is_target(diff_line, line, side);
            if hit && target.is_none() {
                target = Some(rows.len());
            }
            let text = line_text(diff_line);
            let width = text.chars().count();
            push(
                &mut rows,
                PeekRow::Line {
                    kind: diff_line.kind,
                    old_no: diff_line.old_no,
                    new_no: diff_line.new_no,
                    text: text.into(),
                    target: hit,
                },
                width,
            );
        }
    }
    DiffRows {
        rows,
        target,
        widest: widest.0,
    }
}

fn loaded_files(state: Option<&DiffState>, resolving: bool) -> Result<&Arc<PrFiles>, PeekBody> {
    match state {
        Some(DiffState::Loaded(files)) => Ok(files),
        Some(DiffState::Loading) => Err(PeekBody::Loading),
        Some(DiffState::Failed) => Err(PeekBody::Failed),
        None if resolving => Err(PeekBody::Loading),
        None => Err(PeekBody::Note(labels::PEEK_UNAVAILABLE)),
    }
}

impl ThreadView {
    pub(super) fn toggle_peek(&mut self, peek: Peek, cx: &mut Context<Self>) {
        self.peek_rows = None;
        if self.peek.as_ref() == Some(&peek) {
            self.peek = None;
        } else {
            let source = peek.source.clone();
            self.peek = Some(peek);
            self.model
                .update(cx, |model, cx| model.request_diff(&source, cx));
        }
        cx.notify();
    }

    pub(super) fn close_peek(&mut self, cx: &mut Context<Self>) -> bool {
        self.peek_rows = None;
        if self.peek.take().is_none() {
            return false;
        }
        cx.notify();
        true
    }

    fn sync_peek_rows(&mut self, peek: &Peek, cx: &App) -> PeekBody {
        let model = self.model.read(cx);
        let resolving = matches!(peek.source, DiffSource::Member(_)) && !model.members_loaded();
        let files = match loaded_files(model.diff_state(&peek.source), resolving) {
            Ok(files) => files.clone(),
            Err(body) => return body,
        };
        let fresh = self
            .peek_rows
            .as_ref()
            .is_some_and(|rows| rows.peek == *peek && Arc::ptr_eq(&rows.files, &files));
        if fresh {
            return PeekBody::Rows;
        }
        self.peek_rows = None;
        let hunks = match files.file(&pr_path(&peek.path)) {
            FileDiff::Missing => return PeekBody::Note(labels::PEEK_NOT_IN_DIFF),
            FileDiff::NoText => return PeekBody::Note(labels::PEEK_NO_TEXT),
            FileDiff::Hunks(hunks) => hunks,
        };
        let built = diff_rows(hunks, peek.line, peek.side);
        if let Some(target) = built.target {
            self.peek_scroll
                .scroll_to_item(target, ScrollStrategy::Center);
        } else {
            self.peek_scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        self.peek_rows = Some(PeekRows {
            peek: peek.clone(),
            files: files.clone(),
            rows: Rc::new(built.rows),
            widest: built.widest,
        });
        PeekBody::Rows
    }

    pub(super) fn peek_overlay(&mut self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let peek = self.peek.clone()?;
        let body = self.sync_peek_rows(&peek, cx);
        let theme = cx.theme();
        let (border, background, muted) = (theme.border, theme.background, theme.muted_foreground);
        let mono = self.chat_style.mono_font_family.clone();
        let target = peek.clone();
        let open = Button::new("agent-peek-open-in-pr")
            .icon(Icon::new(IconName::ExternalLink))
            .label(labels::PEEK_OPEN_IN_PR)
            .xsmall()
            .ghost()
            .on_click(cx.listener(move |this, _, window, cx| {
                reveal(&target, window, cx);
                this.close_peek(cx);
            }));
        let close = Button::new("agent-peek-close")
            .icon(Icon::new(IconName::X))
            .xsmall()
            .ghost()
            .tooltip(labels::PEEK_CLOSE)
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_peek(cx);
            }));
        let header = h_flex()
            .flex_none()
            .h(px(HEADER_HEIGHT))
            .px_3()
            .gap_2()
            .items_center()
            .border_b_1()
            .border_color(border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_family(mono.clone())
                    .text_color(muted)
                    .child(labels::peek_location(&peek.path, peek.line)),
            )
            .child(open)
            .child(close);
        let body = self.peek_body(body, &peek, mono, cx);
        Some(
            v_flex()
                .id("agent-peek")
                .occlude()
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .w(px(PEEK_WIDTH))
                .max_w(relative(1.))
                .border_l_1()
                .border_color(border)
                .bg(background)
                .shadow_lg()
                .child(header)
                .child(div().relative().flex_1().min_h_0().child(body)),
        )
    }

    fn peek_body(
        &self,
        body: PeekBody,
        peek: &Peek,
        mono: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let note = |text: &'static str| {
            div()
                .p_3()
                .text_xs()
                .text_color(muted)
                .child(text)
                .into_any_element()
        };
        match body {
            PeekBody::Loading => note(labels::PEEK_LOADING),
            PeekBody::Note(text) => note(text),
            PeekBody::Failed => {
                let source = peek.source.clone();
                v_flex()
                    .p_3()
                    .gap_2()
                    .items_start()
                    .text_xs()
                    .text_color(muted)
                    .child(labels::PEEK_FAILED)
                    .child(
                        Button::new("agent-peek-retry")
                            .label(labels::PEEK_RETRY)
                            .xsmall()
                            .outline()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.peek_rows = None;
                                this.model
                                    .update(cx, |model, cx| model.retry_diff(&source, cx));
                            })),
                    )
                    .into_any_element()
            }
            PeekBody::Rows => {
                let (count, widest) = self
                    .peek_rows
                    .as_ref()
                    .map_or((0, 0), |rows| (rows.rows.len(), rows.widest));
                div()
                    .size_full()
                    .font_family(mono)
                    .text_xs()
                    .child(
                        uniform_list(
                            "agent-peek-rows",
                            count,
                            cx.processor(|this, range: Range<usize>, _, cx| {
                                this.peek_row_elements(range, cx)
                            }),
                        )
                        .with_horizontal_sizing_behavior(
                            ListHorizontalSizingBehavior::Unconstrained,
                        )
                        .with_width_from_item(Some(widest))
                        .track_scroll(&self.peek_scroll)
                        .size_full()
                        .py_2(),
                    )
                    .vertical_scrollbar(&self.peek_scroll)
                    .horizontal_scrollbar(&self.peek_scroll)
                    .into_any_element()
            }
        }
    }

    fn peek_row_elements(&self, range: Range<usize>, cx: &App) -> Vec<Div> {
        let Some(rows) = self.peek_rows.as_ref() else {
            return Vec::new();
        };
        let rows = rows.rows.clone();
        range
            .filter_map(|ix| rows.get(ix))
            .map(|row| row_view(row, cx))
            .collect()
    }
}

fn row_view(row: &PeekRow, cx: &App) -> Div {
    let theme = cx.theme();
    match row {
        PeekRow::Header(header) => div()
            .px_3()
            .bg(theme.muted)
            .text_color(theme.muted_foreground)
            .whitespace_nowrap()
            .child(header.clone()),
        PeekRow::Line {
            kind,
            old_no,
            new_no,
            text,
            target,
        } => {
            let (color, bg) = match kind {
                LineKind::Added => (theme.success, Some(theme.success.opacity(0.1))),
                LineKind::Removed => (theme.danger, Some(theme.danger.opacity(0.1))),
                LineKind::Context => (theme.foreground, None),
            };
            let bg = if *target {
                Some(theme.warning.opacity(0.22))
            } else {
                bg
            };
            let number = |value: Option<u32>| {
                div()
                    .flex_none()
                    .w(px(GUTTER_WIDTH))
                    .pr_2()
                    .text_right()
                    .text_color(theme.muted_foreground)
                    .child(value.map_or_else(String::new, |value| value.to_string()))
            };
            let row = h_flex()
                .child(number(*old_no))
                .child(number(*new_no))
                .child(
                    div()
                        .flex_none()
                        .pr_3()
                        .whitespace_nowrap()
                        .text_color(color)
                        .child(text.clone()),
                );
            match bg {
                Some(bg) => row.bg(bg),
                None => row,
            }
        }
    }
}

fn reveal(peek: &Peek, window: &mut gpui_kit::Window, cx: &mut App) {
    let Some(workspace) = Workspace::global(cx) else {
        return;
    };
    _ = workspace.update(cx, |workspace, cx| {
        workspace.reveal_in_diff(
            peek.pr.clone(),
            &pr_path(&peek.path),
            peek.line.unwrap_or(1),
            peek.side,
            window,
            cx,
        )
    });
}

#[cfg(test)]
mod tests {
    use argon_core::parse_patch;

    use super::*;

    fn hunks() -> Vec<Hunk> {
        parse_patch("@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n@@ -20,2 +20,3 @@ fn x() {\n d\n+e\n f\n")
            .unwrap()
    }

    #[test]
    fn a_diff_never_requested_reads_as_unavailable() {
        assert_eq!(
            loaded_files(None, false),
            Err(PeekBody::Note(labels::PEEK_UNAVAILABLE))
        );
    }

    #[test]
    fn a_diff_still_resolving_its_source_reads_as_loading() {
        assert_eq!(loaded_files(None, true), Err(PeekBody::Loading));
    }

    #[test]
    fn started_loads_follow_their_state() {
        assert_eq!(
            loaded_files(Some(&DiffState::Loading), false),
            Err(PeekBody::Loading)
        );
        assert_eq!(
            loaded_files(Some(&DiffState::Failed), false),
            Err(PeekBody::Failed)
        );
        let files = Arc::new(PrFiles::default());
        let state = DiffState::Loaded(files.clone());
        assert!(loaded_files(Some(&state), false).is_ok_and(|loaded| Arc::ptr_eq(loaded, &files)));
    }

    #[test]
    fn a_line_selects_only_the_hunk_that_contains_it() {
        let hunks = hunks();
        let picked = select_hunks(&hunks, Some(21), Side::Right);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].new_start, 20);
        let picked = select_hunks(&hunks, Some(2), Side::Left);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].old_start, 1);
    }

    #[test]
    fn a_line_outside_every_hunk_falls_back_to_all_of_them() {
        let hunks = hunks();
        assert_eq!(select_hunks(&hunks, Some(99), Side::Right).len(), 2);
        assert_eq!(select_hunks(&hunks, Some(22), Side::Left).len(), 2);
    }

    #[test]
    fn a_file_row_shows_every_hunk() {
        let hunks = hunks();
        assert_eq!(select_hunks(&hunks, None, Side::Right).len(), 2);
        assert!(select_hunks(&[], Some(1), Side::Right).is_empty());
    }

    #[test]
    fn the_target_line_is_matched_on_its_side() {
        let hunks = hunks();
        let removed = &hunks[0].lines[1];
        let added = &hunks[0].lines[2];
        assert!(is_target(removed, Some(2), Side::Left));
        assert!(!is_target(added, Some(2), Side::Left));
        assert!(is_target(added, Some(2), Side::Right));
        assert!(!is_target(added, None, Side::Right));
    }

    #[test]
    fn rows_flatten_the_chosen_hunk_and_point_at_the_target() {
        let hunks = hunks();
        let built = diff_rows(&hunks, Some(21), Side::Right);
        assert_eq!(built.rows.len(), 4);
        assert_eq!(
            built.rows[0],
            PeekRow::Header("@@ -20,2 +20,3 @@ fn x() {".into())
        );
        assert_eq!(built.target, Some(2));
        assert_eq!(
            built.rows[2],
            PeekRow::Line {
                kind: LineKind::Added,
                old_no: None,
                new_no: Some(21),
                text: "+e".into(),
                target: true,
            }
        );
        assert_eq!(built.widest, 0);
    }

    #[test]
    fn rows_for_a_file_cover_every_hunk_without_a_target() {
        let hunks = parse_patch("@@ -1,1 +1,1 @@\n-a\n+\tlonger line\n").unwrap();
        let built = diff_rows(&hunks, None, Side::Right);
        assert_eq!(built.rows.len(), 3);
        assert_eq!(built.target, None);
        assert_eq!(built.widest, 2);
        let built = diff_rows(&hunks, Some(1), Side::Right);
        assert_eq!(built.target, Some(2));
        let long =
            parse_patch("@@ -1,1 +1,1 @@\n-a\n+a very very long replacement line\n").unwrap();
        assert_eq!(diff_rows(&long, None, Side::Right).widest, 2);
        assert!(diff_rows(&[], Some(1), Side::Right).rows.is_empty());
    }

    #[test]
    fn paths_are_compared_the_way_the_pr_writes_them() {
        assert_eq!(pr_path("src\\a\\b.rs"), "src/a/b.rs");
        assert_eq!(pr_path("./src/a.rs"), "src/a.rs");
        assert_eq!(pr_path("src/a.rs"), "src/a.rs");
        assert_eq!(pr_path("/abs/x.rs"), "/abs/x.rs");
    }
}
