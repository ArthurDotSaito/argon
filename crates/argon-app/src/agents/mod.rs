mod activity;
mod agent_bar;
mod agents_view;
mod attachments;
mod badges;
mod card_status;
mod catalog;
pub(crate) mod chat_layout;
mod chat_pill;
pub(crate) mod chat_style;
mod choice;
mod composer;
mod context;
mod detection;
mod diff_lines;
mod finding_card;
pub(crate) mod finding_set;
mod grouping;
mod labels;
mod launcher;
mod launches;
mod lifecycle;
mod message_text;
mod model_listing;
mod panel_labels;
mod permission_card;
mod plan_card;
mod recovery;
mod resume;
mod safe_markdown;
pub(crate) mod session_actions;
mod session_tab;
mod sessions;
mod sessions_list;
mod sink;
mod start_dialog;
mod subject_agent;
mod summary_card;
mod thread_model;
mod thread_view;
mod tool_title;
mod transcript;
mod usage_cache;
mod usage_format;
mod usage_refresh;
mod usage_view;
pub mod warmup;

pub use agents_view::AgentsView;
pub(crate) use card_status::CardStatus;
pub use card_status::SessionFilter;
pub use catalog::SessionCatalog;
pub use chat_pill::ChatPillView;
pub(crate) use choice::{Choice, permission_choices};
pub(crate) use context::{ContextOptions, Gathered, ReviewPaths, gather, prompt_context};
pub(crate) use detection::{AgentOption, CardState, card_state};
pub use labels::{
    AGENT_PLAN, BUTTON_TOOLTIP, CLOSED_TOOLTIP, ISSUE_CLOSED, PLAN_BUTTON_TOOLTIP, PR_CLOSED,
    SUMMARIZE, SUMMARIZE_TOOLTIP,
};
pub(crate) use labels::{FULL_ACCESS_RISK, MONTHS, permission_mode_hint};
pub(crate) use model_listing::Trigger;
pub use panel_labels::filter_label as session_filter_label;
pub use panel_labels::status_bar as activity_label;
pub(crate) use safe_markdown::agent_markdown;
pub use session_tab::{SessionTab, session_tab_title};
pub use sessions::{Activity, AgentSessions, AgentsEvent};
pub(crate) use sessions_list::SessionCard;
pub use start_dialog::{
    PlanTarget, RelatedSource, ReviewTarget, SummaryTarget, Target, open as open_start_dialog,
};
pub use subject_agent::{
    ISSUE_KINDS, PR_KINDS, SubjectAgent, SubjectAgentEvent, empty_state as agent_empty_state,
};
pub(crate) use usage_cache::{UsageState, needs_consent, plan_usage_consent};
pub(crate) use usage_format::{Tone, UsageDetail, UsageLine, WindowRow, card_line, detail};
pub(crate) use usage_view::{open_usage_url, tone_color};
