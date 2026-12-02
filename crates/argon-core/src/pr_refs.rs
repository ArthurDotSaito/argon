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
    let mut fence: Option<usize> = None;
    for line in body.lines() {
        let trimmed = line.trim_start();
        let run = trimmed.chars().take_while(|&c| c == '`').count();
        match fence {
            Some(open) => {
                if run >= open && trimmed[run..].trim().is_empty() {
                    fence = None;
                }
                continue;
            }
            None if run >= 3 => {
                fence = Some(run);
                continue;
            }
            None => {}
        }
        for found in line_refs(&without_inline_code(line), &url_prefix, host, own) {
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

    #[test]
    fn refs_after_a_fence_are_found() {
        assert_eq!(refs("```\n#99\n```\n(#5)").len(), 1);
    }

    #[test]
    fn parse_url_accepts_only_pull_urls() {
        assert_eq!(
            PrRef::parse_url("https://github.com/acme/api/pull/7", "github.com"),
            Some(PrRef::new("acme/api", 7))
        );
        assert_eq!(PrRef::parse_url("acme/api#7", "github.com"), None);
        assert_eq!(PrRef::parse_url("texto livre", "github.com"), None);
    }
}
