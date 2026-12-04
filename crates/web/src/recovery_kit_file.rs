//! The Recovery Kit's Download: one self-contained HTML file that prints as
//! the kit (decision 121, "The Recovery Kit"). The page makes it from the
//! kit it shows, once the hub answered that it recorded the Download as a
//! view, and saves it from memory; no server sends it. It holds no script
//! and no external reference, and its content security policy lets it load
//! nothing but its own inline style and `data:` images. The seed is in its
//! groups and its QR code alone: not in its title, and no name holds more
//! than one of its characters (I4). The seed's groups and the fingerprints
//! are marked up as the page's [`Fingerprint`](crate::components::Fingerprint)
//! draws them, so a screen reader speaks them a character at a time.

use crate::components::fingerprint::rules::groups as fingerprint_groups;
use crate::qr::{QR_STYLE, Qr};
use crate::recovery_kit::seed_groups;

/// The file's content security policy, in a `<meta>`, since a file opened
/// from a disk has no headers.
pub(crate) const CONTENT_SECURITY_POLICY: &str =
    "default-src 'none'; style-src 'unsafe-inline'; img-src data:";

/// The file's style: plain black on white, the groups on a line that wraps
/// between them and never inside one, and the QR code beside nothing that
/// could shrink it.
const STYLE: &str = "body{font-family:system-ui,sans-serif;color:#000;background:#fff;\
max-inline-size:40rem;margin:2rem auto;padding:0 1rem;line-height:1.5}\
ol.seed{display:flex;flex-wrap:wrap;list-style:none;padding:0;font-size:1.25rem;\
font-family:ui-monospace,monospace}dt{font-weight:bold}dd{margin:0 0 .5rem}\
.fingerprint{font-family:ui-monospace,monospace}\
.fingerprint-group{display:inline-block;white-space:nowrap}figure{margin:1rem 0}";

/// What the file says, in the page's language, and the kit's data.
#[derive(Clone, Debug)]
pub(crate) struct KitFile<'a> {
    /// The page's language tag, as `<html lang>` has it.
    pub(crate) lang: &'a str,
    /// `ltr` or `rtl`.
    pub(crate) dir: &'a str,
    pub(crate) title: &'a str,
    pub(crate) heading: &'a str,
    pub(crate) warning: &'a str,
    pub(crate) seed_heading: &'a str,
    /// The seed's 13 groups.
    pub(crate) groups: &'a [String],
    /// Each group's name, as "Group 1 of 13", in the groups' order.
    pub(crate) group_names: &'a [String],
    /// The QR code's text alternative, which holds none of the seed.
    pub(crate) qr_label: &'a str,
    /// The kit's fingerprints: each term, which names it, and its value.
    pub(crate) fingerprints: &'a [(String, String)],
    /// The kit's other lines: each term and its value.
    pub(crate) facts: &'a [(String, String)],
    pub(crate) steps_heading: &'a str,
    pub(crate) steps: &'a [String],
}

/// `text` written for HTML's text and attribute values.
pub(crate) fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(character),
        }
    }
    out
}

/// The file's name for a kit made on `made_on`, as `2026-11-18`.
pub(crate) fn file_name(made_on: &str) -> String {
    format!("ladderback-recovery-kit-{made_on}.html")
}

/// The fingerprint `value` named `name`, as
/// [`Fingerprint`](crate::components::Fingerprint) draws it: a group named
/// `name`, then one image per character named by that character alone, its
/// groups of four kept whole, the hyphens between them hidden from a screen
/// reader, left to right in every language.
fn fingerprint(value: &str, name: &str) -> String {
    let drawn = fingerprint_groups(value);
    let last = drawn.len().saturating_sub(1);
    let mut out = format!(
        "<span role=\"group\" aria-label=\"{}\" dir=\"ltr\" translate=\"no\" \
         class=\"fingerprint\">",
        escaped(name)
    );
    for (place, group) in drawn.iter().enumerate() {
        out.push_str("<span class=\"fingerprint-group\">");
        for character in group.chars() {
            let said = escaped(&character.to_string());
            out.push_str(&format!(
                "<span role=\"img\" aria-label=\"{said}\">{said}</span>"
            ));
        }
        out.push_str("</span>");
        if place < last {
            out.push_str(HYPHEN);
        }
    }
    out.push_str("</span>");
    out
}

/// The hyphen between two groups, hidden from a screen reader.
const HYPHEN: &str = "<span aria-hidden=\"true\">-</span>";

/// The file of `kit`; none when its seed isn't 13 groups of four Crockford
/// characters, or a group has no name, so no file holds a seed the page
/// wouldn't show.
pub(crate) fn kit_file(kit: &KitFile<'_>) -> Option<String> {
    let groups = seed_groups(kit.groups)?;
    let qr = Qr::of_seed(groups)?;
    if kit.group_names.len() != groups.len() {
        return None;
    }
    let last = groups.len().saturating_sub(1);
    let seed: String = groups
        .iter()
        .zip(kit.group_names)
        .enumerate()
        .map(|(place, (group, name))| {
            let hyphen = if place < last { HYPHEN } else { "" };
            format!("<li>{}{hyphen}</li>", fingerprint(group, name))
        })
        .collect();
    let fingerprints = kit.fingerprints.iter().map(|(term, value)| {
        format!(
            "<dt>{}</dt><dd>{}</dd>",
            escaped(term),
            fingerprint(value, term)
        )
    });
    let others = kit.facts.iter().map(|(term, value)| {
        format!(
            "<dt>{}</dt><dd><bdi translate=\"no\">{}</bdi></dd>",
            escaped(term),
            escaped(value)
        )
    });
    let facts: String = fingerprints.chain(others).collect();
    let steps: String = kit
        .steps
        .iter()
        .map(|step| format!("<li>{}</li>", escaped(step)))
        .collect();
    Some(format!(
        "<!DOCTYPE html>\n<html lang=\"{lang}\" dir=\"{dir}\"><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{CONTENT_SECURITY_POLICY}\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <meta name=\"referrer\" content=\"no-referrer\">\
         <title>{title}</title><style>{STYLE}{QR_STYLE}</style></head><body><main>\
         <h1>{heading}</h1><p><strong>{warning}</strong></p>\
         <h2 id=\"seed\">{seed_heading}</h2><ol class=\"seed\" aria-labelledby=\"seed\">{seed}</ol>\
         <figure>{qr}</figure><dl>{facts}</dl>\
         <h2 id=\"steps\">{steps_heading}</h2><ol aria-labelledby=\"steps\">{steps}</ol>\
         </main></body></html>\n",
        lang = escaped(kit.lang),
        dir = escaped(kit.dir),
        title = escaped(kit.title),
        heading = escaped(kit.heading),
        warning = escaped(kit.warning),
        seed_heading = escaped(kit.seed_heading),
        qr = qr.svg(kit.qr_label),
        steps_heading = escaped(kit.steps_heading),
    ))
}

#[cfg(test)]
mod tests;
