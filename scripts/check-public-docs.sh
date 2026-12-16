#!/usr/bin/env bash
# Fails when a `pub fn` has no `///` doc comment directly above it. Attributes
# such as `#[allow(...)]` may sit between the comment and the function.
#
# Usage: scripts/check-public-docs.sh [file.rs ...]
#        (default: every contracts/*/src/lib.rs)
set -euo pipefail

if [ "$#" -eq 0 ]; then
  cd "$(dirname "$0")/.."
  set -- contracts/*/src/lib.rs
fi

awk '
  FNR == 1 { documented = 0; in_attr = 0 }

  # Attributes, including multi-line ones, do not break the link.
  in_attr { if ($0 ~ /\][ \t\r]*$/) in_attr = 0; next }
  /^[ \t]*#\[/ { if ($0 !~ /\][ \t\r]*(\/\/.*)?$/) in_attr = 1; next }

  # A `///` line with text; a bare `///` keeps the state of the line above.
  /^[ \t]*\/\/\/[ \t\r]*$/ { next }
  /^[ \t]*\/\/\/[^\/]/ { documented = 1; next }

  /^[ \t]*pub[ \t]+((const|async|unsafe)[ \t]+)*fn[ \t]/ {
    total++
    if (!documented) {
      name = $0
      sub(/^.*fn[ \t]+/, "", name)
      sub(/[^A-Za-z0-9_].*$/, "", name)
      printf "%s:%d: public function `%s` has no /// doc comment\n", FILENAME, FNR, name
      missing++
    }
  }
  { documented = 0 }

  END {
    if (total == 0) { print "no public functions found: wrong path?"; exit 1 }
    if (missing) { printf "%d of %d public functions undocumented\n", missing, total; exit 1 }
    printf "all %d public functions documented\n", total
  }
' "$@"
