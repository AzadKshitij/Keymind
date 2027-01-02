//! Deterministic Layer-1 rules: the 69 prototype cases and the word-end integration in `Keyboard::fix_options`.
use kb_core::model::Model;
use kb_core::{FixStatus, Keyboard, RuleLayer};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join(rel)
}

fn loaded_layer() -> RuleLayer {
    let bytes = std::fs::read(path("models/k0.kbm")).unwrap();
    let l = Model::load(bytes).unwrap();
    RuleLayer::new(l.words.lines())
}

#[test]
fn rule_cases_match_the_prototype() {
    let layer = loaded_layer();
    let cases: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path("tests/rule_cases.json")).unwrap()).unwrap();
    let cases = cases.as_array().unwrap();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut passed = 0usize;
    let mut failures = Vec::new();
    for c in cases {
        let cat = c["category"].as_str().unwrap().to_string();
        let input = c["input"].as_str().unwrap();
        let expected = c["expected"].as_str().unwrap();
        let got = layer.apply(input);
        *counts.entry(cat).or_default() += 1;
        if got == expected {
            passed += 1;
        } else {
            failures.push(format!("{input:?}: expected {expected:?}, got {got:?}"));
        }
    }
    let summary: Vec<String> = counts.iter().map(|(k, v)| format!("{k}={v}")).collect();
    println!("rule cases: {passed}/{} passed ({})", cases.len(), summary.join(", "));
    assert!(failures.is_empty(), "{} of {} cases failed:\n{}", failures.len(), cases.len(), failures.join("\n"));
    assert_eq!(passed, 69);
    assert_eq!(cases.len(), 69);
}

#[test]
fn fix_options_uses_rules_for_trailing_words() {
    let mut kb = Keyboard::load_file(path("models/k0.kbm")).unwrap();

    let f = kb.fix_options("please send teh ").unwrap();
    assert_eq!((f.status, f.applied.as_str(), f.typed.as_str()), (FixStatus::Fixed, "Please send the", "please send teh"));

    let f = kb.fix_options("i dontknow ").unwrap();
    assert_eq!((f.status, f.applied.as_str(), f.typed.as_str()), (FixStatus::Fixed, "I don't know", "i dontknow"));

    let f = kb.fix_options("please ").unwrap();
    assert_eq!((f.status, f.applied.as_str(), f.typed.as_str()), (FixStatus::Fixed, "Please", "please"));

    let f = kb.fix_options("please upload it to github ").unwrap();
    assert_eq!(
        (f.status, f.applied.as_str(), f.typed.as_str()),
        (FixStatus::Fixed, "Please upload it to GitHub", "please upload it to github")
    );

    let f = kb.fix_options("I will be there tomorow ").unwrap();
    assert_eq!((f.status, f.applied.as_str(), f.typed.as_str()), (FixStatus::Fixed, "tomorrow", "tomorow"));
    assert!(f.options.iter().any(|r| r.word == "tomorrow"));

    // a rule change to an earlier word must not hide a typo in the last word
    let f = kb.fix_options("please send me the report direcly ").unwrap();
    assert_eq!(f.status, FixStatus::Fixed);
    assert_eq!(f.applied, "Please send me the report directly");
    assert_eq!(f.typed, "please send me the report direcly");

    // a unique likely one-edit candidate is fixed without consulting the model
    let f = kb.fix_options("I will be there direcly ").unwrap();
    assert_eq!((f.status, f.applied.as_str(), f.typed.as_str()), (FixStatus::Fixed, "directly", "direcly"));
}

#[test]
fn noisy_channel_fallback_and_unchanged_paths() {
    let mut kb = Keyboard::load_file(path("models/k0.kbm")).unwrap();

    // not a deterministic rule: the model fallback still answers
    let f = kb.fix_options("I will be there wrold ").unwrap();
    assert!(matches!(f.status, FixStatus::Kept | FixStatus::Fixed));
    assert!(!f.options.is_empty() || f.status == FixStatus::Kept);

    let f = kb.fix_options("the cat").unwrap();
    assert_eq!((f.status, f.source), (FixStatus::Listed, Some("english")));
    assert!(kb.fix_options("   ").is_none());
}

#[test]
fn fix_last_word_is_scoped_to_the_current_sentence() {
    let layer = loaded_layer();
    let long = format!("please send {} teh ", "the report to the team ".repeat(15));
    assert_eq!(layer.fix_last_word(&long, false), Some(("teh".into(), "the".into())));
    let clean = format!("please send {} the ", "the report to the team ".repeat(15));
    assert_eq!(layer.fix_last_word(&clean, false), None);
    // a sentence terminator starts a new sentence, so capitalization after it is allowed
    assert_eq!(
        layer.fix_last_word("Hello world. please send teh ", false),
        Some(("please send teh".into(), "Please send the".into()))
    );
    // dots in single-letter abbreviations are not sentence ends
    assert_eq!(layer.fix_last_word("See U.S. please send teh ", false), Some(("teh".into(), "the".into())));
}

#[test]
fn fix_last_word_leaves_a_mid_word_fragment_untouched() {
    let layer = loaded_layer();
    assert_eq!(layer.fix_last_word("thecat is fine ", false), None);
    assert_eq!(layer.fix_last_word("thecat send teh ", false), Some(("teh".into(), "the".into())));
}

#[test]
fn fix_options_full_with_a_long_incomplete_context_fixes_only_the_last_word() {
    let mut kb = Keyboard::load_file(path("models/k0.kbm")).unwrap();

    let f = kb.fix_options("please ").unwrap();
    assert_eq!((f.status, f.applied.as_str(), f.typed.as_str()), (FixStatus::Fixed, "Please", "please"));
    let f = kb.fix_options_full("please ", true).unwrap();
    assert_eq!((f.status, f.applied.as_str(), f.typed.as_str()), (FixStatus::Fixed, "Please", "please"));

    // a 300-char slice that starts mid-word and ends in a typo
    let long = format!("{}please send teh ", "the report to the team ".repeat(13));
    let tail: String = long.chars().skip(long.chars().count() - 300).collect();
    assert_eq!(tail.chars().count(), 300);
    assert!(tail.ends_with(" teh "));
    let f = kb.fix_options_full(&tail, false).unwrap();
    assert_eq!((f.status, f.typed.as_str(), f.applied.as_str()), (FixStatus::Fixed, "teh", "the"));

    // no trailing typo: the first word of the incomplete context is not capitalized
    let clean = format!("please send {} the ", "the report to the team ".repeat(15));
    let f = kb.fix_options_full(&clean, false).unwrap();
    assert_eq!((f.status, f.typed.as_str(), f.applied.as_str()), (FixStatus::Listed, "the", "the"));
}
