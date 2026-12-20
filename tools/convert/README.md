# Model converter

`export_kbm.py` turns the published checkpoints of
[`makes-sense/keyboard-36kb`](https://huggingface.co/makes-sense/keyboard-36kb) (Apache-2.0, by **makes-sense**) into
the `.kbm` files in [`models/`](../../models). You only need it to rebuild or audit the models. Building and
running Keymind does not need Python.

```powershell
python -m pip install -r tools/convert/requirements.txt

# fetch only the files needed (about 4 MB) and convert them into models/
python tools/convert/export_kbm.py --download

# or use a copy of the Hugging Face repository you already have
python tools/convert/export_kbm.py --upstream path\to\keyboard-36kb

# convert into a temp folder and compare SHA-256 with the committed models/
python tools/convert/export_kbm.py --download --check
```

`--check` exits 0 when both files are byte for byte identical to the committed ones; CI runs it.

The upstream folder must contain `model-8bit/`, `larger/s4-balanced/` (with `model-8bit/` and
`rules-tune-report.json`) and `packed/words.txt`. The `.kbm` layout is documented at the top of the script and
read by [`crates/kb-core/src/model.rs`](../../crates/kb-core/src/model.rs).

The conversion is lossless: each tensor is asserted to be exactly `int8 * one scale`. The converted files are
derivative works of the upstream model and stay under its Apache-2.0 licence; see [`NOTICE`](../../NOTICE) and
[`models/MODELS.md`](../../models/MODELS.md).
