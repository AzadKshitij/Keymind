//! Deterministic Layer-1 text rules (typos, brands, grammar, a/an, punctuation spacing, sentence caps, joined words).
//! Pure text in, text out: no model, no I/O. A port of the Python prototype with the tightened tables.
use std::collections::HashMap;

const TYPO: &[(&str, &str)] = &[
    ("teh", "the"),
    ("recieve", "receive"),
    ("recieved", "received"),
    ("mesage", "message"),
    ("woking", "working"),
    ("propaly", "properly"),
    ("tomorow", "tomorrow"),
    ("becuase", "because"),
    ("definately", "definitely"),
    ("seperate", "separate"),
    ("adn", "and"),
    ("taht", "that"),
    ("dont", "don't"),
    ("im", "I'm"),
    ("ive", "I've"),
    ("youre", "you're"),
    ("theyre", "they're"),
    ("isnt", "isn't"),
    ("doesnt", "doesn't"),
    ("didnt", "didn't"),
    ("couldnt", "couldn't"),
    ("shouldnt", "shouldn't"),
    ("wouldnt", "wouldn't"),
    ("alot", "a lot"),
    ("infact", "in fact"),
    ("atleast", "at least"),
    ("aswell", "as well"),
    ("everytime", "every time"),
    ("dontknow", "don't know"),
    ("thankyou", "thank you"),
];

const BRANDS: &[(&str, &str)] = &[
    ("github", "GitHub"),
    ("gitlab", "GitLab"),
    ("iphone", "iPhone"),
    ("ipad", "iPad"),
    ("macbook", "MacBook"),
    ("javascript", "JavaScript"),
    ("typescript", "TypeScript"),
    ("whatsapp", "WhatsApp"),
    ("linkedin", "LinkedIn"),
    ("youtube", "YouTube"),
    ("openai", "OpenAI"),
    ("chatgpt", "ChatGPT"),
    ("powerpoint", "PowerPoint"),
    ("quickbooks", "QuickBooks"),
    ("paypal", "PayPal"),
    ("tiktok", "TikTok"),
    ("dropbox", "Dropbox"),
    ("spotify", "Spotify"),
    ("netflix", "Netflix"),
];

const YOUR_PREDICATE: &[&str] = &["welcome", "going", "available", "the", "a", "an", "not", "here", "there"];
const THERE_YOURE: &[&str] = &["going", "coming", "welcome"];
const ITS_PREDICATE: &[&str] = &[
    "a", "an", "the", "not", "been", "going", "because", "ok", "okay", "important", "still", "ready", "my", "your", "our",
    "their",
];
const THERE_VERBS: &[&str] = &["is", "are", "was", "were", "has", "have", "been"];
const THERE_NOUNS: &[&str] = &[
    "team", "car", "house", "report", "manager", "company", "employees", "project", "names", "files", "policy", "budget",
    "office", "clients", "products", "services", "customers",
];

const VOWEL_EXCEPTIONS: &[&str] = &[
    "uni", "use", "user", "usual", "one", "once", "europe", "ewe", "eu", "unanim", "ubiquit", "utens", "utilit", "utopi",
    "uran", "ukulele", "ugand", "ukrain",
];
const H_SILENT: &[&str] = &["hour", "honest", "honor", "honour", "heir"];

const NEXT_STOP: &[&str] = &[
    "and", "or", "but", "nor", "so", "yet", "for", "of", "to", "in", "on", "at", "by", "with", "from", "as", "into",
    "onto", "over", "under", "about", "after", "before", "between", "through", "during", "without", "within", "is", "are",
    "was", "were", "be", "been", "being", "has", "have", "had", "do", "does", "did", "will", "would", "shall", "should",
    "can", "could", "may", "might", "must", "not", "no", "if", "then", "than", "that", "this", "these", "those", "there",
    "here", "it", "its", "he", "she", "we", "you", "they", "i", "a", "an", "the",
];

const PREFIXES: &[&str] = &[
    "over", "under", "out", "up", "down", "side", "foot", "head", "hand", "back", "fore", "mid", "self", "well", "ill",
    "half", "full", "any", "every", "some", "no", "mis", "un", "re", "pre", "pro", "dis", "sub", "super", "inter",
    "trans", "anti", "auto", "non", "post", "semi", "multi", "micro", "macro", "tele", "photo", "com", "con", "de", "ex",
    "co", "bi", "tri",
];

const ABBR_VOWEL: &str = "AEFHILMNORSX";

fn lookup<'a>(table: &'a [(&'a str, &'a str)], key: &str) -> Option<&'a str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

pub struct RuleLayer {
    rank: HashMap<String, usize>,
}

impl RuleLayer {
    /// `words` is the app's word list in frequency order (the .kbm embedded list, same as words.rs uses).
    pub fn new<'a>(words: impl IntoIterator<Item = &'a str>) -> RuleLayer {
        let mut rank = HashMap::new();
        for (i, w) in words.into_iter().enumerate() {
            if !w.is_empty() {
                rank.insert(w.to_string(), i);
            }
        }
        RuleLayer { rank }
    }

    fn is_word(&self, w: &str) -> bool {
        self.rank.contains_key(w)
    }

    fn split_joined(&self, low: &str) -> Option<String> {
        let b = low.as_bytes();
        if b.len() < 6 {
            return None;
        }
        let mut best: Option<(usize, &str, &str)> = None;
        for i in 3..=b.len() - 3 {
            let a = &low[..i];
            let bb = &low[i..];
            if PREFIXES.iter().any(|p| a.starts_with(p)) {
                continue;
            }
            let (Some(&ra), Some(&rb)) = (self.rank.get(a), self.rank.get(bb)) else { continue };
            let score = ra + rb;
            if score < 3300 && best.as_ref().is_none_or(|&(s, _, _)| score < s) {
                best = Some((score, a, bb));
            }
        }
        best.map(|(_, a, b)| format!("{a} {b}"))
    }

    /// Apply the whole deterministic layer to text (pure; no I/O, no model).
    pub fn apply(&self, text: &str) -> String {
        self.apply_with(text, true, false)
    }

    /// Like [`RuleLayer::apply`], for a piece of a larger text: `start_cap` says whether the piece begins a
    /// sentence, and `skip_first_word` leaves the first word token completely alone (a fragment cut mid-word).
    fn apply_with(&self, text: &str, start_cap: bool, skip_first_word: bool) -> String {
        let mut toks = tokenize(text);

        // 2. Word pass.
        let word_idx: Vec<usize> = (0..toks.len()).filter(|&i| is_word_token(&toks[i])).collect();
        for &i in word_idx.iter().skip(usize::from(skip_first_word)) {
            let t = toks[i].clone();
            let low = t.to_lowercase();
            if let Some(rep) = lookup(BRANDS, &low) {
                toks[i] = rep.to_string();
            } else if let Some(rep) = lookup(TYPO, &low) {
                if low != "woking" || t == "woking" {
                    toks[i] = match_case(&t, rep);
                }
            } else if t == "i" {
                toks[i] = "I".to_string();
            } else if low.len() >= 6 && !self.is_word(&low) {
                if let Some(split) = self.split_joined(&low) {
                    toks[i] = match_case(&t, &split);
                }
            }
        }

        // 3. Context pass over the recorded word indices.
        for &i in word_idx.iter().skip(usize::from(skip_first_word)) {
            if !has_letters(&toks[i]) {
                continue;
            }
            let t = toks[i].clone();
            let low = t.to_lowercase();
            let nxt = next_word(&toks, i);
            let nxt_low = nxt.as_ref().map(|x| x.1.clone());
            let nxt_raw = nxt.as_ref().map(|x| x.2.clone());
            let nn = nxt.as_ref().and_then(|(j, _, _)| next_word(&toks, *j)).map(|x| x.1);
            let in_set = |set: &[&str], w: Option<&str>| w.is_some_and(|w| set.contains(&w));
            let going_ok = |next: Option<&str>| next != Some("going") || nn.as_deref() == Some("to");

            if low == "your" {
                if in_set(YOUR_PREDICATE, nxt_low.as_deref()) && going_ok(nxt_low.as_deref()) {
                    toks[i] = match_case(&t, "you're");
                }
            } else if low == "its" {
                if in_set(ITS_PREDICATE, nxt_low.as_deref()) {
                    let nl = nxt_low.as_deref().unwrap_or("");
                    let ok = match nl {
                        "going" => nn.as_deref() == Some("to"),
                        "still" => nn.as_deref() == Some("not"),
                        "ready" | "important" => nn.as_deref().is_none_or(|w| NEXT_STOP.contains(&w)),
                        _ => true,
                    };
                    if ok {
                        toks[i] = match_case(&t, "it's");
                    }
                }
            } else if low == "their" {
                if in_set(THERE_VERBS, nxt_low.as_deref()) {
                    toks[i] = match_case(&t, "there");
                } else if in_set(YOUR_PREDICATE, nxt_low.as_deref()) && going_ok(nxt_low.as_deref()) {
                    toks[i] = match_case(&t, "they're");
                }
            } else if low == "there" {
                if in_set(THERE_NOUNS, nxt_low.as_deref()) {
                    toks[i] = match_case(&t, "their");
                } else if in_set(THERE_YOURE, nxt_low.as_deref()) && going_ok(nxt_low.as_deref()) {
                    toks[i] = match_case(&t, "they're");
                }
            } else if low == "a" || low == "an" {
                if let (Some(raw), Some(nl)) = (nxt_raw, nxt_low) {
                    let wanted = if is_acronym(&raw) {
                        let first = raw.chars().next().unwrap_or(' ');
                        if ABBR_VOWEL.contains(first) { "an" } else { "a" }
                    } else if vowel_sound(&nl) && !NEXT_STOP.contains(&nl.as_str()) {
                        "an"
                    } else {
                        "a"
                    };
                    if low != wanted {
                        toks[i] = match_case(&t, wanted);
                    }
                }
            }
        }

        // 4. Punctuation spacing pass.
        let mut out: Vec<String> = Vec::with_capacity(toks.len() + 4);
        let mut i = 0;
        while i < toks.len() {
            let t = toks[i].clone();
            if matches!(t.as_str(), "," | "." | ";" | ":" | "?" | "!") {
                while out.last().is_some_and(|s| !s.is_empty() && s.chars().all(char::is_whitespace)) {
                    out.pop();
                }
                let guard = if t == "." {
                    match out.last().map(|s| s.as_str()) {
                        Some(".") => true,
                        Some(p) if p.chars().count() == 1 && p.chars().next().is_some_and(char::is_alphabetic) => true,
                        _ => false,
                    }
                } else {
                    false
                };
                out.push(t.clone());
                let mut j = i + 1;
                while j < toks.len() && toks[j].chars().all(char::is_whitespace) {
                    j += 1;
                }
                if j < toks.len() && has_letters(&toks[j]) && matches!(t.as_str(), "," | ";" | ":" | ".") && !guard {
                    out.push(" ".to_string());
                    while i + 1 < toks.len() && toks[i + 1].chars().all(char::is_whitespace) {
                        i += 1;
                    }
                }
                i += 1;
                continue;
            }
            out.push(t);
            i += 1;
        }
        let text: String = out.concat();

        // 5. Sentence caps pass (re-tokenized).
        let mut toks = tokenize(&text);
        let mut start = start_cap;
        let mut skip_word = skip_first_word;
        let mut prev_non_ws = String::new();
        for t in &mut toks {
            if has_letters(t) {
                if skip_word {
                    skip_word = false;
                    start = false;
                    prev_non_ws = t.clone();
                    continue;
                }
                if t == "i" || t.starts_with("i'") {
                    let rest: String = t.chars().skip(1).collect();
                    *t = format!("I{rest}");
                } else if start {
                    if let Some(first) = t.chars().next() {
                        if first.is_lowercase() {
                            let rest: String = t.chars().skip(1).collect();
                            *t = format!("{}{rest}", first.to_uppercase());
                        }
                    }
                }
                start = false;
                prev_non_ws = t.clone();
            } else if matches!(t.as_str(), "." | "?" | "!") {
                let single_alpha_prev =
                    prev_non_ws.chars().count() == 1 && prev_non_ws.chars().next().is_some_and(char::is_alphabetic);
                if !(t == "." && single_alpha_prev) {
                    start = true;
                }
                prev_non_ws = t.clone();
            } else if !t.chars().all(char::is_whitespace) {
                prev_non_ws = t.clone();
            }
        }
        let text: String = toks.concat();

        // 6. Collapse runs of ASCII spaces.
        let mut res = String::with_capacity(text.len());
        let mut prev_space = false;
        for c in text.chars() {
            if c == ' ' {
                if prev_space {
                    continue;
                }
                prev_space = true;
            } else {
                prev_space = false;
            }
            res.push(c);
        }
        res
    }

    /// For ctx that ends with a space after a word: if the rules change the text ending at that word, return
    /// (typed_suffix, corrected_suffix), the shortest suffixes starting at the first differing word token.
    /// Only the sentence that holds the trailing word is considered; `complete` says `ctx` is the whole text
    /// (so the sentence can start at its beginning even without a terminator).
    pub fn fix_last_word(&self, ctx: &str, complete: bool) -> Option<(String, String)> {
        let trimmed = ctx.trim_end_matches(' ');
        if trimmed.is_empty() {
            return None;
        }
        let spans = word_spans(trimmed);
        let Some(&(trailing_start, _)) = spans.last() else {
            return None;
        };
        // the last sentence terminator before the trailing word
        let head = &trimmed[..trailing_start];
        let mut segment_start = 0usize;
        let mut found_terminator = false;
        for (idx, c) in head.char_indices() {
            let ends = match c {
                '?' | '!' => true,
                '.' => dot_is_sentence_end(&head[..idx]),
                _ => false,
            };
            if ends {
                segment_start = idx + c.len_utf8();
                found_terminator = true;
            }
        }
        let segment = &trimmed[segment_start..];
        let sentence_start = found_terminator || complete;
        let skip_first = !sentence_start && segment.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '\'');
        let fixed = self.apply_with(segment, sentence_start, skip_first);
        if fixed == segment {
            return None;
        }
        let ow = word_spans(segment);
        let fw = word_spans(&fixed);
        let mut k = 0;
        while k < ow.len() && k < fw.len() {
            let a = &segment[ow[k].0..ow[k].1];
            let b = &fixed[fw[k].0..fw[k].1];
            if a == b {
                k += 1;
                continue;
            }
            break;
        }
        if k >= ow.len() || k >= fw.len() {
            return None;
        }
        let typed = segment[ow[k].0..].to_string();
        let applied = fixed[fw[k].0..].to_string();
        if typed == applied { None } else { Some((typed, applied)) }
    }
}

/// Is the `.` whose preceding text is `before` the end of a sentence (not an abbreviation or ellipsis)?
fn dot_is_sentence_end(before: &str) -> bool {
    let t = before.trim_end_matches(char::is_whitespace);
    if t.ends_with('.') {
        return false;
    }
    let tok = t.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '\'')).next().unwrap_or("");
    let n = tok.chars().count();
    !(n == 1 && tok.chars().all(|c| c.is_ascii_alphabetic()))
}

fn has_letters(t: &str) -> bool {
    t.chars().any(char::is_alphabetic)
}

fn is_acronym(raw: &str) -> bool {
    !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_uppercase())
}

fn vowel_sound(word: &str) -> bool {
    let w = word.to_lowercase();
    if w.is_empty() {
        return false;
    }
    if H_SILENT.iter().any(|p| w.starts_with(p)) {
        return true;
    }
    if VOWEL_EXCEPTIONS.iter().any(|p| w.starts_with(p)) {
        return false;
    }
    w.chars().next().is_some_and(|c| "aeiou".contains(c))
}

fn match_case(original: &str, repl: &str) -> String {
    if repl.is_empty() {
        return repl.to_string();
    }
    let cased: Vec<char> = original.chars().filter(|c| c.is_uppercase() || c.is_lowercase()).collect();
    if original.chars().count() > 1 && !cased.is_empty() && cased.iter().all(|c| c.is_uppercase()) {
        return repl.to_uppercase();
    }
    if original.chars().next().is_some_and(|c| c.is_uppercase()) {
        let mut cs = repl.chars();
        return match cs.next() {
            Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
            None => String::new(),
        };
    }
    repl.to_string()
}

fn tokenize(text: &str) -> Vec<String> {
    let cs: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_ascii_alphabetic() {
            let start = i;
            i += 1;
            while i < cs.len() && cs[i].is_ascii_alphabetic() {
                i += 1;
            }
            if i + 1 < cs.len() && cs[i] == '\'' && cs[i + 1].is_ascii_alphabetic() {
                i += 2;
                while i < cs.len() && cs[i].is_ascii_alphabetic() {
                    i += 1;
                }
            }
            out.push(cs[start..i].iter().collect());
        } else if c.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < cs.len() && cs[i].is_ascii_digit() {
                i += 1;
            }
            out.push(cs[start..i].iter().collect());
        } else if c.is_whitespace() {
            let start = i;
            i += 1;
            while i < cs.len() && cs[i].is_whitespace() {
                i += 1;
            }
            out.push(cs[start..i].iter().collect());
        } else {
            out.push(c.to_string());
            i += 1;
        }
    }
    out
}

fn is_word_token(t: &str) -> bool {
    let b = t.as_bytes();
    if b.is_empty() || !b[0].is_ascii_alphabetic() || !b[b.len() - 1].is_ascii_alphabetic() {
        return false;
    }
    let mut apos = false;
    for &c in b {
        if c.is_ascii_alphabetic() {
            continue;
        }
        if c == b'\'' && !apos {
            apos = true;
            continue;
        }
        return false;
    }
    true
}

fn next_word(toks: &[String], i: usize) -> Option<(usize, String, String)> {
    for j in (i + 1)..toks.len() {
        if has_letters(&toks[j]) {
            let raw = toks[j].split_whitespace().next().unwrap_or("").to_string();
            let low = raw.to_lowercase();
            return Some((j, low, raw));
        }
    }
    None
}

fn word_spans(text: &str) -> Vec<(usize, usize)> {
    let cs: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i].1.is_ascii_alphabetic() {
            let start = cs[i].0;
            let mut j = i + 1;
            while j < cs.len() && cs[j].1.is_ascii_alphabetic() {
                j += 1;
            }
            if j + 1 < cs.len() && cs[j].1 == '\'' && cs[j + 1].1.is_ascii_alphabetic() {
                j += 2;
                while j < cs.len() && cs[j].1.is_ascii_alphabetic() {
                    j += 1;
                }
            }
            let end = if j < cs.len() { cs[j].0 } else { text.len() };
            out.push((start, end));
            i = j;
        } else {
            i += 1;
        }
    }
    out
}
