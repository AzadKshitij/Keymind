//! Clean-English corpus checks for the deterministic rule layer:
//! false-positive guard (clean sentences must be left alone) and per-call latency.
use kb_core::model::Model;
use kb_core::rules::RuleLayer;
use std::path::PathBuf;
use std::time::Instant;

fn path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join(rel)
}

fn loaded_layer() -> RuleLayer {
    let loaded = Model::load(std::fs::read(path("models/k0.kbm")).unwrap()).unwrap();
    RuleLayer::new(loaded.words.lines())
}

fn corpus_lines() -> Vec<String> {
    let text = std::fs::read_to_string(path("tests/clean_corpus.txt")).unwrap();
    text.lines().filter(|l| !l.is_empty()).map(|l| l.to_string()).collect()
}

#[test]
fn clean_corpus_has_no_unexplained_rule_changes() {
    let layer = loaded_layer();
    let lines = corpus_lines();
    assert!(lines.len() >= 3000, "clean corpus too small: {} lines", lines.len());

    // Allowed, explained true positives: clean sentences the rules may legitimately change.
    // The source sentence has a real article error ("a ugly" should be "an ugly"),
    // and the a/an rule correctly fixes it; every other sentence must stay byte-identical.
    const ALLOWED: &[(&str, &str)] = &[(
        "Rome will be a ugly customer to you, if you don't.",
        "Rome will be an ugly customer to you, if you don't. ",
    )];

    let mut hits: Vec<(String, String)> = Vec::new();
    for line in &lines {
        let input = format!("{line} ");
        let out = layer.apply(&input);
        if out != input {
            hits.push((line.clone(), out));
        }
    }

    println!("clean corpus: {} sentences, {} altered", lines.len(), hits.len());
    for (line, out) in &hits {
        println!("IN  {line}");
        println!("OUT {out}");
    }

    let unexplained: Vec<&(String, String)> = hits
        .iter()
        .filter(|(line, out)| !ALLOWED.iter().any(|(a, b)| a == line && b == out))
        .collect();
    assert!(
        unexplained.is_empty(),
        "{} unexplained rule change(s) on clean English sentences:\n{}",
        unexplained.len(),
        unexplained
            .iter()
            .map(|(line, out)| format!("IN  {line}\nOUT {out}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn rule_layer_latency() {
    let layer = loaded_layer();
    let lines = corpus_lines();
    assert!(!lines.is_empty(), "clean corpus is empty");

    let passes = (20_000 + lines.len() - 1) / lines.len();
    let expected_calls = passes * lines.len();

    let mut durations_us: Vec<f64> = Vec::with_capacity(expected_calls);
    let mut total_us = 0.0f64;
    for _ in 0..passes {
        for line in &lines {
            let input = format!("{line} ");
            let t0 = Instant::now();
            let out = layer.apply(&input);
            let ns = t0.elapsed().as_nanos() as f64;
            std::hint::black_box(&out);
            let us = ns / 1000.0;
            durations_us.push(us);
            total_us += us;
        }
    }

    let n = durations_us.len();
    let mean = total_us / n as f64;
    durations_us.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p50 = durations_us[((0.50 * (n - 1) as f64) as usize).min(n - 1)];
    let p95 = durations_us[((0.95 * (n - 1) as f64) as usize).min(n - 1)];
    let max = *durations_us.last().unwrap();

    println!(
        "rule layer latency: {n} calls, mean {mean:.2} us, p50 {p50:.2} us, p95 {p95:.2} us, max {max:.2} us"
    );
    assert!(mean < 5000.0, "mean latency too high: {mean:.2} us");
}
