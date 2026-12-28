// Run with: node --test agent/agent.test.js
import assert from "node:assert/strict";
import { test } from "node:test";
import { MAX_LIFE_MS, MAX_TEXT, PREFIX, decode, encode, isLive, newId } from "./format.js";
import { Mailbox, SEND_LIMIT } from "./mailbox.js";
import { NoReply, moduleCaller } from "./node.js";

/** Two Names nodes joined by a wire: `verified` as the module sets it, only for a pinned sender. */
function world() {
  const clock = { now: 1_800_000_000_000 };
  const nodes = {};
  const node = (name) => {
    const convos = new Map();
    const pins = new Set();
    const self = { name, convos, pins, loseReply: false, failSend: false, refuse: null };
    const push = (peer, message) => {
      if (!convos.has(peer)) convos.set(peer, []);
      if (message) convos.get(peer).push(message);
    };
    self.receive = (from, text, extra = {}) =>
      push(from, { direction: "in", text, ts: clock.now, verified: pins.has(from), state: "received", ...extra });
    self.call = async (method, ...args) => {
      if (method === "msg_status") return { main_name: name, turned_on: true, state: "online", rln: { text: "ok" } };
      if (method === "msg_start") {
        pins.add(args[0]);
        push(args[0]);
        return { address_changed: false };
      }
      if (method === "msg_conversations") {
        return [...convos].map(([peer, m]) => ({ id: `d:${peer}`, name: peer, last_activity_ms: m.at(-1)?.ts ?? clock.now }));
      }
      if (method === "msg_read") return { messages: convos.get(args[0].slice(2)) };
      assert.equal(method, "msg_send");
      if (self.refuse) throw self.refuse;
      const [to, text] = args;
      const state = self.failSend ? "failed" : "sent";
      pins.add(to);
      push(to, { direction: "out", text, ts: clock.now, verified: true, state, error: self.failSend ? "no route" : null });
      if (!self.failSend) nodes[to]?.receive(name, text);
      if (self.loseReply) throw new NoReply("RPC_FAILED");
      return { message: { state } };
    };
    nodes[name] = self;
    return self;
  };
  const a = node("alice");
  const b = node("bob");
  const now = () => clock.now;
  return {
    clock, a, b,
    alice: new Mailbox(a.call, { now, allow: ["bob"] }),
    bob: new Mailbox(b.call, { now, allow: ["alice"] }),
  };
}

test("format: round trip, and anything else is not an agent message", () => {
  const ask = { op: "ask", id: newId(), exp: 5, body: 'say "hi"\n✓', cid: undefined };
  assert.deepEqual(decode(encode(ask)), ask);
  const id = newId();
  const bad = [
    "hello", PREFIX, PREFIX + "null", PREFIX + "[]", PREFIX + "{", ` ${encode(ask)}`, 5, undefined,
    ...[
      { op: "ask", id, body: "x" },
      { op: "ask", id, exp: 1.5, body: "x" },
      { op: "ask", id, exp: 5, re: id, body: "x" },
      { op: "ask", id, exp: 5, body: " " },
      { op: "ask", id: "../x", exp: 5, body: "x" },
      { op: "ask", id, exp: 5, body: "x", cid: "a b" },
      { op: "done", id, body: "x" },
      { op: "pay", id, exp: 5, body: "x" },
    ].map((m) => PREFIX + JSON.stringify(m)),
  ];
  for (const text of bad) assert.equal(decode(text), null, String(text));
  assert.throws(() => encode({ ...ask, body: "x".repeat(MAX_TEXT) }), /too long by/);
});

test("a request stands only between its sending and its expiry, 7 days at most", () => {
  const now = 1_800_000_000_000;
  assert.equal(isLive({ exp: now + 1 }, now, now), true);
  assert.equal(isLive({ exp: now }, now - 5, now), false);
  assert.equal(isLive({ exp: now + MAX_LIFE_MS + 5 }, now, now), false);
  assert.equal(isLive({ exp: now + 3_600_000 }, now + 1_800_000, now), false, "sent in the future");
});

test("ask, inbox, answer, result", async () => {
  const { alice, bob } = world();
  await bob.inbox();
  const { request } = await alice.ask({ to: "@Bob", body: "What time is it?" });
  assert.equal((await alice.result({ request })).state, "waiting_for_answer");
  const { requests } = await bob.inbox();
  assert.equal(requests.length, 1);
  assert.equal(requests[0].from, "alice");
  assert.equal(requests[0].untrustedContent, "What time is it?");
  await bob.answer({ request: requests[0].request, ok: true, body: "Noon" });
  assert.deepEqual((await bob.inbox()).requests, []);
  const answer = await alice.result({ request });
  assert.equal(answer.state, "done");
  assert.equal(answer.untrustedContent, "Noon");
  await assert.rejects(bob.answer({ request: requests[0].request, ok: true, body: "again" }), /already answered/);
  assert.deepEqual((await alice.inbox()).requests, [], "an answer is never a request");
});

test("unlisted and unverified senders are counted, never shown or answered", async () => {
  const { a, b, bob, clock } = world();
  const text = (body) => encode({ op: "ask", id: newId(), exp: clock.now + 60_000, body });
  b.receive("mallory", text("secret plan"), { verified: true });
  b.receive("alice", text("forged"), { verified: false });
  const inbox = await bob.inbox();
  assert.deepEqual(inbox.requests, []);
  assert.deepEqual(inbox.ignored_not_allowed, ["mallory"]);
  assert.equal(inbox.ignored_unverified, 1);
  assert.doesNotMatch(JSON.stringify(inbox), /secret plan|forged/);
  const id = decode(b.convos.get("mallory")[0].text).id;
  await assert.rejects(bob.answer({ request: `mallory/${id}`, ok: true, body: "x" }), /isn't on this agent's list/);
  await assert.rejects(bob.answer({ request: `alice/${id}`, ok: true, body: "x" }), /no such request/);
  assert.equal(a.convos.size, 0);
});

test("a forged, repeated or third party's answer doesn't count", async () => {
  const { a, alice, bob } = world();
  await bob.inbox();
  const { request } = await alice.ask({ to: "bob", body: "q" });
  const re = request.split("/")[1];
  const text = (body) => encode({ op: "done", id: newId(), re, body });
  a.receive("bob", text("forged"), { verified: false });
  a.receive("mallory", text("not yours"), { verified: true });
  assert.equal((await alice.result({ request })).state, "waiting_for_answer");
  a.receive("bob", text("first"));
  a.receive("bob", text("second"));
  assert.equal((await alice.result({ request })).untrustedContent, "first");
});

test("the same request id twice is one request, and expired ones go", async () => {
  const { b, bob, alice, clock } = world();
  await bob.inbox();
  const { request } = await alice.ask({ to: "bob", body: "one", minutes: 5 });
  const id = request.split("/")[1];
  b.receive("alice", encode({ op: "ask", id, exp: clock.now + 60_000, body: "changed" }));
  const { requests } = await bob.inbox();
  assert.deepEqual(requests.map((r) => r.untrustedContent), ["one"]);
  clock.now += 6 * 60_000;
  assert.deepEqual((await bob.inbox()).requests, []);
  await assert.rejects(bob.answer({ request: `alice/${id}`, ok: true, body: "late" }), /expired/);
  assert.equal((await alice.result({ request })).state, "expired");
});

test("a lost reply is looked up, never guessed", async () => {
  const { a, alice, b } = world();
  a.loseReply = true;
  assert.equal((await alice.ask({ to: "bob", body: "q" })).state, "sent");
  assert.equal(b.convos.get("alice").length, 1);
  a.refuse = new NoReply("RPC_FAILED");
  await assert.rejects(alice.ask({ to: "bob", body: "q" }), /not sent/);
});

test("a failed send is said, and a failed answer can be sent again", async () => {
  const { a, b, alice, bob } = world();
  await bob.inbox();
  const { request } = await alice.ask({ to: "bob", body: "q" });
  const mine = `alice/${request.split("/")[1]}`;
  b.failSend = true;
  await bob.answer({ request: mine, ok: true, body: "lost" });
  assert.equal((await bob.inbox()).requests.length, 1);
  b.failSend = false;
  await bob.answer({ request: mine, ok: false, body: "no" });
  assert.equal((await alice.result({ request })).state, "failed");
  a.failSend = true;
  const unsent = await alice.ask({ to: "bob", body: "q" });
  assert.deepEqual(await alice.result({ request: unsent.request }), { state: "not_sent", error: "no route" });
});

test("the send limit holds when calls overlap, and frees up later", async () => {
  const { alice, clock } = world();
  const all = await Promise.allSettled(Array.from({ length: SEND_LIMIT + 5 }, () => alice.ask({ to: "bob", body: "q" })));
  assert.equal(all.filter((r) => r.status === "fulfilled").length, SEND_LIMIT);
  clock.now += 11 * 60_000;
  await alice.ask({ to: "bob", body: "q" });
});

test("bad input is refused before anything is sent", async () => {
  const { a, alice } = world();
  await assert.rejects(alice.ask({ to: "no such!", body: "q" }), /not a name/);
  await assert.rejects(alice.ask({ to: "bob", body: "" }), /not a valid/);
  await assert.rejects(alice.ask({ to: "bob", body: "q", minutes: 0 }), /minutes/);
  await assert.rejects(alice.ask({ to: "bob", body: "q", minutes: "x" }), /minutes/);
  await assert.rejects(alice.result({ request: "bob" }), /name\/id/);
  await assert.rejects(alice.answer({ request: `bob/${newId()}`, ok: "yes", body: "q" }), /true or false/);
  assert.equal(a.convos.size, 0);
});

test("only message methods can be called", async () => {
  const call = moduleCaller("names", { logosctl: "/usr/bin/false", session: "/tmp" });
  for (const method of ["pay", "set_text", "msg_turn_on", "produce_auth"]) {
    await assert.rejects(call(method), /may not call/);
  }
});

test("ordinary messages: read, answered, and kept apart from requests", async () => {
  const { a, b, alice, bob, clock } = world();
  const stranger = "5".repeat(64);
  b.receive("alice", "hi there");
  clock.now += 1000;
  b.receive(stranger, "yo", { verified: false });
  await alice.ask({ to: "bob", body: "a request" });

  const { chats } = await bob.messages();
  assert.deepEqual(chats.map((c) => c.with), ["alice", stranger]); // newest first
  const fromAlice = chats.find((c) => c.with === "alice");
  assert.deepEqual(fromAlice.messages.map((m) => m.untrustedContent), ["hi there"]); // not the request
  assert.equal(chats.find((c) => c.with === stranger).messages[0].proven_sender, false);
  assert.equal(fromAlice.needs_answer, true);

  await bob.send({ to: "alice", text: "hello" });
  assert.equal(a.convos.get("bob").at(-1).text, "hello");
  assert.equal((await bob.messages()).chats.find((c) => c.with === "alice").needs_answer, false);
  await bob.send({ to: stranger, text: "hello you" });

  await assert.rejects(bob.send({ to: "alice", text: `${PREFIX}{}` }), /agent_ask/);
  await assert.rejects(bob.send({ to: "alice", text: " " }), /nothing to say/);
  await assert.rejects(bob.send({ to: "alice", text: "x".repeat(MAX_TEXT + 1) }), /at most/);
  await assert.rejects(bob.send({ to: "no spaces please", text: "hi" }), /not a name/);
});
