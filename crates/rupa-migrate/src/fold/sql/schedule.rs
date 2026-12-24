//! When an event of MySQL runs, and whether it goes by itself after that.

/// What the clauses of an event say, each `None` if it isn't there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::fold) struct Schedule {
    pub(super) runs: Option<Runs>,
    pub(super) after: Option<After>,
}

/// How long an event runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::fold) enum Runs {
    Forever,
    /// Up to a last time, as `AT` and `ENDS` say.
    Until,
}

/// What becomes of an event that ran for the last time, as `ON COMPLETION`
/// says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::fold) enum After {
    Goes,
    Stays,
}

impl Schedule {
    /// Whether the event goes by itself: it does after its last time unless a
    /// clause says otherwise.
    pub(super) fn goes(self) -> bool {
        self.runs == Some(Runs::Until) && self.after != Some(After::Stays)
    }

    /// Whether it stays until it is dropped.
    pub(super) fn stays(self) -> bool {
        self.runs == Some(Runs::Forever) || self.after == Some(After::Stays)
    }

    /// The schedule once a statement with the clauses `new` changed it.
    pub(super) fn changed(self, new: Self) -> Self {
        Self {
            runs: new.runs.or(self.runs),
            after: new.after.or(self.after),
        }
    }
}
