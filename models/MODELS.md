# Models

Keymind ships three models. **They were not trained by this project.** They are the published weights of
[`makes-sense/keyboard-36kb`](https://huggingface.co/makes-sense/keyboard-36kb) by **makes-sense**, made for the
White Circle Halo Competition and released under the **Apache License 2.0**. This project only repacked them into
one file format its Rust engine reads. See [`NOTICE`](../NOTICE) for the formal attribution.

| File | App name | Upstream path | Parameters | Size |
|---|---|---|---|---|
| `k0.kbm` | Small model 36 KB | `model-8bit/` | 35,856 | 290,057 bytes |
| `k4.kbm` | Medium model 3.5 MB | `larger/s4-balanced/model-8bit/` (rules from `larger/s4-balanced/rules-tune-report.json`) | 3.55 M | 3,804,773 bytes |
| `k4-control.kbm` | (evaluation) | converted from the 3.55M new-data control | 3.55 M | 3,804,773 bytes |
| `k5.kbm` | Large model 6.8 MB | converted from the 6.83M new-data K5 model | 6.83 M | 7,085,413 bytes |
| `hinglish_seed.txt` | (optional word list) | none: written by hand for this project | | |

All three are character-level Llama models (RMSNorm, RoPE, SwiGLU, tied embeddings, a 43-symbol alphabet, 64-character
context for K0/K4 and 256-character context for the new `k4-control`/`k5`). K0 has 5 layers of width 24, K4 has 8
layers of width 192; K5 has 8 layers of width 256. The dictionary in every `.kbm` was expanded from the upstream
15,000 words to 30,000 words (15,000 upstream + 14,682 corpus-frequency words + 318 curated workplace/everyday words).

## What was changed

Nothing was retrained or fine-tuned. `tools/convert/export_kbm.py` does three things:

1. Reads the upstream `model.safetensors` (the "8-bit" checkpoint, stored dequantised). Every tensor is exactly
   `int8 * one scale`, which the script asserts, so storing it as int8 plus a scale is **lossless**.
2. Appends the expanded 30,000-word list (`packed/words.txt` in the Keyboard project: the upstream 15,000 words followed by high-frequency corpus words and curated workplace/everyday words).
3. Appends the decision rules (slip rate, fix threshold and so on). K0 uses the rule defaults; K4 reads the first
   `fix` and `complete` rows of the authors' `rules-tune-report.json`.

The layout (`KBM1`) is documented at the top of the script.

## Checksums

Upstream inputs (as downloaded from the repository):

| Input | SHA-256 |
|---|---|
| `model-8bit/model.safetensors` | `369fa8576d86e67bbe23af147db3b02d6a5d834bd87135034459eb6c07328514` |
| `larger/s4-balanced/model-8bit/model.safetensors` | `888a7ce491b79c8c8c7889440abefb850b42ac1b0eee87336e3a4bf6ad33ef2c` |
| `larger/s4-balanced/rules-tune-report.json` | `be8cbd4ea2027618a91bd5c517bbe7c58ec40b9ae275611a635c2787228606ad` |
| `packed/words.txt` | `63e534b6c305df7672bb4dbebc90d137a270da37f5c6429a3779a62474d282ee` |

Outputs (committed in this folder):

| File | SHA-256 |
|---|---|
| `k0.kbm` | `1ac86351bd36945b696438514cce4bfda526ad0055a5bdbc216b3d21b7bfa4a2` |
| `k4.kbm` | `7d7f29420f773e0ea8ca152fbd4f68afb99d21e70c1166a39b199fd539630c06` |
| `hinglish_seed.txt` | `92051cb998af966a919aff160e59f45400c857993ae4c9785aa7ac6d9bf95e3d` |

To check them yourself: `python tools/convert/export_kbm.py --download --check` (see
[`tools/convert/README.md`](../tools/convert/README.md)). The converter was run against a local copy of the upstream
repository and reproduced both `.kbm` files byte for byte.

## Where the model's knowledge comes from

According to the upstream model card, the small model was trained from scratch on 120,000 typed lines (WildChat
English user turns and Civil Comments), and the word list was counted over the same sources. For the 3.55 M model, see the
upstream card (it was trained on more text). The data is published as
[`makes-sense/keyboard-train`](https://huggingface.co/datasets/makes-sense/keyboard-train).

> **Not independently verified.** The licences of those training sources are set by their own owners. This project
> relied on the upstream repository's Apache-2.0 declaration for the weights and could not open the dataset card
> while this repository was prepared. If you need to be certain for your use, read the dataset card and the upstream
> model card yourself.

## Benchmark and test data

The upstream benchmark ([`makes-sense/keyboard-eval`](https://huggingface.co/datasets/makes-sense/keyboard-eval))
mixes sources under different licences (Apache-2.0, CC-BY-4.0 and per-repository licences). It is **not** included
here. `tests/golden_*.json` hold only token ids and logits produced from the models, used to check that the Rust
engine matches the reference. `kb bench` (the developer CLI) needs the benchmark files to be downloaded separately.

## Limits (from the upstream card)

English only; it cannot suggest digits; it stays silent at the start of a sentence; it cannot see the screen. Chat
slang is not measured, so a correct slang word can still be "fixed".
