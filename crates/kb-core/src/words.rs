//! A sorted word list stored as one string plus offsets (about 4 bytes of overhead per word).

#[derive(Default, Clone)]
pub struct WordList {
    blob: String,
    starts: Vec<u32>, // len = n + 1
}

impl WordList {
    /// Build from words in any order; duplicates and empty words are dropped.
    pub fn new<'a>(words: impl IntoIterator<Item = &'a str>) -> WordList {
        let mut v: Vec<&str> = words.into_iter().filter(|w| !w.is_empty()).collect();
        v.sort_unstable();
        v.dedup();
        let mut blob = String::with_capacity(v.iter().map(|w| w.len()).sum());
        let mut starts = Vec::with_capacity(v.len() + 1);
        for w in v {
            starts.push(blob.len() as u32);
            blob.push_str(w);
        }
        starts.push(blob.len() as u32);
        WordList { blob, starts }
    }

    pub fn len(&self) -> usize {
        self.starts.len().saturating_sub(1)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, i: usize) -> &str {
        &self.blob[self.starts[i] as usize..self.starts[i + 1] as usize]
    }

    /// index of the first word >= `key`
    fn lower_bound(&self, key: &str) -> usize {
        let (mut lo, mut hi) = (0, self.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.get(mid) < key {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    pub fn contains(&self, w: &str) -> bool {
        let i = self.lower_bound(w);
        i < self.len() && self.get(i) == w
    }

    /// Words starting with `prefix`; `None` if there are more than `max`.
    pub fn with_prefix(&self, prefix: &str, max: usize) -> Option<Vec<&str>> {
        let mut out = Vec::new();
        let mut i = self.lower_bound(prefix);
        while i < self.len() && self.get(i).starts_with(prefix) {
            out.push(self.get(i));
            if out.len() > max {
                return None;
            }
            i += 1;
        }
        Some(out)
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        (0..self.len()).map(|i| self.get(i))
    }
}

/// The English list plus the extra (seed and learned) words, searched as one sorted set.
pub struct WordSet {
    pub base: WordList,
    pub extra: WordList,
}

impl WordSet {
    pub fn contains(&self, w: &str) -> bool {
        self.base.contains(w) || self.extra.contains(w)
    }

    /// Sorted union of the words starting with `prefix`; `None` if there are more than `max` of them.
    pub fn completions(&self, prefix: &str, max: usize) -> Option<Vec<String>> {
        let a = self.base.with_prefix(prefix, max)?;
        let b = self.extra.with_prefix(prefix, max)?;
        let (mut i, mut j) = (0, 0);
        let mut out: Vec<String> = Vec::with_capacity(a.len() + b.len());
        while i < a.len() || j < b.len() {
            let w = if j >= b.len() || (i < a.len() && a[i] <= b[j]) {
                let w = a[i];
                if j < b.len() && b[j] == w {
                    j += 1;
                }
                i += 1;
                w
            } else {
                j += 1;
                b[j - 1]
            };
            out.push(w.to_string());
        }
        if out.len() > max { None } else { Some(out) }
    }
}
