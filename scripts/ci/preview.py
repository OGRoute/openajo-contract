"""Render the testnet preview comment from a deployment record (#337)."""
import json
import re

CONTRACT_ID = re.compile(r"C[A-Z2-7]{55}")


def render(path, head_sha):
    """The record was written by the PR's own code: accept only contract ids."""
    with open(path, encoding="utf-8") as handle:
        data = json.load(handle)
    rows = []
    for name in ("circle", "reputation"):
        contract_id = data.get(f"{name}_contract_id")
        if not isinstance(contract_id, str) or not CONTRACT_ID.fullmatch(contract_id):
            raise ValueError(f"invalid {name} contract id")
        link = f"https://stellar.expert/explorer/testnet/contract/{contract_id}"
        rows.append(f"| {name} | [`{contract_id}`]({link}) |")
    return "\n".join(
        [
            "### Testnet preview",
            "",
            f"Deployed from `{head_sha[:7]}` with a new, throwaway testnet account.",
            "",
            "| Contract | Id |",
            "| --- | --- |",
            *rows,
        ]
    )


CLOSED = (
    "### Testnet preview\n\nThis PR is closed, so its preview is retired. The "
    "throwaway deploy key was discarded with the CI runner. Testnet contracts "
    "cannot be deleted; they lapse with their TTL or the next testnet reset."
)
