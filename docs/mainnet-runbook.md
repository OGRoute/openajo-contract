# OpenAjo mainnet deployment

## Go or no-go

- [ ] Name a release lead, separate signer and verifier. Record the reviewed
  commit, release artifacts, token contract IDs, limits and recovery contacts.
- [ ] Run the same commit on testnet first. Check a complete circle, a default,
  balances and the reporter link. Rehearse the [incident steps](incident-response.md).
- [ ] Review the two constructors' arguments. Each contract receives its
  administrator in the deployment transaction. Do not proceed with funds or
  traffic unless the expected administrator and reporter wiring are
  independently verified.
- [ ] Check that the mainnet network alias uses the public network passphrase,
  the approved RPC, and a funded, access-controlled signing identity. Confirm
  the expected account and fee budget. Never paste key material into a ticket.
- [ ] Save current application configuration and deployment JSON separately.
  Check for old ID overrides. Resume only from independently verified IDs.

## Build and deploy

From a clean checkout in Bash with the pinned toolchain, Stellar CLI and jq:

```bash
set -eu
git status --short
git rev-parse HEAD
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
stellar contract build
sha256sum target/wasm32v1-none/release/{reputation,circle}.wasm
export STELLAR_NETWORK=mainnet STELLAR_IDENTITY=openajo
stellar network ls --long
ADMIN=$(stellar keys address "$STELLAR_IDENTITY")
echo "$ADMIN"
export DEPLOYMENTS_DIR="deployments/release-$(git rev-parse --short HEAD)"
mkdir -p "$DEPLOYMENTS_DIR"
```

Stop if the working tree, hashes, network or account differ from the
reviewed release. For a fresh deployment confirm the deployment directory
is empty and no override is inherited. Only the approved signer runs:

```bash
unset REPUTATION_ID CIRCLE_ID REPUTATION_CONTRACT_ID CIRCLE_CONTRACT_ID
CONFIRM_MAINNET=1 bash scripts/deploy.sh
cat "$DEPLOYMENTS_DIR/mainnet.json"
```

The script deploys reputation, then circle, each with its constructor
arguments, then authorizes circle as a reporter. Record each successful
transaction and address. If interrupted, inspect the ledger before retrying.
Supplying an ID skips its deployment. Never reuse an unexpected contract.

## Verify before routing users

Copy the two verified contract addresses from the deployment record.

```bash
read -r -p "Reputation contract ID: " REPUTATION_CONTRACT_ID
read -r -p "Circle contract ID: " CIRCLE_CONTRACT_ID
export REPUTATION_CONTRACT_ID CIRCLE_CONTRACT_ID
bash scripts/verify-deployment.sh
rep() { stellar contract invoke --network mainnet --id "$REPUTATION_CONTRACT_ID" --send=no -- "$@"; }
circle() { stellar contract invoke --network mainnet --id "$CIRCLE_CONTRACT_ID" --send=no -- "$@"; }
rep get_admin
rep is_reporter --address "$CIRCLE_CONTRACT_ID"
rep decay
circle get_config
circle is_paused
circle total_circles
```

Verify both WASM hashes, both admin addresses, the reputation address in
circle config, a true reporter flag, default retention of 10000, an unpaused
circle and zero circles on a fresh deployment. Leave staking disabled until
the token, treasury and smallest-unit denomination have separate approval.
Run a read-only canary through the application. Publish the verified IDs to
clients and keepers together and monitor failed calls and payment events.

## Rollback

Stop new onboarding and revert the client and keeper routing for **new**
circles to the saved release. Keep existing circles on their original IDs.
Recheck deadlines before any pause. Preserve both deployment records,
transaction hashes and balances. Reconcile all outstanding deposits and
payouts per contract. Deployment cannot be undone and a new address cannot
spend another contract's deposits. Require a reviewed migration or settlement
plan and two-person verification before reopening.
