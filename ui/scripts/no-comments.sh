#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
hits=$(grep -rnE '^\s*//' --include='*.rs' src crates || true)
if [ -n "$hits" ]; then
  echo "$hits"
  echo "comments are banned in ui/ (Konan 2026-12-04); delete them" >&2
  exit 1
fi
