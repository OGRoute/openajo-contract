#!/usr/bin/env python3
"""Open one labelled issue per new RustSec advisory (#338).

  advisories.py <cargo-audit --json output>

Reads REPO from the environment. An advisory is "new" when no open issue with
the label mentions its id in the title.
"""
import json
import os
import sys

from github import gh

LABEL = "security-advisory"


def findings(report):
    """Advisory id -> details, merging the crate versions it affects."""
    found = {}
    for item in report["vulnerabilities"]["list"]:
        advisory, package = item["advisory"], item["package"]
        entry = found.setdefault(advisory["id"], {"advisory": advisory, "packages": set()})
        entry["packages"].add(f"{package['name']} {package['version']}")
    return found


def new_issues(report, open_titles):
    issues = []
    for advisory_id, entry in sorted(findings(report).items()):
        if any(advisory_id in title for title in open_titles):
            continue
        advisory, packages = entry["advisory"], sorted(entry["packages"])
        issues.append(
            {
                "title": f"[{advisory_id}] {advisory['title']}",
                "labels": [LABEL],
                "body": "\n".join(
                    [
                        f"`cargo audit` reports **{advisory_id}** in `Cargo.lock`.",
                        "",
                        f"Affected: {', '.join(f'`{p}`' for p in packages)}",
                        "",
                        f"Details: https://rustsec.org/advisories/{advisory_id}",
                    ]
                ),
            }
        )
    return issues


def main(path):
    repo = os.environ["REPO"]
    with open(path, encoding="utf-8") as handle:
        report = json.load(handle)
    pages = gh(f"repos/{repo}/issues?state=open&labels={LABEL}&per_page=100", "--paginate", "--slurp")
    titles = [issue["title"] for page in pages for issue in page]
    for issue in new_issues(report, titles):
        created = gh(f"repos/{repo}/issues", "-X", "POST", payload=issue)
        print(f"opened #{created['number']}: {issue['title']}")


if __name__ == "__main__":
    main(sys.argv[1])
