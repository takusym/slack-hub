// The CLI's per-process read cache: one command must not ask Slack the same
// auth.test / conversations.info / users.info twice, and a write starts fresh.
import { describe, test, expect, beforeAll, afterAll } from "./harness.ts";
import { startMock } from "./mock.ts";
import { authScopes, authTest, conversationInfo, enableReadCache, listUsers, reactionAdd, userName, usersInfoMany } from "../ts/slack.ts";

const TOKEN = "xoxp-fake";
const prevBase = process.env.SLACK_API_BASE;
let mock: Awaited<ReturnType<typeof startMock>>;

beforeAll(async () => {
  mock = await startMock({
    inline: {
      "auth.test": { ok: true, user_id: "U00000001", user: "alice", team: "Acme", team_id: "T00000001", url: "https://acme.slack.com/" },
      "conversations.info__channel=C00000001": { ok: true, channel: { id: "C00000001", name: "general" } },
      "users.info__user=U00000002": { ok: true, user: { id: "U00000002", name: "bob", profile: { display_name: "bob" } } },
      "reactions.add": { ok: true },
    },
  });
  process.env.SLACK_API_BASE = `${mock.baseUrl}/api`;
});

afterAll(async () => {
  enableReadCache(false);
  if (prevBase === undefined) delete process.env.SLACK_API_BASE;
  else process.env.SLACK_API_BASE = prevBase;
  await mock.stop();
});

const count = (method: string): number => mock.requests.filter((q) => q.method === method).length;

describe("read cache", () => {
  test("off by default: every lookup goes to Slack", async () => {
    enableReadCache(false);
    const before = count("conversations.info");
    await conversationInfo(TOKEN, "C00000001");
    await conversationInfo(TOKEN, "C00000001");
    expect(count("conversations.info") - before).toBe(2);
  });

  test("on: a repeated lookup is asked once, concurrent ones too", async () => {
    enableReadCache();
    const info = count("conversations.info");
    const users = count("users.info");
    await conversationInfo(TOKEN, "C00000001");
    await conversationInfo(TOKEN, "C00000001");
    expect(await Promise.all([userName(TOKEN, "U00000002"), userName(TOKEN, "U00000002")])).toEqual(["bob", "bob"]);
    expect(count("conversations.info") - info).toBe(1);
    expect(count("users.info") - users).toBe(1);
  });

  test("auth.test from the identity check answers a later authTest", async () => {
    enableReadCache();
    const before = count("auth.test");
    expect((await authScopes(TOKEN)).userId).toBe("U00000001");
    expect((await authTest(TOKEN)).teamId).toBe("T00000001");
    expect(count("auth.test") - before).toBe(1);
  });

  test("a write clears it", async () => {
    enableReadCache();
    await conversationInfo(TOKEN, "C00000001");
    const before = count("conversations.info");
    await reactionAdd(TOKEN, "C00000001", "1700000000.000100", "eyes");
    await conversationInfo(TOKEN, "C00000001");
    expect(count("conversations.info") - before).toBe(1);
  });
});


test("cache keys isolate desktop cookies", async () => {
  enableReadCache();
  const before = count("users.info");
  await userName("xoxc-fake", "U00000002", "xoxd-a");
  await userName("xoxc-fake", "U00000002", "xoxd-b");
  expect(count("users.info") - before).toBe(2);
});

test("failed metadata is retried rather than cached", async () => {
  enableReadCache();
  const before = count("users.info");
  await userName(TOKEN, "U00000009");
  await userName(TOKEN, "U00000009");
  expect(count("users.info") - before).toBe(2);
});

test("the directory is read once for several users of it, and again after a write or a failure", async () => {
  const pages = await startMock({
    inline: {
      "users.list": { __sequence: [
        { ok: false, error: "missing_scope" },
        { ok: true, members: [{ id: "U00000001", name: "alice" }], response_metadata: { next_cursor: "p2" } },
        { ok: true, members: [{ id: "U00000002", name: "bob" }] },
      ] },
      "reactions.add": { ok: true },
    },
  });
  process.env.SLACK_API_BASE = `${pages.baseUrl}/api`;
  const lists = (): number => pages.requests.filter((q) => q.method === "users.list").length;
  try {
    enableReadCache();
    await expect(listUsers(TOKEN)).rejects.toThrow("missing_scope");
    const both = { members: [{ id: "U00000001", name: "alice" }, { id: "U00000002", name: "bob" }] };
    expect(await listUsers(TOKEN)).toEqual(both);
    expect(await listUsers(TOKEN)).toEqual(both);
    expect(lists()).toBe(3); // the failure, then two pages once
    await listUsers("xoxp-other");
    expect(lists()).toBe(4); // another token sees its own directory
    await reactionAdd(TOKEN, "C00000001", "1700000000.000100", "eyes");
    await listUsers(TOKEN);
    expect(lists()).toBe(5);
  } finally {
    process.env.SLACK_API_BASE = `${mock.baseUrl}/api`;
    await pages.stop();
  }
});

describe("usersInfoMany", () => {
  const id = (i: number): string => `U000000${String(i).padStart(2, "0")}`;
  const people = (n: number): string[] => Array.from({ length: n }, (_, i) => id(i));
  const user = (u: string): Record<string, unknown> => ({ ok: true, user: { id: u, name: `n${u}` } });
  async function lookUp(ids: string[], inline: Record<string, unknown>) {
    const m = await startMock({ inline, answerDelayMs: 20 });
    process.env.SLACK_API_BASE = `${m.baseUrl}/api`;
    enableReadCache();
    try {
      const answers = await usersInfoMany(TOKEN, ids);
      let most = 0;
      for (const r of m.requests) most = Math.max(most, m.requests.filter((o) => o.at! <= r.at! && o.done! > r.at!).length);
      return { answers, asked: m.requests.length, most };
    } finally {
      process.env.SLACK_API_BASE = `${mock.baseUrl}/api`;
      await m.stop();
    }
  }

  test("asks side by side, eight at most, each person once", async () => {
    const ids = people(20);
    const r = await lookUp([...ids, ...ids], Object.fromEntries(ids.map((u) => [`users.info__user=${u}`, user(u)])));
    expect([...r.answers.keys()].sort()).toEqual(ids);
    expect(r.answers.get(id(3))).toEqual(user(id(3)) as never);
    expect(r.asked).toBe(20);
    expect(r.most).toBeGreaterThan(4);
    expect(r.most).toBeLessThanOrEqual(8);
  });

  test("a person Slack does not know is null, and the rest are still asked", async () => {
    const ids = people(12);
    const r = await lookUp(ids, { ...Object.fromEntries(ids.map((u) => [`users.info__user=${u}`, user(u)])), [`users.info__user=${id(0)}`]: { ok: false, error: "user_not_found" } });
    expect(r.answers.get(id(0))).toBe(null);
    expect(r.answers.size).toBe(12);
  });

  test("a rate limit is not waited out: no more requests start, and those ids are left out", async () => {
    const ids = people(30);
    const started = Date.now();
    const r = await lookUp(ids, Object.fromEntries(ids.map((u) => [`users.info__user=${u}`, { __status: 429, __retryAfter: 30, ok: false }])));
    expect(r.answers.size).toBe(0);
    expect(r.asked).toBe(8);
    expect(Date.now() - started).toBeLessThan(10_000);
  });
});
