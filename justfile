# Local mirror of CI. Run `just check` before opening a PR.

default: check

fmt:
    cargo fmt --all -- --check

clippy:
    cargo clippy --all-targets -- -D warnings

test:
    cargo test

# Every public contract function has a doc comment.
docs:
    scripts/test-check-public-docs.sh
    scripts/check-public-docs.sh
    python3 scripts/test-gen-api-docs.py
    python3 scripts/gen-api-docs.py --check

# Regenerate docs/reference/api.md from the contracts' entry points (#348).
api-docs:
    python3 scripts/gen-api-docs.py

# Needs the stellar CLI v25.2.0+ (soroban-sdk 28 refuses plain `cargo build`).
build:
    stellar contract build

# Licences and duplicate dependencies (needs cargo-deny).
deny:
    cargo deny check licenses bans

# docs, fmt, clippy, test and wasm build, as in CI.
check: docs fmt clippy test build
