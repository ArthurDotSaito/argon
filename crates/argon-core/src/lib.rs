mod arch;
mod comment_output;
mod config;
mod diff;
mod fence;
mod findings;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod fixtures;
mod follow_up;
mod mention;
mod model;
mod paths;
mod plan_output;
mod pr_refs;
mod prompt;
mod reason;
mod redact;
mod related;
mod review;
mod summary_output;
mod time;
mod views;

pub use arch::{
    ArchEdge, ArchGraph, ArchNode, Lane, MAX_ARCH_EDGES, MAX_ARCH_NODES, NodeKind, Via,
    is_repo_full_name, parse_arch, parse_touched,
};
pub use comment_output::{ReviewComment, parse_review_comment};
pub use config::{
    AgentCfg, AgentKind, AppearanceCfg, CHAT_ZOOM_DEFAULT, CHAT_ZOOM_MAX, CHAT_ZOOM_MIN,
    CHAT_ZOOM_STEP, ChatCfg, ChatDockSide, ChatLayout, ChatLineHeight, ChatSendKey, ChatSide,
    Config, ConfigError, Density, MAX_CONSUMER_REPOS, MAX_JOINT_PRS, MAX_RELATED_REPOS,
    NotificationsCfg, OrgsCfg, PanelState, PermissionMode, ReviewCfg, SyncCfg, ThemeChoice,
    repo_key,
};
pub use diff::{DiffError, DiffLine, Hunk, LineKind, SplitRow, anchor, parse_patch, split_rows};
pub use findings::{
    Finding, FindingsError, FindingsParse, ReviewMember, Severity, filter_findings, parse_findings,
};
pub use follow_up::{
    AuthorRemark, ReviewHistory, SubmittedReview, follow_up, is_follow_up_candidate,
};
pub use mention::{is_mention_candidate, mentions_login};
pub use model::{
    ChecksState, DEFAULT_HOST, FollowUp, Involvement, Issue, IssueLabel, IssueRef, IssueState,
    IssueStateReason, LatestReview, LinkedPr, Mergeable, PrId, PrKey, PrState, PullRequest,
    RepoKey, ReviewDecision, ReviewState, SessionKind, Side, SubIssues, SubjectKind, Verdict,
    VerdictKind,
};
pub use paths::Paths;
pub use plan_output::parse_plan;
pub use pr_refs::{PrRef, body_pr_refs};
pub use prompt::{
    InvalidTemplate, MemberContext, PROFILE_END, PROFILE_SLOT, PlanComment, PlanContext,
    ProfileParts, PromptContext, PromptError, PromptTemplate, RelatedRepo, RenderedPrompt,
    SummaryContext, TemplateKind, TemplateSet, base_body, base_parts, detached_body,
    ensure_default_templates, load_templates, profile_parts, render_plan_prompt, render_prompt,
    render_summary_prompt, resolve_template, scan_templates,
};
pub use reason::{Reason, issue_reason, reason};
pub use redact::{redact_line, redact_text};
pub use related::{
    LocalFolderError, RelatedEntry, checked_local_folder, local_folder_name, related_entries,
    same_local_folder, user_home,
};
pub use review::{
    DraftComment, DraftReview, DraftSource, DraftThreadInput, ReviewError, ReviewEvent,
    ReviewSubmission, build_submission, single_comment_submission,
};
pub use summary_output::{SummaryOutput, parse_summary};
pub use time::{DateBucket, date_bucket};
pub use views::{ViewSet, classify, classify_issue, is_ready};
