//! The footer as the browser build draws it (components §4.5), run by
//! `just test-wasm` under Node: Node has no DOM, so the footer is rendered to
//! HTML, which is the markup the page mounts.

use std::sync::Arc;

use l10n::Localizer;
use leptos::prelude::*;
use wasm_bindgen_test::wasm_bindgen_test;

use crate::components::Footer;
use crate::page_width::PageWidth;

const VERSION: &str = "0.7.0+0af3c4e";

/// The footer's markup in `locale`, the page's localizer isolating values as
/// the page's does.
fn footer_html(locale: &str) -> String {
    let localizer =
        Arc::new(Localizer::new(&[locale.parse().expect("a locale")]).with_isolation(true));
    Owner::new().with(|| {
        view! { <Footer localizer=localizer version=Some(VERSION.to_owned()) width=PageWidth::Narrow /> }
        .to_html()
    })
}

/// The words of `html`, its tags and comments left out.
fn words(html: &str) -> String {
    let mut words = String::new();
    let mut in_tag = false;
    for char in html.chars() {
        match char {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => words.push(char),
            _ => {}
        }
    }
    words
}

#[wasm_bindgen_test]
fn the_footers_version_copies_as_it_reads_with_no_isolation_marks_in_a_bdi_of_its_own() {
    for locale in ["en-US", "ar-XB"] {
        let html = footer_html(locale);
        assert!(
            !html.contains(['\u{2068}', '\u{2069}']),
            "{locale}: isolation marks in the footer: {html:?}"
        );
        assert!(
            html.contains(&format!("<bdi translate=\"no\">{VERSION}</bdi>")),
            "{locale}: the version stands in a <bdi> of its own: {html:?}"
        );
    }
    assert_eq!(
        words(&footer_html("en-US")).trim(),
        format!("Version {VERSION}")
    );
}
