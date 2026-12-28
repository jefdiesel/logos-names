// The agent's requests and answers, read from its Names messages each time. Nothing is kept
// here: what was asked, answered or already sent is whatever the message store says.

import { isValidName, normalizeName } from "../resolver/names.js";
import { MAX_LIFE_MS, MAX_TEXT, PREFIX, decode, encode, isId, isLive, newId } from "./format.js";
import { NoReply } from "./node.js";

/** Well under one messaging pass (100 messages in 10 minutes), and a stop for two agents in a loop. */
export const SEND_LIMIT = 30;
export const SEND_WINDOW_MS = 10 * 60 * 1000;

const ADDRESS = /^[0-9a-f]{64}$/;

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

export function requireName(typed) {
  const name = normalizeName(typed ?? "");
  if (!isValidName(name)) throw new Error(`not a name: ${JSON.stringify(typed)}`);
  return name;
}

/** Sorts one conversation's messages into asks and answers, both ways. */
export function sortMessages(messages) {
  const out = { asksIn: new Map(), asksOut: new Map(), answersIn: new Map(), answersOut: new Map(), unverified: 0 };
  for (const message of messages) {
    const fields = decode(message.text);
    if (!fields) continue;
    const incoming = message.direction === "in";
    // Only a sender proven to hold the name's messaging key counts.
    if (incoming && message.verified !== true) {
      out.unverified += 1;
      continue;
    }
    const entry = { ...fields, ts: message.ts, state: message.state, error: message.error };
    const ask = fields.op === "ask";
    const map = ask ? (incoming ? out.asksIn : out.asksOut) : incoming ? out.answersIn : out.answersOut;
    const key = ask ? fields.id : fields.re;
    // The first one counts, so a repeat can't change it; only our own failed send gives way.
    const had = map.get(key);
    if (!had || (!incoming && had.state === "failed")) map.set(key, entry);
  }
  return out;
}

export class Mailbox {
  /** `allow`: the names whose requests this agent sees. */
  constructor(call, { allow = [], now = Date.now, pollMs = 2000 } = {}) {
    this.call = call;
    this.allow = new Set(allow.map(requireName));
    this.known = new Set();
    this.now = now;
    this.pollMs = pollMs;
    this.sending = Promise.resolve();
  }

  /** Looks each allowed name up once, so that its very first request can be verified. */
  async #knowAllowed() {
    const problems = [];
    for (const name of this.allow) {
      if (this.known.has(name)) continue;
      try {
        const { address_changed: changed } = await this.call("msg_start", name);
        // Names keeps the address it first saw; a new one is for a person to accept, not an agent.
        if (changed) problems.push(`${name}'s messaging address changed: accept the new one before its requests count`);
        else this.known.add(name);
      } catch (error) {
        problems.push(`${name}: ${error.message}`);
      }
    }
    return problems;
  }

  async #conversation(name) {
    const list = await this.call("msg_conversations");
    if (!list.some((c) => c.id === `d:${name}`)) return sortMessages([]);
    return sortMessages((await this.call("msg_read", `d:${name}`)).messages);
  }

  async status() {
    const problems = await this.#knowAllowed();
    const s = await this.call("msg_status");
    return {
      name: s.main_name,
      messages_on: s.turned_on,
      online: s.state === "online",
      state: s.state,
      messaging_pass: s.rln?.text ?? null,
      may_ask_me: [...this.allow],
      problems: s.error ? [s.error, ...problems] : problems,
    };
  }

  /** Open requests from allowed names, oldest first, and who else tried. */
  async inbox() {
    const problems = await this.#knowAllowed();
    await this.call("msg_status");
    const requests = [];
    const notAllowed = [];
    let unverified = 0;
    for (const { id, name } of await this.call("msg_conversations")) {
      if (!name) continue;
      const box = sortMessages((await this.call("msg_read", id)).messages);
      const now = this.now();
      const open = [...box.asksIn.values()].filter(
        (ask) => isLive(ask, ask.ts, now) && !(box.answersOut.has(ask.id) && box.answersOut.get(ask.id).state !== "failed"),
      );
      if (!this.allow.has(name)) {
        if (open.length || box.unverified) notAllowed.push(name);
        continue;
      }
      unverified += box.unverified;
      for (const ask of open) {
        requests.push({
          request: `${name}/${ask.id}`,
          from: name,
          sent: new Date(ask.ts).toISOString(),
          answer_before: new Date(ask.exp).toISOString(),
          cid: ask.cid,
          untrustedContent: ask.body,
        });
      }
    }
    requests.sort((a, b) => a.sent.localeCompare(b.sent));
    return { requests, ignored_unverified: unverified, ignored_not_allowed: notAllowed, problems };
  }

  async ask({ to, body, cid, minutes = 60 }) {
    const name = requireName(to);
    const life = Number(minutes) * 60_000;
    if (!(life >= 60_000 && life <= MAX_LIFE_MS)) throw new Error("minutes must be from 1 to 10080 (7 days)");
    const id = newId();
    const sent = await this.#send(name, { op: "ask", id, exp: Math.floor(this.now() + life), body, cid });
    return { request: `${name}/${id}`, ...sent };
  }

  async answer({ request, ok, body, cid }) {
    const { name, id } = splitRequest(request);
    if (typeof ok !== "boolean") throw new Error("ok must be true or false");
    if (!this.allow.has(name)) throw new Error(`${name} isn't on this agent's list of names that may ask it`);
    return this.#send(name, { op: ok ? "done" : "failed", id: newId(), re: id, body, cid }, (box) => {
      const ask = box.asksIn.get(id);
      if (!ask) throw new Error("no such request from that name");
      if (!isLive(ask, ask.ts, this.now())) throw new Error("that request has expired");
      const had = box.answersOut.get(id);
      if (had && had.state !== "failed") throw new Error("that request was already answered");
    });
  }

  /** The answer to a request this agent sent; waits up to `waitSeconds` for it. */
  async result({ request, waitSeconds = 0 }) {
    const { name, id } = splitRequest(request);
    const until = this.now() + Math.min(Math.max(Number(waitSeconds) || 0, 0), 50) * 1000;
    for (;;) {
      await this.call("msg_status"); // moves the node along: sends what waits, takes what came
      const box = await this.#conversation(name);
      const ask = box.asksOut.get(id);
      if (!ask) throw new Error("this agent sent no such request");
      const answer = box.answersIn.get(id);
      if (answer) {
        return {
          state: answer.op,
          from: name,
          answered: new Date(answer.ts).toISOString(),
          cid: answer.cid,
          untrustedContent: answer.body,
        };
      }
      const now = this.now();
      if (ask.state === "failed") return { state: "not_sent", error: ask.error };
      if (ask.exp <= now) return { state: "expired" };
      if (now >= until) return { state: ask.state === "sent" ? "waiting_for_answer" : "sending" };
      await sleep(Math.min(this.pollMs, until - now));
    }
  }

  /** Ordinary messages, from people or agents: the newest conversation first, each oldest first. */
  async messages({ last = 20 } = {}) {
    await this.call("msg_status"); // moves the node along: takes what came
    const count = Math.min(Math.max(Math.trunc(Number(last)) || 20, 1), 100);
    const list = await this.call("msg_conversations");
    const chats = [];
    for (const { id, name } of list.sort((a, b) => b.last_activity_ms - a.last_activity_ms)) {
      const plain = (await this.call("msg_read", id)).messages.filter((m) => !m.text?.startsWith(PREFIX));
      if (!plain.length) continue;
      chats.push({
        with: name ?? id.replace(/^d:/, ""),
        needs_answer: plain.at(-1).direction === "in",
        messages: plain.slice(-count).map((m) => ({
          at: new Date(m.ts).toISOString(),
          from: m.direction === "in" ? "them" : "me",
          // Without the proof, anyone may have written it under that name.
          ...(m.direction === "in" ? { proven_sender: m.verified === true } : { state: m.state }),
          untrustedContent: m.text,
        })),
      });
    }
    return { chats };
  }

  /** An ordinary message to a name, or to the address of someone who wrote without one. */
  async send({ to, text }) {
    const who = ADDRESS.test(to ?? "") ? to : requireName(to);
    if (!text?.trim()) throw new Error("there is nothing to say");
    if (text.length > MAX_TEXT) throw new Error(`at most ${MAX_TEXT} characters`);
    if (text.startsWith(PREFIX)) throw new Error("use agent_ask or agent_answer for requests");
    const run = this.sending.then(async () => {
      await this.#underLimit();
      return { to: who, state: (await this.call("msg_send", who, text)).message.state };
    });
    this.sending = run.catch(() => {});
    return run;
  }

  /** One send at a time, so that the checks and the limit hold when calls overlap. */
  #send(name, fields, check = () => {}) {
    const run = this.sending.then(async () => {
      const text = encode(fields);
      check(await this.#conversation(name));
      await this.#underLimit();
      let state;
      try {
        state = (await this.call("msg_send", name, text)).message.state;
      } catch (error) {
        if (!(error instanceof NoReply)) throw error;
        // logosctl can lose the reply to a call that worked: the message store says which it was.
        const box = await this.#conversation(name);
        const kept = fields.op === "ask" ? box.asksOut.get(fields.id) : box.answersOut.get(fields.re);
        if (kept?.id !== fields.id) throw new Error(`not sent: ${error.message}`);
        state = kept.state;
      }
      return { state };
    });
    this.sending = run.catch(() => {});
    return run;
  }

  async #underLimit() {
    const since = this.now() - SEND_WINDOW_MS;
    let sent = 0;
    for (const { id, last_activity_ms: last } of await this.call("msg_conversations")) {
      if (last < since) continue;
      const { messages } = await this.call("msg_read", id);
      sent += messages.filter((m) => m.direction === "out" && m.ts >= since).length;
    }
    if (sent >= SEND_LIMIT) throw new Error(`send limit reached: ${SEND_LIMIT} messages in 10 minutes. Try again later.`);
  }
}

function splitRequest(request) {
  const [name, id, more] = String(request ?? "").split("/");
  if (more !== undefined || !isId(id)) throw new Error("request must look like name/id, as ask or inbox gave it");
  return { name: requireName(name), id };
}
