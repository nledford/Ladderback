//! A check's findings without rustic's advice to run a command (#2180; §16,
//! decision 51). rustic ends some findings with advice to run `rustic repair
//! index` or `prune`, which I5 forbids on a repository Ladderback maintains:
//! the worker sends each finding's words without it ([`without_advice`]),
//! and an operation's detail cuts it again from a finding recorded before.

use std::borrow::Cow;

/// How rustic_core begins an error of its own written out whole, inside a
/// finding's words.
const RUSTIC_ERROR: &str = "`rustic_core` experienced an error related to `";

/// What, in lowercase, marks a sentence of rustic's words as advice to run a
/// command, or as rustic's own boilerplate, which names it.
const ADVICE: [&str; 9] = [
    "rustic",
    "restic",
    "to repair",
    "repair index",
    "run prune",
    "run `",
    "run '",
    "please run",
    "try to run",
];

/// rustic's words for a finding without any advice to run a command: what
/// follows "To repair:" is cut, an error of rustic_core's written out whole
/// keeps only its message, and any sentence that names rustic or restic, or
/// says to run something, is left out. What is left is joined into one line.
/// A finding whose every sentence is advice comes out empty, and a message
/// that shows a detail then shows none.
pub fn without_advice(text: &str) -> String {
    let text = text
        .find("To repair:")
        .map_or(text, |at| text.get(..at).unwrap_or(text));
    let text = rustic_message(text);
    sentences(&text)
        .filter(|sentence| {
            let lower = sentence.to_lowercase();
            !ADVICE.iter().any(|advice| lower.contains(advice))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` with an error of rustic_core's written out whole, which runs to
/// its context, its causes and where to report it, cut to its message.
fn rustic_message(text: &str) -> Cow<'_, str> {
    let Some(at) = text.find(RUSTIC_ERROR) else {
        return Cow::Borrowed(text);
    };
    let before = text.get(..at).unwrap_or_default();
    let message = text
        .get(at..)
        .and_then(|rest| rest.split_once("\nMessage:\n"))
        .map_or("", |(_, rest)| {
            rest.split("\n\n").next().unwrap_or_default()
        });
    Cow::Owned(format!("{before}{message}"))
}

/// The sentences of `text`: each line, cut after a `.`, `!` or `?` that ends
/// a sentence, trimmed, the empty ones left out.
fn sentences(text: &str) -> impl Iterator<Item = &str> {
    text.lines().flat_map(|line| {
        let mut sentences = Vec::new();
        let mut start = 0;
        let mut chars = line.char_indices().peekable();
        while let Some((at, ch)) = chars.next() {
            let ends = matches!(ch, '.' | '!' | '?')
                && chars.peek().is_none_or(|(_, next)| next.is_whitespace());
            if ends {
                let end = at.saturating_add(ch.len_utf8());
                sentences.extend(line.get(start..end));
                start = end;
            }
        }
        sentences.extend(line.get(start..));
        sentences
            .into_iter()
            .map(str::trim)
            .filter(|sentence| !sentence.is_empty())
    })
}

#[cfg(test)]
mod tests;
