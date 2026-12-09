//! Counts and a rendered agreement report.
//!
//! The report deliberately reports each comparison kind with its own eligible
//! denominator rather than collapsing everything into one score. A candidate
//! that accepts every source, for example, can look perfect on the accepted
//! cases while its rejection denominator exposes it. The report also fails a
//! run whose required partitions are empty, so agreement is never vacuous.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
};

use crate::{
    compare::{Comparison, DiscrepancyKind},
    domain::{AnswerKind, CaseId, Disposition},
};

/// A partition that must contain at least one eligible case in a passing run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Partition {
    /// A syntax case the oracle accepted.
    AcceptedSyntax,
    /// A syntax case the oracle rejected.
    RejectedSyntax,
    /// An accepted structure that can be compared.
    Structure,
    /// A validation case the oracle passed.
    PassingSemantics,
    /// A validation case the oracle failed.
    FailingSemantics,
    /// A validation case whose predicate is `visible`.
    Visible,
}

impl Partition {
    /// Every required partition, in report order.
    pub(crate) const ALL: [Self; 6] = [
        Self::AcceptedSyntax,
        Self::RejectedSyntax,
        Self::Structure,
        Self::PassingSemantics,
        Self::FailingSemantics,
        Self::Visible,
    ];

    /// Returns the human-readable name.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::AcceptedSyntax => "accepted syntax",
            Self::RejectedSyntax => "rejected syntax",
            Self::Structure => "structure",
            Self::PassingSemantics => "passing semantics",
            Self::FailingSemantics => "failing semantics",
            Self::Visible => "visible",
        }
    }
}

/// Why a case is left out of the comparison counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Exclusion {
    /// The case is compared.
    Included,
    /// The integer model cannot evaluate it.
    Unmodelled,
    /// Its recorded answer is a harness failure with a written reason.
    Quarantined,
}

/// One case's contribution to the report.
#[derive(Debug, Clone)]
pub(crate) struct ReportEntry {
    /// The case identifier.
    pub(crate) id: CaseId,
    /// Core or quirk.
    pub(crate) disposition: Disposition,
    /// Why the case is excluded, if it is.
    pub(crate) exclusion: Exclusion,
    /// Partitions the case is eligible to satisfy.
    pub(crate) partitions: BTreeSet<Partition>,
    /// The comparison, absent for cases excluded from comparison.
    pub(crate) comparison: Option<Comparison>,
    /// Whether the oracle recognized the input.
    pub(crate) oracle_accepted: bool,
    /// Whether the candidate recognized the input.
    pub(crate) candidate_accepted: bool,
    /// The query's answer family.
    pub(crate) answer_kind: AnswerKind,
}

/// Agreement counts for one comparison kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct KindCount {
    /// Cases eligible for this comparison.
    pub(crate) eligible: usize,
    /// Eligible cases where the candidate disagreed.
    pub(crate) disagreements: usize,
}

impl KindCount {
    /// Returns the number of agreements.
    #[must_use]
    pub(crate) const fn agreements(&self) -> usize { self.eligible - self.disagreements }
}

/// The rendered conformance report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    /// Recognition comparisons.
    pub(crate) recognition: KindCount,
    /// Rejection comparisons.
    pub(crate) rejection: KindCount,
    /// Structural comparisons.
    pub(crate) structural: KindCount,
    /// Semantic comparisons.
    pub(crate) semantic: KindCount,
    /// Comparable cases.
    pub(crate) comparable: usize,
    /// Cases with no oracle answer.
    pub(crate) inconclusive: usize,
    /// Quirk cases, reported but not scored.
    pub(crate) quirk: usize,
    /// Cases excluded from model comparison.
    pub(crate) unmodelled: usize,
    /// Quarantined cases.
    pub(crate) quarantined: usize,
    /// Eligible counts per required partition.
    pub(crate) partition_counts: BTreeMap<Partition, usize>,
    /// Every discrepancy, in case order.
    pub(crate) discrepancies: Vec<(CaseId, DiscrepancyKind)>,
    /// Required partitions with no eligible case.
    pub(crate) missing_partitions: Vec<Partition>,
}

impl Report {
    /// Builds a report from the per-case entries.
    #[must_use]
    pub(crate) fn from_entries(entries: &[ReportEntry]) -> Self {
        let mut report = Self::empty();
        for entry in entries {
            report.add(entry);
        }
        report.missing_partitions = Partition::ALL
            .iter()
            .copied()
            .filter(|partition| report.count(*partition) == 0)
            .collect();
        report
    }

    fn empty() -> Self {
        Self {
            recognition: KindCount::default(),
            rejection: KindCount::default(),
            structural: KindCount::default(),
            semantic: KindCount::default(),
            comparable: 0,
            inconclusive: 0,
            quirk: 0,
            unmodelled: 0,
            quarantined: 0,
            partition_counts: Partition::ALL
                .iter()
                .map(|partition| (*partition, 0))
                .collect(),
            discrepancies: Vec::new(),
            missing_partitions: Vec::new(),
        }
    }

    fn add(&mut self, entry: &ReportEntry) {
        if self.count_exclusion(entry) {
            return;
        }
        let Some(comparison) = &entry.comparison else {
            return;
        };
        if comparison.is_inconclusive() {
            self.inconclusive += 1;
            return;
        }
        self.comparable += 1;
        self.count_partitions(&entry.partitions);
        let kind = comparison.discrepancy_kind();
        self.count_recognition(kind);
        self.count_rejection(entry, kind);
        self.count_acceptance(entry, kind);
        if let Some(discrepancy) = kind {
            self.discrepancies.push((entry.id.clone(), discrepancy));
        }
    }

    fn count_exclusion(&mut self, entry: &ReportEntry) -> bool {
        match entry.exclusion {
            Exclusion::Quarantined => self.quarantined += 1,
            Exclusion::Unmodelled => self.unmodelled += 1,
            Exclusion::Included if entry.disposition == Disposition::Quirk => self.quirk += 1,
            Exclusion::Included => return false,
        }
        true
    }

    fn count_partitions(&mut self, partitions: &BTreeSet<Partition>) {
        for partition in partitions {
            *self.partition_counts.entry(*partition).or_insert(0_usize) += 1;
        }
    }

    fn count_recognition(&mut self, kind: Option<DiscrepancyKind>) {
        self.recognition.eligible += 1;
        if matches!(
            kind,
            Some(DiscrepancyKind::Recognition | DiscrepancyKind::Rejection)
        ) {
            self.recognition.disagreements += 1;
        }
    }

    fn count_rejection(&mut self, entry: &ReportEntry, kind: Option<DiscrepancyKind>) {
        if entry.oracle_accepted {
            return;
        }
        self.rejection.eligible += 1;
        if matches!(
            kind,
            Some(DiscrepancyKind::Recognition | DiscrepancyKind::Rejection)
        ) {
            self.rejection.disagreements += 1;
        }
    }

    fn count_acceptance(&mut self, entry: &ReportEntry, kind: Option<DiscrepancyKind>) {
        if !(entry.oracle_accepted && entry.candidate_accepted) {
            return;
        }
        let (counter, disagreement) = match entry.answer_kind {
            AnswerKind::Syntax => (&mut self.structural, DiscrepancyKind::Structural),
            AnswerKind::Validation => (&mut self.semantic, DiscrepancyKind::Semantic),
        };
        counter.eligible += 1;
        if kind == Some(disagreement) {
            counter.disagreements += 1;
        }
    }

    fn count(&self, partition: Partition) -> usize {
        self.partition_counts.get(&partition).copied().unwrap_or(0)
    }

    /// Reports whether the run passed: no discrepancies, no inconclusive
    /// cases, and no empty required partition.
    #[must_use]
    pub(crate) fn is_passing(&self) -> bool {
        self.discrepancies.is_empty()
            && self.inconclusive == 0
            && self.missing_partitions.is_empty()
            && self.comparable > 0
    }

    /// Renders the report as stable text.
    #[must_use]
    pub(crate) fn render(&self) -> String {
        let mut text = String::new();
        let _title = writeln!(text, "Conformance report");
        let _cases = writeln!(
            text,
            "  cases: comparable {}, inconclusive {}",
            self.comparable, self.inconclusive
        );
        for (label, count) in [
            ("recognition", &self.recognition),
            ("rejection", &self.rejection),
            ("structural", &self.structural),
            ("semantic", &self.semantic),
        ] {
            let _kind = writeln!(
                text,
                "  {label}: {} of {}",
                count.agreements(),
                count.eligible
            );
        }
        for partition in Partition::ALL {
            let _partition = writeln!(
                text,
                "  partition {}: {}",
                partition.label(),
                self.count(partition)
            );
        }
        let _exclusions = writeln!(
            text,
            "  quirk: {}; unmodelled: {}; quarantined: {}",
            self.quirk, self.unmodelled, self.quarantined
        );
        if self.discrepancies.is_empty() {
            let _none = writeln!(text, "  no discrepancies");
        } else {
            let _heading = writeln!(text, "  discrepancies:");
            for (id, kind) in &self.discrepancies {
                let _entry = writeln!(text, "    {id}: {kind:?}");
            }
        }
        if !self.missing_partitions.is_empty() {
            let labels: Vec<&str> = self
                .missing_partitions
                .iter()
                .map(|partition| partition.label())
                .collect();
            let _missing = writeln!(text, "  missing partitions: {}", labels.join(", "));
        }
        text
    }
}
