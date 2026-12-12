// `watch --mention`: wake on an @mention of the watching identity itself.
//
// Slack writes a mention as `<@U…>` or `<@U…|label>` in the raw text, by user
// id — never by display name, which anyone can change or share. So the match
// is on the identity's own auth.test user id, closed by `>` or `|`, so one id
// never matches a longer one that starts with it. Broadcasts (`<!channel>`,
// `<!here>`, `<!everyone>`) and user groups (`<!subteam^…>`) are a different
// token, so they only wake the watcher when the id is also in the text.

/** The `--grep` for "this user id is mentioned", plus an optional extra
 *  filter that must also match (both as lookaheads, so order does not matter). */
export function mentionPattern(userId: string, filter = ""): RegExp {
  if (!/^[UW][A-Z0-9]{2,}$/.test(userId)) throw new Error(`not a Slack user id: "${userId}"`);
  const mention = `<@${userId}(?:\\|[^>]*)?>`;
  if (!filter) return new RegExp(mention);
  new RegExp(filter); // a bad --filter fails here, with its own message
  return new RegExp(`^(?=[\\s\\S]*${mention})(?=[\\s\\S]*?(?:${filter}))`);
}

/** `--reconcile off`: no safety-net poll while the relay is connected. A day
 *  rather than Infinity, since the stream's wait ends up in setTimeout. */
export const RECONCILE_OFF_MS = 86_400_000;
