use std::path::Path;

const VERBATIM: [char; 4] = ['/', '/', '?', '/'];
const VERBATIM_UNC: [char; 8] = ['/', '/', '?', '/', 'u', 'n', 'c', '/'];
const UNC_ROOT: [char; 2] = ['/', '/'];

pub fn display_title(title: &str, worktree: Option<&Path>, case_insensitive: bool) -> String {
    let Some(worktree) = worktree else {
        return title.to_owned();
    };
    let folded: Vec<char> = worktree
        .to_string_lossy()
        .chars()
        .map(|ch| fold(ch, case_insensitive))
        .collect();
    let root = without_verbatim(&folded);
    let root = trim_separators(&root);
    if root.is_empty() {
        return title.to_owned();
    }
    let matcher = Matcher {
        root,
        case_insensitive,
    };
    let split = title.find(": ").map_or(0, |ix| ix + 2);
    let (prefix, body) = match matcher.strip_cd(&title[split..]) {
        Some(rest) => (&title[..split], rest),
        None => match matcher.strip_cd(title) {
            Some(rest) => ("", rest),
            None => (&title[..split], &title[split..]),
        },
    };
    if body.trim().is_empty() {
        return title.to_owned();
    }
    format!("{prefix}{}", matcher.relativize(body))
}

fn fold(ch: char, case_insensitive: bool) -> char {
    match ch {
        '\\' => '/',
        _ if case_insensitive => ch.to_lowercase().next().unwrap_or(ch),
        _ => ch,
    }
}

fn has_prefix_ignoring_case(chars: &[char], prefix: &[char]) -> bool {
    chars.len() >= prefix.len()
        && chars
            .iter()
            .zip(prefix)
            .all(|(ch, expected)| ch.to_lowercase().eq(expected.to_lowercase()))
}

fn without_verbatim(chars: &[char]) -> Vec<char> {
    if has_prefix_ignoring_case(chars, &VERBATIM_UNC) {
        UNC_ROOT
            .iter()
            .chain(&chars[VERBATIM_UNC.len()..])
            .copied()
            .collect()
    } else if chars.starts_with(&VERBATIM) {
        chars[VERBATIM.len()..].to_vec()
    } else {
        chars.to_vec()
    }
}

fn trim_separators(chars: &[char]) -> &[char] {
    let end = chars
        .iter()
        .rposition(|ch| *ch != '/')
        .map_or(0, |ix| ix + 1);
    &chars[..end]
}

fn is_separator(ch: char) -> bool {
    matches!(ch, '/' | '\\')
}

fn opens_path(ch: Option<char>) -> bool {
    ch.is_none_or(|ch| ch.is_whitespace() || matches!(ch, '"' | '\'' | '(' | '=' | '`'))
}

fn closes_path(ch: Option<char>) -> bool {
    ch.is_none_or(|ch| ch.is_whitespace() || matches!(ch, '"' | '\'' | ')' | '`'))
}

fn split_path(text: &str) -> Option<(&str, &str)> {
    let first = text.chars().next()?;
    if matches!(first, '"' | '\'') {
        let inner = &text[1..];
        let end = inner.find(first)?;
        return Some((&inner[..end], &inner[end + 1..]));
    }
    let end = text
        .find(|ch: char| ch.is_whitespace() || matches!(ch, ';' | '&'))
        .unwrap_or(text.len());
    (end > 0).then(|| (&text[..end], &text[end..]))
}

struct Matcher<'a> {
    root: &'a [char],
    case_insensitive: bool,
}

impl Matcher<'_> {
    fn match_at(&self, text: &str) -> Option<usize> {
        let head: Vec<char> = text
            .chars()
            .take(VERBATIM_UNC.len())
            .map(|ch| fold(ch, false))
            .collect();
        if has_prefix_ignoring_case(&head, &VERBATIM_UNC)
            && let Some(root) = self.root.strip_prefix(&UNC_ROOT[..])
            && let Some(end) = self.match_root(text, VERBATIM_UNC.len(), root)
        {
            return Some(end);
        }
        if head.starts_with(&VERBATIM)
            && let Some(end) = self.match_root(text, VERBATIM.len(), self.root)
        {
            return Some(end);
        }
        self.match_root(text, 0, self.root)
    }

    fn match_root(&self, text: &str, skip: usize, root: &[char]) -> Option<usize> {
        let mut chars = text.char_indices().skip(skip);
        for expected in root {
            let (_, ch) = chars.next()?;
            if fold(ch, self.case_insensitive) != *expected {
                return None;
            }
        }
        Some(chars.next().map_or(text.len(), |(ix, _)| ix))
    }

    fn strip_cd<'t>(&self, text: &'t str) -> Option<&'t str> {
        let rest = text.strip_prefix("cd")?;
        if !rest.starts_with(char::is_whitespace) {
            return None;
        }
        let rest = rest.trim_start();
        let rest = match rest.get(..2).zip(rest.get(2..)) {
            Some((flag, tail))
                if flag.eq_ignore_ascii_case("/d") && tail.starts_with(char::is_whitespace) =>
            {
                tail.trim_start()
            }
            _ => rest,
        };
        let (path, rest) = split_path(rest)?;
        let folded: Vec<char> = path
            .chars()
            .map(|ch| fold(ch, self.case_insensitive))
            .collect();
        if trim_separators(&without_verbatim(&folded)) != self.root {
            return None;
        }
        let rest = rest.trim_start();
        if rest.is_empty() {
            return Some(rest);
        }
        let rest = rest
            .strip_prefix("&&")
            .or_else(|| rest.strip_prefix(';'))
            .or_else(|| rest.strip_prefix('&'))?;
        Some(rest.trim_start())
    }

    fn relativize(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut skip_to = 0;
        let mut before: Option<char> = None;
        for (ix, ch) in text.char_indices() {
            if ix < skip_to {
                before = Some(ch);
                continue;
            }
            if opens_path(before)
                && let Some(len) = self.match_at(&text[ix..])
            {
                let end = ix + len;
                let after = text[end..].chars().next();
                if let Some(separator) = after.filter(|ch| is_separator(*ch)) {
                    skip_to = end + separator.len_utf8();
                    if closes_path(text[skip_to..].chars().next()) {
                        out.push('.');
                    }
                    before = Some(ch);
                    continue;
                }
                if closes_path(after) {
                    out.push('.');
                    skip_to = end;
                    before = Some(ch);
                    continue;
                }
            }
            out.push(ch);
            before = Some(ch);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(title: &str, worktree: &str, case_insensitive: bool) -> String {
        display_title(title, Some(Path::new(worktree)), case_insensitive)
    }

    #[test]
    fn drops_a_quoted_cd_into_the_worktree() {
        assert_eq!(
            show("Bash: cd \"C:/a/wt\" && gh pr diff 62", "C:\\a\\wt", false),
            "Bash: gh pr diff 62"
        );
    }

    #[test]
    fn drops_bare_and_single_quoted_cd_with_either_slash_style() {
        assert_eq!(
            show("Bash: cd C:\\a\\wt && ls", "C:/a/wt", false),
            "Bash: ls"
        );
        assert_eq!(
            show("Bash: cd 'C:\\a\\wt\\' && ls", "C:/a/wt", false),
            "Bash: ls"
        );
        assert_eq!(show("Bash: cd /a/wt && ls", "/a/wt/", false), "Bash: ls");
    }

    #[test]
    fn handles_cmd_switch_and_other_separators() {
        assert_eq!(
            show("Bash: cd /d C:\\a\\wt && dir", "C:\\a\\wt", false),
            "Bash: dir"
        );
        assert_eq!(
            show("Bash: cd /a/wt; ls -la", "/a/wt", false),
            "Bash: ls -la"
        );
        assert_eq!(show("Bash: cd /a/wt & ls", "/a/wt", false), "Bash: ls");
        assert_eq!(
            show("Bash: cd /data/wt && ls", "/data/wt", false),
            "Bash: ls"
        );
    }

    #[test]
    fn matches_case_insensitively_only_when_asked() {
        assert_eq!(
            show("Bash: cd c:/A/WT && ls", "C:\\a\\wt", true),
            "Bash: ls"
        );
        assert_eq!(
            show("Bash: cd c:/A/WT && ls", "C:\\a\\wt", false),
            "Bash: cd c:/A/WT && ls"
        );
    }

    #[test]
    fn leaves_a_cd_into_another_directory_alone() {
        assert_eq!(
            show("Bash: cd /a/other && ls", "/a/wt", false),
            "Bash: cd /a/other && ls"
        );
        assert_eq!(
            show("Bash: cd /a/wt-2 && ls", "/a/wt", false),
            "Bash: cd /a/wt-2 && ls"
        );
    }

    #[test]
    fn makes_paths_inside_the_worktree_relative() {
        assert_eq!(
            show("Read C:\\a\\wt\\src\\x.rs", "C:/a/wt", false),
            "Read src\\x.rs"
        );
        assert_eq!(
            show(
                "Bash: grep -n foo \"/a/wt/src/x.rs\" /a/wt/y.rs",
                "/a/wt",
                false
            ),
            "Bash: grep -n foo \"src/x.rs\" y.rs"
        );
        assert_eq!(show("Read /a/wt", "/a/wt", false), "Read .");
    }

    #[test]
    fn only_replaces_at_a_path_boundary() {
        assert_eq!(
            show("Read /b/a/wt/x.rs", "/a/wt", false),
            "Read /b/a/wt/x.rs"
        );
        assert_eq!(show("Read /a/wt2/x.rs", "/a/wt", false), "Read /a/wt2/x.rs");
        assert_eq!(
            show("Edit --path=/a/wt/x.rs", "/a/wt", false),
            "Edit --path=x.rs"
        );
    }

    #[test]
    fn combines_the_cd_drop_with_relative_paths() {
        assert_eq!(
            show("Bash: cd /a/wt && cat /a/wt/x.rs", "/a/wt", false),
            "Bash: cat x.rs"
        );
    }

    #[test]
    fn keeps_the_original_when_nothing_is_left_after_the_cd() {
        let title = "Bash: cd \"C:/a/wt\" && ";
        assert_eq!(show(title, "C:/a/wt", false), title);
        let title = "Bash: cd /a/wt";
        assert_eq!(show(title, "/a/wt", false), title);
    }

    #[test]
    fn handles_non_ascii_paths() {
        assert_eq!(
            show(
                "Bash: cd \"/home/jo\u{e3}o/\u{e1}rvore\" && ls",
                "/home/jo\u{e3}o/\u{e1}rvore",
                false
            ),
            "Bash: ls"
        );
        assert_eq!(
            show("Read /home/JO\u{c3}O/x.rs", "/home/jo\u{e3}o", true),
            "Read x.rs"
        );
    }

    #[test]
    fn without_a_worktree_the_title_is_unchanged() {
        assert_eq!(
            display_title("Bash: cd /a/wt && ls", None, false),
            "Bash: cd /a/wt && ls"
        );
    }

    #[test]
    fn a_verbatim_worktree_matches_plain_paths() {
        assert_eq!(
            show(r"Bash: cd C:\a\wt && ls", r"\\?\C:\a\wt", false),
            "Bash: ls"
        );
        assert_eq!(
            show(r"Read C:\a\wt\src\x.rs", r"\\?\C:\a\wt", false),
            r"Read src\x.rs"
        );
    }

    #[test]
    fn verbatim_paths_in_the_title_match_a_plain_worktree() {
        assert_eq!(
            show(r"Read \\?\C:\a\wt\x.rs", r"C:\a\wt", false),
            "Read x.rs"
        );
        assert_eq!(
            show(r#"Bash: cd "\\?\c:\a\wt" && ls"#, "C:/a/wt", true),
            "Bash: ls"
        );
        assert_eq!(
            show(r"Read \\?\UNC\srv\share\x.rs", r"\\srv\share", false),
            "Read x.rs"
        );
        assert_eq!(
            show("Read //srv/share/x.rs", r"\\?\UNC\srv\share", false),
            "Read x.rs"
        );
    }

    #[test]
    fn the_worktree_as_a_bare_trailing_argument_becomes_a_dot() {
        assert_eq!(show("Bash: ls /a/wt/", "/a/wt", false), "Bash: ls .");
        assert_eq!(show("Bash: ls /a/wt", "/a/wt", false), "Bash: ls .");
        assert_eq!(
            show("Bash: ls /a/wt/ -la", "/a/wt", false),
            "Bash: ls . -la"
        );
        assert_eq!(
            show(r"Bash: ls \\?\C:\a\wt\", r"C:\a\wt", false),
            "Bash: ls ."
        );
    }

    #[test]
    fn titles_without_a_prefix_are_handled() {
        assert_eq!(show("cd /a/wt && ls", "/a/wt", false), "ls");
        assert_eq!(show("ls", "/a/wt", false), "ls");
    }
}
