//! The Recovery Kit's Download: one self-contained HTML file that prints as
//! the kit (decision 121, "The Recovery Kit"). The page makes it from the
//! kit it shows, once the hub answered that it recorded the Download as a
//! view, and saves it from memory; no server sends it. It holds no script
//! and no external reference, and its content security policy lets it load
//! nothing but its own inline style and `data:` images. The seed is in its
//! groups and its QR code alone: not in its title and not in any
//! `aria-label` (I4).

use crate::qr::{QR_STYLE, Qr};
use crate::recovery_kit::seed_groups;

/// The file's content security policy, in a `<meta>`, since a file opened
/// from a disk has no headers.
pub(crate) const CONTENT_SECURITY_POLICY: &str =
    "default-src 'none'; style-src 'unsafe-inline'; img-src data:";

/// The file's style: plain black on white, the groups on a line that wraps
/// between them, and the QR code beside nothing that could shrink it.
const STYLE: &str = "body{font-family:system-ui,sans-serif;color:#000;background:#fff;\
max-inline-size:40rem;margin:2rem auto;padding:0 1rem;line-height:1.5}\
ol.seed{display:flex;flex-wrap:wrap;list-style:none;padding:0;font-size:1.25rem;\
font-family:ui-monospace,monospace}dt{font-weight:bold}dd{margin:0 0 .5rem}\
figure{margin:1rem 0}";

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
    todo!("{made_on}")
}

/// The file of `kit`; none when its seed isn't 13 groups of four Crockford
/// characters, so no file holds a seed the page wouldn't show.
pub(crate) fn kit_file(kit: &KitFile<'_>) -> Option<String> {
    todo!("{kit:?}")
}

#[cfg(test)]
mod tests;
