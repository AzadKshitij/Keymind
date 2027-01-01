//! Integration tests: tokenizer, word list, lexicon, and the model against logits dumped from the numpy engine
//! (tests/golden_*.json were dumped from a numpy re-implementation of the reference; `tools/convert/export_kbm.py` writes models/*.kbm).
use kb_core::lexicon::Lexicon;
use kb_core::model::{Model, Out, State};
use kb_core::tok::{BOS, SYMBOLS, UNK, decode, encode};
use kb_core::words::{WordList, WordSet};
use kb_core::{FixStatus, Keyboard};
use std::path::PathBuf;

fn path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join(rel)
}

#[test]
fn encodes_like_the_reference() {
    assert_eq!(decode(&encode("It's 2024 and the café is open", false)), "it's 0000 and the cafe is open");
    assert_eq!(decode(&encode("a \t\n  b", false)), "a b");
    assert_eq!(encode("hi", true), vec![BOS, 24, 25]);
    assert_eq!(encode("é", false), vec![SYMBOLS.iter().position(|s| *s == "e").unwrap() as u8]);
    assert_eq!(encode("<", false), vec![UNK]);
    assert_eq!(encode("日", false), vec![UNK]);
    assert_eq!(encode("ＡＢ１", false), encode("ab0", false)); // compatibility forms fold to ASCII
    assert!(encode("", false).is_empty());
}

#[test]
fn tokenizer_matches_the_golden_ids() {
    // the strings the golden dump used, both with and without BOS
    let texts = [
        "see you tomo",
        "Hello, how are you doing today? I'm fine",
        "it's 2024 and the café is open",
        "do you know if olive oil is ment",
        "a",
        "xxxxx the quick brown fox jumps over the lazy dog and keeps running far",
    ];
    let g: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path("tests/golden_k0.json")).unwrap()).unwrap();
    let rows = g.as_array().unwrap();
    for (i, t) in texts.iter().enumerate() {
        for (j, bos) in [true, false].into_iter().enumerate() {
            let want: Vec<u8> = rows[i * 2 + j]["ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u8).collect();
            let mut got = encode(t, bos);
            got.truncate(64);
            assert_eq!(got, want, "{t:?} bos={bos}");
        }
    }
}

fn check_logits(model_file: &str, golden: &str, tol: f32) {
    let bytes = std::fs::read(path(model_file)).unwrap();
    let m = Model::load(bytes).unwrap().model;
    let c = m.cfg.clone();
    let g: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path(golden)).unwrap()).unwrap();
    for row in g.as_array().unwrap() {
        let ids: Vec<u8> = row["ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u8).collect();
        let want: Vec<f32> = row["logits"].as_array().unwrap().iter().flat_map(|r| r.as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32)).collect();
        let mut st = State::new(&c, c.ctx);
        let all = m.forward(None, &mut st, &ids, Out::All);
        assert_eq!(all.len(), want.len());
        let worst = all.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(worst < tol, "logits differ from numpy by {worst}");

        // token by token through a growing cache gives the same bits as one pass
        let mut inc = State::new(&c, c.ctx);
        let mut last = Vec::new();
        for (i, &t) in ids.iter().enumerate() {
            last = m.forward(None, &mut inc, &[t], Out::Last);
            assert_eq!(last[..], all[i * c.vocab..(i + 1) * c.vocab], "incremental run differs at {i}");
        }
        assert_eq!(last.len(), c.vocab);

        // a shared prefix plus a separate tail gives the same bits too
        let cut = ids.len() / 3;
        let mut base = State::new(&c, c.ctx);
        m.forward(None, &mut base, &ids[..cut], Out::None);
        let mut tail = State::new(&c, c.ctx);
        let rest = m.forward(Some(&base), &mut tail, &ids[cut..], Out::All);
        assert_eq!(rest[..], all[cut * c.vocab..]);
        // forking the tail keeps its positions
        let mut a = State::new(&c, c.ctx);
        m.forward(Some(&base), &mut a, &ids[cut..cut + 1], Out::None);
        let mut b = a.fork(8);
        let x = m.forward(Some(&base), &mut a, &ids[cut + 1..], Out::Last);
        if ids.len() > cut + 1 && ids.len() - cut <= 8 {
            let y = m.forward(Some(&base), &mut b, &ids[cut + 1..], Out::Last);
            assert_eq!(x, y);
        }
    }
}

#[test]
fn k0_logits_match_numpy() {
    check_logits("models/k0.kbm", "tests/golden_k0.json", 2e-4);
}

#[test]
fn k4_logits_match_numpy() {
    if path("models/k4.kbm").exists() {
        check_logits("models/k4.kbm", "tests/golden_k4.json", 5e-5);
    }
}

#[test]
fn file_checks() {
    assert!(Model::load(b"nope".to_vec()).is_err());
    let bytes = std::fs::read(path("models/k0.kbm")).unwrap();
    assert!(Model::load(bytes[..bytes.len() - 10].to_vec()).is_err());
    let l = Model::load(bytes).unwrap();
    assert_eq!(l.model.n_params(), 35_856);
    assert_eq!(l.model.cfg.layers, 5);
    assert!(l.rules.listed_words && l.rules.min_fix_letters == 2);
    assert_eq!(l.words.lines().count(), 30_000);
}

#[test]
fn word_lists() {
    let base = WordList::new(["tomorrow", "to", "today", "tom", "tomato", "to"]);
    assert_eq!(base.len(), 5);
    assert!(base.contains("tom") && !base.contains("tomo"));
    assert_eq!(base.with_prefix("tom", 32).unwrap(), vec!["tom", "tomato", "tomorrow"]);
    assert_eq!(base.with_prefix("zzz", 32).unwrap(), Vec::<&str>::new());
    assert!(base.with_prefix("to", 3).is_none()); // 5 words start with "to"
    let set = WordSet { base, extra: WordList::new(["tomo", "tom", "toast"]) };
    assert!(set.contains("tomo") && set.contains("tomato") && !set.contains("tomx"));
    assert_eq!(set.completions("tom", 32).unwrap(), vec!["tom", "tomato", "tomo", "tomorrow"]); // union, no duplicates
    assert!(set.completions("to", 5).is_none());
}

#[test]
fn lexicon_learns_after_two_commits() {
    let mut lex = Lexicon::with_seed(["yaar"]);
    let english = |w: &str| w == "hello";
    assert!(!lex.observe("hello", english)); // listed English word
    assert!(!lex.observe("yaar", english)); // seed word
    assert!(!lex.observe("a", english) && !lex.observe("x9z", english)); // not a word
    assert!(!lex.observe("Bhaiyaa", english));
    let v = lex.version;
    assert!(lex.observe("bhaiyaa", english));
    assert!(lex.version > v && lex.learned.contains("bhaiyaa"));
    assert_eq!(lex.extra(), vec!["bhaiyaa", "yaar"]);
    lex.set_seed(false);
    assert_eq!(lex.extra(), vec!["bhaiyaa"]);
    lex.teach("kyunki");
    let mut other = Lexicon::default();
    other.load_text(&lex.to_text());
    assert_eq!(other.learned, lex.learned);
    assert_eq!(other.counts, lex.counts);
    assert!(!other.use_seed);
    lex.forget("bhaiyaa");
    assert!(!lex.learned.contains("bhaiyaa"));
}

#[test]
fn k0_decisions() {
    let mut kb = Keyboard::load_file(path("models/k0.kbm")).unwrap();
    assert_eq!(kb.complete("see you tomo").as_deref(), Some("rrow"));
    assert_eq!(kb.complete(""), None);
    assert_eq!(kb.complete("Done. "), None); // right after a sentence end
    let f = kb.fix_options("I will be there tomorow ").unwrap();
    assert!(f.options.iter().any(|r| r.word == "tomorrow") && matches!(f.status, FixStatus::Kept | FixStatus::Fixed));
    assert_eq!(kb.fix("It was gooood").to_lowercase().chars().next(), Some('g'));
    let f = kb.fix_options("the cat").unwrap();
    assert_eq!((f.status, f.source), (FixStatus::Listed, Some("english")));
    assert_eq!(kb.fix_options("call 555").unwrap().status, FixStatus::NotAWord);
    assert!(kb.fix_options("   ").is_none());
    // the cache must not change answers: ask twice, and in a different order
    let a = kb.complete("see you tomo");
    kb.complete("Hello, how are you doing to");
    kb.next_letters("see you", 3);
    assert_eq!(kb.complete("see you tomo"), a);
}

#[test]
fn prefix_cache_survives_context_switches_and_can_be_dropped() {
    let mut kb = Keyboard::load_file(path("models/k5.kbm")).unwrap();
    let a = "i will meet you at the station tomorrow morning";
    let b = "please send the invoice before the meeting";
    kb.complete(a);
    kb.complete(b);
    let t0 = kb.model.tokens_run.get();
    kb.complete(a);
    let warm = kb.model.tokens_run.get() - t0;
    kb.clear_prefix_cache();
    let t0 = kb.model.tokens_run.get();
    kb.complete(a);
    let cold = kb.model.tokens_run.get() - t0;
    assert!(warm < cold, "expected the parked prefix to save work: warm {warm}, cold {cold}");
}

#[test]
fn personal_words_are_kept_and_completed() {
    let mut kb = Keyboard::load_file(path("models/k0.kbm")).unwrap();
    // an unknown word is "fixed" toward English one slip away; once learned it is left alone
    let before = kb.fix_options("see you tmrw").unwrap();
    assert!(!matches!(before.status, FixStatus::Listed));
    kb.lex.teach("tmrw");
    let after = kb.fix_options("see you tmrw").unwrap();
    assert_eq!((after.status, after.source), (FixStatus::Listed, Some("learned")));
    assert_eq!(after.applied, "tmrw");
}

/// Guard for "I see no English suggestions": with the real Hinglish seed list loaded, on or off, and some learned
/// words, ordinary English prefixes still get completed by both models, and the Hinglish switch never removes one.
#[test]
fn english_completions_survive_the_hinglish_switch() {
    let seed = std::fs::read_to_string(path("models/hinglish_seed.txt")).unwrap();
    let cases = [
        ("k4", "beau", "tiful"),
        ("k4", "I am going to the sto", "ry"),
        ("k4", "what is your na", "me"),
        ("k4", "good mor", "ning"),
        ("k4", "Thanks for the inform", "ation"),
        ("k0", "beau", "tiful"),
        ("k0", "conver", "sation"),
        ("k0", "Thanks for the inform", "ation"),
        ("k0", "Let me know if you have any quest", "ion"),
    ];
    for (model, ctx, want) in cases {
        let mut got = Vec::new();
        for hinglish in [true, false] {
            let mut kb = Keyboard::load_file(path(&format!("models/{model}.kbm"))).unwrap();
            let mut lex = Lexicon::with_seed(seed.lines());
            lex.teach("beau"); // a half-typed word that was learned by accident must not hide the real word
            lex.use_seed = hinglish;
            kb.lex = lex;
            got.push(kb.complete(ctx));
        }
        assert_eq!(got[0], got[1], "{model} {ctx:?}: the Hinglish switch changed an English suggestion");
        assert!(got[0].as_deref().is_some_and(|g| g.trim_end().starts_with(want)), "{model} {ctx:?}: expected {want:?}, got {:?}", got[0]);
    }
}
