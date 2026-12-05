use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::Path;

use argon_agents::ToolStatus;
use argon_core::{PrKey, PrRef, SessionKind, Severity, Side};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div,
};

use super::ThreadView;
use super::peek::{Peek, pr_path};
use crate::agents::badges::severity_pill;
use crate::agents::finding_set::{DraftDestination, FindingSet, resolve_destination};
use crate::agents::panel_labels as labels;
use crate::agents::thread_model::DiffSource;
use crate::agents::tool_title::display_title;
use crate::agents::transcript::{Item, ToolItem};
use crate::inbox::InboxModel;
use crate::issue::{IssueStatus, status_style};
use crate::ui::properties;
use crate::workspace::{Workspace, subject_item};

const READ_KIND: &str = "read";
const FILE_READ_TOOLS: [&str; 2] = ["read", "notebookread"];
pub(super) const MAX_FILES: usize = 30;
const TITLE_LINES: usize = 3;
const FINDING_LINES: usize = 2;
const TAIL_ITEMS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FindingRow {
    pub id: i64,
    pub severity: Severity,
    pub title: String,
    pub file: String,
    pub line: u32,
    pub side: Side,
    pub target: Option<PrRef>,
}

pub(super) fn finding_rows(findings: &FindingSet) -> Vec<FindingRow> {
    findings
        .entries()
        .map(|(id, entry)| FindingRow {
            id,
            severity: entry.finding.severity,
            title: entry.finding.title.trim().to_owned(),
            file: entry.finding.file.clone(),
            line: entry.finding.line,
            side: entry.finding.side,
            target: entry.finding.target.clone(),
        })
        .collect()
}

pub(super) fn files_read(
    items: &[Item],
    worktree: Option<&Path>,
    case_insensitive: bool,
) -> Vec<String> {
    let mut seen = HashSet::new();
    items
        .iter()
        .filter_map(|item| match item {
            Item::Tool(tool) => read_path(tool, worktree, case_insensitive),
            _ => None,
        })
        .filter(|path| seen.insert(path.clone()))
        .collect()
}

fn read_path(tool: &ToolItem, worktree: Option<&Path>, case_insensitive: bool) -> Option<String> {
    if tool.kind != READ_KIND || tool.status == ToolStatus::Failed {
        return None;
    }
    let title = display_title(&tool.title, worktree, case_insensitive);
    let (name, path) = title.split_once(' ')?;
    if !FILE_READ_TOOLS.contains(&name.to_ascii_lowercase().as_str()) {
        return None;
    }
    let path = path.trim();
    (!path.is_empty() && path != ".").then(|| path.to_owned())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScanKey {
    items: usize,
    tail: u64,
}

fn scan_key(items: &[Item]) -> ScanKey {
    let mut hasher = DefaultHasher::new();
    for item in items.iter().rev().take(TAIL_ITEMS) {
        if let Item::Tool(tool) = item {
            (tool.title.len(), tool.status as u8).hash(&mut hasher);
        }
    }
    ScanKey {
        items: items.len(),
        tail: hasher.finish(),
    }
}

#[derive(Debug, Default)]
pub(super) struct FilesRead {
    key: Option<ScanKey>,
    files: Vec<String>,
}

impl FilesRead {
    pub(super) fn refresh(
        &mut self,
        items: &[Item],
        worktree: Option<&Path>,
        case_insensitive: bool,
    ) -> bool {
        let key = scan_key(items);
        if self.key == Some(key) {
            return false;
        }
        self.key = Some(key);
        self.files = files_read(items, worktree, case_insensitive);
        true
    }

    pub(super) fn files(&self) -> &[String] {
        &self.files
    }
}

pub(super) fn capped(files: &[String], max: usize) -> (&[String], usize) {
    let shown = files.len().min(max);
    (&files[..shown], files.len() - shown)
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

struct SubjectState {
    pill: Div,
    counts: Option<String>,
}

fn subject_state(key: &PrKey, kind: SessionKind, cx: &App) -> Option<SubjectState> {
    let inbox = InboxModel::global(cx)?;
    let inbox = inbox.read(cx);
    match kind {
        SessionKind::Review | SessionKind::Summary => {
            let pr = inbox.pr(key)?;
            let style = crate::ui::state_style(pr, cx);
            let files = (pr.changed_files > 0).then_some(pr.changed_files);
            Some(SubjectState {
                pill: crate::pr::state_pill(style.icon, style.color, style.label),
                counts: files.map(labels::subject_counts),
            })
        }
        SessionKind::Plan => {
            let issue = inbox.issue(key)?;
            let status = IssueStatus::of(issue.state, issue.state_reason);
            let (icon, color) = status_style(status, cx);
            Some(SubjectState {
                pill: crate::pr::state_pill(icon, color, status.label()),
                counts: None,
            })
        }
    }
}

impl ThreadView {
    pub(super) fn finding_peek(&self, row: &FindingRow, cx: &App) -> Peek {
        let model = self.model.read(cx);
        let origin = model.origin_ref(cx);
        let destination =
            resolve_destination(row.target.as_ref(), origin.as_ref(), model.members());
        let (source, pr) = match destination {
            DraftDestination::Member { pr, .. } => (DiffSource::Member(pr.clone()), pr),
            DraftDestination::Origin | DraftDestination::Unknown(_) => {
                (DiffSource::Origin, model.info().pr.clone())
            }
        };
        Peek {
            path: row.file.clone(),
            line: Some(row.line),
            side: row.side,
            source,
            pr,
        }
    }

    fn file_peek(&self, path: &str, cx: &App) -> Peek {
        Peek {
            path: pr_path(path),
            line: None,
            side: Side::Right,
            source: DiffSource::Origin,
            pr: self.model.read(cx).info().pr.clone(),
        }
    }

    pub(super) fn context_block(
        &self,
        title: SharedString,
        reference: SharedString,
        cx: &mut Context<Self>,
    ) -> Div {
        let model = self.model.read(cx);
        let info = model.info();
        let kind = info.kind;
        let subject = subject_item(info.pr.clone(), kind);
        let state = subject_state(&info.pr, kind, cx);
        let review = kind == SessionKind::Review;
        let rows = review.then(|| finding_rows(model.findings()));
        let files = self.files_read.files();
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let mono = theme.mono_font_family.clone();
        let open_label = match kind {
            SessionKind::Plan => labels::CONTEXT_OPEN_ISSUE,
            SessionKind::Review | SessionKind::Summary => labels::CONTEXT_OPEN_PR,
        };
        let open = Button::new("agent-context-open-subject")
            .label(open_label)
            .xsmall()
            .outline()
            .on_click(move |_, window, cx| {
                let Some(workspace) = Workspace::global(cx) else {
                    return;
                };
                let subject = subject.clone();
                _ = workspace.update(cx, |workspace, cx| {
                    workspace.open_item(subject, false, window, cx)
                });
            });
        let (pill, counts) = match state {
            Some(state) => (Some(state.pill), state.counts),
            None => (None, None),
        };
        let header = v_flex()
            .gap_1p5()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_family(mono.clone())
                    .text_color(muted)
                    .child(reference),
            )
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .line_clamp(TITLE_LINES)
                    .child(title),
            )
            .when(pill.is_some() || counts.is_some(), |this| {
                this.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .flex_wrap()
                        .children(pill.map(|pill| pill.flex_none()))
                        .children(
                            counts.map(|counts| div().text_xs().text_color(muted).child(counts)),
                        ),
                )
            })
            .child(h_flex().child(open));
        let findings = rows.map(|rows| self.findings_section(rows, cx));
        let files = (!files.is_empty()).then(|| self.files_section(files, review, cx));
        v_flex()
            .gap_3()
            .child(header)
            .children(findings)
            .children(files)
    }

    fn findings_section(&self, rows: Vec<FindingRow>, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = theme.accent;
        let radius = theme.radius;
        let empty = rows.is_empty().then(|| {
            div()
                .text_xs()
                .text_color(muted)
                .child(labels::CONTEXT_FINDINGS_EMPTY)
        });
        let items: Vec<AnyElement> = rows
            .iter()
            .map(|row| {
                let peek = self.finding_peek(row, cx);
                let selected = self.peek.as_ref() == Some(&peek);
                h_flex()
                    .id(SharedString::from(format!(
                        "agent-context-finding-{}",
                        row.id
                    )))
                    .items_start()
                    .gap_1p5()
                    .px_1()
                    .py_0p5()
                    .rounded(radius)
                    .cursor_pointer()
                    .when(selected, |this| this.bg(accent))
                    .hover(move |style| style.bg(accent))
                    .child(severity_pill(row.severity, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .line_clamp(FINDING_LINES)
                            .child(row.title.clone()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_peek(peek.clone(), cx)))
                    .into_any_element()
            })
            .collect();
        section(labels::CONTEXT_FINDINGS, cx)
            .children(empty)
            .children(items)
    }

    fn files_section(&self, files: &[String], clickable: bool, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = theme.accent;
        let radius = theme.radius;
        let (shown, hidden) = capped(files, MAX_FILES);
        let items: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(ix, path)| {
                let tooltip = SharedString::from(path.clone());
                let row = h_flex()
                    .id(("agent-context-file", ix))
                    .items_center()
                    .gap_1p5()
                    .px_1()
                    .py_0p5()
                    .rounded(radius)
                    .min_w_0()
                    .text_xs()
                    .child(Icon::new(IconName::FileText).xsmall().text_color(muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(file_name(path).to_owned()),
                    )
                    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx));
                if !clickable {
                    return row.into_any_element();
                }
                let peek = self.file_peek(path, cx);
                let selected = self.peek.as_ref() == Some(&peek);
                row.cursor_pointer()
                    .when(selected, |this| this.bg(accent))
                    .hover(move |style| style.bg(accent))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_peek(peek.clone(), cx)))
                    .into_any_element()
            })
            .collect();
        let more = (hidden > 0).then(|| {
            div()
                .px_1()
                .text_xs()
                .text_color(muted)
                .child(labels::more_files(hidden))
        });
        section(labels::CONTEXT_FILES_READ, cx)
            .children(items)
            .children(more)
    }
}

fn section(title: &'static str, cx: &App) -> Div {
    properties::group(cx).gap_1().child(
        div()
            .pb_1()
            .text_xs()
            .font_semibold()
            .text_color(cx.theme().muted_foreground)
            .child(title),
    )
}

#[cfg(test)]
mod tests {
    use argon_core::Finding;
    use argon_store::{FindingState, StoredFinding};

    use super::*;

    fn tool(id: &str, kind: &str, title: &str, status: ToolStatus) -> Item {
        Item::Tool(ToolItem {
            id: id.to_owned(),
            title: title.to_owned(),
            kind: kind.to_owned(),
            status,
            output: None,
            started: None,
            finished: None,
            subagent: None,
            stopped: false,
        })
    }

    fn read(id: &str, title: &str) -> Item {
        tool(id, READ_KIND, title, ToolStatus::Completed)
    }

    #[test]
    fn files_read_are_relative_unique_and_in_first_read_order() {
        let items = vec![
            read("1", "Read /wt/src/b.rs"),
            Item::Agent("ok".into()),
            read("2", "Read /wt/src/a.rs"),
            read("3", "Read /wt/src/b.rs"),
            read("4", "read /wt/README.md"),
        ];
        assert_eq!(
            files_read(&items, Some(Path::new("/wt")), false),
            vec!["src/b.rs", "src/a.rs", "README.md"]
        );
    }

    #[test]
    fn files_outside_the_worktree_are_kept_as_given() {
        let items = vec![read("1", "Read /other/x.rs"), read("2", "Read /wt/y.rs")];
        assert_eq!(
            files_read(&items, Some(Path::new("/wt")), false),
            vec!["/other/x.rs", "y.rs"]
        );
        assert_eq!(
            files_read(&items, None, false),
            vec!["/other/x.rs", "/wt/y.rs"]
        );
    }

    #[test]
    fn only_file_reads_count() {
        let items = vec![
            tool("1", "search", "Grep foo", ToolStatus::Completed),
            tool("2", "edit", "Edit /wt/a.rs", ToolStatus::Completed),
            tool("3", "execute", "Bash: cat /wt/a.rs", ToolStatus::Completed),
            tool("4", READ_KIND, "LS /wt/src", ToolStatus::Completed),
            tool("5", READ_KIND, "list /wt/src", ToolStatus::Completed),
            tool("6", READ_KIND, "Read /wt/gone.rs", ToolStatus::Failed),
            tool("7", READ_KIND, "Read", ToolStatus::Completed),
            tool("8", READ_KIND, "Read /wt", ToolStatus::Completed),
            tool(
                "9",
                READ_KIND,
                "NotebookRead /wt/n.ipynb",
                ToolStatus::InProgress,
            ),
        ];
        assert_eq!(
            files_read(&items, Some(Path::new("/wt")), false),
            vec!["n.ipynb"]
        );
    }

    #[test]
    fn worktree_matching_can_ignore_case() {
        let items = vec![
            read("1", r"Read C:\A\WT\src\x.rs"),
            read("2", "READ c:/a/wt/src/x.rs"),
        ];
        assert_eq!(
            files_read(&items, Some(Path::new(r"c:\a\wt")), true),
            vec![r"src\x.rs", "src/x.rs"]
        );
        assert_eq!(
            files_read(&items, Some(Path::new(r"c:\a\wt")), false),
            vec![r"C:\A\WT\src\x.rs", "src/x.rs"]
        );
    }

    #[test]
    fn the_cache_rescans_only_when_the_transcript_changes() {
        let wt = Some(Path::new("/wt"));
        let mut items = vec![tool("1", READ_KIND, "read", ToolStatus::Pending)];
        let mut cache = FilesRead::default();
        assert!(cache.refresh(&items, wt, false));
        assert!(cache.files().is_empty());
        assert!(!cache.refresh(&items, wt, false));
        items[0] = tool("1", READ_KIND, "read /wt/a.rs", ToolStatus::InProgress);
        assert!(cache.refresh(&items, wt, false));
        assert_eq!(cache.files(), ["a.rs"]);
        items.push(Item::Agent("done".into()));
        assert!(cache.refresh(&items, wt, false));
        assert!(!cache.refresh(&items, wt, false));
    }

    #[test]
    fn the_file_list_is_capped_with_a_remainder() {
        let files: Vec<String> = (0..33).map(|ix| format!("f{ix}.rs")).collect();
        let (shown, hidden) = capped(&files, MAX_FILES);
        assert_eq!(shown.len(), 30);
        assert_eq!(shown[29], "f29.rs");
        assert_eq!(hidden, 3);
        let (shown, hidden) = capped(&files[..5], MAX_FILES);
        assert_eq!((shown.len(), hidden), (5, 0));
    }

    #[test]
    fn file_names_come_from_either_separator() {
        assert_eq!(file_name("src/a/b.rs"), "b.rs");
        assert_eq!(file_name("src\\a\\c.rs"), "c.rs");
        assert_eq!(file_name("README.md"), "README.md");
    }

    fn stored(id: i64, severity: Severity, title: &str, target: Option<PrRef>) -> StoredFinding {
        StoredFinding {
            id,
            session_id: "s".to_owned(),
            finding: Finding {
                severity,
                file: format!("src/{id}.rs"),
                line: id as u32,
                side: Side::Right,
                title: title.to_owned(),
                body: String::new(),
                suggestion: None,
                target,
            },
            state: FindingState::New,
            target_pr_id: None,
        }
    }

    #[test]
    fn finding_rows_follow_the_set_order() {
        let mut set = FindingSet::default();
        let api = PrRef::new("org/api", 2);
        set.merge_stored(vec![
            stored(7, Severity::Low, " later ", None),
            stored(3, Severity::High, "first", Some(api.clone())),
        ]);
        let rows = finding_rows(&set);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].id, rows[0].severity), (3, Severity::High));
        assert_eq!(rows[0].target, Some(api));
        assert_eq!((rows[0].file.as_str(), rows[0].line), ("src/3.rs", 3));
        assert_eq!(rows[1].title, "later");
        assert!(finding_rows(&FindingSet::default()).is_empty());
    }
}
