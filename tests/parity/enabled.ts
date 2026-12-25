// When the parity suites run (runner.ts ENABLED).

/** `bun run test` sets SLACK_HUB_PARITY=0: a release binary left by a local
 *  `cargo build` must not turn the everyday run into the ~3,000 cases, against
 *  a binary that may be older than the source. `bun run test:parity`, and
 *  `bun test tests/parity.test.ts tests/parity/` as CI runs it, leave it unset.
 *  A binary named outright (RUSTIFY_BIN_DIR) and PARITY_SELF=1 always run. */
export function parityEnabled(env: Record<string, string | undefined>, binaryExists: boolean): boolean {
  if (env.PARITY_SELF === "1") return true;
  if (!binaryExists) return false;
  return !!env.RUSTIFY_BIN_DIR || env.SLACK_HUB_PARITY !== "0";
}
