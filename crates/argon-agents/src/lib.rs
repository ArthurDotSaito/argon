mod claude;
mod codex;
pub mod defaults;
mod http;
mod jsonrpc;
mod opencode;
pub mod process;
mod registry;
pub mod session;
mod usage;
mod util;
mod worktree;

pub use defaults::{ModelSelection, Transport};
pub use registry::{
    AgentSpec, Detection, ModelInfo, ModelsCache, Support, agent_spec, agent_spec_for, detect_all,
    effective_transport, list_models, listing_spec, lists_models, outdated_version,
    override_applies_to, spec_fingerprint, spec_lists_models, support_for, warm_up_agents,
};
pub use session::{
    AgentEvent, AgentSessionHandle, Attachment, IMAGES_UNSUPPORTED, MAX_ATTACHMENT_BYTES,
    MAX_ATTACHMENTS, PendingPermission, PermissionOption, SUBAGENT_KIND, SavedFinding,
    SessionContext, SessionError, SessionHandle, SessionOptions, SessionWriter, Snapshot,
    ToolStatus, image_media_type, new_session_id, resume_session, start_session,
    start_session_with, supports_images,
};
pub use usage::{AccountUsage, UsageSeverity, UsageWindow, account_usage};
pub use worktree::{
    BaseRef, FoundWorktree, PreparedWorktree, Snapshot as RepoSnapshot, SnapshotRefs,
    WorktreeError, WorktreeManager, is_snapshot_path, orphan_worktrees, stale_snapshots,
};
