#!/usr/bin/env python3
"""WASM size delta between a PR and its base (#339).

  wasm_size.py measure <wasm dir> <out.json>
  wasm_size.py report <base.json> <head.json>   # prints the markdown table
"""
import json
import os
import sys

CONTRACTS = ("circle", "reputation")
WARN_PERCENT = 5.0


def measure(wasm_dir):
    return {name: os.path.getsize(os.path.join(wasm_dir, f"{name}.wasm")) for name in CONTRACTS}


def load(path):
    """Read sizes, accepting only known contracts with whole-number values.

    The files come from a run of the PR's own code, so they are untrusted.
    """
    with open(path, encoding="utf-8") as handle:
        data = json.load(handle)
    return {n: data[n] for n in CONTRACTS if type(data.get(n)) is int and data[n] >= 0}


def report(base, head):
    lines = ["### WASM size", "", "| Contract | Base (bytes) | PR (bytes) | Delta |", "| --- | ---: | ---: | ---: |"]
    over = []
    for name in CONTRACTS:
        old, new = base.get(name), head.get(name)
        if not old or new is None:
            lines.append(f"| {name} | {old or 'n/a'} | {'n/a' if new is None else new} | n/a |")
            continue
        percent = (new - old) * 100 / old
        flag = ""
        if percent > WARN_PERCENT:
            over.append(name)
            flag = " ⚠️"
        lines.append(f"| {name} | {old} | {new} | {new - old:+d} ({percent:+.2f}%){flag} |")
    if over:
        lines += ["", f"⚠️ **{', '.join(over)}** grew by more than {WARN_PERCENT:g}%."]
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    if sys.argv[1] == "measure":
        with open(sys.argv[3], "w", encoding="utf-8") as out:
            json.dump(measure(sys.argv[2]), out)
    else:
        sys.stdout.reconfigure(encoding="utf-8")
        print(report(load(sys.argv[2]), load(sys.argv[3])), end="")
