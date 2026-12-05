use std::ops::Range;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _,
};

use super::ThreadView;
use crate::agents::activity::{ActivitySummary, summarize};
use crate::agents::panel_labels as labels;
use crate::agents::transcript::Item;

const ACTIVITY_MIN_ITEMS: usize = 3;
const LIVE_TAIL_TOOLS: usize = 3;

impl ThreadView {
    pub(super) fn activity_row(
        &self,
        row: usize,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let transcript = self.model.read(cx).transcript();
        let total = transcript.items().len();
        let run = transcript.items().get(range.clone()).unwrap_or_default();
        let in_turn = transcript.in_turn();
        let open_ix = in_turn.then(|| total.saturating_sub(1));
        let start = range.start;
        if run.len() < ACTIVITY_MIN_ITEMS {
            let items = run.to_vec();
            return self.run_items(row, start, &items, open_ix, cx);
        }
        let live = in_turn && range.end == total;
        let key: SharedString = format!("activity:{start}").into();
        let expanded = self.is_expanded(&key);
        let summary = self.cached_summary(&range, run);
        let expanded_items = expanded.then(|| run.to_vec());
        let tail_lines = (!expanded && live).then(|| {
            let tail = &run[live_tail_start(run, LIVE_TAIL_TOOLS)..];
            self.tool_lines(tail, cx)
        });
        let body = match (expanded_items, tail_lines) {
            (Some(items), _) => Some(self.run_items(row, start, &items, open_ix, cx)),
            (None, Some(lines)) if !lines.is_empty() => Some(self.tool_table(row, lines, cx)),
            _ => None,
        };
        let theme = cx.theme();
        let chevron = if expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        let label = if live {
            labels::activity_working(summary.actions)
        } else {
            labels::activity_summary(&summary)
        };
        let failed = (!live && summary.failed > 0).then(|| {
            h_flex()
                .text_color(theme.danger)
                .child(labels::activity_failed(summary.failed))
        });
        let spinner = live.then(|| Spinner::new().xsmall().color(theme.muted_foreground));
        let header = h_flex()
            .id(SharedString::from(format!("activity-{start}")))
            .gap_1p5()
            .items_center()
            .text_xs()
            .text_color(theme.muted_foreground)
            .cursor_pointer()
            .child(Icon::new(chevron).xsmall())
            .children(spinner)
            .child(label)
            .children(failed)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(key.clone(), row, cx)));
        v_flex()
            .gap_1p5()
            .child(header)
            .children(body)
            .into_any_element()
    }

    fn cached_summary(&self, range: &Range<usize>, run: &[Item]) -> ActivitySummary {
        self.activity_summaries
            .borrow_mut()
            .entry(range.clone())
            .or_insert_with(|| summarize(run))
            .clone()
    }

    fn run_items(
        &self,
        row: usize,
        start: usize,
        items: &[Item],
        open_ix: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut children: Vec<AnyElement> = Vec::new();
        let mut ix = 0;
        while ix < items.len() {
            match &items[ix] {
                Item::Tool(_) => {
                    let end = items[ix..]
                        .iter()
                        .position(|item| !matches!(item, Item::Tool(_)))
                        .map_or(items.len(), |len| ix + len);
                    let lines = self.tool_lines(&items[ix..end], cx);
                    children.push(self.tool_table(row, lines, cx));
                    ix = end;
                }
                Item::Thought(thought) => {
                    let open = open_ix == Some(start + ix);
                    children.push(self.thought(start + ix, row, thought, open, cx));
                    ix += 1;
                }
                _ => ix += 1,
            }
        }
        v_flex().gap_2().children(children).into_any_element()
    }
}

fn live_tail_start(items: &[Item], tools: usize) -> usize {
    if tools == 0 {
        return items.len();
    }
    items
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, item)| matches!(item, Item::Tool(_)))
        .nth(tools - 1)
        .map_or(0, |(ix, _)| ix)
}

#[cfg(test)]
mod tests {
    use argon_agents::ToolStatus;

    use super::*;
    use crate::agents::transcript::{ThoughtItem, ToolItem};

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

    fn thought() -> Item {
        Item::Thought(ThoughtItem {
            text: String::new(),
            started: None,
            finished: None,
        })
    }

    #[test]
    fn live_tail_starts_at_the_third_last_tool() {
        let items = [tool(0), thought(), tool(1), tool(2), thought(), tool(3)];
        assert_eq!(live_tail_start(&items, 3), 2);
        assert_eq!(live_tail_start(&items, 1), 5);
    }

    #[test]
    fn live_tail_covers_the_whole_run_when_it_has_few_tools() {
        let items = [thought(), tool(0), thought()];
        assert_eq!(live_tail_start(&items, 3), 0);
        assert_eq!(live_tail_start(&[thought()], 3), 0);
    }

    #[test]
    fn live_tail_is_empty_when_no_tool_is_asked_for() {
        let items = [tool(0), tool(1)];
        assert_eq!(live_tail_start(&items, 0), 2);
    }
}
