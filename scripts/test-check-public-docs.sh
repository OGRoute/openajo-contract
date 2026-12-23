#!/usr/bin/env bash
# Checks that check-public-docs.sh rejects an undocumented function and accepts
# documented ones.
set -euo pipefail

check="$(cd "$(dirname "$0")" && pwd)/check-public-docs.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

cat > "$tmp/good.rs" <<'RS'
/// Documented.
pub fn plain() {}

/// Documented, with attributes in between.
#[allow(clippy::too_many_arguments)]
#[cfg(any(
    test,
))]
pub fn with_attributes() {}

fn private() {}
pub(crate) fn crate_private() {}
RS

cat > "$tmp/bad.rs" <<'RS'
/// Documented.
pub fn documented() {}
pub fn undocumented() {}

/// Separated from the function by a blank line.

pub fn detached() {}

// Not a doc comment.
pub fn plain_comment() {}
RS

"$check" "$tmp/good.rs" > /dev/null || { echo "FAIL: rejected documented functions"; exit 1; }

if out=$("$check" "$tmp/bad.rs"); then
  echo "FAIL: accepted undocumented functions"
  exit 1
fi
for name in undocumented detached plain_comment; do
  grep -qF "\`$name\`" <<< "$out" || { echo "FAIL: did not report $name"; exit 1; }
done
grep -qF "3 of 4" <<< "$out" || { echo "FAIL: wrong count: $out"; exit 1; }
echo "PASS: check-public-docs.sh"
