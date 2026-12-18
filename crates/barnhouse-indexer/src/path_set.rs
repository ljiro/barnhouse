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

impl PathSet {
    /// The set of `paths` without those `excluded` returns true for.
    ///
    /// `None` when the paths do not fit 32-bit offsets (4 GiB of path text);
    /// a caller verifies nothing then, the safe side.
    pub fn build(mut paths: Vec<String>, excluded: impl Fn(&str) -> bool) -> Option<Self> {
        paths.sort_unstable();
        paths.dedup();
        let kept = |p: &String| !excluded(p);
        let total: usize = paths.iter().filter(|p| kept(p)).map(String::len).sum();
        u32::try_from(total).ok()?;
        let mut text = String::with_capacity(total);
        let mut ends = Vec::new();
        for p in paths.into_iter().filter(kept) {
            text.push_str(&p);
            ends.push(u32::try_from(text.len()).ok()?);
        }
        ends.shrink_to_fit();
        Some(Self { text, ends })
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

impl FromIterator<String> for PathSet {
    /// Every path (nothing excluded). Panics beyond 4 GiB of path text; use
    /// [`PathSet::build`] where that can happen.
    fn from_iter<I: IntoIterator<Item = String>>(iter: I) -> Self {
        Self::build(iter.into_iter().collect(), |_| false).expect("path text fits 32-bit offsets")
    }
}

#[cfg(test)]
mod tests {
    use super::PathSet;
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
