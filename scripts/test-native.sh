#!/bin/sh
# Tool-side validation only; never starts Windows or the game.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
CARGO_BIN=${CARGO_BIN:-"$HOME/.cargo/bin/cargo"}
if [ "$#" -eq 0 ]; then
    exec "$CARGO_BIN" smoke
fi
if [ "$#" -ne 1 ] || [ "$1" != "--full" ]; then
    echo "usage: sh scripts/test-native.sh [--full]" >&2
    exit 2
fi

"$CARGO_BIN" test --locked --workspace
"$CARGO_BIN" run --locked -p lom-editor -- --smoke-preview samples/showcase3
mkdir -p out
sample=$(mktemp -d out/showcase3-XXXXXX)/project
"$CARGO_BIN" run --locked -p lomc --example build_showcase3 -- "$sample"
"$CARGO_BIN" run --locked -p lomc -- inspect "$sample/showcase3.lommod" --json
"$CARGO_BIN" fmt --all -- --check
