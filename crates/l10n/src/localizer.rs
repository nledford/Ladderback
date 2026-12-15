//! The localizer: formats catalog messages in a chain of locales and renders
//! the API's codes (technical design §8.4).

use std::borrow::Cow;
use std::fmt;

use api::{ErrorCode, MsgArg, WarningCode};
use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use unic_langid::LanguageIdentifier;

use crate::args::{MAX_ARGS, clamp_text, duration_parts, size_parts};
use crate::catalog::{Catalog, Offer};
use crate::locale::{negotiate, source};
use crate::pseudo::{self, Pseudo};
use crate::{Direction, MessageId, code, format, msg};

type Bundle = FluentBundle<FluentResource>;

/// The attribute of a code's message that shows the sender's detail.
const WITH_DETAIL: &str = "with-detail";

/// What an optional argument the sender left out is bound to, so that a
/// message can choose its wording on it (`[none]`).
const ABSENT: &str = "none";

/// The largest count a Fluent number holds exactly: it is an `f64`, which
/// counts every integer up to 2^53.
const MAX_EXACT_COUNT: u64 = 1 << 53;

/// Unicode's first-strong and pop isolates, which Fluent puts around values.
const ISOLATION_MARKS: [char; 2] = ['\u{2068}', '\u{2069}'];

/// A message as shown, and what went wrong while making it.
///
/// Rendering never fails: a message the catalogs lack is shown as its ID, an
/// argument nobody supplied as its name. Each such slip is one entry in
/// [`problems`](Formatted::problems), so a test, or a log line, can tell a
/// clean rendering from a degraded one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Formatted {
    text: String,
    problems: Vec<String>,
}

impl Formatted {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    pub fn into_text(self) -> String {
        self.text
    }
}

impl fmt::Display for Formatted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// Formats messages in a chain of locales that always ends in `en-US`. It
/// holds parsed catalogs only and does no I/O, so one is shared freely
/// between threads.
///
/// A message is looked up locale by locale, best first, so a translation may
/// leave messages out. The helper messages `size` and `duration`, which
/// arrange the parts of a [`MsgArg::Bytes`] or [`MsgArg::DurationMs`], are
/// looked up from the locale that formats the message onward.
///
/// A development build can be asked for a pseudolocale, `en-XA` or `ar-XB`.
/// It is the `en-US` catalog with its text transformed, and it stands in for
/// `en-US` in the chain: `[de, ar-XB, en-US]`, where `ar-XB` has every
/// message `en-US` has. What is asked for after a pseudolocale is not
/// reached, and a build without the `pseudo` feature has none.
pub struct Localizer {
    locales: Vec<LanguageIdentifier>,
    bundles: Vec<Bundle>,
    /// Whether the host the bundles were built with writes a locale's
    /// instants ([`format::writes_instants`]).
    writes: fn(&LanguageIdentifier) -> bool,
}

impl fmt::Debug for Localizer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Localizer")
            .field("locales", &self.locales)
            .finish_non_exhaustive()
    }
}

impl Localizer {
    /// A localizer for the `preferences`, best first, over the embedded
    /// catalogs this build offers ([`offered`](Self::offered)). Locales
    /// without a catalog are left out, and `en-US` is added last, so every
    /// message has an answer.
    pub fn new(preferences: &[LanguageIdentifier]) -> Self {
        Self::offered(preferences, crate::catalog::catalogs())
    }

    /// The same over every one of `catalogs`, which tests use to bring a
    /// catalog of their own. Without an `en-US` catalog among them nothing
    /// ends the chain, and a message no locale has is shown as its ID.
    pub fn from_catalogs(preferences: &[LanguageIdentifier], catalogs: &[Catalog]) -> Self {
        Self::on::<format::Active>(preferences, catalogs, Offer::Every)
    }

    /// The same over the catalogs among `catalogs` that this build offers
    /// (technical design §8.4, decision 101): a development build offers
    /// every one, a release build only those `offered-locales.txt` lists.
    pub fn offered(preferences: &[LanguageIdentifier], catalogs: &[Catalog]) -> Self {
        Self::on::<format::Active>(preferences, catalogs, Offer::BUILD)
    }

    /// The same, with host `H` writing numbers and instants (a test builds a
    /// localizer without one), over the catalogs `offer` includes.
    pub(crate) fn on<H: format::Host>(
        preferences: &[LanguageIdentifier],
        catalogs: &[Catalog],
        offer: Offer,
    ) -> Self {
        let known: Vec<(LanguageIdentifier, &Catalog)> = catalogs
            .iter()
            .filter(|catalog| offer.includes(catalog.tag))
            .filter_map(|catalog| Some((catalog.tag.parse().ok()?, catalog)))
            .collect();
        let tags: Vec<LanguageIdentifier> = known.iter().map(|(tag, _)| tag.clone()).collect();
        let (asked, pseudo) = pseudo::split(preferences);
        let mut locales = Vec::new();
        let mut bundles = Vec::new();
        for locale in negotiate(asked, &tags) {
            if let Some((_, catalog)) = known.iter().find(|(tag, _)| *tag == locale) {
                // A pseudolocale is looked up where `en-US` would be, ahead of
                // it. Without an `en-US` catalog there is nothing to transform.
                if let Some(pseudo) = pseudo.filter(|_| locale == source()) {
                    bundles.push(pseudo_bundle::<H>(pseudo, &locale, catalog));
                    locales.push(pseudo.tag());
                }
                bundles.push(new_bundle::<H>(&locale, catalog));
                locales.push(locale);
            }
        }
        Self {
            locales,
            bundles,
            writes: format::writes_instants::<H>,
        }
    }

    /// Whether a value put into a message is wrapped in Unicode isolation
    /// marks (U+2068, U+2069), as Fluent does by default. Off by default: a
    /// terminal, and a log line, would show the marks as stray characters.
    /// An interface that mixes right-to-left text into a message turns it on.
    pub fn with_isolation(mut self, isolate: bool) -> Self {
        for bundle in &mut self.bundles {
            bundle.set_use_isolating(isolate);
        }
        self
    }

    /// The locales messages are looked up in, best first; ends with `en-US`.
    pub fn locales(&self) -> &[LanguageIdentifier] {
        &self.locales
    }

    /// The language a page shown in this localizer's first locale declares
    /// in its `lang` attribute. That locale, except that the pseudolocale
    /// `ar-XB` declares `ar`, so that a right-to-left page is tested as one.
    /// `en-US` when the localizer has no catalog at all.
    pub fn language(&self) -> LanguageIdentifier {
        match self.locales.first() {
            Some(first) => Pseudo::from_tag(first).map_or_else(|| first.clone(), Pseudo::language),
            None => source(),
        }
    }

    /// The direction text of [`language`](Self::language) runs, for the
    /// page's `dir` attribute.
    pub fn direction(&self) -> Direction {
        Direction::of(&self.language())
    }

    /// Whether the host (the browser's `Intl`, or ICU4X) writes the
    /// instants of every locale this localizer looks messages up in. Where
    /// it doesn't, an instant is written plainly, read in UTC and labeled
    /// so (§8.4): a page that shows a clock reading rather than an instant
    /// writes that reading itself there (§16, decision 56).
    pub fn writes_instants(&self) -> bool {
        // A pseudolocale's bundle is in the locale of its source.
        self.bundles
            .iter()
            .flat_map(|bundle| &bundle.locales)
            .all(|locale| (self.writes)(locale))
    }

    /// The message `id`, with `args` for its variables. At most 32 arguments
    /// are read, and a text argument is cut at 16 KiB.
    pub fn message(&self, id: MessageId, args: &[(&str, MsgArg)]) -> Formatted {
        self.render(id, &[], args, None)
    }

    /// The text of an error code. A `detail` is text the sender can't
    /// translate, such as an operating system's message: it goes where the
    /// message puts `{ $detail }`, and the message's `.with-detail` form is
    /// used when there is one. A detail wins over an argument named `detail`,
    /// and a blank detail is no detail. An argument the code declares
    /// optional that the sender left out is the text `none`.
    pub fn error(
        &self,
        code: ErrorCode,
        args: &[(&str, MsgArg)],
        detail: Option<&str>,
    ) -> Formatted {
        self.render(code::error_message(code), code.args(), args, detail)
    }

    /// The text of a warning code; see [`Localizer::error`].
    pub fn warning(
        &self,
        code: WarningCode,
        args: &[(&str, MsgArg)],
        detail: Option<&str>,
    ) -> Formatted {
        self.render(code::warning_message(code), code.args(), args, detail)
    }

    fn render(
        &self,
        id: MessageId,
        declared: &[api::ArgSpec],
        args: &[(&str, MsgArg)],
        detail: Option<&str>,
    ) -> Formatted {
        let mut problems = Vec::new();
        // A blank detail is no detail: it would leave a dangling colon.
        let detail = detail.filter(|text| !text.trim().is_empty());
        let with_detail = detail
            .and_then(|_| self.locate(id.as_str(), Some(WITH_DETAIL)))
            .map(|index| (index, Some(WITH_DETAIL)));
        let found =
            with_detail.or_else(|| self.locate(id.as_str(), None).map(|index| (index, None)));
        let text = match found {
            Some((index, attribute)) => {
                // Only the first arguments are read. An optional argument the
                // sender left out is the text `none`, so a message can choose.
                let read = args.get(..MAX_ARGS).unwrap_or(args);
                let mut all = read.to_vec();
                all.extend(
                    declared
                        .iter()
                        .filter(|spec| {
                            spec.optional && !read.iter().any(|(name, _)| *name == spec.name)
                        })
                        .map(|spec| (spec.name, MsgArg::Text(ABSENT.to_owned()))),
                );
                self.format(index, id.as_str(), attribute, &all, detail, &mut problems)
            }
            None => {
                problems.push(format!("message not found: {}", id.as_str()));
                id.as_str().to_owned()
            }
        };
        Formatted { text, problems }
    }

    /// The first locale that has `id`: its attribute, or its value.
    fn locate(&self, id: &str, attribute: Option<&str>) -> Option<usize> {
        self.bundles.iter().position(|bundle| {
            bundle
                .get_message(id)
                .is_some_and(|message| match attribute {
                    Some(name) => message.get_attribute(name).is_some(),
                    None => message.value().is_some(),
                })
        })
    }

    fn format(
        &self,
        index: usize,
        id: &str,
        attribute: Option<&str>,
        args: &[(&str, MsgArg)],
        detail: Option<&str>,
        problems: &mut Vec<String>,
    ) -> String {
        let Some(bundle) = self.bundles.get(index) else {
            return id.to_owned();
        };
        let Some(message) = bundle.get_message(id) else {
            return id.to_owned();
        };
        let pattern = match attribute {
            Some(name) => message
                .get_attribute(name)
                .map(|attribute| attribute.value()),
            None => message.value(),
        };
        let Some(pattern) = pattern else {
            return id.to_owned();
        };
        let mut fluent_args = FluentArgs::new();
        for (name, arg) in args {
            fluent_args.set(*name, self.value(index, arg, problems));
        }
        if let Some(detail) = detail {
            fluent_args.set("detail", FluentValue::String(clamp_text(detail)));
        }
        let mut errors = Vec::new();
        let text = bundle
            .format_pattern(pattern, Some(&fluent_args), &mut errors)
            .into_owned();
        problems.extend(errors.iter().map(ToString::to_string));
        text
    }

    /// A message argument as a Fluent value. A number stays a number, so
    /// plural selectors work, and the bundle's host writes it; an instant
    /// stays an instant for `DATETIME` and the host to write; sizes and
    /// durations are written by the catalog's helper messages, then passed on
    /// as text; text is never taken for a number. A count past
    /// [`MAX_EXACT_COUNT`] is text too, so its digits are exact, and it
    /// selects the `other` plural form.
    fn value<'a>(
        &self,
        from: usize,
        arg: &'a MsgArg,
        problems: &mut Vec<String>,
    ) -> FluentValue<'a> {
        match arg {
            MsgArg::Count(count) if *count <= MAX_EXACT_COUNT => FluentValue::from(*count),
            MsgArg::Count(count) => FluentValue::String(Cow::Owned(count.to_string())),
            MsgArg::Text(text) => FluentValue::String(clamp_text(text)),
            MsgArg::Bytes(bytes) => {
                let (value, unit) = size_parts(*bytes);
                let parts = [
                    ("value", FluentValue::from(value)),
                    ("unit", FluentValue::String(Cow::Borrowed(unit.key()))),
                ];
                FluentValue::String(Cow::Owned(self.helper(from, msg::SIZE, &parts, problems)))
            }
            MsgArg::DurationMs(milliseconds) => {
                let duration = duration_parts(*milliseconds);
                let mut parts = vec![("form", FluentValue::String(Cow::Borrowed(duration.form())))];
                parts.extend(
                    duration
                        .parts()
                        .into_iter()
                        .map(|(name, part)| (name, FluentValue::from(part))),
                );
                FluentValue::String(Cow::Owned(self.helper(
                    from,
                    msg::DURATION,
                    &parts,
                    problems,
                )))
            }
            MsgArg::Timestamp { utc_ms, zone } => {
                FluentValue::Custom(Box::new(format::Timestamp::new(*utc_ms, zone.clone())))
            }
        }
    }

    /// Formats the helper message `id` in the first locale from `from` on
    /// that has it. Its isolation marks are dropped: the placeable it is
    /// passed to isolates the whole text once.
    fn helper(
        &self,
        from: usize,
        id: MessageId,
        args: &[(&str, FluentValue<'_>)],
        problems: &mut Vec<String>,
    ) -> String {
        for bundle in self.bundles.iter().skip(from) {
            let Some(pattern) = bundle
                .get_message(id.as_str())
                .and_then(|message| message.value())
            else {
                continue;
            };
            let mut fluent_args = FluentArgs::with_capacity(args.len());
            for (name, value) in args {
                fluent_args.set(*name, value.clone());
            }
            let mut errors = Vec::new();
            let text = bundle.format_pattern(pattern, Some(&fluent_args), &mut errors);
            problems.extend(errors.iter().map(ToString::to_string));
            return text.replace(ISOLATION_MARKS, "");
        }
        problems.push(format!("message not found: {}", id.as_str()));
        id.as_str().to_owned()
    }
}

fn new_bundle<H: format::Host>(locale: &LanguageIdentifier, catalog: &Catalog) -> Bundle {
    let mut bundle = FluentBundle::new_concurrent(vec![locale.clone()]);
    bundle.set_use_isolating(false);
    // `NUMBER` keeps a count numeric, so plural selectors work. An error only
    // means it was already added.
    let _ = bundle.add_builtins();
    format::install::<H, _>(&mut bundle);
    for source in catalog.sources {
        // The catalog tests keep every file clean. A bundle in the field
        // takes what parses, and the first of an ID defined twice.
        let resource = FluentResource::try_new(source.text.to_owned())
            .unwrap_or_else(|(resource, _)| resource);
        let _ = bundle.add_resource(resource);
    }
    bundle
}

/// The bundle of a pseudolocale: the catalog of the source locale, in that
/// locale, so that its plural rules are English's, with every text of it run
/// through the pseudolocale's transform.
fn pseudo_bundle<H: format::Host>(
    pseudo: Pseudo,
    source: &LanguageIdentifier,
    catalog: &Catalog,
) -> Bundle {
    let mut bundle = new_bundle::<H>(source, catalog);
    bundle.set_transform(Some(pseudo.transform()));
    bundle
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without a host, an instant is written plainly, read in UTC, and the
    /// localizer says so, for a page that shows another clock's reading.
    #[test]
    fn a_localizer_whose_host_writes_no_instants_says_so() {
        let en_us = vec![source()];
        let plain =
            Localizer::on::<format::NoHost>(&en_us, crate::catalog::catalogs(), Offer::Every);
        assert!(!plain.writes_instants());
        assert!(Localizer::from_catalogs(&en_us, crate::catalog::catalogs()).writes_instants());
    }

    /// A damaged prune tells the person explicitly that it deleted nothing,
    /// before the check and repair guidance (#2167).
    #[test]
    fn a_damaged_prune_says_nothing_was_deleted() {
        let localizer = Localizer::new(&[source()]);
        let text = localizer
            .error(
                ErrorCode::PruneRefusedRepositoryDamaged,
                &[],
                Some("Tree ID `5ca1ab1e` not found in index"),
            )
            .into_text();
        assert!(text.contains("Nothing was marked or deleted"), "{text}");
        assert!(text.contains("Check the repository"), "{text}");
    }
}
