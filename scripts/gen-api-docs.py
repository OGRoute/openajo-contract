#!/usr/bin/env python3
"""Generate docs/reference/api.md from the contracts' public entry points (#348).

Reads every `#[contractimpl]` block in `contracts/*/src/lib.rs` and the
`#[contracttype]` / `#[contracterror]` definitions beside it, and writes one
page with, for each public function: its signature (request and response
types), its doc comment, and an example `stellar contract invoke` command.
Types the signatures use are listed with their fields, and every error with
its code and meaning.

    python3 scripts/gen-api-docs.py            # rewrite docs/reference/api.md
    python3 scripts/gen-api-docs.py --check    # exit 1 if the file is stale

Standard library only. The page is generated: edit the `///` comments in the
contract source (the hand-written pages in this folder are the narrative).
Example values are placeholders chosen by type; a function is shown as
read-only (simulated with `--send=no`) when its name starts with `get_`,
`is_`, `has_`, `can_`, `list_` or `preview`, or is one of READ_ONLY below.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "reference" / "api.md"
CONTRACTS = ["circle", "reputation"]
READ_ONLY_PREFIXES = ("get_", "is_", "has_", "can_", "list_", "preview")
READ_ONLY = {
    "version", "total_circles", "cycle_deadline", "payout_position", "next_recipient",
    "pot_preview", "get_unpaid", "token_allowlist_enabled", "is_token_allowed",
}
ACTORS = (
    "admin", "creator", "member", "payer", "keeper", "caller", "owner", "reporter",
    "funder", "new_admin", "sponsor", "recipient", "inviter", "a", "b", "voter",
)


def strip_doc(lines):
    out = []
    for line in lines:
        text = line.strip()[3:]
        text = text[1:] if text.startswith(" ") else text
        # rustdoc intra-doc links ([`Name`]) have no target in Markdown: keep the code span.
        text = re.sub(r"\[`([^`]+)`\]\((?:Self|crate|super)::[^)]*\)", r"`\1`", text)
        out.append(re.sub(r"\[`([^`]+)`\](?!\()", r"`\1`", text))
    return out


def balanced_end(text, start, open_ch, close_ch):
    depth = 0
    for i in range(start, len(text)):
        if text[i] == open_ch:
            depth += 1
        elif text[i] == close_ch:
            depth -= 1
            if depth == 0:
                return i
    raise ValueError("unbalanced " + open_ch)


def split_top(text, sep=","):
    parts, depth, cur = [], 0, ""
    for ch in text:
        if ch in "<([":
            depth += 1
        elif ch in ">)]":
            depth -= 1
        if ch == sep and depth == 0:
            parts.append(cur)
            cur = ""
        else:
            cur += ch
    if cur.strip():
        parts.append(cur)
    return [p.strip() for p in parts if p.strip()]


def impl_blocks(source):
    """Yield the body text of each `#[contractimpl]` impl block."""
    for m in re.finditer(r"#\[contractimpl\]", source):
        brace = source.index("{", m.end())
        end = balanced_end(source, brace, "{", "}")
        yield source[brace + 1 : end]


def functions(source):
    """Public functions of the contract impls, in source order."""
    out = []
    for body in impl_blocks(source):
        docs, i = [], 0
        lines = body.split("\n")
        while i < len(lines):
            line = lines[i]
            stripped = line.strip()
            if stripped.startswith("///"):
                docs.append(line)
            elif stripped.startswith("#[") or stripped == "":
                if stripped == "":
                    docs = []
            elif re.match(r"pub\s+fn\s", stripped):
                rest = "\n".join(lines[i:])
                name = re.match(r"\s*pub\s+fn\s+(\w+)", rest).group(1)
                open_paren = rest.index("(")
                close_paren = balanced_end(rest, open_paren, "(", ")")
                params = split_top(rest[open_paren + 1 : close_paren])
                tail = rest[close_paren + 1 : rest.index("{", close_paren)]
                ret = tail.strip()[2:].strip() if tail.strip().startswith("->") else None
                args = []
                for p in params:
                    pname, ptype = [x.strip() for x in p.split(":", 1)]
                    pname = re.sub(r"^mut\s+", "", pname)
                    if ptype == "Env":
                        continue
                    args.append((pname, ptype))
                out.append({"name": name, "args": args, "ret": ret, "doc": strip_doc(docs)})
                # Skip past the body of this function.
                brace = rest.index("{", close_paren)
                consumed = rest[: balanced_end(rest, brace, "{", "}")].count("\n")
                i += consumed
                docs = []
            else:
                docs = []
            i += 1
    return out


def type_defs(source):
    """`#[contracttype]` structs and enums, and `#[contracterror]` enums."""
    defs = {}
    pattern = re.compile(r"((?:[ \t]*///[^\n]*\n)*)[ \t]*#\[(contracttype|contracterror)\][^{;]*?\bpub\s+(struct|enum)\s+(\w+)[^{]*\{", re.S)
    for m in pattern.finditer(source):
        kind, name = m.group(3), m.group(4)
        end = balanced_end(source, m.end() - 1, "{", "}")
        body = source[m.end() : end]
        doc = " ".join(strip_doc([l for l in m.group(1).split("\n") if l.strip()]))
        entries, pending = [], []
        for line in body.split("\n"):
            s = line.strip()
            if s.startswith("///"):
                pending.append(line)
            elif s.startswith("#[") or s == "" or s.startswith("//"):
                continue
            else:
                entries.append((s.rstrip(","), " ".join(strip_doc(pending))))
                pending = []
        defs[name] = {"attr": m.group(2), "kind": kind, "doc": doc, "entries": entries}
    return defs


def sample(ty, name, types, nested=False):
    """A placeholder value for a CLI argument of type `ty`."""
    ty = ty.strip()
    if ty == "Address":
        return f'"${name.upper()}"' if not nested else f'"<{name.upper()}>"'
    if ty in ("u32", "i32"):
        return "1"
    if ty in ("u64", "i64"):
        return "3600"
    if ty in ("u128", "i128"):
        return "100"
    if ty == "bool":
        return "true"
    if ty in ("String", "Symbol"):
        return '"example"'
    if ty == "Bytes":
        return '"6578616d706c65"'
    if re.fullmatch(r"BytesN<\d+>", ty):
        n = int(re.search(r"\d+", ty).group())
        return '"' + "ab" * n + '"'
    m = re.fullmatch(r"Vec<(.+)>", ty)
    if m:
        inner = sample(m.group(1), name, types, True)
        return "'[" + json_value(inner) + "]'"
    if ty in types and types[ty]["kind"] == "struct":
        fields = []
        for entry, _doc in types[ty]["entries"]:
            fname, ftype = [x.strip() for x in entry.replace("pub ", "", 1).split(":", 1)]
            if ftype.startswith("Option<"):
                fields.append(f'"{fname}": null')
            else:
                v = sample(ftype, fname, types, True)
                fields.append(f'"{fname}": {json_value(v)}')
        return "'{" + ", ".join(fields) + "}'"
    if ty in types and types[ty]["kind"] == "enum":
        first = types[ty]["entries"][0][0].split("=")[0].split("(")[0].strip()
        return f"'\"{first}\"'"
    return '"<value>"'


def json_value(v):
    if v.startswith("'"):
        return v.strip("'")
    return v if re.fullmatch(r"-?\d+|true|false", v) or v.startswith('"') else '"' + v + '"'


def is_read_only(name):
    return name in READ_ONLY or name.startswith(READ_ONLY_PREFIXES)


def example(contract, fn, types):
    actor = next((n for n, t in fn["args"] if t == "Address" and n in ACTORS), None)
    lines = [f"stellar contract invoke --id \"${contract.upper()}_ID\" --network testnet \\"]
    ro = is_read_only(fn["name"])
    lines.append(f"  --source {actor if actor and not ro else 'alice'} \\")
    if ro:
        lines.append("  --send=no \\")
    lines.append("  -- " + fn["name"] + (" \\" if any(not t.startswith("Option<") for _, t in fn["args"]) else ""))
    shown = [(n, t) for n, t in fn["args"] if not t.startswith("Option<")]
    for k, (n, t) in enumerate(shown):
        tail = " \\" if k < len(shown) - 1 else ""
        lines.append(f"  --{n.replace('_', '-')} {sample(t, n, types)}{tail}")
    omitted = [n for n, t in fn["args"] if t.startswith("Option<")]
    out = "\n".join(lines)
    note = f"\nOptional arguments left out (omit for `None`): {', '.join('`' + n + '`' for n in omitted)}." if omitted else ""
    return out, note


def user_types(ty, types, seen):
    for word in re.findall(r"[A-Z]\w*", ty):
        if word in types and word not in seen:
            seen.append(word)
            for entry, _ in types[word]["entries"]:
                user_types(entry.split(":", 1)[-1], types, seen)


def render():
    out = [
        "# API reference",
        "",
        "> Generated by `scripts/gen-api-docs.py` from the contracts' public entry points and",
        "> their `///` doc comments; do not edit by hand. Regenerate with",
        "> `python3 scripts/gen-api-docs.py`; CI fails if this file is stale.",
        "",
        "Every public function of the `circle` and `reputation` contracts, with its request and",
        "response types, what it does, and an example call. Example values are placeholders:",
        "`$NAME` stands for an address you supply (a `G...` account or `C...` contract), `$CIRCLE_ID`",
        "style variables for contract ids, and `alice` for a `stellar keys` identity that signs.",
        "Read-only functions are simulated with `--send=no`. The narrative pages",
        "([circle](circle.md), [reputation](reputation.md), [errors](errors.md), [events](events.md))",
        "explain the behaviour; this page is the complete, always-current list.",
        "",
    ]
    for contract in CONTRACTS:
        base = ROOT / "contracts" / contract / "src"
        source = (base / "lib.rs").read_text(encoding="utf-8")
        types = {}
        for f in sorted(base.glob("*.rs")):
            if not f.name.startswith("test"):
                types.update(type_defs(f.read_text(encoding="utf-8")))
        fns = functions(source)
        out += [f"## `{contract}`", "", f"{len(fns)} public functions.", "", "| Function | Arguments | Returns |", "|---|---|---|"]
        for fn in fns:
            args = ", ".join(f"`{n}: {t}`" for n, t in fn["args"]) or "none"
            out.append(f"| [`{fn['name']}`](#{contract}-{fn['name'].strip('_').replace('_', '-')}) | {args} | {('`' + fn['ret'] + '`') if fn['ret'] else 'nothing'} |")
        out.append("")
        for fn in fns:
            out += [f'<a id="{contract}-{fn["name"].strip("_").replace("_", "-")}"></a>', f"### `{contract}::{fn['name']}`", ""]
            sig_args = ", ".join(f"{n}: {t}" for n, t in fn["args"])
            out += ["```rust", f"fn {fn['name']}({sig_args})" + (f" -> {fn['ret']}" if fn["ret"] else ""), "```", ""]
            out += [*fn["doc"], ""] if fn["doc"] else []
            seen = []
            for _, t in fn["args"]:
                user_types(t, types, seen)
            if fn["ret"]:
                user_types(fn["ret"], types, seen)
            if seen:
                out += ["Types: " + ", ".join(f"[`{s}`](#{contract}-type-{s.lower()})" for s in seen) + ".", ""]
            ex, note = example(contract, fn, types)
            out += ["```sh", ex, "```", ""]
            if note:
                out += [note.strip(), ""]
        shown = sorted(n for n, d in types.items() if d["attr"] == "contracttype" and n != "DataKey")
        if shown:
            out += [f"### `{contract}` types", ""]
            for name in shown:
                d = types[name]
                out += [f'<a id="{contract}-type-{name.lower()}"></a>', f"#### `{name}` ({d['kind']})", ""]
                if d["doc"]:
                    out += [d["doc"], ""]
                out += ["| Member | Notes |", "|---|---|"]
                for entry, doc in d["entries"]:
                    out.append(f"| `{entry.replace('pub ', '', 1)}` | {doc.replace('|', chr(92) + '|')} |")
                out.append("")
        errs = [d for n, d in types.items() if d["attr"] == "contracterror"]
        for d in errs:
            out += [f"### `{contract}` errors", "", "| Code | Name | Raised when |", "|---|---|---|"]
            for entry, doc in d["entries"]:
                name, _, code = entry.partition("=")
                out.append(f"| {code.strip()} | `{name.strip()}` | {doc.replace('|', chr(92) + '|')} |")
            out.append("")
    return "\n".join(out).rstrip() + "\n"


def main(argv):
    text = render()
    if "--check" in argv:
        current = OUT.read_text(encoding="utf-8").replace("\r\n", "\n") if OUT.exists() else ""
        if current != text:
            print(f"error: {OUT.relative_to(ROOT)} is stale; run python3 scripts/gen-api-docs.py", file=sys.stderr)
            return 1
        print("api reference is up to date")
        return 0
    OUT.write_text(text, encoding="utf-8", newline="\n")
    print(f"wrote {OUT.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
