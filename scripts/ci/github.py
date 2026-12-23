"""Small wrappers around the `gh` CLI shared by the CI scripts."""
import json
import subprocess


def gh(*args, payload=None):
    result = subprocess.run(
        ["gh", "api", *args] + (["--input", "-"] if payload is not None else []),
        input=None if payload is None else json.dumps(payload),
        capture_output=True,
        text=True,
        check=True,
    )
    return json.loads(result.stdout) if result.stdout.strip() else None


def upsert_comment(repo, pr, marker, body):
    """Create the bot's comment on a PR, or edit the one carrying `marker`."""
    pages = gh(f"repos/{repo}/issues/{pr}/comments", "--paginate", "--slurp")
    existing = next(
        (
            c
            for page in pages
            for c in page
            if c["user"]["login"] == "github-actions[bot]" and c["body"].startswith(marker)
        ),
        None,
    )
    payload = {"body": f"{marker}\n{body}"}
    if existing:
        gh(f"repos/{repo}/issues/comments/{existing['id']}", "-X", "PATCH", payload=payload)
    else:
        gh(f"repos/{repo}/issues/{pr}/comments", "-X", "POST", payload=payload)


def find_pull_request(repo, head_owner, head_branch, head_sha):
    """The PR a workflow_run belongs to. Its payload omits PRs from forks."""
    pulls = gh(f"repos/{repo}/pulls?state=all&sort=updated&direction=desc&head={head_owner}:{head_branch}")
    return next((p for p in pulls if p["head"]["sha"] == head_sha), None)
