const HIDDEN_INFOS: [&str; 3] = ["argon-findings", "argon-plan", "argon-comment"];

fn fence(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start();
    let ticks = trimmed.chars().take_while(|ch| *ch == '`').count();
    (ticks >= 3).then(|| (ticks, trimmed[ticks..].trim()))
}

pub fn hide_output_blocks(text: &str) -> String {
    let mut out = Vec::new();
    let mut hidden: Option<usize> = None;
    for line in text.split('\n') {
        match (hidden, fence(line)) {
            (Some(open), Some((ticks, info))) if ticks >= open && info.is_empty() => hidden = None,
            (Some(_), _) => {}
            (None, Some((ticks, info)))
                if HIDDEN_INFOS.iter().any(|prefix| info.starts_with(prefix)) =>
            {
                hidden = Some(ticks)
            }
            (None, _) => out.push(line),
        }
    }
    out.join("\n").trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findings_block_is_hidden_and_the_rest_kept() {
        let text =
            "Resumo.\n\n```rust\nfn a() {}\n```\n\n```argon-findings-abc\n[{\"x\":1}]\n```\nFim.";
        assert_eq!(
            hide_output_blocks(text),
            "Resumo.\n\n```rust\nfn a() {}\n```\n\nFim."
        );
    }

    #[test]
    fn plan_block_is_hidden_like_findings() {
        let text = "Pronto.\n````argon-plan-n\n## Passos\n```rust\nfn a() {}\n```\n````\nFim.";
        assert_eq!(hide_output_blocks(text), "Pronto.\nFim.");
    }

    #[test]
    fn unterminated_block_hides_the_streaming_tail() {
        let text = "Achei 2 pontos.\n````argon-findings-n\n[{\"severity\":";
        assert_eq!(hide_output_blocks(text), "Achei 2 pontos.");
    }

    #[test]
    fn comment_block_with_inner_code_fences_is_hidden() {
        let text = "Veredito abaixo.

````argon-comment-n
verdict: comment

Troque:
```rust
fn a() {}
```
````

```argon-findings-n
[]
```
Fim.";
        assert_eq!(
            hide_output_blocks(text),
            "Veredito abaixo.


Fim."
        );
    }

    #[test]
    fn unterminated_comment_block_hides_the_streaming_tail() {
        let text = "Pronto.
````argon-comment-n
verdict: approve

Texto
```rust
fn a()";
        assert_eq!(hide_output_blocks(text), "Pronto.");
    }

    #[test]
    fn plain_text_is_untouched() {
        assert_eq!(hide_output_blocks("sem blocos"), "sem blocos");
    }
}
