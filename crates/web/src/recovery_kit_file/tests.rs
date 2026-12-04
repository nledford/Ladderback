use super::*;

/// Thirteen groups of four Crockford characters, each with a letter, so no
/// group is found among the QR code's numbers.
fn seed() -> Vec<String> {
    "K7QM M9XD 2RTV 8HFA QW5N 5H2R 7K3Q 0T23 45P7 89AB CDEF GHJK MNPQ"
        .split(' ')
        .map(str::to_owned)
        .collect()
}

/// "Group n of 13", for each of the seed's groups.
fn group_names() -> Vec<String> {
    (1..=13)
        .map(|number| format!("Group {number} of 13"))
        .collect()
}

/// The file of `groups`, with words that hold markup.
fn file_of(groups: &[String]) -> Option<String> {
    file_named(groups, &group_names())
}

/// The file of `groups` named `names`.
fn file_named(groups: &[String], names: &[String]) -> Option<String> {
    let fingerprints = [(
        "Recovery key <fingerprint>".to_owned(),
        "5H2R-QW5N".to_owned(),
    )];
    let facts = [
        (
            "Address <of> the hub".to_owned(),
            "https://hub.example:8443".to_owned(),
        ),
        ("Made on".to_owned(), "2026-11-18".to_owned()),
    ];
    let steps = [
        "Run \"ladderback hub-recover\"".to_owned(),
        "Compare the hub's fingerprint".to_owned(),
    ];
    kit_file(&KitFile {
        lang: "en-US",
        dir: "ltr",
        title: "Recovery Kit – Ladderback",
        heading: "Recovery Kit",
        warning: "Print this kit & keep it safe",
        seed_heading: "Recovery seed",
        groups,
        group_names: names,
        qr_label: "QR code of the recovery seed above",
        fingerprints: &fingerprints,
        facts: &facts,
        steps_heading: "How to recover the hub",
        steps: &steps,
    })
}

/// `group` as a fingerprint's group draws it: one image per character,
/// named by that character alone.
fn spoken(group: &str) -> String {
    let characters: String = group
        .chars()
        .map(|character| {
            format!("<span role=\"img\" aria-label=\"{character}\">{character}</span>")
        })
        .collect();
    format!("<span class=\"fingerprint-group\">{characters}</span>")
}

/// The whole seed, its groups joined with no separator, upper case, and
/// `text` with every character but letters and digits dropped.
fn holds_seed(text: &str) -> bool {
    let compact: String = text
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase();
    compact.contains(&seed().concat()) || seed().iter().any(|group| text.contains(group.as_str()))
}

/// The text between `open` and the next `close` in `file`.
fn between<'a>(file: &'a str, open: &str, close: &str) -> &'a str {
    let after = file.split_once(open).map_or(file, |(_, after)| after);
    after.split_once(close).map_or(after, |(inside, _)| inside)
}

/// The file holds the seed in its 13 groups, in order, each once, marked
/// up as the page's fingerprint is: a group named "Group n of 13", spoken a
/// character at a time, the hyphens between groups hidden from a screen
/// reader.
#[test]
fn the_file_holds_the_seed_in_its_thirteen_groups_spoken_as_on_the_page() {
    let file = file_of(&seed()).expect("a file");
    let seed_list = between(&file, "<ol class=\"seed\"", "</ol>");
    let mut rest = seed_list;
    for (group, name) in seed().iter().zip(group_names()) {
        let item = format!(
            "<li><span role=\"group\" aria-label=\"{name}\" dir=\"ltr\" translate=\"no\" \
             class=\"fingerprint\">{}</span>",
            spoken(group)
        );
        let (_, after) = rest
            .split_once(&item)
            .unwrap_or_else(|| panic!("{group} missing, out of order or not spoken"));
        rest = after;
        assert_eq!(seed_list.matches(&spoken(group)).count(), 1, "{group}");
    }
    assert_eq!(
        seed_list
            .matches("<span aria-hidden=\"true\">-</span>")
            .count(),
        12
    );
}

/// The kit's fingerprints are spoken as on the page too, each named by its
/// term.
#[test]
fn the_files_fingerprints_are_spoken_as_on_the_page() {
    let file = file_of(&seed()).expect("a file");
    assert!(file.contains(&format!(
        "<dt>Recovery key &lt;fingerprint&gt;</dt><dd><span role=\"group\" \
         aria-label=\"Recovery key &lt;fingerprint&gt;\" dir=\"ltr\" translate=\"no\" \
         class=\"fingerprint\">{}<span aria-hidden=\"true\">-</span>{}</span></dd>",
        spoken("5H2R"),
        spoken("QW5N")
    )));
}

/// No script, and nothing that loads from elsewhere: no http(s) `src` or
/// `href`, no `@import`, no `url(`.
#[test]
fn the_file_holds_no_script_and_no_external_reference() {
    let file = file_of(&seed()).expect("a file").to_ascii_lowercase();
    for banned in [
        "<script",
        "src=",
        "href=",
        "@import",
        "url(",
        "<link",
        "<iframe",
        "<object",
        "<embed",
        "<img",
        "javascript:",
        "onclick",
        "onerror",
        "onload",
    ] {
        assert!(!file.contains(banned), "the file holds {banned:?}");
    }
}

/// A `<meta>` content security policy lets it load nothing but its inline
/// style and `data:` images.
#[test]
fn the_file_has_a_content_security_policy_that_loads_nothing() {
    let file = file_of(&seed()).expect("a file");
    assert!(file.contains(
        "<meta http-equiv=\"Content-Security-Policy\" \
         content=\"default-src 'none'; style-src 'unsafe-inline'; img-src data:\">"
    ));
    let head = between(&file, "<head>", "</head>");
    let policy = head.find("Content-Security-Policy").unwrap_or(usize::MAX);
    assert!(
        policy < head.find("<title>").unwrap_or(0),
        "the policy comes first"
    );
    assert!(head.contains(".kit-qr{forced-color-adjust:none;"), "{head}");
}

/// The seed is in its groups alone: not in the title, and in no name but
/// one character at a time, the QR code's text alternative included.
#[test]
fn the_seed_is_in_neither_the_title_nor_any_aria_label() {
    let file = file_of(&seed()).expect("a file");
    assert!(!holds_seed(between(&file, "<title>", "</title>")));
    for label in file.split("aria-label=\"").skip(1) {
        assert!(!holds_seed(between(label, "", "\"")), "{label}");
    }
    let svg = between(&file, "<figure>", "</figure>");
    assert!(svg.contains("role=\"img\""));
    assert!(!holds_seed(svg));
}

/// The file has the QR code of the seed, version 3, as inline SVG.
#[test]
fn the_file_holds_the_seeds_qr_code_inline() {
    let file = file_of(&seed()).expect("a file");
    let expected = Qr::of_seed(&seed())
        .expect("fits")
        .svg("QR code of the recovery seed above");
    assert!(file.contains(&expected));
}

/// Words that hold markup are written as text.
#[test]
fn the_files_words_are_written_as_text() {
    let file = file_of(&seed()).expect("a file");
    assert!(file.contains("Print this kit &amp; keep it safe"));
    assert!(file.contains("<dt>Address &lt;of&gt; the hub</dt>"));
    assert!(file.contains("Run &quot;ladderback hub-recover&quot;"));
    assert!(file.contains("Compare the hub&#39;s fingerprint"));
    assert!(file.contains("<html lang=\"en-US\" dir=\"ltr\">"));
}

/// No file holds a seed that isn't 13 groups of four Crockford characters.
#[test]
fn no_file_holds_a_seed_the_page_would_not_show() {
    assert_eq!(file_of(&seed()[..12]), None);
    let mut seed = seed();
    seed[0] = "K7Q<".to_owned();
    assert_eq!(file_of(&seed), None);
    assert_eq!(
        file_named(&self::seed(), &group_names()[..12]),
        None,
        "a group with no name"
    );
}

/// The file's name holds the day the kit was made.
#[test]
fn the_files_name_holds_the_day_the_kit_was_made() {
    assert_eq!(
        file_name("2026-11-18"),
        "ladderback-recovery-kit-2026-11-18.html"
    );
}
