//! A compact, immutable set of paths (ADR 0070).
//!
//! The freshness set of a full index holds every tracked path for the whole
//! run. A `HashSet<String>` costs one allocation per path plus a table; this
//! keeps the paths sorted in one string and finds one by binary search. The
//! answer to [`PathSet::contains`] is exactly that of a `HashSet<String>`
//! built from the same paths: it is an exact comparison, not a hash.

/// Sorted, de-duplicated paths in one buffer.
#[derive(Debug, Default, Clone)]
pub struct PathSet {
    text: String,
    /// `ends[i]` is the end offset of path `i` in `text`; its start is
    /// `ends[i - 1]` (0 for the first).
    ends: Vec<u32>,
}

/// Collects paths one at a time, without a `String` per path.
///
/// Git lists paths in byte order, so normally they are appended as they
/// come; a path out of order (or repeated) makes [`finish`](Self::finish)
/// sort and de-duplicate once, so the result never depends on the order.
#[derive(Debug, Default)]
pub struct PathSetBuilder {
    set: PathSet,
    in_order: bool,
    overflow: bool,
}

impl PathSetBuilder {
    pub fn new() -> Self {
        Self {
            set: PathSet::default(),
            in_order: true,
            overflow: false,
        }
    }

    pub fn push(&mut self, path: &str) {
        let set = &mut self.set;
        if self.overflow || u32::try_from(set.text.len() + path.len()).is_err() {
            self.overflow = true;
            return;
        }
        if self.in_order && set.ends.last().is_some() {
            let last = set.get(set.ends.len() - 1);
            self.in_order = last < path;
        }
        set.text.push_str(path);
        set.ends.push(set.text.len() as u32);
    }

    /// `None` when the paths did not fit 32-bit offsets (4 GiB of path
    /// text); a caller verifies nothing then, the safe side.
    pub fn finish(self) -> Option<PathSet> {
        if self.overflow {
            return None;
        }
        let mut set = self.set;
        if !self.in_order {
            let mut paths: Vec<&str> = (0..set.ends.len()).map(|i| set.get(i)).collect();
            paths.sort_unstable();
            paths.dedup();
            let mut sorted = PathSet {
                text: String::with_capacity(set.text.len()),
                ends: Vec::with_capacity(paths.len()),
            };
            for p in paths {
                sorted.text.push_str(p);
                sorted.ends.push(sorted.text.len() as u32);
            }
            set = sorted;
        }
        set.text.shrink_to_fit();
        set.ends.shrink_to_fit();
        Some(set)
    }
}

impl PathSet {
    /// The set of `paths` without those `excluded` returns true for.
    pub fn build(paths: Vec<String>, excluded: impl Fn(&str) -> bool) -> Option<Self> {
        let mut builder = PathSetBuilder::new();
        for p in paths.iter().filter(|p| !excluded(p)) {
            builder.push(p);
        }
        builder.finish()
    }

    fn get(&self, i: usize) -> &str {
        let start = if i == 0 { 0 } else { self.ends[i - 1] as usize };
        &self.text[start..self.ends[i] as usize]
    }

    pub fn contains(&self, path: &str) -> bool {
        let (mut lo, mut hi) = (0, self.ends.len());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match self.get(mid).cmp(path) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return true,
            }
        }
        false
    }

    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }
}

/// Tests build a set from an iterator of paths.
#[cfg(test)]
impl FromIterator<String> for PathSet {
    fn from_iter<I: IntoIterator<Item = String>>(iter: I) -> Self {
        Self::build(iter.into_iter().collect(), |_| false).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::{PathSet, PathSetBuilder};
    use std::collections::HashSet;

    /// A tiny deterministic generator (no dependency).
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 33
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    const PIECES: &[&str] = &[
        "src",
        "src2",
        "sr",
        "a",
        "ab",
        "abc",
        "b",
        "lib",
        "lib.rs",
        "mod",
        "mod.rs",
        "é",
        "日本",
        "日本語",
        "ß",
        "emoji🦀",
        "x y",
        "-",
        "_",
        ".",
        "..",
        "A",
        "Z",
        "z",
        "0",
        "00",
        "10",
        "9",
        "ä",
        "a\u{0308}",
        "\u{10ffff}",
        "\u{ffff}",
        "\u{7f}",
        "\u{80}",
    ];

    fn random_path(g: &mut Lcg) -> String {
        let depth = 1 + g.below(4);
        let mut parts = Vec::new();
        for _ in 0..depth {
            parts.push(PIECES[g.below(PIECES.len() as u64) as usize]);
        }
        let mut p = parts.join("/");
        match g.below(4) {
            0 => p.push_str(".ts"),
            1 => p.push('/'),
            _ => {}
        }
        p
    }

    /// The old construction, verbatim: collect, then remove the hidden paths.
    fn old_set(tracked: &[String], hidden: &[String]) -> HashSet<String> {
        let mut set: HashSet<String> = tracked.iter().cloned().collect();
        for h in hidden {
            set.remove(h);
        }
        set
    }

    #[test]
    fn matches_a_hash_set_on_random_paths() {
        let mut g = Lcg(0x5eed);
        for round in 0..300 {
            let n = g.below(if round % 10 == 0 { 400 } else { 40 }) as usize;
            let mut tracked: Vec<String> = (0..n).map(|_| random_path(&mut g)).collect();
            // Duplicates and an unsorted order, as a caller might pass.
            if n > 2 {
                tracked.push(tracked[0].clone());
            }
            let hidden: Vec<String> = (0..g.below(10))
                .map(|_| {
                    if !tracked.is_empty() && g.below(2) == 0 {
                        tracked[g.below(tracked.len() as u64) as usize].clone()
                    } else {
                        random_path(&mut g)
                    }
                })
                .collect();
            let old = old_set(&tracked, &hidden);
            let hidden_set: HashSet<&str> = hidden.iter().map(String::as_str).collect();
            let new = PathSet::build(tracked.clone(), |p| hidden_set.contains(p)).unwrap();
            // The same paths in Git's order (sorted, once each) take the
            // append-only route and give the same set.
            let mut ordered = tracked.clone();
            ordered.sort_unstable();
            ordered.dedup();
            let mut builder = PathSetBuilder::new();
            for p in ordered.iter().filter(|p| !hidden_set.contains(p.as_str())) {
                builder.push(p);
            }
            assert!(builder.in_order, "sorted input needs no re-sort");
            let streamed = builder.finish().unwrap();
            assert_eq!(streamed.text, new.text);
            assert_eq!(streamed.ends, new.ends);
            assert_eq!(new.len(), old.len());
            assert_eq!(new.is_empty(), old.is_empty());

            // Every member, every hidden path, every prefix and extension of
            // either, and fresh random probes agree.
            let mut probes: Vec<String> = Vec::new();
            for p in tracked.iter().chain(&hidden) {
                probes.push(p.clone());
                probes.push(format!("{p}x"));
                probes.push(format!("{p}/"));
                probes.push(format!("{p}\u{0}"));
                let mut cut = p.len();
                while cut > 0 {
                    cut -= 1;
                    if p.is_char_boundary(cut) {
                        probes.push(p[..cut].to_owned());
                    }
                }
            }
            probes.extend((0..50).map(|_| random_path(&mut g)));
            probes.push(String::new());
            for probe in &probes {
                assert_eq!(
                    new.contains(probe),
                    old.contains(probe),
                    "round {round}, probe {probe:?}"
                );
            }
        }
    }

    #[test]
    fn empty_and_single() {
        let none = PathSet::build(Vec::new(), |_| false).unwrap();
        assert!(none.is_empty());
        assert!(!none.contains(""));
        assert!(!none.contains("a"));
        let one = PathSet::build(vec!["a".into()], |_| false).unwrap();
        assert!(one.contains("a"));
        assert!(!one.contains("") && !one.contains("b") && !one.contains("aa"));
        let hidden = PathSet::build(vec!["a".into()], |p| p == "a").unwrap();
        assert!(hidden.is_empty() && !hidden.contains("a"));
    }

    #[test]
    fn from_iter_keeps_every_path() {
        let set: PathSet = ["b/c", "a", "b", "a"]
            .map(String::from)
            .into_iter()
            .collect();
        assert_eq!(set.len(), 3);
        assert!(set.contains("a") && set.contains("b") && set.contains("b/c"));
        assert!(!set.contains("b/") && !set.contains("c"));
    }
}
