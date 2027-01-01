#!/usr/bin/env python3
# Copyright 2026 Azad Kshitij
# SPDX-License-Identifier: Apache-2.0
#
# This script reads the published weights of makes-sense/keyboard-36kb (Apache-2.0, by makes-sense, made for the
# White Circle Halo Competition) and repacks them into the .kbm format. The decision rules in `Rules.read` follow
# the authors' tuned-rules report. See NOTICE and models/MODELS.md.
"""Convert the upstream checkpoints to the self-contained .kbm files that the Rust core loads.

    python tools/convert/export_kbm.py --download            # fetch the upstream files, then convert
    python tools/convert/export_kbm.py --upstream <folder>   # use a local copy of makes-sense/keyboard-36kb
    python tools/convert/export_kbm.py --check               # convert, then compare with the committed models/

<folder> holds what the Hugging Face repo holds: model-8bit/, larger/s4-balanced/ and packed/words.txt.

KBM1 layout, little-endian:
    "KBM1"
    u32 version (=1)
    u32 layers, width, heads, head_dim, mlp, vocab, context
    f32 rms_eps, rope_theta
    f64 slip_rate, far_odds, fix_at, min_gain
    u32 flags (bit0 whole_words, bit1 listed_words), u32 min_fix_letters
    u32 words_len, then the word list, UTF-8, one word per line
    tensors, in this order, each as  f32 scale + int8 data (the dequantised value is int8 * scale):
        embed_tokens [vocab, width]
        per layer: input_layernorm [width], q_proj, k_proj, v_proj, o_proj [width, width] (HF [out, in] layout),
                   post_attention_layernorm [width], gate_proj, up_proj [mlp, width], down_proj [width, mlp]
        final norm [width]
Every tensor of K0 and K4 is exactly representable as int8 * one per-tensor scale (asserted in `quant`), so the
conversion is lossless.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import struct
import sys
from pathlib import Path

import numpy as np
from safetensors.numpy import load_file

REPO = Path(__file__).resolve().parents[2]
UPSTREAM_ID = "makes-sense/keyboard-36kb"


class Rules:
    """The keyboard's decision rules (when to complete, how far, when a fix is worth it)."""

    def __init__(self, slip_rate=0.01, far_odds=0.03, fix_at=0.9, min_gain=0.0, whole_words=False,
                 listed_words=True, min_fix_letters=2):
        self.slip_rate, self.far_odds, self.fix_at, self.min_gain = slip_rate, far_odds, fix_at, min_gain
        self.whole_words, self.listed_words, self.min_fix_letters = whole_words, listed_words, min_fix_letters

    @classmethod
    def read(cls, path: Path) -> "Rules":
        """The first fix row and the first complete row of the authors' rules-tune-report.json."""
        r = json.loads(Path(path).read_text())
        f, c = r["fix"][0], r["complete"][0]
        return cls(f["slip_rate"], f["far_odds"], f["fix_at"], c["min_gain"], c["whole_words"],
                   c.get("listed_words", False), f.get("min_fix_letters", 1))


def quant(v: np.ndarray, name: str, allow_quantize: bool = False):
    v = np.asarray(v, dtype=np.float32)
    amax = np.abs(v).max()
    s = np.float32(amax / 127.0) if amax > 0 else np.float32(1.0)
    q = np.round(v / s)
    if not allow_quantize:
        assert np.array_equal((q * s).astype(np.float32), v), f"{name} is not exactly int8 * scale"
    else:
        q = np.clip(q, -127, 127)
    return q.astype(np.int8), s


def export(folder: Path, rules_path: Path | None, words_path: Path, out_path: Path, allow_quantize: bool = False) -> bytes:
    cfg = json.loads((folder / "config.json").read_text())
    W = load_file(str(folder / "model.safetensors"))
    rules = Rules.read(rules_path) if rules_path else Rules()
    L, D, H, I, V = (cfg[k] for k in ("num_hidden_layers", "hidden_size", "num_attention_heads", "intermediate_size", "vocab_size"))
    HD, CTX = cfg.get("head_dim", D // H), cfg["max_position_embeddings"]
    theta = cfg.get("rope_parameters", {}).get("rope_theta", cfg.get("rope_theta", 10000.0))
    assert cfg["tie_word_embeddings"] and cfg["num_key_value_heads"] == H and cfg["hidden_act"] == "silu"
    blob = "\n".join(words_path.read_text().split()).encode("utf8")

    out = bytearray(b"KBM1")
    out += struct.pack("<I", 1)
    out += struct.pack("<7I", L, D, H, HD, I, V, CTX)
    out += struct.pack("<2f", cfg["rms_norm_eps"], theta)
    out += struct.pack("<4d", rules.slip_rate, rules.far_odds, rules.fix_at, rules.min_gain)
    out += struct.pack("<2I", int(rules.whole_words) | (int(rules.listed_words) << 1), rules.min_fix_letters)
    out += struct.pack("<I", len(blob)) + blob

    order = ["model.embed_tokens.weight"]
    for i in range(L):
        p = f"model.layers.{i}."
        order += [p + n for n in ("input_layernorm.weight", "self_attn.q_proj.weight", "self_attn.k_proj.weight",
                                  "self_attn.v_proj.weight", "self_attn.o_proj.weight", "post_attention_layernorm.weight",
                                  "mlp.gate_proj.weight", "mlp.up_proj.weight", "mlp.down_proj.weight")]
    order.append("model.norm.weight")
    assert set(order) == set(W), set(W) ^ set(order)
    for name in order:
        q, s = quant(W[name], name, allow_quantize=allow_quantize)
        out += struct.pack("<f", float(s)) + q.tobytes()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_bytes(bytes(out))
    print(f"{out_path.name}: {len(out):,} bytes  (L={L} D={D} H={H} hd={HD} I={I} V={V} ctx={CTX}; "
          f"fix_at={rules.fix_at} min_fix={rules.min_fix_letters} listed={rules.listed_words} min_gain={rules.min_gain})")
    return bytes(out)


def download(target: Path) -> Path:
    try:
        from huggingface_hub import snapshot_download
    except ImportError:
        sys.exit("--download needs huggingface_hub (pip install -r tools/convert/requirements.txt)")
    return Path(snapshot_download(UPSTREAM_ID, local_dir=str(target), allow_patterns=[
        "model-8bit/config.json", "model-8bit/model.safetensors",
        "larger/s4-balanced/model-8bit/config.json", "larger/s4-balanced/model-8bit/model.safetensors",
        "larger/s4-balanced/rules-tune-report.json", "packed/words.txt", "README.md"]))


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    src = ap.add_mutually_exclusive_group(required=True)
    src.add_argument("--upstream", type=Path, help="local copy of the Hugging Face repo")
    src.add_argument("--download", action="store_true", help=f"fetch the needed files of {UPSTREAM_ID} into tools/convert/.upstream")
    src.add_argument("--checkpoint", type=Path, help="a local HF checkpoint folder (config.json + model.safetensors); float weights are quantised to per-tensor int8")
    ap.add_argument("--out", type=Path, default=REPO / "models", help="where to write k0.kbm and k4.kbm (default: models/)")
    ap.add_argument("--check", action="store_true", help="write to a temp folder and compare SHA-256 with the committed models/")
    ap.add_argument("--words", type=Path, help="word list for --checkpoint (one word per line)")
    ap.add_argument("--out-file", type=Path, help="output .kbm file for --checkpoint")
    a = ap.parse_args()

    if a.checkpoint:
        if a.words is None or a.out_file is None:
            ap.error("--checkpoint needs --words and --out-file")
        export(a.checkpoint, None, a.words, a.out_file, allow_quantize=True)
        return 0
    up = download(Path(__file__).parent / ".upstream") if a.download else a.upstream
    out = a.out
    if a.check:
        import tempfile
        out = Path(tempfile.mkdtemp(prefix="kbm-"))
    words = up / "packed" / "words.txt"
    k4 = up / "larger" / "s4-balanced"
    built = {
        "k0.kbm": export(up / "model-8bit", None, words, out / "k0.kbm"),
        "k4.kbm": export(k4 / "model-8bit", k4 / "rules-tune-report.json", words, out / "k4.kbm"),
    }
    if not a.check:
        return 0
    bad = 0
    for name, data in built.items():
        have = (REPO / "models" / name).read_bytes()
        same = hashlib.sha256(have).hexdigest() == hashlib.sha256(data).hexdigest()
        print(f"{name}: {'identical to the committed file' if same else 'DIFFERENT from the committed file'}"
              f"  sha256 {hashlib.sha256(data).hexdigest()}")
        bad += not same
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
