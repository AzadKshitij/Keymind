# Benchmarks

All numbers below were measured by the author on **one machine**: a Ryzen 7 PRO 8840U laptop, Windows 11, one thread
for the engine figures. Treat them as indicative, not as a promise.

## Correctness against the reference

The Rust core was checked against a numpy re-implementation of the authors' reference (itself matching the upstream
`transformers` model to 5e-5) on the upstream benchmark `makes-sense/keyboard-eval`
(three seeds, five sets, **11,145 items**):

| Check | Small (36 KB, "K0") | Medium (3.55M, "K4") |
|---|---|---|
| logits vs numpy, worst absolute difference | 8e-5 | 1e-5 |
| benchmark items whose output equals the numpy engine | 11,145 / 11,145 | 11,145 / 11,145 |
| equal to the authors' published predictions | 11,145 / 11,145 | (none published) |
| beam options / next letters / fix posterior vs numpy (120 / 120 / 240 cases) | all match | all match |

Those runs were done in the author's workbench, which holds the benchmark files and the numpy reference outputs; neither is
shipped in this repository (the benchmark mixes licences). This repository's tests re-check the logits against
`tests/golden_k0.json` and `tests/golden_k4.json` and run the engine on its own sentences.

## Speed and memory

| | Small | Medium |
|---|---|---|
| cold completion, mean (p95) | 0.3 ms (0.5) | 12-16 ms (20-34) |
| completion per key while typing, mean | 0.2 ms | 7-10 ms |
| beam-6 alternatives, mean | 1.6 ms | 45-70 ms |
| private memory after loading / after use | 1.4 / 2.4 MB | 5.4 / 7.1 MB |

How: weights stay int8 and are widened inside the dot product, AVX2 is chosen at run time, the KV cache is reused
between keystrokes and between the steps of one suggestion, and all kernels sum in a fixed order, so results are
bit-identical with or without AVX2.

## The program

| | |
|---|---|
| `keymind.exe` | about 11 MB (the models, the window, the icon inside) |
| tray alone, "Suggest in all apps" on | about 8 MB private, about 40 MB working set (mostly the mapped model file), about 16 ms CPU in 10 s idle |
| window while open | about 95 MB private; a separate process whose memory returns when it closes |

## Quality of the models (upstream numbers)

These are the upstream authors' figures, not ours; see the
[model card](https://huggingface.co/makes-sense/keyboard-36kb). Against the macOS built-in on their benchmark, the small
model saves about +0.24 keystrokes per prompt on chat completion and +7.0 per 100 words on fixing chat typos. The model
changes about 13 correct words in 10,000 on chat.

## Reproduce

```powershell
cargo test --release --workspace                       # includes the logits checks against tests/golden_*.json
cargo run --release -p kb-cli -- suggest models\k4.kbm "see you tomo"
```
`kb bench`, `kb parity`, `kb extras` and `kb timing` need the benchmark data (download `makes-sense/keyboard-eval`) and, for
`bench`, the numpy reference outputs; they are developer tools.
