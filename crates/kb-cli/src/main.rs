//! `kb`: command-line front end for kb-core. Used to test the Rust port against the Python reference and to measure it.
//!
//!   kb suggest  <model.kbm> "text so far"            what the keyboard would do with this text
//!   kb parity   <model.kbm> <golden.json>             logits against the numpy engine
//!   kb extras   <model.kbm> <ref_extras.json>         beam options / fix posterior / next letters against numpy
//!   kb bench    <model.kbm> <project root> <k0|k4>    all 11,145 benchmark items against the Python outputs
//!   kb timing   <model.kbm> <project root>            latency and memory
use kb_core::{FixStatus, Keyboard};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Instant;

fn die(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(2)
}

fn load_kb(path: &str) -> Keyboard {
    Keyboard::load_file(path).unwrap_or_else(|e| die(&e))
}

fn read_json(path: &Path) -> Value {
    let s = std::fs::read_to_string(path).unwrap_or_else(|e| {
        die(&format!("{}: {e}\n(benchmark data is not shipped with this repository: download makes-sense/keyboard-eval, see models/MODELS.md)", path.display()))
    });
    serde_json::from_str(&s).unwrap_or_else(|e| die(&format!("{}: {e}", path.display())))
}

fn read_jsonl(path: &Path) -> Vec<Value> {
    let s = std::fs::read_to_string(path).unwrap_or_else(|e| die(&format!("{}: {e}", path.display())));
    s.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).unwrap_or_else(|e| die(&format!("{}: {e}", path.display())))).collect()
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn opt_s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}

// ---- memory (Windows) ---------------------------------------------------------------------------------------------

#[cfg(windows)]
mod mem {
    #[repr(C)]
    struct Counters {
        cb: u32,
        page_faults: u32,
        peak_ws: usize,
        ws: usize,
        _a: [usize; 4],
        pagefile: usize,
        _peak_pagefile: usize,
        private: usize,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(h: isize, c: *mut Counters, cb: u32) -> i32;
    }
    /// (working set, peak working set, private bytes) in bytes
    pub fn now() -> (usize, usize, usize) {
        let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, page_faults: 0, peak_ws: 0, ws: 0, _a: [0; 4], pagefile: 0, _peak_pagefile: 0, private: 0 };
        // SAFETY: `c` is a correctly sized, writable PROCESS_MEMORY_COUNTERS_EX and `cb` says so.
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
        let _ = (c.page_faults, c.pagefile);
        (c.ws, c.peak_ws, c.private)
    }
}
#[cfg(not(windows))]
mod mem {
    pub fn now() -> (usize, usize, usize) {
        (0, 0, 0)
    }
}

fn mb(b: usize) -> String {
    format!("{:.1} MB", b as f64 / 1048576.0)
}

fn mem_line(label: &str) {
    let (ws, peak, private) = mem::now();
    println!("  {label:<34} working set {:>9}   peak {:>9}   private {:>9}", mb(ws), mb(peak), mb(private));
}

// ---- commands -----------------------------------------------------------------------------------------------------

fn cmd_suggest(model: &str, text: &str) {
    let mut kb = load_kb(model);
    let t = Instant::now();
    let steps = kb.rollout(text);
    let choice = kb.complete(text);
    println!("context        {text:?}");
    println!("complete       {:?}   ({:.1} ms)", choice, t.elapsed().as_secs_f64() * 1000.0);
    for st in &steps {
        println!("   {:<18} chance {:.3}   {}", format!("{:?}", st.text), st.chance, if st.at_word_end { "word ends here" } else { "" });
    }
    let t = Instant::now();
    let opts = kb.complete_options_only(text, 6);
    println!("options        ({:.1} ms)", t.elapsed().as_secs_f64() * 1000.0);
    for o in opts.iter().take(6) {
        println!("   {:<18} chance {:.3}   value {:+.2}", format!("{:?}", o.text), o.chance, o.value);
    }
    let letters: Vec<String> = kb.next_letters(text, 3).iter().map(|(c, p)| format!("{c} {:.0}%", p * 100.0)).collect();
    println!("next letters   {}", letters.join(", "));
    match kb.fix_options(text) {
        None => println!("fix            (no word)"),
        Some(f) => {
            println!("fix            {:?} -> {:?}  [{:?}]", f.typed, f.applied, f.status);
            for r in f.options.iter().take(5) {
                println!("   {:<14} share {:.3}  {}", r.word, r.share, r.kind.map_or("keep", |k| k.name()));
            }
        }
    }
}

fn cmd_parity(model: &str, golden: &str) {
    let kb = load_kb(model);
    let g = read_json(Path::new(golden));
    let c = &kb.model.cfg;
    let mut worst = 0f32;
    for row in g.as_array().unwrap() {
        let ids: Vec<u8> = row["ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u8).collect();
        let want: Vec<f32> = row["logits"].as_array().unwrap().iter().flat_map(|r| r.as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32)).collect();
        let mut st = kb_core::model::State::new(c, c.ctx);
        let got = kb.model.forward(None, &mut st, &ids, kb_core::model::Out::All);
        assert_eq!(got.len(), want.len());
        let d = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        // the same sequence in two pieces through a shared prefix must agree with the one-shot run
        let cut = ids.len() / 2;
        let mut base = kb_core::model::State::new(c, c.ctx);
        kb.model.forward(None, &mut base, &ids[..cut], kb_core::model::Out::None);
        let mut tail = kb_core::model::State::new(c, c.ctx);
        let two = kb.model.forward(Some(&base), &mut tail, &ids[cut..], kb_core::model::Out::All);
        let d2 = two.iter().zip(&got[cut * c.vocab..]).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        worst = worst.max(d);
        println!("  len {:>2}: max |logit diff| vs numpy {:.2e}   split-prefix run vs one-shot {:.2e}", ids.len(), d, d2);
    }
    println!("worst against numpy: {worst:.2e}");
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 2e-4 * (1.0 + b.abs())
}

fn cmd_extras(model: &str, path: &str) {
    let mut kb = load_kb(model);
    let r = read_json(Path::new(path));
    let (mut ok, mut bad) = (0, 0);
    for e in r["complete"].as_array().unwrap() {
        let ctx = s(e, "ctx");
        let (opts, greedy) = kb.complete_options(&ctx, 6);
        let want = e["options"].as_array().unwrap();
        let same = greedy == opt_s(e, "greedy")
            && opts.len() == want.len()
            && opts.iter().zip(want).all(|(a, b)| a.text == s(b, "text") && close(a.chance, b["chance"].as_f64().unwrap()) && close(a.value, b["value"].as_f64().unwrap()));
        if same {
            ok += 1
        } else {
            bad += 1;
            if bad <= 5 {
                println!("  complete_options differs for {ctx:?}\n    rust  {:?} greedy {:?}\n    numpy {:?} greedy {:?}", opts.iter().map(|o| (&o.text, o.chance)).collect::<Vec<_>>(), greedy, want.iter().map(|o| (s(o, "text"), o["chance"].as_f64())).collect::<Vec<_>>(), e["greedy"]);
            }
        }
    }
    println!("beam options : {ok} match, {bad} differ");
    let (mut ok, mut bad) = (0, 0);
    for e in r["letters"].as_array().unwrap() {
        let ctx = s(e, "ctx");
        let got = kb.next_letters(&ctx, 3);
        let want = e["top"].as_array().unwrap();
        if got.len() == want.len() && got.iter().zip(want).all(|(a, b)| a.0.to_string() == s(b, "ch") && close(a.1 as f64, b["p"].as_f64().unwrap())) {
            ok += 1
        } else {
            bad += 1;
        }
    }
    println!("next letters : {ok} match, {bad} differ");
    let (mut ok, mut bad) = (0, 0);
    for e in r["fix"].as_array().unwrap() {
        let ctx = s(e, "ctx");
        let got = kb.fix_options(&ctx);
        let same = match (&got, &e["result"]) {
            (None, Value::Null) => true,
            (Some(g), w) if !w.is_null() => {
                let status = match g.status {
                    FixStatus::Listed => "listed",
                    FixStatus::NotAWord => "not-a-word",
                    FixStatus::NoCandidates => "no-candidates",
                    FixStatus::Kept => "kept",
                    FixStatus::Fixed => "fixed",
                };
                let wo = w["options"].as_array().unwrap();
                status == s(w, "status")
                    && g.applied == s(w, "applied")
                    && g.options.len() == wo.len()
                    && g.options.iter().zip(wo).all(|(a, b)| a.word == s(b, "word") && close(a.share, b["share"].as_f64().unwrap()) && close(a.logp, b["logp"].as_f64().unwrap()) && a.kind.map(|k| k.name().to_string()) == opt_s(b, "kind"))
            }
            _ => false,
        };
        if same {
            ok += 1
        } else {
            bad += 1;
            if bad <= 5 {
                println!("  fix differs for {ctx:?}\n    rust  {:?}\n    numpy {}", got, e["result"]);
            }
        }
    }
    println!("fix posterior: {ok} match, {bad} differ");
}

fn retype_cost(have: &str, want: &str) -> f64 {
    if have == want {
        return 0.0;
    }
    let (h, w): (Vec<char>, Vec<char>) = (have.chars().collect(), want.chars().collect());
    let same = h.iter().zip(&w).take_while(|(a, b)| a == b).count();
    ((h.len() - same + 1) + (w.len() - same + 1)) as f64
}

struct Set {
    task: &'static str,
    src: &'static str,
}

fn cmd_bench(model: &str, root: &str, key: &str) {
    let root = PathBuf::from(root);
    let mut kb = load_kb(model);
    let refs: std::collections::HashMap<String, Option<String>> =
        read_jsonl(&root.join("results").join(format!("ref_{key}.jsonl"))).iter().map(|v| (s(v, "id"), opt_s(v, "output"))).collect();
    let sets = [Set { task: "complete", src: "oasst2" }, Set { task: "complete", src: "commits" }, Set { task: "fix", src: "oasst2" }, Set { task: "fix", src: "commits" }, Set { task: "fix", src: "real" }];
    let (mut total, mut total_same, mut total_pub, mut total_pub_n) = (0usize, 0usize, 0usize, 0usize);
    let t_all = Instant::now();
    println!("{:<22} {:>6} {:>12} {:>12} {:>10} {:>10}", "set", "items", "= numpy ref", "= published", "headline", "ms/item");
    for set in &sets {
        let (mut n, mut same, mut pubs, mut pub_n) = (0usize, 0usize, 0usize, 0usize);
        let mut scores = Vec::new();
        let mut elapsed = 0f64;
        let mut shown = 0;
        for seed in 1..=3 {
            let items = read_jsonl(&root.join("eval_data/data").join(format!("{}-{}-seed{seed}.jsonl", set.task, set.src)));
            let published: std::collections::HashMap<String, Option<String>> =
                read_jsonl(&root.join("eval_data/predictions").join(format!("keyboard-{}-{}-seed{seed}.jsonl", set.task, set.src))).iter().map(|v| (s(v, "id"), opt_s(v, "output"))).collect();
            let mut outs: Vec<Option<String>> = Vec::with_capacity(items.len());
            for it in &items {
                let ctx = s(it, "context");
                let t = Instant::now();
                let out = if set.task == "complete" { kb.complete(&ctx) } else { Some(kb.fix(&ctx)) };
                elapsed += t.elapsed().as_secs_f64();
                let id = s(it, "id");
                n += 1;
                if refs.get(&id) == Some(&out) {
                    same += 1;
                } else if shown < 4 {
                    shown += 1;
                    println!("    mismatch {id}: context ...{:?}\n      rust {:?}   numpy {:?}   published {:?}", ctx.chars().rev().take(40).collect::<String>().chars().rev().collect::<String>(), out, refs.get(&id), published.get(&id));
                }
                if key == "k0" {
                    pub_n += 1;
                    if published.get(&id) == Some(&out) {
                        pubs += 1;
                    }
                }
                outs.push(out);
            }
            scores.push(if set.task == "complete" { score_complete(&items, &outs) } else { score_fix(&items, &outs) });
        }
        let head = scores.iter().sum::<f64>() / scores.len() as f64;
        total += n;
        total_same += same;
        total_pub += pubs;
        total_pub_n += pub_n;
        let pubcol = if pub_n > 0 { format!("{pubs}/{pub_n}") } else { "-".into() };
        println!("{:<22} {:>6} {:>12} {:>12} {:>10.3} {:>10.2}", format!("{}:{}", set.task, set.src), n, format!("{same}/{n}"), pubcol, head, elapsed * 1000.0 / n as f64);
    }
    println!("all items: {total_same}/{total} equal the numpy engine's output{}", if total_pub_n > 0 { format!(", {total_pub}/{total_pub_n} equal the authors' published predictions") } else { String::new() });
    println!("wall time {:.1} s", t_all.elapsed().as_secs_f64());
    mem_line("after the benchmark");
}

fn score_complete(items: &[Value], outs: &[Option<String>]) -> f64 {
    let (mut saved, mut wrong) = (0f64, 0f64);
    for (i, o) in items.iter().zip(outs) {
        if let Some(o) = o {
            if o.is_empty() {
                continue; // an empty string is falsy in the reference
            }
            if s(i, "truth").starts_with(o.as_str()) {
                saved += o.chars().count() as f64 - 1.0;
            } else {
                wrong += 1.0;
            }
        }
    }
    (saved - 2.0 * wrong) / items.len() as f64
}

fn score_fix(items: &[Value], outs: &[Option<String>]) -> f64 {
    let (mut ms, mut ns, mut mc, mut nc) = (0f64, 0f64, 0f64, 0f64);
    for (i, o) in items.iter().zip(outs) {
        let (typed, truth, out) = (s(i, "typed"), s(i, "truth"), o.clone().unwrap_or_default());
        if !s(i, "kind").is_empty() {
            ms += retype_cost(&typed, &truth) - retype_cost(&out, &truth);
            ns += 1.0;
        } else {
            mc += -retype_cost(&out, &truth);
            nc += 1.0;
        }
    }
    100.0 * (0.02 * (ms / ns.max(1.0)) + 0.98 * (mc / nc.max(1.0)))
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() as f64 * p) as usize).min(v.len() - 1)]
}

fn timeit(label: &str, n: usize, mut f: impl FnMut(usize)) {
    for i in 0..n.min(20) {
        f(i); // warm up
    }
    let mut ts = Vec::with_capacity(n);
    for i in 0..n {
        let t = Instant::now();
        f(i);
        ts.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let mean = ts.iter().sum::<f64>() / n as f64;
    println!("  {label:<34} mean {mean:>7.2} ms   p50 {:>7.2}   p95 {:>7.2}   max {:>7.2}", pct(&mut ts.clone(), 0.5), pct(&mut ts.clone(), 0.95), pct(&mut ts, 1.0));
}

fn cmd_timing(model: &str, root: &str) {
    mem_line("process start");
    let mut kb = load_kb(model);
    mem_line("model loaded");
    let root = PathBuf::from(root);
    let comp: Vec<String> = read_jsonl(&root.join("eval_data/data/complete-oasst2-seed1.jsonl")).iter().map(|v| s(v, "context")).collect();
    let fixs: Vec<String> = read_jsonl(&root.join("eval_data/data/fix-oasst2-seed1.jsonl")).iter().map(|v| s(v, "context")).collect();
    println!("{} parameters", kb.model.n_params());
    let n = 300;
    timeit("complete (cold context each time)", n, |i| {
        kb.complete(&comp[i % comp.len()]);
    });
    timeit("fix (cold)", n, |i| {
        kb.fix(&fixs[i % fixs.len()]);
    });
    timeit("complete_options, beam 6", 60, |i| {
        kb.complete_options_only(&comp[i % comp.len()], 6);
    });
    timeit("next_letters", n, |i| {
        kb.next_letters(&comp[i % comp.len()], 3);
    });
    // typing a sentence one key at a time, a suggestion after each key: the prefix cache is warm
    let text = "Hey, can you send me the report before the meeting tomorrow morning please";
    let chars: Vec<char> = text.chars().collect();
    let t0 = kb.model.tokens_run.get();
    let mut calls = 0u64;
    timeit("complete while typing (per key)", chars.len() * 3, |i| {
        let k = i % chars.len() + 1;
        let ctx: String = chars[..k].iter().collect();
        kb.complete(&ctx);
        calls += 1;
    });
    println!("  tokens through the network per keystroke while typing: {:.1}", (kb.model.tokens_run.get() - t0) as f64 / calls as f64);
    let t0 = kb.model.tokens_run.get();
    for c in comp.iter().take(100) {
        kb.complete(c);
    }
    println!("  tokens through the network per cold complete: {:.1}", (kb.model.tokens_run.get() - t0) as f64 / 100.0);
    mem_line("after all of the above");
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let cmd = a.get(1).map(String::as_str).unwrap_or("");
    let arg = |i: usize| a.get(i).map(String::as_str).unwrap_or_else(|| die("missing argument; see the header of main.rs"));
    match cmd {
        "suggest" => cmd_suggest(arg(2), arg(3)),
        "parity" => cmd_parity(arg(2), arg(3)),
        "extras" => cmd_extras(arg(2), arg(3)),
        "bench" => cmd_bench(arg(2), arg(3), arg(4)),
        "timing" => cmd_timing(arg(2), arg(3)),
        _ => die("usage: kb suggest|parity|extras|bench|timing ... (see the header of main.rs)"),
    }
}
