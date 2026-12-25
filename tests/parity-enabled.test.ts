// What `bun run test` and `bun run test:parity` run: the everyday suite must
// not grow the parity suites because a Rust binary happens to be there, and
// the parity run must not pass against no binary, or an old one.

import { describe, test, expect } from "./harness.ts";
import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { parityEnabled } from "./parity/enabled.ts";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const scripts = (JSON.parse(readFileSync(join(ROOT, "package.json"), "utf8")) as { scripts: Record<string, string> }).scripts;

describe("the parity suites", () => {
  test("a binary alone does not bring them into `bun run test`", () => {
    const everyday = { SLACK_HUB_PARITY: /(?:^| )SLACK_HUB_PARITY=(\S+) /.exec(scripts.test ?? "")?.[1] };
    expect(parityEnabled(everyday, true)).toBe(false);
    expect(parityEnabled(everyday, false)).toBe(false);
  });

  test("CI's own command, a named binary and PARITY_SELF run them", () => {
    expect(parityEnabled({}, true)).toBe(true);
    expect(parityEnabled({}, false)).toBe(false);
    expect(parityEnabled({ SLACK_HUB_PARITY: "0", RUSTIFY_BIN_DIR: "/bin" }, true)).toBe(true);
    expect(parityEnabled({ SLACK_HUB_PARITY: "0", PARITY_SELF: "1" }, false)).toBe(true);
  });
});

// tests/parity.sh is bash, with a stub `bun` ahead on PATH.
describe.skipIf(process.platform === "win32")("test:parity", () => {
  /** The script in a tree of its own; `binary`: how old the binary is, in
   *  seconds against a source file written `source` seconds ago. */
  function runScript(binary?: number, source = 100, env: Record<string, string> = {}): { status: number | null; stdout: string; stderr: string } {
    const dir = mkdtempSync(join(tmpdir(), "slack-parity-sh-"));
    try {
      const put = (rel: string, age: number, text = ""): void => {
        const p = join(dir, rel);
        mkdirSync(dirname(p), { recursive: true });
        writeFileSync(p, text);
        const t = new Date(Date.now() - age * 1000);
        utimesSync(p, t, t);
      };
      for (const f of ["rs/Cargo.toml", "rs/Cargo.lock", "ts/vendor/gitleaks.toml", "package.json"]) put(f, 1000);
      put("rs/src/send.rs", source);
      if (binary !== undefined) put("rs/target/release/slack", binary);
      put("bin/bun", 0, '#!/bin/sh\necho "bun $*"\n');
      chmodSync(join(dir, "bin", "bun"), 0o755);
      mkdirSync(join(dir, "tests"));
      copyFileSync(join(ROOT, "tests", "parity.sh"), join(dir, "tests", "parity.sh"));
      const r = spawnSync("bash", [join(dir, "tests", "parity.sh")], { encoding: "utf8", env: { PATH: `${join(dir, "bin")}${delimiter}${process.env.PATH ?? ""}`, ...env } });
      return { status: r.status, stdout: r.stdout, stderr: r.stderr };
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }

  test("runs the parity files only, against a binary newer than its source", () => {
    expect(runScript(50)).toEqual({ status: 0, stdout: "bun test tests/parity.test.ts tests/parity/ --timeout 90000\n", stderr: "" });
  });

  test("says so when the binary is missing or older than rs/src", () => {
    const missing = runScript();
    expect(missing.status).toBe(1);
    expect(missing.stdout).toBe("");
    expect(missing.stderr).toContain("no Rust binary at rs/target/release/slack. Build it first:  cargo build --release");
    const old = runScript(500);
    expect(old.status).toBe(1);
    expect(old.stdout).toBe("");
    expect(old.stderr).toContain("the Rust binary is older than rs/src/send.rs. Build it again:");
  });

  test("PARITY_SELF=1 needs no binary", () => {
    expect(runScript(undefined, 100, { PARITY_SELF: "1" }).status).toBe(0);
  });
});
