//! Pure checks on memory text: which existing memories a draft resembles,
//! and lint warnings. Everything here is advisory: nothing is blocked, and
//! word overlap cannot tell that two memories contradict each other, so a
//! pair is only ever called "possibly conflicting".

use std::collections::{BTreeMap, BTreeSet};

use barnhouse_domain::context::MemoryUsage;
use barnhouse_domain::memory::{
    MemoryDraft, MemoryRecord, MemoryScope, MemorySource, MemoryType, MemoryVerification,
    SourceKind,
};
use barnhouse_shared::{Timestamp, Uid};
use serde::Serialize;

use crate::edit_context::one_line;

/// Hints returned for one draft.
pub const MAX_HINTS: usize = 3;

/// Weighted score from which two memories are reported at all.
const RELATED: f64 = 0.30;
/// Score from which a pair without opposing wording is "possibly duplicate".
const DUPLICATE: f64 = 0.40;
/// Shorter content than this says too little to act on.
const MIN_CONTENT_CHARS: usize = 30;
/// Longer content than this is costly in every packet that carries it.
const MAX_ADVISED_CHARS: usize = 2_000;

const STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "into", "are", "was", "were", "will",
    "can", "has", "have", "its", "their", "our", "your", "which", "when", "than", "then", "all",
    "any", "each", "every", "use", "used", "uses", "using", "via", "be", "is", "an", "of", "in",
    "on", "to", "or", "by", "as", "at", "it", "we", "so", "do", "does", "should", "may",
];

/// Words that turn a statement around.
const NEGATIONS: &[&str] = &[
    "not",
    "no",
    "never",
    "don",
    "cannot",
    "avoid",
    "without",
    "forbidden",
    "instead",
    "must_not",
    "exclude",
    "excludes",
];

/// Wording that dates a memory.
const DATED: &[&str] = &[
    "currently",
    "for now",
    "temporarily",
    "temporary",
    "recently",
    "today",
    "at the moment",
    "this week",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    PossiblyDuplicate,
    PossiblyConflicting,
}

impl Relation {
    pub fn label(self) -> &'static str {
        match self {
            Relation::PossiblyDuplicate => "possibly duplicate",
            Relation::PossiblyConflicting => "possibly conflicting",
        }
    }
}

/// What two memories are compared on.
#[derive(Debug, Clone)]
pub struct Features {
    words: BTreeSet<String>,
    title: BTreeSet<String>,
    numbers: BTreeSet<String>,
    negated: bool,
    cited: BTreeSet<String>,
    repository: Option<String>,
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
}

/// A crude stem, enough to match `expire`/`expires`, `store`/`stored`.
fn stem(word: &str) -> String {
    let mut w = word;
    for suffix in ["ing", "ed", "es", "s", "e"] {
        if let Some(base) = w.strip_suffix(suffix)
            && base.len() >= 3
        {
            w = base;
            break;
        }
    }
    w.strip_suffix('e')
        .filter(|b| b.len() >= 3)
        .unwrap_or(w)
        .to_owned()
}

fn content_words(text: &str) -> BTreeSet<String> {
    words(text)
        .filter(|w| w.len() >= 2 && !STOPWORDS.contains(&w.as_str()))
        .filter(|w| !NEGATIONS.contains(&w.as_str()))
        .filter(|w| !w.chars().all(|c| c.is_ascii_digit()))
        .map(|w| stem(&w))
        .collect()
}

impl Features {
    pub fn new(title: &str, content: &str, scope: &MemoryScope, sources: &[MemorySource]) -> Self {
        let text = format!("{title}\n{content}");
        Self {
            words: content_words(&text),
            title: content_words(title),
            numbers: words(&text)
                .filter(|w| w.chars().all(|c| c.is_ascii_digit()))
                .collect(),
            negated: words(&text).any(|w| NEGATIONS.contains(&w.as_str())),
            cited: sources
                .iter()
                .filter(|s| matches!(s.kind(), SourceKind::File | SourceKind::Symbol))
                .filter_map(|s| {
                    Some(format!(
                        "{}:{}",
                        s.repository_id.as_ref()?,
                        s.path.as_ref()?
                    ))
                })
                .collect(),
            repository: scope.repository_id().map(ToString::to_string),
        }
    }

    pub fn of_record(m: &MemoryRecord) -> Self {
        Self::new(&m.title, &m.content, &m.scope, &m.sources)
    }

    pub fn of_draft(d: &MemoryDraft) -> Self {
        Self::new(&d.title, &d.content, &d.scope, &d.sources)
    }
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let shared = a.intersection(b).count();
    shared as f64 / (a.len() + b.len() - shared) as f64
}

/// How two memories relate, with a score in 0..=1, or `None` when they do
/// not look alike. Memories of two different repositories never relate.
pub fn compare(a: &Features, b: &Features) -> Option<(Relation, f64)> {
    if let (Some(x), Some(y)) = (&a.repository, &b.repository)
        && x != y
    {
        return None;
    }
    let text = 0.6 * jaccard(&a.words, &b.words) + 0.4 * jaccard(&a.title, &b.title);
    // A shared citation raises the score but is never enough by itself.
    let score = (text + 0.2 * jaccard(&a.cited, &b.cited)).min(1.0);
    if score < RELATED {
        return None;
    }
    let numbers_differ = !a.numbers.is_empty() && !b.numbers.is_empty() && a.numbers != b.numbers;
    if a.negated != b.negated || numbers_differ {
        Some((Relation::PossiblyConflicting, score))
    } else {
        (score >= DUPLICATE).then_some((Relation::PossiblyDuplicate, score))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SimilarMemory {
    pub lineage_id: Uid,
    pub id: Uid,
    pub status: String,
    pub title: String,
    pub relation: Relation,
    pub score: f64,
}

/// The [`MAX_HINTS`] closest memories among `others`, one per lineage,
/// leaving out the lineages in `skip`.
pub fn similar<'a>(
    draft: &Features,
    others: impl IntoIterator<Item = &'a MemoryRecord>,
    skip: &[Uid],
) -> Vec<SimilarMemory> {
    let mut found: Vec<SimilarMemory> = others
        .into_iter()
        .filter(|m| !skip.contains(&m.lineage_id))
        .filter_map(|m| {
            let (relation, score) = compare(draft, &Features::of_record(m))?;
            Some(SimilarMemory {
                lineage_id: m.lineage_id,
                id: m.id,
                status: m.status.as_str().to_owned(),
                title: m.title.clone(),
                relation,
                score,
            })
        })
        .collect();
    found.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
    let mut lineages = BTreeSet::new();
    found.retain(|s| lineages.insert(s.lineage_id));
    found.truncate(MAX_HINTS);
    found
}

/// One line per hint; titles are untrusted, so they stay on that line.
pub fn hint_line(s: &SimilarMemory) -> String {
    let id = s.lineage_id.to_string();
    format!(
        "{} with {} memory {}: {}",
        s.relation.label(),
        s.status,
        &id[id.len().saturating_sub(8)..],
        one_line(&s.title)
    )
}

/// Pairs listed by an audit; the rest are only counted.
pub const MAX_AUDIT_PAIRS: usize = 100;

#[derive(Debug, Clone, Serialize)]
pub struct AuditedMemory {
    pub id: Uid,
    pub status: String,
    pub title: String,
    /// Lint warnings, and a note when a cited source changed.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditPair {
    pub first: Uid,
    pub first_title: String,
    pub second: Uid,
    pub second_title: String,
    pub relation: Relation,
    pub score: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AuditReport {
    pub checked: u64,
    pub memories: Vec<AuditedMemory>,
    /// Closest first, at most [`MAX_AUDIT_PAIRS`].
    pub pairs: Vec<AuditPair>,
    pub total_pairs: u64,
    /// Advisory findings from how approved memories were delivered and
    /// rated. Never makes the report unclean (so `--strict` ignores them).
    pub usage: Vec<UsageFinding>,
    /// Days the usage counts cover (the activity retention).
    pub usage_days: u32,
}

/// Ratings needed before "rated irrelevant" is said at all.
pub const MIN_RATINGS: u64 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UsageFinding {
    pub id: Uid,
    pub title: String,
    pub finding: String,
}

/// Usage advice for approved memories. `usage` covers the last `days` days
/// (`now - days` onwards); a memory is "never delivered" only if it is
/// older than that window too. Deterministic: ordered like `records`.
pub fn usage_findings(
    records: &[MemoryRecord],
    usage: &[MemoryUsage],
    days: u32,
    now: Timestamp,
) -> Vec<UsageFinding> {
    let cutoff = now.minus_days(i64::from(days));
    let by_lineage: BTreeMap<Uid, &MemoryUsage> = usage.iter().map(|u| (u.lineage_id, u)).collect();
    // No memory delivered at all: hooks are not running here, so "never
    // delivered" says nothing.
    let tracked = usage.iter().any(|u| u.delivered > 0);
    let mut out = Vec::new();
    for m in records
        .iter()
        .filter(|m| m.status == barnhouse_domain::memory::MemoryStatus::Approved)
    {
        let u = by_lineage.get(&m.lineage_id);
        let delivered = u.map_or(0, |u| u.delivered);
        if tracked && delivered == 0 && m.created_at < cutoff {
            out.push(UsageFinding {
                id: m.id,
                title: m.title.clone(),
                finding: format!("usage: never delivered to an agent in the last {days} days"),
            });
        }
        if let Some(u) = u
            && u.useful + u.irrelevant >= MIN_RATINGS
            && u.irrelevant > u.useful
        {
            out.push(UsageFinding {
                id: m.id,
                title: m.title.clone(),
                finding: format!(
                    "usage: rated irrelevant {} times and useful {} in the last {days} days",
                    u.irrelevant, u.useful
                ),
            });
        }
    }
    out
}

impl AuditReport {
    pub fn is_clean(&self) -> bool {
        self.memories.is_empty() && self.total_pairs == 0
    }
}

/// Lint every record and compare records of different lineages.
pub fn audit_records(records: &[MemoryRecord]) -> AuditReport {
    let mut report = AuditReport {
        checked: records.len() as u64,
        ..AuditReport::default()
    };
    let features: Vec<Features> = records.iter().map(Features::of_record).collect();
    let mut pairs: BTreeMap<(Uid, Uid), AuditPair> = BTreeMap::new();
    for (i, a) in records.iter().enumerate() {
        let mut warnings = lint(a.memory_type, &a.title, &a.content, &a.scope, &a.sources);
        if a.verification == MemoryVerification::Stale {
            warnings.push("stale: a cited source changed".to_owned());
        }
        if !warnings.is_empty() {
            report.memories.push(AuditedMemory {
                id: a.id,
                status: a.status.as_str().to_owned(),
                title: a.title.clone(),
                warnings,
            });
        }
        for (j, b) in records.iter().enumerate().skip(i + 1) {
            if a.lineage_id == b.lineage_id {
                continue;
            }
            let Some((relation, score)) = compare(&features[i], &features[j]) else {
                continue;
            };
            let key = (
                a.lineage_id.min(b.lineage_id),
                a.lineage_id.max(b.lineage_id),
            );
            if pairs.get(&key).is_none_or(|p| p.score < score) {
                pairs.insert(
                    key,
                    AuditPair {
                        first: a.id,
                        first_title: a.title.clone(),
                        second: b.id,
                        second_title: b.title.clone(),
                        relation,
                        score,
                    },
                );
            }
        }
    }
    report.total_pairs = pairs.len() as u64;
    report.pairs = pairs.into_values().collect();
    report.pairs.sort_by(|a, b| b.score.total_cmp(&a.score));
    report.pairs.truncate(MAX_AUDIT_PAIRS);
    report
}

/// Advice on a memory's wording and evidence. Never an error.
pub fn lint(
    memory_type: MemoryType,
    title: &str,
    content: &str,
    scope: &MemoryScope,
    sources: &[MemorySource],
) -> Vec<String> {
    let mut out = Vec::new();
    let content = content.trim();
    let length = content.chars().count();
    if length < MIN_CONTENT_CHARS {
        out.push("lint: content is very short; say what to do and why".to_owned());
    } else if length > MAX_ADVISED_CHARS {
        out.push(format!(
            "lint: content is {length} characters; every packet carrying it pays for that"
        ));
    }
    if content.eq_ignore_ascii_case(title.trim()) {
        out.push("lint: content only repeats the title".to_owned());
    }
    let flat = format!(
        " {} ",
        words(&format!("{title} {content}"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    if let Some(w) = DATED.iter().find(|w| flat.contains(&format!(" {w} "))) {
        out.push(format!(
            "lint: `{w}` dates this memory; say what would make it untrue"
        ));
    }
    let checkable = matches!(
        memory_type,
        MemoryType::TechnicalConstraint | MemoryType::ApiContract | MemoryType::KnownBug
    );
    if checkable
        && !sources
            .iter()
            .any(|s| matches!(s.kind(), SourceKind::File | SourceKind::Symbol))
    {
        out.push(format!(
            "lint: {} cites no file or symbol, so it cannot go stale or appear before edits",
            memory_type.as_str()
        ));
    }
    if memory_type == MemoryType::PackageConvention && !matches!(scope, MemoryScope::Package { .. })
    {
        out.push("lint: a package convention should use package scope".to_owned());
    }
    out
}

#[cfg(test)]
#[path = "memory_quality_tests.rs"]
mod tests;
