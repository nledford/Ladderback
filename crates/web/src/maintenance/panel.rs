//! What the Snapshots page's maintenance holds while a request is out or a
//! run goes on, what it tells a person of it, and what the page does next
//! (technical design §4.4).

use api::{ErrorCode, MsgArg};

use super::end::{End, Findings};
use super::follow::Watched;
use super::request::{Kind, rereads};
use crate::announcer::Politeness;

/// A request the page has out, which it waits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// The preview of a run is on its way.
    Preparing,
    /// The start of a run of this kind is on its way, and the review that
    /// confirmed it is still open.
    Starting(Kind),
}

/// What the page tells a person about a run: a line to read and, but for the
/// start, which its own dialog says, a message to hear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Told {
    /// A review is being prepared.
    Preparing,
    /// A run of this kind is being started.
    Starting(Kind),
    /// A run of this kind waits for its turn: the agent runs only so many
    /// maintenance runs at once (decision 75, point 8).
    Waiting(Kind),
    /// A run of this kind goes on.
    Running(Kind),
    /// A run ended.
    Ended(End),
    /// The page stopped watching a run of this kind, which goes on.
    Unwatched(Kind),
}

impl From<Step> for Told {
    fn from(step: Step) -> Told {
        match step {
            Step::Preparing => Told::Preparing,
            Step::Starting(kind) => Told::Starting(kind),
        }
    }
}

impl Told {
    /// How it is announced: only the end of a run that failed, or of a check
    /// that found errors, is assertive.
    pub(crate) fn politeness(self) -> Politeness {
        match self {
            Told::Ended(end) => end.politeness,
            Told::Preparing
            | Told::Starting(_)
            | Told::Waiting(_)
            | Told::Running(_)
            | Told::Unwatched(_) => Politeness::Polite,
        }
    }
}

/// A refusal the daemon answered with: its typed code, the arguments of its
/// message, and the engine's own words when it sent any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub(crate) code: ErrorCode,
    pub(crate) args: Vec<(String, MsgArg)>,
    pub(crate) detail: Option<String>,
}

/// The run that goes on: what it is, the operation to stop it by, and where
/// it stands as last read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) kind: Kind,
    pub(crate) operation: String,
    pub(crate) state: RunState,
}

impl Run {
    /// What the page shows of it: that it waits for its turn, or runs.
    pub(crate) fn told(&self) -> Told {
        match self.state {
            RunState::Waiting => Told::Waiting(self.kind),
            RunState::Running => Told::Running(self.kind),
        }
    }
}

/// Where a run that goes on stands, as its start's answer or the last read
/// said: waiting for its turn, or running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunState {
    Waiting,
    Running,
}

impl RunState {
    fn of(waiting: bool) -> Self {
        if waiting {
            Self::Waiting
        } else {
            Self::Running
        }
    }
}

/// What the page does next, as the panel decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Say it to a screen reader.
    Say(Told),
    /// Open the review that was prepared.
    OpenReview,
    /// Close the review: what it confirmed is on its way, or was refused.
    CloseReview,
    /// Read the repository's history again.
    Reload,
    /// Wait for the run that started to end.
    Watch,
    /// Move focus to the maintenance heading if it has fallen to the page, as
    /// it does when the control that held it is gone.
    RecoverFocus,
}

/// What the page's maintenance holds besides the history it lists: the
/// request that is out, the run that goes on, how the last one ended and what
/// it found, and the refusal to read. Each change returns what the page then
/// does, so that what is shown, said and focused is decided here and not
/// where the elements are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Panel {
    pub(crate) step: Option<Step>,
    pub(crate) run: Option<Run>,
    pub(crate) ended: Option<Told>,
    pub(crate) findings: Findings,
    pub(crate) refusal: Option<Refusal>,
}

impl Panel {
    /// A person asks for `step`: the preview of a run, or the start of the
    /// one a review describes. Nothing is asked while a request is out, which
    /// answers `None`. What was told of the last run, and the refusal that
    /// was shown, are stale once something new is asked.
    pub(crate) fn asks(&mut self, step: Step) -> Option<Vec<Effect>> {
        if self.step.is_some() {
            return None;
        }
        self.step = Some(step);
        self.ended = None;
        self.findings = Findings::default();
        self.refusal = None;
        Some(match step {
            Step::Preparing => vec![Effect::Say(Told::Preparing)],
            Step::Starting(_) => Vec::new(),
        })
    }

    /// Whether the start of a run is out: the review that confirmed it then
    /// holds still.
    pub(crate) fn starting(&self) -> bool {
        matches!(self.step, Some(Step::Starting(_)))
    }

    /// The preview came back and holds a review.
    pub(crate) fn previewed(&mut self) -> Vec<Effect> {
        self.step = None;
        vec![Effect::OpenReview]
    }

    /// The request out was refused. The review that asked for it is closed,
    /// and what the page shows is read again when the refusal says that it
    /// is out of date.
    pub(crate) fn refused(&mut self, refusal: Refusal) -> Vec<Effect> {
        let stale = rereads(refusal.code);
        self.step = None;
        self.ended = None;
        self.findings = Findings::default();
        self.refusal = Some(refusal);
        vec![
            Effect::CloseReview,
            if stale {
                Effect::Reload
            } else {
                Effect::RecoverFocus
            },
        ]
    }

    /// The request out got no usable answer: nothing is waited on any more.
    pub(crate) fn silent(&mut self) -> Vec<Effect> {
        self.step = None;
        vec![Effect::CloseReview]
    }

    /// A refusal of something the person did not ask for as a request, the
    /// read of the history or a cancel: it is shown, and nothing else changes.
    pub(crate) fn reports(&mut self, refusal: Refusal) {
        self.refusal = Some(refusal);
    }

    /// The start was accepted: the run goes on, and is watched. Whether it
    /// runs or waits for its turn, as the start's answer says, is told at
    /// once.
    pub(crate) fn started(&mut self, kind: Kind, operation: String, waiting: bool) -> Vec<Effect> {
        self.step = None;
        self.ended = None;
        self.findings = Findings::default();
        self.refusal = None;
        let run = Run {
            kind,
            operation,
            state: RunState::of(waiting),
        };
        let told = run.told();
        self.run = Some(run);
        vec![Effect::CloseReview, Effect::Say(told), Effect::Watch]
    }

    /// The run that goes on was read as `waiting` for its turn, or as
    /// running: what changed is told.
    pub(crate) fn seen(&mut self, waiting: bool) -> Vec<Effect> {
        let Some(run) = self.run.as_mut() else {
            return Vec::new();
        };
        let state = RunState::of(waiting);
        if std::mem::replace(&mut run.state, state) == state {
            Vec::new()
        } else {
            vec![Effect::Say(run.told())]
        }
    }

    /// The wait for the run came to `how`. A run that ended is told, and the
    /// history it changed is read again; a run the page no longer watches is
    /// said to go on.
    pub(crate) fn watched(&mut self, how: Watched) -> Vec<Effect> {
        let Some(run) = self.run.as_ref() else {
            return Vec::new();
        };
        let (told, findings) = match how {
            Watched::Ended(end, findings) => (Told::Ended(end), Some(findings)),
            Watched::GaveUp => (Told::Unwatched(run.kind), None),
            Watched::Gone => return Vec::new(),
        };
        let ended = findings.is_some();
        self.findings = findings.unwrap_or_default();
        self.run = None;
        self.ended = Some(told);
        let mut effects = vec![Effect::Say(told), Effect::RecoverFocus];
        if ended {
            effects.push(Effect::Reload);
        }
        effects
    }
}
