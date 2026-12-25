#!/usr/bin/env bash
# The parity suites (tests/parity.test.ts and tests/parity/): the Rust binary
# against the TypeScript. `bun run test` leaves them out. They need a release
# binary at least as new as what it is built from; PARITY_SELF=1 (the
# TypeScript against itself) and RUSTIFY_BIN_DIR (a binary built elsewhere) are
# the caller's word. Arguments go to `bun test`, e.g. `-t "parity: send"`.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ "${PARITY_SELF:-}" != 1 ] && [ -z "${RUSTIFY_BIN_DIR:-}" ]; then
  bin=rs/target/release/slack
  [ -e "$bin" ] || bin=$bin.exe
  build="cargo build --release --manifest-path rs/Cargo.toml"
  if [ ! -e "$bin" ]; then
    echo "test:parity: no Rust binary at rs/target/release/slack. Build it first:  $build" >&2
    exit 1
  fi
  # What the binary embeds besides rs/src: rs/src/gitleaks.rs and rs/src/relay.rs.
  newer=$(find rs/src rs/Cargo.toml rs/Cargo.lock ts/vendor/gitleaks.toml package.json -type f -newer "$bin" -print)
  if [ -n "$newer" ]; then
    echo "test:parity: the Rust binary is older than ${newer%%$'\n'*}. Build it again:  $build" >&2
    exit 1
  fi
fi
unset SLACK_HUB_PARITY
exec bun test tests/parity.test.ts tests/parity/ --timeout 90000 "$@"
