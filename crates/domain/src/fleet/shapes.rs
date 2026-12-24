//! The message shapes each side of a hub connection reads (#2212):
//! `Connect` and `Challenge` list the handshake's, unsigned, and `Hello`
//! and `Welcome` the session's, signed. A side sends a new shape only when
//! its peer listed it, so a peer that lists none, as one older than these
//! lists, reads only the shapes every build reads.

/// The most names of a `reads` list that are read; the rest are passed
/// over, so a later build that lists more is read as listing fewer, which
/// only falls back to today's shapes, never refused.
pub const MAX_READS: usize = 16;

/// The longest name in a `reads` list, in bytes: every shape's name fits,
/// so a longer one is no shape this build knows and is passed over.
pub const MAX_READS_NAME_BYTES: usize = 32;

/// A message shape a later build reads, and so a peer may send only to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Shape {
    /// A machine's report of its repositories, and the hub's grants, sent
    /// in pages.
    PagedReports,
    /// The machine asks first for this hub's consent to its commands
    /// (#2220); not a message shape, but a capability the hub reads from
    /// the machine's signed `reads` list.
    Consent,
}

impl Shape {
    /// Every shape this build knows.
    pub const ALL: [Self; 2] = [Self::PagedReports, Self::Consent];

    /// Its name in a `reads` list.
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::PagedReports => "paged-reports",
            Self::Consent => "consent",
        }
    }

    /// The shape a name in a `reads` list stands for; none for one this
    /// build doesn't know.
    pub fn from_wire_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|shape| shape.wire_name() == name)
    }
}

// Every list this build sends is one its peers read whole.
const _: () = {
    assert!(Shape::ALL.len() <= MAX_READS);
    let mut left: &[Shape] = &Shape::ALL;
    while let [shape, rest @ ..] = left {
        assert!(shape.wire_name().len() <= MAX_READS_NAME_BYTES);
        left = rest;
    }
};

/// The shapes a peer said it reads; none from a peer that sent no list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ShapesRead {
    paged_reports: bool,
    consent: bool,
}

impl ShapesRead {
    /// None: what a peer that sent no list reads.
    pub const NONE: Self = Self {
        paged_reports: false,
        consent: false,
    };

    /// The handshake's shapes this build reads, which its `Connect` and
    /// `Challenge` list: none of the later ones yet.
    pub const OWN_HANDSHAKE: Self = Self::NONE;

    /// The session's shapes this build reads, which its `Hello` and
    /// `Welcome` list: reports and grants in pages (#2213).
    pub const OWN_SESSION: Self = Self {
        paged_reports: true,
        consent: true,
    };

    /// The shapes `shapes` names.
    pub fn of(shapes: impl IntoIterator<Item = Shape>) -> Self {
        let mut reads = Self::NONE;
        for shape in shapes {
            *reads.slot(shape) = true;
        }
        reads
    }

    /// Whether the peer reads `shape`.
    pub const fn reads(self, shape: Shape) -> bool {
        match shape {
            Shape::PagedReports => self.paged_reports,
            Shape::Consent => self.consent,
        }
    }

    /// Whether it reads none of the later shapes.
    pub fn is_empty(self) -> bool {
        self == Self::NONE
    }

    /// Where it keeps whether the peer reads `shape`.
    const fn slot(&mut self, shape: Shape) -> &mut bool {
        match shape {
            Shape::PagedReports => &mut self.paged_reports,
            Shape::Consent => &mut self.consent,
        }
    }

    /// Its names in a `reads` list, in a fixed order.
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        Shape::ALL
            .into_iter()
            .filter(move |shape| self.reads(*shape))
            .map(Shape::wire_name)
    }

    /// The shapes `names` stand for: a name this build doesn't know, as one
    /// a newer peer reads, is passed over, as are the names past the
    /// first [`MAX_READS`]; one over [`MAX_READS_NAME_BYTES`] names no
    /// shape. None refuses the list: a later build that lists more is read
    /// as listing fewer, which only falls back to today's shapes.
    pub fn from_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let mut reads = Self::NONE;
        for name in names.into_iter().take(MAX_READS) {
            if let Some(shape) = Shape::from_wire_name(name) {
                *reads.slot(shape) = true;
            }
        }
        reads
    }
}

#[cfg(test)]
mod tests;
