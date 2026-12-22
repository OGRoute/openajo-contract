#!/usr/bin/env python3
"""Post the PR comment for a finished workflow run. Runs from the default branch.

  comment.py wasm-size|preview <artifact dir>

Reads REPO, HEAD_OWNER, HEAD_BRANCH and HEAD_SHA from the environment.
"""
import os
import sys

import preview
import wasm_size
from github import find_pull_request, upsert_comment


def main(kind, artifacts):
    repo, sha = os.environ["REPO"], os.environ["HEAD_SHA"]
    pr = find_pull_request(repo, os.environ["HEAD_OWNER"], os.environ["HEAD_BRANCH"], sha)
    if pr is None:
        print("No pull request matches this run; nothing to do.")
        return
    if kind == "wasm-size":
        base, head = (os.path.join(artifacts, f"{side}.json") for side in ("base", "head"))
        if not (os.path.exists(base) and os.path.exists(head)):
            return
        body = wasm_size.report(wasm_size.load(base), wasm_size.load(head))
    elif pr["state"] == "closed":
        body = preview.CLOSED
    else:
        record = os.path.join(artifacts, "testnet.json")
        if not os.path.exists(record):
            return
        body = preview.render(record, sha)
    upsert_comment(repo, pr["number"], f"<!-- openajo-{kind} -->", body)


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
