#!/usr/bin/env python3
# Copyright 2026 Azad Kshitij
# SPDX-License-Identifier: Apache-2.0
"""Write THIRD_PARTY_LICENSES.md: every crate that goes into the Windows build, with its licence text.

    python tools/third_party.py [target-triple]      (run from the repository root, after a `cargo fetch` or build)
"""
import json, os, glob, hashlib, collections, subprocess, sys
target = sys.argv[1] if len(sys.argv) > 1 else "x86_64-pc-windows-msvc"
d = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--filter-platform", target], check=True, capture_output=True, text=True).stdout)
ws = set(d["workspace_members"])
resolve_ids = {n["id"] for n in d["resolve"]["nodes"]}
pk = [p for p in d["packages"] if p["id"] in resolve_ids and p["id"] not in ws]
pk.sort(key=lambda p: (p["name"], p["version"]))
cnt = collections.Counter((p.get("license") or "NONE") for p in pk)
texts = collections.OrderedDict()  # hash -> (text, [crates])
nolic = []
for p in pk:
    base = os.path.dirname(p["manifest_path"])
    files = []
    for pat in ("LICEN[SC]E*", "COPYING*", "NOTICE*", "UNLICENSE*", "licenses/*", "fonts/*.txt", "LICENSES/*"):
        files += glob.glob(os.path.join(base, pat))
    files = sorted({f for f in files if os.path.isfile(f)})
    if not files: nolic.append(p["name"])
    for f in files:
        t = open(f, encoding="utf8", errors="replace").read().strip()
        h = hashlib.sha256(t.encode()).hexdigest()
        texts.setdefault(h, (t, []))[1].append(f"{p['name']} {p['version']}")
out = ["# Third-party licences", "",
       "Keymind itself is Apache-2.0 (see `LICENSE`). The program is built with the open source crates below (the ones that go into",
       f"`keymind.exe` for `{target}`, and the dev/test tools in this workspace), plus the fonts that egui embeds.",
       "Windows' Segoe UI is read from the system at run time and is not distributed here.",
       "The AI models are covered separately in `NOTICE` and `models/MODELS.md`.", "",
       f"Generated from `cargo metadata` ({len(pk)} crates). Regenerate with `python tools/third_party.py`.", "",
       "## Licence summary", "", "| Licence expression | Crates |", "|---|---|"]
for k, v in cnt.most_common(): out.append(f"| {k} | {v} |")
out += ["", "## Crates", "", "| Crate | Version | Licence |", "|---|---|---|"]
for p in pk: out.append(f"| {p['name']} | {p['version']} | {p.get('license') or 'see source'} |")
if nolic: out += ["", "No licence file was found in the packaged source of: " + ", ".join(sorted(set(nolic))) + " (their `Cargo.toml` states the licence above)."]
out += ["", "## Licence texts", "", "Identical texts are shown once, with the crates that carry them.", ""]
for h, (t, who) in texts.items():
    out += ["<details><summary>" + ", ".join(sorted(set(who))[:6]) + (f" and {len(set(who))-6} more" if len(set(who)) > 6 else "") + "</summary>", "", "```text", t, "```", "", "</details>", ""]
open("THIRD_PARTY_LICENSES.md", "w", encoding="utf8", newline="\n").write("\n".join(out))
print(len(pk), "crates;", len(texts), "unique texts;", "no file:", len(set(nolic)))
print(cnt.most_common(30))
bad = [k for k in cnt if any(x in k for x in ("GPL", "MPL", "CC-BY", "SSPL", "NONE"))]
print("flag:", bad)
