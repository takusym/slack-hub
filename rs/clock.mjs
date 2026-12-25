#!/usr/bin/env bun
// What bun makes of local time, for the test in rs/src/tz.rs that compares
// every time zone the binary carries with it (`cargo test` in rs/; taken over
// from snomiao/qqdocs, rs/parity/runtime-day.ts).
//
//   TZ=<zone> bun rs/clock.mjs < questions > answers
//
// It is started once per zone with TZ set, as `slack` is. One question a
// line, the milliseconds since 1970; one answer a line, `new Date(ms)`'s
// local getters (getFullYear, getMonth, getDate, getHours, getMinutes,
// getSeconds): `YYYY-MM-DD HH:MM:SS`.
//
// With FRESH set, the zone is set again before every question: bun remembers
// the clock changes it has come across, and a process that asks thousands of
// questions in a row can get one wrong that a process asking one gets right.
// The test asks again so for what differs.

import { setTimeZone } from "bun:jsc";

const zone = process.env.TZ;
if (!zone) throw new Error("TZ has to name the zone");
const fresh = Boolean(process.env.FRESH);

const pad = (n) => String(n).padStart(2, "0");
const answers = [];
for (const line of (await Bun.stdin.text()).split("\n")) {
  if (!line) continue;
  if (fresh) setTimeZone(zone);
  const d = new Date(Number(line));
  answers.push(`${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`);
}
// Bun.write waits until everything is written; console.log may not.
await Bun.write(Bun.stdout, answers.map((answer) => `${answer}\n`).join(""));
