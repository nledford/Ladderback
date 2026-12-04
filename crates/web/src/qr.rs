//! The Recovery Kit's QR code of the seed, drawn as inline SVG from the
//! encoder's module matrix (decision 121, "The Recovery Kit" and "The QR
//! code"), the one drawing the kit's page and its Download share: black on
//! white whatever the theme, a quiet zone of 4 modules, `crispEdges` and
//! `forced-color-adjust: none`, so no theme or high-contrast mode repaints
//! it. It fetches nothing. Its text alternative is the caller's and never
//! holds the seed (I4).

use qrcode::{Color, EcLevel, QrCode};

use crate::recovery_kit_file::escaped;

/// The light modules around the code that a reader needs to find it.
pub(crate) const QUIET_ZONE: usize = 4;

/// The CSS pixels of a module, at least the 4 decision 121 asks for.
const MODULE_PX: usize = 5;

/// The class of the code's `<svg>`.
pub(crate) const QR_CLASS: &str = "kit-qr";

/// The code's style, kept out of a `style` attribute, which the page's
/// content security policy refuses: the page's style.css holds the same
/// rule, and the kit's file this. No high-contrast mode repaints it, and it
/// shrinks to fit a narrow screen.
pub(crate) const QR_STYLE: &str =
    ".kit-qr{forced-color-adjust:none;max-inline-size:100%;block-size:auto;background:#fff}";

/// A QR code, as its modules a side and one SVG path of its dark modules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Qr {
    modules: usize,
    path: String,
}

impl Qr {
    /// The code of `text`, at level L; none when `text` doesn't fit a code.
    pub(crate) fn of(text: &str) -> Option<Self> {
        let code = QrCode::with_error_correction_level(text, EcLevel::L).ok()?;
        let modules = code.width();
        let colors = code.to_colors();
        let mut path = String::new();
        for (y, row) in colors.chunks(modules).enumerate() {
            let mut x = 0;
            for run in row.chunk_by(|a, b| a == b) {
                if run.first() == Some(&Color::Dark) {
                    let length = run.len();
                    path.push_str(&format!(
                        "M{} {}h{length}v1h-{length}z",
                        x + QUIET_ZONE,
                        y + QUIET_ZONE
                    ));
                }
                x += run.len();
            }
        }
        Some(Self { modules, path })
    }

    /// The code of the seed's `groups` joined by hyphens, as the kit
    /// writes them.
    pub(crate) fn of_seed(groups: &[String]) -> Option<Self> {
        Self::of(&groups.join("-"))
    }

    /// The code as an `<svg>` element named `label`, its quiet zone
    /// included, of the class [`QR_CLASS`], which [`QR_STYLE`] styles.
    pub(crate) fn svg(&self, label: &str) -> String {
        let side = self.modules + 2 * QUIET_ZONE;
        let px = side * MODULE_PX;
        format!(
            "<svg viewBox=\"0 0 {side} {side}\" width=\"{px}\" height=\"{px}\" role=\"img\" \
             aria-label=\"{label}\" shape-rendering=\"crispEdges\" class=\"{QR_CLASS}\">\
             <rect width=\"{side}\" height=\"{side}\" fill=\"#fff\"/>\
             <path fill=\"#000\" d=\"{path}\"/></svg>",
            label = escaped(label),
            path = self.path,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Thirteen groups of four Crockford characters.
    fn seed() -> Vec<String> {
        "K7QM M9XD 2RTV 8HFA QW5N 5H2R 7K3Q 0123 4567 89AB CDEF GHJK MNPQ"
            .split(' ')
            .map(str::to_owned)
            .collect()
    }

    /// The seed's 64 characters fit version 3, 29 modules a side (17 and 4
    /// a version), as decision 121 reads the capacity tables.
    #[test]
    fn the_seed_is_a_version_3_code_of_29_modules() {
        let qr = Qr::of_seed(&seed()).expect("the seed fits a code");
        assert_eq!(qr.modules, 29);
        assert_eq!((qr.modules - 17) / 4, 3);
    }

    /// The code holds the 13 groups joined by hyphens, as the kit writes
    /// them, and nothing else.
    #[test]
    fn the_code_holds_the_groups_joined_by_hyphens() {
        assert_eq!(
            Qr::of_seed(&seed()),
            Qr::of("K7QM-M9XD-2RTV-8HFA-QW5N-5H2R-7K3Q-0123-4567-89AB-CDEF-GHJK-MNPQ")
        );
        assert_ne!(Qr::of_seed(&seed()), Qr::of(&seed().join(" ")));
    }

    /// The path draws exactly the encoder's dark modules, each once, moved
    /// by the quiet zone.
    #[test]
    fn the_path_draws_exactly_the_dark_modules() {
        let text = seed().join("-");
        let qr = Qr::of(&text).expect("fits");
        let side = qr.modules + 2 * QUIET_ZONE;
        let mut drawn = vec![false; side * side];
        for step in qr.path.split('z').filter(|step| !step.is_empty()) {
            let (at, run) = step.trim_start_matches('M').split_once('h').expect("a run");
            let (x, y) = at.split_once(' ').expect("a point");
            let (x, y): (usize, usize) = (x.parse().expect("x"), y.parse().expect("y"));
            let run: usize = run
                .split_once('v')
                .expect("a height")
                .0
                .parse()
                .expect("run");
            assert!(step.ends_with(&format!("v1h-{run}")), "{step}");
            for column in x..x + run {
                let module = &mut drawn[y * side + column];
                assert!(!*module, "drawn twice at {column},{y}");
                *module = true;
            }
        }
        let code = QrCode::with_error_correction_level(&text, EcLevel::L).expect("fits");
        let expected: Vec<bool> = (0..side * side)
            .map(|at| {
                let (x, y) = (at % side, at / side);
                let inside = QUIET_ZONE..QUIET_ZONE + qr.modules;
                inside.contains(&x)
                    && inside.contains(&y)
                    && code[(x - QUIET_ZONE, y - QUIET_ZONE)] == Color::Dark
            })
            .collect();
        assert_eq!(drawn, expected);
    }

    /// The SVG is black on white with its quiet zone, crisp, not repainted
    /// by a high-contrast mode, and named by its label alone.
    #[test]
    fn the_svg_is_black_on_white_with_its_quiet_zone_and_its_label() {
        let svg = Qr::of_seed(&seed()).expect("the seed fits").svg("A <code>");
        assert!(svg.contains("viewBox=\"0 0 37 37\""), "{svg}");
        assert!(svg.contains("width=\"185\""), "{svg}");
        assert!(svg.contains("shape-rendering=\"crispEdges\""));
        assert!(svg.contains("class=\"kit-qr\""));
        assert!(
            !svg.contains("style="),
            "the page's policy refuses inline style"
        );
        assert!(svg.contains("<rect width=\"37\" height=\"37\" fill=\"#fff\"/>"));
        assert!(
            svg.contains("<path fill=\"#000\" d=\"M4 4h7v1h-7z"),
            "{svg}"
        );
        assert!(svg.contains("aria-label=\"A &lt;code&gt;\""));
        assert!(!svg.contains("K7QM"));
    }

    /// A finder pattern's corner module and the quiet zone around it.
    #[test]
    fn the_code_starts_after_the_quiet_zone() {
        let qr = Qr::of("HELLO").expect("fits");
        assert!(qr.path.starts_with("M4 4h7v1h-7z"), "{}", qr.path);
        assert!(!qr.path.contains("M3 ") && !qr.path.contains(" 3h"));
    }
}
