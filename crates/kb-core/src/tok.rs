//! The 43-symbol character vocabulary and the text normalisation in front of it (same as the Python reference).
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

pub const SYMBOLS: [&str; 43] = [
    "<pad>", "<s>", "</s>", "<c>", "<f>", "<g>", "<n>", "<h>", "<unk>", " ", "'", ".", ",", "?", "!", "-", "0", "a", "b",
    "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s", "t", "u", "v", "w", "x", "y", "z",
];
pub const BOS: u8 = 1;
pub const EOS: u8 = 2;
pub const UNK: u8 = 8;
/// ids below this are control symbols
pub const NSPECIAL: u8 = 9;
pub const ZERO: u8 = 16;
pub const VOCAB: usize = 43;

/// id of a single character, if it is in the vocabulary.
pub fn stoi(c: char) -> Option<u8> {
    match c {
        ' ' => Some(9),
        '\'' => Some(10),
        '.' => Some(11),
        ',' => Some(12),
        '?' => Some(13),
        '!' => Some(14),
        '-' => Some(15),
        '0' => Some(16),
        'a'..='z' => Some(17 + (c as u8 - b'a')),
        _ => None,
    }
}

/// Text to ids: NFKD, drop combining marks, lowercase, digits to "0", whitespace runs to one space.
pub fn encode(text: &str, bos: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 1);
    if bos {
        out.push(BOS);
    }
    let mut in_space = false;
    let mut push = |c: char, out: &mut Vec<u8>| {
        if c.is_whitespace() {
            if !in_space {
                out.push(9);
            }
            in_space = true;
            return;
        }
        in_space = false;
        let c = if c.is_ascii_digit() { '0' } else { c };
        out.push(stoi(c).unwrap_or(UNK));
    };
    if text.is_ascii() {
        for c in text.chars() {
            for l in c.to_lowercase() {
                push(l, &mut out);
            }
        }
    } else {
        // lowercase after removing marks, as the reference does (NFKD -> strip Mn -> lower)
        let stripped: String = text.nfkd().filter(|c| !is_combining_mark(*c)).collect();
        for l in stripped.to_lowercase().chars() {
            push(l, &mut out);
        }
    }
    out
}

pub fn decode(ids: &[u8]) -> String {
    ids.iter().map(|&i| SYMBOLS[i as usize]).collect()
}

/// letters and the apostrophe: the characters a word is made of
pub fn is_in_word_id(id: u8) -> bool {
    id == 10 || id >= 17
}
