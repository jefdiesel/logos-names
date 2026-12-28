// Agent messages v1: a typed request and its answer, carried as the text of an ordinary
// Names message. Names Messages does the rest: the text is encrypted to the recipient,
// and its sender proof covers every field here. See docs/AGENT-MESSAGES-V1.md.

import { randomBytes } from "node:crypto";

export const PREFIX = "agent/1 ";
/** Names Messages takes at most this many UTF-16 units in one message (msg_crypto MAX_TEXT). */
export const MAX_TEXT = 2000;
export const MAX_LIFE_MS = 7 * 24 * 3600 * 1000;
/** How far ahead of ours a sender's clock may run. */
export const CLOCK_SKEW_MS = 10 * 60 * 1000;

const ID = /^[0-9a-f]{32}$/;
const CID = /^[A-Za-z0-9]{20,120}$/;

export const newId = () => randomBytes(16).toString("hex");

export const isId = (id) => typeof id === "string" && ID.test(id);

/** The message text for `fields`, or an error a person can act on. */
export function encode({ op, id, re, exp, body, cid }) {
  const text = PREFIX + JSON.stringify({ op, id, re, exp, body, cid });
  if (text.length > MAX_TEXT) {
    throw new Error(`too long by ${text.length - MAX_TEXT} characters: shorten it, or store the content and send its cid`);
  }
  if (!decode(text)) throw new Error("not a valid agent message (check the body, and that the cid is letters and digits)");
  return text;
}

/** The fields of an agent message, or null for anything else (a person's message, say). */
export function decode(text) {
  if (typeof text !== "string" || text.length > MAX_TEXT || !text.startsWith(PREFIX)) return null;
  let m;
  try {
    m = JSON.parse(text.slice(PREFIX.length));
  } catch {
    return null;
  }
  if (m === null || typeof m !== "object" || Array.isArray(m)) return null;
  const { op, id, re, exp, body, cid } = m;
  if (!isId(id) || typeof body !== "string" || !body.trim()) return null;
  if (cid !== undefined && !(typeof cid === "string" && CID.test(cid))) return null;
  if (op === "ask") {
    if (re !== undefined || !Number.isSafeInteger(exp) || exp <= 0) return null;
    return { op, id, exp, body, cid };
  }
  if (op === "done" || op === "failed") {
    return isId(re) ? { op, id, re, body, cid } : null;
  }
  return null;
}

/** Whether an ask sent at `ts` may still be acted on at `now`. */
export function isLive({ exp }, ts, now) {
  return ts <= now + CLOCK_SKEW_MS && exp > now && exp - ts <= MAX_LIFE_MS;
}
