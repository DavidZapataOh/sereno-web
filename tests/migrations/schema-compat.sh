#!/usr/bin/env bash
# Runs the tests of the code at <base-ref>, the version that keeps serving while a migration runs, against
# this checkout's migrations (CONTRIBUTING.md, "Database migrations"). A migration the previous version
# cannot live with fails its tests here, before it is merged.
# Usage: schema-compat.sh <base-ref>
set -euo pipefail

[ $# -eq 1 ] && [ -n "$1" ] || { echo "usage: $(basename "$0") <base-ref>" >&2; exit 2; }
base_ref=$1
migrations=crates/store/migrations

root=$(git rev-parse --show-toplevel)
cd "$root"

if ! git cat-file -e "$base_ref:$migrations" 2>/dev/null; then
  echo "::notice::$base_ref has no migrations yet, so there is no previous version to test."
  exit 0
fi

work=$(mktemp -d)
trap 'git worktree remove --force "$work/base" 2>/dev/null || true; rm -rf "$work"' EXIT
git worktree add --detach "$work/base" "$base_ref"

# The previous code embeds whatever is in this directory when it compiles.
rm -rf "${work:?}/base/$migrations"
cp -R "$root/$migrations" "$work/base/$migrations"

cd "$work/base"
rustup toolchain install --profile minimal >/dev/null
# The skipped test asks the base's own seed to cover every table, which a table added here never meets.
SQLX_OFFLINE=true cargo nextest run -p api -p store --locked --profile ci \
  -E 'not test(=the_seed_covers_every_table)'
