use serde::{Deserialize, Serialize};

use crate::is_repo_full_name;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PrRef {
    pub repo: String,
    pub number: u64,
}

impl PrRef {
    pub fn new(repo: &str, number: u64) -> PrRef {
        PrRef {
            repo: repo.to_ascii_lowercase(),
            number,
        }
    }

    pub fn parse_short(text: &str) -> Option<PrRef> {
        let (repo, number) = text.trim().split_once('#')?;
        if !is_repo_full_name(repo) || !number.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let number = number.parse::<u64>().ok().filter(|&n| n > 0)?;
        Some(PrRef::new(repo, number))
    }

    pub fn parse_url(text: &str, host: &str) -> Option<PrRef> {
        let rest = strip_prefix_ignore_case(text, "https://")?;
        let rest = strip_prefix_ignore_case(rest, host)?.strip_prefix('/')?;
        let mut parts = rest.splitn(4, '/');
        let owner = parts.next()?;
        let name = parts.next()?;
        let kind = parts.next()?;
        let tail = parts.next()?;
        if !matches!(kind, "pull" | "issues") {
            return None;
        }
        let repo = format!("{owner}/{name}");
        if !is_repo_full_name(&repo) {
            return None;
        }
        Some(PrRef::new(&repo, leading_number(tail)?))
    }
}

pub fn body_pr_refs(body: &str, host: &str, own: &PrRef) -> Vec<PrRef> {
    let url_prefix = format!("https://{host}/");
    let mut refs: Vec<PrRef> = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut in_comment = false;
    for line in body.lines() {
        if !in_comment {
            let trimmed = line.trim_start();
            let marker = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'));
            let run = marker.map_or(0, |m| trimmed.chars().take_while(|&c| c == m).count());
            let tail = &trimmed[run..];
            match (fence, marker) {
                (Some((open, len)), Some(m)) if m == open && run >= len => {
                    if tail.trim().is_empty() {
                        fence = None;
                    }
                    continue;
                }
                (Some(_), _) => continue,
                (None, Some(m)) if run >= 3 && (m == '~' || !tail.contains('`')) => {
                    fence = Some((m, run));
                    continue;
                }
                _ => {}
            }
        }
        let visible = without_html_comments(line, &mut in_comment);
        for found in line_refs(&without_inline_code(&visible), &url_prefix, host, own) {
            if found != *own && !refs.contains(&found) {
                refs.push(found);
            }
        }
    }
    refs
}

fn line_refs(line: &str, url_prefix: &str, host: &str, own: &PrRef) -> Vec<PrRef> {
    let mut found = Vec::new();
    let mut index = 0;
    while index < line.len() {
        let rest = &line[index..];
        let Some(ch) = rest.chars().next() else { break };
        if strip_prefix_ignore_case(rest, url_prefix).is_some() {
            if let Some(pr) = PrRef::parse_url(rest, host) {
                found.push(pr);
            }
            index += url_prefix.len();
            continue;
        }
        if ch == '#'
            && let Some(number) = leading_number(&rest[1..])
            && let Some(repo) = hash_repo(&line[..index], own)
        {
            found.push(PrRef::new(&repo, number));
        }
        index += ch.len_utf8();
    }
    found
}

fn hash_repo(before: &str, own: &PrRef) -> Option<String> {
    let start = before
        .char_indices()
        .rev()
        .take_while(|&(_, c)| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
        .last()
        .map_or(before.len(), |(i, _)| i);
    let name = &before[start..];
    let boundary = before[..start]
        .chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '['));
    if !boundary {
        return None;
    }
    if name.is_empty() {
        Some(own.repo.clone())
    } else if is_repo_full_name(name) {
        Some(name.to_ascii_lowercase())
    } else {
        None
    }
}

fn leading_number(text: &str) -> Option<u64> {
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let next = text[digits..].chars().next();
    if next.is_some_and(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    text[..digits].parse().ok().filter(|&n| n > 0)
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

fn without_html_comments(line: &str, in_comment: &mut bool) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    loop {
        if *in_comment {
            match rest.find("-->") {
                Some(end) => {
                    rest = &rest[end + 3..];
                    *in_comment = false;
                    out.push(' ');
                }
                None => return out,
            }
        } else {
            match rest.find("<!--") {
                Some(start) => {
                    out.push_str(&rest[..start]);
                    rest = &rest[start + 4..];
                    *in_comment = true;
                }
                None => {
                    out.push_str(rest);
                    return out;
                }
            }
        }
    }
}

fn without_inline_code(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        out.push_str(&rest[..start]);
        let run = rest[start..].chars().take_while(|&c| c == '`').count();
        let ticks = &rest[start..start + run];
        let after = &rest[start + run..];
        match find_closing(after, run) {
            Some(end) => {
                out.push(' ');
                rest = &after[end + run..];
            }
            None => {
                out.push_str(ticks);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn find_closing(text: &str, run: usize) -> Option<usize> {
    let mut offset = 0;
    while let Some(pos) = text[offset..].find('`') {
        let start = offset + pos;
        let len = text[start..].chars().take_while(|&c| c == '`').count();
        if len == run {
            return Some(start);
        }
        offset = start + len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own() -> PrRef {
        PrRef::new("nuria-tech/connect-server", 16)
    }

    fn refs(body: &str) -> Vec<PrRef> {
        body_pr_refs(body, "github.com", &own())
    }

    #[test]
    fn parse_short_accepts_owner_repo_number_and_lowercases() {
        assert_eq!(
            PrRef::parse_short("  Nuria-Tech/Web#88 "),
            Some(PrRef::new("nuria-tech/web", 88))
        );
    }

    #[test]
    fn parse_short_rejects_malformed_text() {
        for text in [
            "",
            "web#1",
            "a/b",
            "a/b#",
            "a/b#0",
            "a/b#-1",
            "a/b#1x",
            "a/b#99999999999999999999999",
            "#12",
            "a/b #1",
            "a/b# 1",
            "a/b#+1",
            "a/b/c#1",
            "https://github.com/a/b/pull/1",
        ] {
            assert_eq!(PrRef::parse_short(text), None, "{text}");
        }
    }

    #[test]
    fn finds_cross_repo_and_same_repo_refs() {
        assert_eq!(
            refs("Depende de nuria-tech/nuria-infra#124 e #17"),
            vec![
                PrRef::new("nuria-tech/nuria-infra", 124),
                PrRef::new("nuria-tech/connect-server", 17)
            ]
        );
    }

    #[test]
    fn urls_match_host_and_lowercase_repo() {
        let body = "https://github.com/Nuria-Tech/Web/pull/88";
        assert_eq!(refs(body), vec![PrRef::new("nuria-tech/web", 88)]);
        assert!(body_pr_refs(body, "ghe.acme.io", &own()).is_empty());
    }

    #[test]
    fn issue_urls_and_markdown_links_are_found() {
        assert_eq!(
            refs("[x](https://github.com/acme/api/issues/5)"),
            vec![PrRef::new("acme/api", 5)]
        );
    }

    #[test]
    fn skips_own_and_duplicates() {
        assert!(refs("#16").is_empty());
        assert_eq!(refs("#17 ... #17").len(), 1);
    }

    #[test]
    fn skips_code_and_lookalikes() {
        assert!(refs("```\n#99\n```").is_empty());
        assert!(refs("`#98`").is_empty());
        assert!(refs("&#123; foo#1 README.md#L10").is_empty());
    }

    fn same(number: u64) -> PrRef {
        PrRef::new("nuria-tech/connect-server", number)
    }

    #[test]
    fn crlf_line_endings_work() {
        assert_eq!(refs("a\r\n```\r\n#99\r\n```\r\n#5\r\n"), vec![same(5)]);
    }

    #[test]
    fn unclosed_fence_drops_the_rest() {
        assert_eq!(refs("#1\n```\n#2\n#3"), vec![same(1)]);
    }

    #[test]
    fn trailing_punctuation_is_ignored() {
        assert_eq!(refs("#12. #13, (#14)"), vec![same(12), same(13), same(14)]);
    }

    #[test]
    fn url_fragments_and_paths_resolve() {
        assert_eq!(
            refs("https://github.com/acme/api/pull/1#discussion_r1"),
            vec![PrRef::new("acme/api", 1)]
        );
    }

    #[test]
    fn html_comments_are_ignored() {
        assert_eq!(refs("<!-- closes #123 --> #4"), vec![same(4)]);
        assert_eq!(refs("a\n<!--\ncloses #123\n-->\n#4"), vec![same(4)]);
        assert!(refs("<!-- #1\n#2").is_empty());
    }

    #[test]
    fn inline_triple_backticks_do_not_open_a_fence() {
        assert_eq!(refs("```code``` #5"), vec![same(5)]);
    }

    #[test]
    fn tilde_fences_are_ignored() {
        assert_eq!(refs("~~~\n#99\n~~~\n#5"), vec![same(5)]);
    }

    #[test]
    fn refs_after_a_fence_are_found() {
        assert_eq!(refs("```\n#99\n```\n(#5)").len(), 1);
    }

    #[test]
    fn parse_url_handles_url_shapes_and_rejects_free_text() {
        assert_eq!(
            PrRef::parse_url("https://github.com/acme/api/pull/7", "github.com"),
            Some(PrRef::new("acme/api", 7))
        );
        assert_eq!(
            PrRef::parse_url("https://github.com/acme/api/issues/9", "github.com"),
            Some(PrRef::new("acme/api", 9))
        );
        assert_eq!(
            PrRef::parse_url("https://github.com/acme/api/pull/7/files", "github.com"),
            Some(PrRef::new("acme/api", 7))
        );
        assert_eq!(PrRef::parse_url("acme/api#7", "github.com"), None);
        assert_eq!(PrRef::parse_url("texto livre", "github.com"), None);
    }
}
