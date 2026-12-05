use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

use crate::TemplateKind;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("failed to access config file {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("invalid config file {path}: {source}")]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("failed to serialize config: {0}")]
    Serialize(#[from] toml::ser::Error),
}

static SAVE_SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub type Result<T> = std::result::Result<T, ConfigError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AgentKind {
    #[serde(rename = "claude-code")]
    ClaudeCode,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "opencode")]
    OpenCode,
    #[serde(rename = "command-code")]
    CommandCode,
    #[serde(rename = "antigravity")]
    Antigravity,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionMode {
    #[default]
    Supervised,
    AcceptEdits,
    FullAccess,
}

impl PermissionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Supervised => "supervised",
            Self::AcceptEdits => "accept-edits",
            Self::FullAccess => "full-access",
        }
    }

    pub fn parse(value: &str) -> Option<PermissionMode> {
        match value {
            "supervised" => Some(Self::Supervised),
            "accept-edits" => Some(Self::AcceptEdits),
            "full-access" => Some(Self::FullAccess),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeChoice {
    #[default]
    OneDark,
    OneLight,
    System,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Density {
    #[default]
    Compact,
    Comfortable,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PanelState {
    #[default]
    Open,
    Collapsed,
}

impl PanelState {
    pub fn toggled(self) -> Self {
        match self {
            Self::Open => Self::Collapsed,
            Self::Collapsed => Self::Open,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncCfg {
    pub interval_secs: u64,
    pub closed_window_days: i64,
}

impl Default for SyncCfg {
    fn default() -> Self {
        Self {
            interval_secs: 120,
            closed_window_days: 7,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OrgsCfg {
    pub tracked: Vec<String>,
    pub initialized: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentCfg {
    pub command: Option<PathBuf>,
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub override_transport: Option<String>,
    pub env: BTreeMap<String, String>,
    pub default_model: Option<String>,
    #[serde(
        deserialize_with = "lenient_enum",
        skip_serializing_if = "Option::is_none"
    )]
    pub permission_mode: Option<PermissionMode>,
    #[serde(skip_serializing_if = "is_false")]
    pub full_access: bool,
    #[serde(default)]
    pub use_acp: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub read_plan_usage: bool,
}

impl AgentCfg {
    pub fn permission_mode(&self) -> PermissionMode {
        match self.permission_mode {
            Some(mode) => mode,
            None if self.full_access => PermissionMode::FullAccess,
            None => PermissionMode::Supervised,
        }
    }

    pub fn with_permission_mode(mut self, mode: PermissionMode) -> AgentCfg {
        self.permission_mode = Some(mode);
        self.full_access = false;
        self
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewCfg {
    pub default_template: String,
    pub default_plan_template: String,
    pub default_summary_template: String,
    pub max_diff_chars: usize,
    pub use_worktree: bool,
    pub include_previous_reviews: bool,
    pub include_ci_failures: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub repo_templates: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub repo_related: BTreeMap<String, Vec<String>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub repo_consumers: BTreeMap<String, Vec<String>>,
}

pub const MAX_RELATED_REPOS: usize = 8;
pub const MAX_CONSUMER_REPOS: usize = 64;
pub const MAX_JOINT_PRS: usize = 5;

impl Default for ReviewCfg {
    fn default() -> Self {
        Self {
            default_template: "review-padrao".into(),
            default_plan_template: "plan-padrao".into(),
            default_summary_template: "resumo-padrao".into(),
            max_diff_chars: 0,
            use_worktree: true,
            include_previous_reviews: true,
            include_ci_failures: false,
            repo_templates: BTreeMap::new(),
            repo_related: BTreeMap::new(),
            repo_consumers: BTreeMap::new(),
        }
    }
}

pub fn repo_key(host: &str, repo: &str) -> String {
    format!("{host}/{repo}")
}

impl ReviewCfg {
    pub fn template_candidates(&self, kind: TemplateKind, host: &str, repo: &str) -> Vec<&str> {
        match kind {
            TemplateKind::Review => self
                .repo_templates
                .get(&repo_key(host, repo))
                .map(String::as_str)
                .into_iter()
                .chain([self.default_template.as_str()])
                .collect(),
            TemplateKind::Plan => vec![self.default_plan_template.as_str()],
            TemplateKind::Summary => vec![self.default_summary_template.as_str()],
        }
    }

    pub fn related_repos(&self, host: &str, repo: &str) -> &[String] {
        self.repo_related
            .get(&repo_key(host, repo))
            .map_or(&[], Vec::as_slice)
    }

    pub fn consumer_repos(&self, host: &str, repo: &str) -> &[String] {
        self.repo_consumers
            .get(&repo_key(host, repo))
            .map_or(&[], Vec::as_slice)
    }

    pub fn repo_template(&self, host: &str, repo: &str) -> Option<&str> {
        self.repo_templates
            .get(&repo_key(host, repo))
            .map(String::as_str)
    }

    pub fn repos_using(&self, template_id: &str) -> Vec<String> {
        self.repo_templates
            .iter()
            .filter(|(_, id)| id.as_str() == template_id)
            .map(|(repo, _)| repo.clone())
            .collect()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceCfg {
    #[serde(deserialize_with = "lenient_enum")]
    pub theme: ThemeChoice,
    #[serde(deserialize_with = "lenient_enum")]
    pub density: Density,
    #[serde(deserialize_with = "lenient_enum")]
    pub pr_panel: PanelState,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChatLineHeight {
    Compact,
    #[default]
    Normal,
    Relaxed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatLayout {
    #[default]
    Side,
    Dock,
    Focus,
    Drawer,
    PrTab,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatSide {
    #[default]
    Right,
    Bottom,
    Tab,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatDockSide {
    #[default]
    Right,
    Left,
    Bottom,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatSendKey {
    #[default]
    Enter,
    CtrlEnter,
}

pub const CHAT_ZOOM_MIN: u16 = 80;
pub const CHAT_ZOOM_MAX: u16 = 160;
pub const CHAT_ZOOM_STEP: u16 = 10;
pub const CHAT_ZOOM_DEFAULT: u16 = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatCfg {
    #[serde(deserialize_with = "lenient_string")]
    pub font_family: String,
    #[serde(deserialize_with = "lenient_string")]
    pub mono_font_family: String,
    #[serde(deserialize_with = "lenient_zoom")]
    pub zoom: u16,
    #[serde(deserialize_with = "lenient_enum")]
    pub line_height: ChatLineHeight,
    #[serde(deserialize_with = "lenient_enum")]
    pub layout: ChatLayout,
    #[serde(deserialize_with = "lenient_enum")]
    pub side: ChatSide,
    #[serde(deserialize_with = "lenient_enum")]
    pub dock_side: ChatDockSide,
    #[serde(deserialize_with = "lenient_enum")]
    pub send_key: ChatSendKey,
}

impl Default for ChatCfg {
    fn default() -> Self {
        Self {
            font_family: String::new(),
            mono_font_family: String::new(),
            zoom: CHAT_ZOOM_DEFAULT,
            line_height: ChatLineHeight::default(),
            layout: ChatLayout::default(),
            side: ChatSide::default(),
            dock_side: ChatDockSide::default(),
            send_key: ChatSendKey::default(),
        }
    }
}

impl ChatCfg {
    pub fn zoom(&self) -> u16 {
        let clamped = self.zoom.clamp(CHAT_ZOOM_MIN, CHAT_ZOOM_MAX);
        let snapped = (clamped + CHAT_ZOOM_STEP / 2) / CHAT_ZOOM_STEP * CHAT_ZOOM_STEP;
        snapped.clamp(CHAT_ZOOM_MIN, CHAT_ZOOM_MAX)
    }

    pub fn zoomed(&self, steps: i16) -> u16 {
        let moved = i32::from(self.zoom()) + i32::from(steps) * i32::from(CHAT_ZOOM_STEP);
        let clamped = moved.clamp(i32::from(CHAT_ZOOM_MIN), i32::from(CHAT_ZOOM_MAX));
        u16::try_from(clamped).unwrap_or(CHAT_ZOOM_DEFAULT)
    }
}

fn lenient_string<'de, D>(deserializer: D) -> std::result::Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let value = toml::Value::deserialize(deserializer)?;
    Ok(match value {
        toml::Value::String(text) => text,
        _ => String::new(),
    })
}

fn lenient_zoom<'de, D>(deserializer: D) -> std::result::Result<u16, D::Error>
where
    D: Deserializer<'de>,
{
    let value = toml::Value::deserialize(deserializer)?;
    Ok(match value {
        toml::Value::Integer(zoom) => {
            u16::try_from(zoom.clamp(0, i64::from(u16::MAX))).unwrap_or(CHAT_ZOOM_DEFAULT)
        }
        _ => CHAT_ZOOM_DEFAULT,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationsCfg {
    pub needs_you: bool,
    pub agent_events: bool,
}

impl Default for NotificationsCfg {
    fn default() -> Self {
        Self {
            needs_you: true,
            agent_events: true,
        }
    }
}

fn lenient_enum<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let value = toml::Value::deserialize(deserializer)?;
    Ok(T::deserialize(value).unwrap_or_default())
}

fn known_agents<'de, D>(
    deserializer: D,
) -> std::result::Result<BTreeMap<AgentKind, AgentCfg>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = BTreeMap::<String, toml::Value>::deserialize(deserializer)?;
    let mut agents = BTreeMap::new();
    for (key, value) in raw {
        let Ok(kind) = AgentKind::deserialize(toml::Value::String(key)) else {
            continue;
        };
        let cfg = AgentCfg::deserialize(value).map_err(serde::de::Error::custom)?;
        agents.insert(kind, cfg);
    }
    Ok(agents)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub sync: SyncCfg,
    pub orgs: OrgsCfg,
    #[serde(deserialize_with = "known_agents")]
    pub agents: BTreeMap<AgentKind, AgentCfg>,
    pub review: ReviewCfg,
    pub appearance: AppearanceCfg,
    pub notifications: NotificationsCfg,
    pub chat: ChatCfg,
}

impl Config {
    pub fn load(path: &Path) -> Result<Config> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Config::default()),
            Err(source) => {
                return Err(ConfigError::Io {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        toml::from_str(&text).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source,
        })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let io_error = |source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io_error)?;
        }
        let text = toml::to_string_pretty(self)?;
        let mut temp_name = path.file_name().unwrap_or_default().to_os_string();
        let serial = SAVE_SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        temp_name.push(format!(".{}.{serial}.tmp", std::process::id()));
        let temp_path = path.with_file_name(temp_name);
        let written =
            std::fs::write(&temp_path, text).and_then(|()| std::fs::rename(&temp_path, path));
        if written.is_err() {
            let _ = std::fs::remove_file(&temp_path);
        }
        written.map_err(io_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("argon-core-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn customized() -> Config {
        let mut agents = BTreeMap::new();
        agents.insert(
            AgentKind::ClaudeCode,
            AgentCfg {
                command: Some(PathBuf::from("claude-agent-acp")),
                args: vec!["--verbose".into()],
                override_transport: Some("acp".into()),
                env: BTreeMap::from([("ANTHROPIC_LOG".into(), "debug".into())]),
                default_model: Some("opus".into()),
                permission_mode: Some(PermissionMode::AcceptEdits),
                full_access: false,
                use_acp: true,
                read_plan_usage: false,
            },
        );
        agents.insert(AgentKind::Antigravity, AgentCfg::default());
        Config {
            sync: SyncCfg {
                interval_secs: 30,
                closed_window_days: 14,
            },
            orgs: OrgsCfg {
                tracked: vec!["github.com/acme".into(), "ghe.example.com/platform".into()],
                initialized: true,
            },
            agents,
            review: ReviewCfg {
                default_template: "seguranca".into(),
                default_plan_template: "meu-plano".into(),
                default_summary_template: "meu-resumo".into(),
                max_diff_chars: 50_000,
                use_worktree: false,
                include_previous_reviews: false,
                include_ci_failures: true,
                repo_templates: BTreeMap::from([(
                    "github.com/acme/api".into(),
                    "perfil-api".into(),
                )]),
                repo_related: BTreeMap::from([(
                    "github.com/acme/api".into(),
                    vec!["acme/contracts".into(), "acme/web".into()],
                )]),
                repo_consumers: BTreeMap::from([(
                    "github.com/acme/contracts".into(),
                    vec!["acme/api".into()],
                )]),
            },
            appearance: AppearanceCfg {
                theme: ThemeChoice::System,
                density: Density::Compact,
                pr_panel: PanelState::Collapsed,
            },
            notifications: NotificationsCfg {
                needs_you: false,
                agent_events: false,
            },
            chat: ChatCfg {
                font_family: "Georgia".into(),
                mono_font_family: "Cascadia Mono".into(),
                zoom: 120,
                line_height: ChatLineHeight::Relaxed,
                layout: ChatLayout::PrTab,
                side: ChatSide::Bottom,
                dock_side: ChatDockSide::Left,
                send_key: ChatSendKey::CtrlEnter,
            },
        }
    }

    #[test]
    fn defaults_match_the_spec() {
        let config = Config::default();
        assert_eq!(config.sync.interval_secs, 120);
        assert_eq!(config.sync.closed_window_days, 7);
        assert!(config.orgs.tracked.is_empty());
        assert!(!config.orgs.initialized);
        assert!(config.agents.is_empty());
        assert_eq!(config.review.default_template, "review-padrao");
        assert_eq!(config.review.default_plan_template, "plan-padrao");
        assert_eq!(config.review.max_diff_chars, 0);
        assert!(config.review.use_worktree);
        assert!(config.review.include_previous_reviews);
        assert!(!config.review.include_ci_failures);
        assert_eq!(config.appearance.theme, ThemeChoice::OneDark);
        assert_eq!(config.appearance.density, Density::Compact);
        assert_eq!(config.appearance.pr_panel, PanelState::Open);
        assert!(config.notifications.needs_you);
        assert!(config.notifications.agent_events);
    }

    #[test]
    fn toml_round_trip_preserves_every_field() {
        let config = customized();
        let text = toml::to_string_pretty(&config).unwrap();
        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(parsed, config);
    }

    #[test]
    fn agent_kinds_use_stable_toml_keys() {
        let text = toml::to_string_pretty(&customized()).unwrap();
        assert!(text.contains("[agents.claude-code]"), "{text}");
        assert!(text.contains("[agents.antigravity]"), "{text}");
        let kinds = [
            (AgentKind::ClaudeCode, "claude-code"),
            (AgentKind::Codex, "codex"),
            (AgentKind::OpenCode, "opencode"),
            (AgentKind::CommandCode, "command-code"),
            (AgentKind::Antigravity, "antigravity"),
        ];
        for (kind, key) in kinds {
            let text = format!("[agents.{key}]\ndefault_model = \"m\"\n");
            let parsed: Config = toml::from_str(&text).unwrap();
            assert_eq!(
                parsed
                    .agents
                    .get(&kind)
                    .and_then(|a| a.default_model.as_deref()),
                Some("m"),
                "{key}"
            );
        }
    }

    #[test]
    fn partial_file_fills_defaults() {
        let text = "[sync]\ninterval_secs = 45\n\n[review]\nuse_worktree = false\n";
        let parsed: Config = toml::from_str(text).unwrap();
        let expected = Config {
            sync: SyncCfg {
                interval_secs: 45,
                ..SyncCfg::default()
            },
            review: ReviewCfg {
                use_worktree: false,
                ..ReviewCfg::default()
            },
            ..Config::default()
        };
        assert_eq!(parsed, expected);
    }

    #[test]
    fn review_section_without_plan_template_keeps_the_default_plan_template() {
        let text = "[review]\ndefault_template = \"seguranca\"\nmax_diff_chars = 1000\n";
        let parsed: Config = toml::from_str(text).unwrap();
        assert_eq!(parsed.review.default_template, "seguranca");
        assert_eq!(parsed.review.default_plan_template, "plan-padrao");
        let text = "[review]\ndefault_plan_template = \"meu-plano\"\n";
        let parsed: Config = toml::from_str(text).unwrap();
        assert_eq!(parsed.review.default_plan_template, "meu-plano");
        assert_eq!(parsed.review.default_template, "review-padrao");
    }

    #[test]
    fn repo_templates_are_omitted_when_empty_and_read_back_when_set() {
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!text.contains("repo_templates"), "{text}");
        let text = "[review.repo_templates]\n\"github.com/acme/api\" = \"perfil-api\"\n";
        let parsed: Config = toml::from_str(text).unwrap();
        assert_eq!(
            parsed.review.repo_template("github.com", "acme/api"),
            Some("perfil-api")
        );
        assert_eq!(parsed.review.default_template, "review-padrao");
        assert_eq!(parsed.review.repo_template("github.com", "acme/web"), None);
    }

    #[test]
    fn template_candidates_put_the_repo_template_first() {
        let review = ReviewCfg {
            repo_templates: BTreeMap::from([("github.com/acme/api".into(), "perfil-api".into())]),
            ..ReviewCfg::default()
        };
        assert_eq!(
            review.template_candidates(TemplateKind::Review, "github.com", "acme/api"),
            ["perfil-api", "review-padrao"]
        );
        assert_eq!(
            review.template_candidates(TemplateKind::Review, "github.com", "acme/web"),
            ["review-padrao"]
        );
        assert_eq!(
            review.template_candidates(TemplateKind::Plan, "github.com", "acme/api"),
            ["plan-padrao"]
        );
        assert_eq!(
            review.template_candidates(TemplateKind::Summary, "github.com", "acme/api"),
            ["resumo-padrao"]
        );
        assert_eq!(review.repos_using("perfil-api"), ["github.com/acme/api"]);
        assert!(review.repos_using("review-padrao").is_empty());
    }

    #[test]
    fn default_summary_template_is_read_back_and_defaults_when_absent() {
        assert_eq!(
            Config::default().review.default_summary_template,
            "resumo-padrao"
        );
        let text = "[review]\ndefault_summary_template = \"meu-resumo\"\n";
        let parsed: Config = toml::from_str(text).unwrap();
        assert_eq!(parsed.review.default_summary_template, "meu-resumo");
        let parsed: Config = toml::from_str("[review]\nuse_worktree = false\n").unwrap();
        assert_eq!(parsed.review.default_summary_template, "resumo-padrao");
    }

    #[test]
    fn repo_related_is_omitted_when_empty_and_read_back_when_set() {
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!text.contains("repo_related"), "{text}");
        let text = "[review.repo_related]\n\"github.com/acme/api\" = [\"acme/web\"]\n";
        let parsed: Config = toml::from_str(text).unwrap();
        assert_eq!(
            parsed.review.related_repos("github.com", "acme/api"),
            ["acme/web"]
        );
        assert!(
            parsed
                .review
                .related_repos("github.com", "acme/web")
                .is_empty()
        );
        let written = toml::to_string_pretty(&parsed).unwrap();
        assert!(written.contains("repo_related"), "{written}");
    }

    #[test]
    fn repo_consumers_is_omitted_when_empty_and_read_back_when_set() {
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!text.contains("repo_consumers"), "{text}");
        let text = "[review.repo_consumers]
\"github.com/acme/sdk\" = [\"acme/api\", \"acme/web\"]
";
        let parsed: Config = toml::from_str(text).unwrap();
        assert_eq!(
            parsed.review.consumer_repos("github.com", "acme/sdk"),
            ["acme/api", "acme/web"]
        );
        assert!(
            parsed
                .review
                .consumer_repos("github.com", "acme/api")
                .is_empty()
        );
        assert!(
            parsed
                .review
                .related_repos("github.com", "acme/sdk")
                .is_empty()
        );
        let written = toml::to_string_pretty(&parsed).unwrap();
        assert!(written.contains("repo_consumers"), "{written}");
    }

    #[test]
    fn unknown_agents_are_discarded() {
        let text = "[agents.foo]\ncommand = \"foo\"\n\n[agents.codex]\ndefault_model = \"m\"\n";
        let parsed: Config = toml::from_str(text).unwrap();
        assert_eq!(parsed.agents.len(), 1);
        assert_eq!(
            parsed.agents[&AgentKind::Codex].default_model.as_deref(),
            Some("m")
        );
    }

    #[test]
    fn agent_without_use_acp_defaults_to_false() {
        let text = "[agents.claude-code]\nfull_access = true\n";
        let parsed: Config = toml::from_str(text).unwrap();
        let agent = &parsed.agents[&AgentKind::ClaudeCode];
        assert!(agent.full_access);
        assert!(!agent.use_acp);
    }

    #[test]
    fn override_transport_is_absent_by_default_and_only_written_when_set() {
        assert_eq!(agent("").override_transport, None);
        let marked = agent("override_transport = \"claude-stream\"\n");
        assert_eq!(marked.override_transport.as_deref(), Some("claude-stream"));
        let text = toml::to_string_pretty(&AgentCfg::default()).unwrap();
        assert!(!text.contains("override_transport"), "{text}");
        let text = toml::to_string_pretty(&marked).unwrap();
        assert!(
            text.contains("override_transport = \"claude-stream\""),
            "{text}"
        );
    }

    #[test]
    fn plan_usage_consent_is_off_by_default_and_only_written_when_on() {
        assert!(!agent("").read_plan_usage);
        assert!(agent("read_plan_usage = true\n").read_plan_usage);
        let text = toml::to_string_pretty(&AgentCfg::default()).unwrap();
        assert!(!text.contains("read_plan_usage"), "{text}");
        let granted = AgentCfg {
            read_plan_usage: true,
            ..AgentCfg::default()
        };
        let text = toml::to_string_pretty(&granted).unwrap();
        assert!(text.contains("read_plan_usage = true"), "{text}");
    }

    fn agent(text: &str) -> AgentCfg {
        let parsed: Config = toml::from_str(&format!("[agents.codex]\n{text}")).unwrap();
        parsed.agents[&AgentKind::Codex].clone()
    }

    #[test]
    fn legacy_full_access_maps_to_a_permission_mode() {
        let legacy_on = agent("full_access = true\n");
        assert_eq!(legacy_on.permission_mode(), PermissionMode::FullAccess);
        let legacy_off = agent("full_access = false\n");
        assert_eq!(legacy_off.permission_mode(), PermissionMode::Supervised);
        assert_eq!(agent("").permission_mode(), PermissionMode::Supervised);
    }

    #[test]
    fn explicit_permission_mode_wins_over_legacy_full_access() {
        let cfg = agent("full_access = true\npermission_mode = \"accept-edits\"\n");
        assert_eq!(cfg.permission_mode(), PermissionMode::AcceptEdits);
        let cfg = agent("full_access = false\npermission_mode = \"full-access\"\n");
        assert_eq!(cfg.permission_mode(), PermissionMode::FullAccess);
    }

    #[test]
    fn with_permission_mode_replaces_the_legacy_flag() {
        let legacy = agent("full_access = true\n");
        let migrated = legacy
            .clone()
            .with_permission_mode(legacy.permission_mode());
        assert_eq!(migrated.permission_mode, Some(PermissionMode::FullAccess));
        assert!(!migrated.full_access);
        let text = toml::to_string_pretty(&migrated).unwrap();
        assert!(text.contains("permission_mode = \"full-access\""), "{text}");
        assert!(!text.contains("full_access"), "{text}");
    }

    #[test]
    fn unknown_permission_mode_falls_back_to_legacy_rule() {
        let cfg = agent("permission_mode = \"yolo\"\nfull_access = true\n");
        assert_eq!(cfg.permission_mode, None);
        assert_eq!(cfg.permission_mode(), PermissionMode::FullAccess);
    }

    #[test]
    fn serialization_writes_permission_mode_and_not_full_access() {
        let cfg = AgentCfg {
            permission_mode: Some(PermissionMode::AcceptEdits),
            ..AgentCfg::default()
        };
        let text = toml::to_string_pretty(&cfg).unwrap();
        assert!(
            text.contains("permission_mode = \"accept-edits\""),
            "{text}"
        );
        assert!(!text.contains("full_access"), "{text}");
        let text = toml::to_string_pretty(&AgentCfg::default()).unwrap();
        assert!(!text.contains("full_access"), "{text}");
        assert!(!text.contains("permission_mode"), "{text}");
    }

    #[test]
    fn permission_mode_text_round_trips() {
        for mode in [
            PermissionMode::Supervised,
            PermissionMode::AcceptEdits,
            PermissionMode::FullAccess,
        ] {
            assert_eq!(PermissionMode::parse(mode.as_str()), Some(mode));
            let value = toml::Value::try_from(mode).unwrap();
            assert_eq!(value.as_str(), Some(mode.as_str()));
        }
        assert_eq!(PermissionMode::parse("bogus"), None);
        assert_eq!(PermissionMode::default(), PermissionMode::Supervised);
    }

    #[test]
    fn unknown_enum_values_fall_back_to_defaults() {
        let text = "[appearance]\ntheme = \"solarized\"\ndensity = \"xyz\"\n";
        let parsed: Config = toml::from_str(text).unwrap();
        assert_eq!(parsed.appearance, AppearanceCfg::default());
        let text = "[appearance]\ntheme = \"one-light\"\ndensity = \"xyz\"\n";
        let parsed: Config = toml::from_str(text).unwrap();
        assert_eq!(parsed.appearance.theme, ThemeChoice::OneLight);
        assert_eq!(parsed.appearance.density, Density::Compact);
    }

    #[test]
    fn config_without_pr_panel_loads_open() {
        let parsed: Config = toml::from_str("[appearance]\ntheme = \"one-light\"\n").unwrap();
        assert_eq!(parsed.appearance.pr_panel, PanelState::Open);
    }

    #[test]
    fn collapsed_pr_panel_round_trips_through_toml() {
        let mut config = Config::default();
        config.appearance.pr_panel = PanelState::Collapsed;
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("pr_panel = \"collapsed\""));
        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(parsed.appearance.pr_panel, PanelState::Collapsed);
    }

    #[test]
    fn chat_defaults_round_trip_through_toml() {
        let config = Config::default();
        assert_eq!(config.chat.zoom, CHAT_ZOOM_DEFAULT);
        assert_eq!(config.chat.line_height, ChatLineHeight::Normal);
        assert!(config.chat.font_family.is_empty());
        assert!(config.chat.mono_font_family.is_empty());
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("[chat]"), "{text}");
        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(parsed.chat, ChatCfg::default());
    }

    #[test]
    fn unknown_chat_line_height_falls_back_to_normal() {
        let text = "[chat]\nline_height = \"huge\"\nzoom = 120\n";
        let parsed: Config = toml::from_str(text).unwrap();
        assert_eq!(parsed.chat.line_height, ChatLineHeight::Normal);
        assert_eq!(parsed.chat.zoom, 120);
        let parsed: Config = toml::from_str("[chat]\nline_height = \"relaxed\"\n").unwrap();
        assert_eq!(parsed.chat.line_height, ChatLineHeight::Relaxed);
    }

    #[test]
    fn chat_position_defaults_to_side_right() {
        let chat = ChatCfg::default();
        assert_eq!(chat.layout, ChatLayout::Side);
        assert_eq!(chat.side, ChatSide::Right);
        assert_eq!(chat.dock_side, ChatDockSide::Right);
    }

    #[test]
    fn chat_position_round_trips_in_snake_case() {
        let config = Config {
            chat: ChatCfg {
                layout: ChatLayout::PrTab,
                side: ChatSide::Tab,
                dock_side: ChatDockSide::Bottom,
                ..ChatCfg::default()
            },
            ..Config::default()
        };
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("layout = \"pr_tab\""), "{text}");
        assert!(text.contains("side = \"tab\""), "{text}");
        assert!(text.contains("dock_side = \"bottom\""), "{text}");
        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(parsed.chat, config.chat);
    }

    #[test]
    fn unknown_chat_position_falls_back_to_defaults() {
        let text = "[chat]\nlayout = \"floating\"\nside = 3\ndock_side = \"top\"\nzoom = 120\n\n[sync]\ninterval_secs = 10\n";
        let parsed: Config = toml::from_str(text).unwrap();
        assert_eq!(parsed.chat.layout, ChatLayout::Side);
        assert_eq!(parsed.chat.side, ChatSide::Right);
        assert_eq!(parsed.chat.dock_side, ChatDockSide::Right);
        assert_eq!(parsed.chat.zoom, 120);
        assert_eq!(parsed.sync.interval_secs, 10);
        let parsed: Config =
            toml::from_str("[chat]\nlayout = \"dock\"\ndock_side = \"left\"\n").unwrap();
        assert_eq!(parsed.chat.layout, ChatLayout::Dock);
        assert_eq!(parsed.chat.dock_side, ChatDockSide::Left);
    }

    #[test]
    fn chat_send_key_defaults_to_enter_and_round_trips() {
        assert_eq!(ChatCfg::default().send_key, ChatSendKey::Enter);
        let config = Config {
            chat: ChatCfg {
                send_key: ChatSendKey::CtrlEnter,
                ..ChatCfg::default()
            },
            ..Config::default()
        };
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("send_key = \"ctrl_enter\""), "{text}");
        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(parsed.chat, config.chat);
    }

    #[test]
    fn missing_or_unknown_chat_send_key_falls_back_to_enter() {
        let parsed: Config = toml::from_str("[chat]\nzoom = 120\n").unwrap();
        assert_eq!(parsed.chat.send_key, ChatSendKey::Enter);
        let parsed: Config =
            toml::from_str("[chat]\nsend_key = \"alt_enter\"\nzoom = 120\n").unwrap();
        assert_eq!(parsed.chat.send_key, ChatSendKey::Enter);
        assert_eq!(parsed.chat.zoom, 120);
    }

    #[test]
    fn non_string_chat_families_fall_back_to_empty() {
        let text = "[chat]
font_family = 5
mono_font_family = true
zoom = 120
";
        let parsed: Config = toml::from_str(text).unwrap();
        assert!(parsed.chat.font_family.is_empty());
        assert!(parsed.chat.mono_font_family.is_empty());
        assert_eq!(parsed.chat.zoom, 120);
        let parsed: Config = toml::from_str(
            "[chat]
font_family = \"Georgia\"
",
        )
        .unwrap();
        assert_eq!(parsed.chat.font_family, "Georgia");
    }

    #[test]
    fn chat_zoom_is_clamped_and_snapped() {
        let zoom = |zoom| ChatCfg {
            zoom,
            ..ChatCfg::default()
        };
        assert_eq!(zoom(0).zoom(), CHAT_ZOOM_MIN);
        assert_eq!(zoom(500).zoom(), CHAT_ZOOM_MAX);
        assert_eq!(zoom(u16::MAX).zoom(), CHAT_ZOOM_MAX);
        assert_eq!(zoom(114).zoom(), 110);
        assert_eq!(zoom(115).zoom(), 120);
        assert_eq!(zoom(100).zoom(), 100);
        for text in ["zoom = 500", "zoom = -5", "zoom = 99999", "zoom = \"big\""] {
            let parsed: Config = toml::from_str(&format!("[chat]\n{text}\n")).unwrap();
            let read = parsed.chat.zoom();
            assert!((CHAT_ZOOM_MIN..=CHAT_ZOOM_MAX).contains(&read), "{text}");
        }
    }

    #[test]
    fn chat_zoomed_stops_at_both_ends() {
        let zoom = |zoom| ChatCfg {
            zoom,
            ..ChatCfg::default()
        };
        assert_eq!(zoom(100).zoomed(1), 110);
        assert_eq!(zoom(100).zoomed(-2), 80);
        assert_eq!(zoom(150).zoomed(1), CHAT_ZOOM_MAX);
        assert_eq!(zoom(CHAT_ZOOM_MAX).zoomed(1), CHAT_ZOOM_MAX);
        assert_eq!(zoom(CHAT_ZOOM_MIN).zoomed(-1), CHAT_ZOOM_MIN);
        assert_eq!(zoom(0).zoomed(-3), CHAT_ZOOM_MIN);
        assert_eq!(zoom(500).zoomed(i16::MAX), CHAT_ZOOM_MAX);
        assert_eq!(zoom(500).zoomed(i16::MIN), CHAT_ZOOM_MIN);
    }

    #[test]
    fn config_without_chat_section_loads_defaults() {
        let dir = TempDir::new("no-chat");
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[appearance]\ntheme = \"one-light\"\n").unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.chat, ChatCfg::default());
        assert_eq!(config.appearance.theme, ThemeChoice::OneLight);
    }

    #[test]
    fn panel_state_toggles_both_ways() {
        assert_eq!(PanelState::Open.toggled(), PanelState::Collapsed);
        assert_eq!(PanelState::Collapsed.toggled(), PanelState::Open);
    }

    #[test]
    fn save_overwrites_existing_file_without_leaving_temp_files() {
        let dir = TempDir::new("atomic");
        let path = dir.path().join("config.toml");
        Config::default().save(&path).unwrap();
        let config = customized();
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn empty_file_yields_defaults() {
        let parsed: Config = toml::from_str("").unwrap();
        assert_eq!(parsed, Config::default());
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let text = "future_flag = true\n\n[sync]\ninterval_secs = 10\nunknown = \"x\"\n\n[telemetry]\nenabled = true\n";
        let parsed: Config = toml::from_str(text).unwrap();
        assert_eq!(parsed.sync.interval_secs, 10);
        assert_eq!(parsed.sync.closed_window_days, 7);
    }

    #[test]
    fn load_missing_file_returns_defaults() {
        let dir = TempDir::new("missing");
        let config = Config::load(&dir.path().join("config.toml")).unwrap();
        assert_eq!(config, Config::default());
    }

    #[test]
    fn save_creates_parent_directory_and_load_reads_it_back() {
        let dir = TempDir::new("roundtrip");
        let path = dir.path().join("nested").join("Argon").join("config.toml");
        let config = customized();
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);
    }

    #[test]
    fn load_invalid_toml_reports_the_path() {
        let dir = TempDir::new("invalid");
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "sync = [").unwrap();
        let error = Config::load(&path).unwrap_err();
        assert!(matches!(error, ConfigError::Parse { .. }));
        assert!(error.to_string().contains("config.toml"));
    }
}
