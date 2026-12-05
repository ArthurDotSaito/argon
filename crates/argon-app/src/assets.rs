use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        Archive,
        AtSign,
        Bot,
        Brain,
        Bug,
        Check,
        CheckCheck,
        Circle,
        CircleDashed,
        CircleDot,
        CircleSlash,
        Clock,
        Copy,
        CornerDownLeft,
        Crosshair,
        FileCode,
        FileDiff,
        FileText,
        GitBranch,
        GitCommitHorizontal,
        GitMerge,
        GitPullRequest,
        GitPullRequestClosed,
        GitPullRequestDraft,
        Hand,
        ImageOff,
        Lightbulb,
        Link,
        List,
        ListChecks,
        ListTree,
        Lock,
        MessageSquare,
        MessageSquarePlus,
        MessageSquareReply,
        Milestone,
        Minus,
        NotebookPen,
        Paperclip,
        Pencil,
        RotateCcw,
        Save,
        Send,
        ShieldAlert,
        Sparkles,
        SquareCheck,
        Tag,
        Terminal,
        TextAlignStart,
        Trash,
        TriangleAlert,
        UserMinus,
        UserPlus,
        Users,
        Wrench,
        X
    ]
);

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use gpui_kit::assets::IconName;

    use super::*;

    fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                rust_sources(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }

    fn is_used(source: &str, variant: &str) -> bool {
        let needle = format!("IconName::{variant}");
        source.match_indices(&needle).any(|(at, _)| {
            source[at + needle.len()..]
                .chars()
                .next()
                .is_none_or(|next| !next.is_ascii_alphanumeric())
        })
    }

    #[test]
    fn every_icon_the_app_uses_is_embedded() {
        let mut files = Vec::new();
        rust_sources(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let source: String = files
            .iter()
            .map(|path| fs::read_to_string(path).unwrap())
            .collect();
        let missing: Vec<String> = IconName::ALL
            .iter()
            .map(|icon| (format!("{icon:?}"), icon.path()))
            .filter(|(variant, _)| is_used(&source, variant))
            .filter(|(_, path)| !matches!(AppAssets.load(path), Ok(Some(_))))
            .map(|(variant, _)| variant)
            .collect();
        assert!(
            missing.is_empty(),
            "icons missing from ExtraIcons: {missing:?}"
        );
    }
}
