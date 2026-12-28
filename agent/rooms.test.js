// Run with: node --test agent/rooms.test.js
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { Rooms } from "./rooms.js";

const HOST = "a".repeat(64);
const ANN = "1".repeat(64);
const BOB = "2".repeat(64);
const BAD = "3".repeat(64);

/** The host's chat module: adds stay pending until `commit()`, as for its two minutes. */
function world() {
  const file = join(mkdtempSync(join(tmpdir(), "rooms-")), "room.json");
  const convos = new Map();
  const sent = [];
  let next = 0;
  const w = {
    file, convos, sent,
    group: () => [...convos.values()].filter((c) => c.kind === "group" && !c.history_only).at(-1),
    commit: () => w.group().members.forEach((m) => (m.pending = false)),
    knock(peer, content = "join") {
      let c = [...convos.values()].find((x) => x.peer === peer && !x.history_only);
      if (!c) convos.set(`d${++next}`, (c = { convo_id: `d${next}`, kind: "direct", peer, history_only: false, messages: [] }));
      c.messages.push({ from_self: false, content, sender: peer, timestamp_ms: 1 });
      return c;
    },
    restart: () => convos.forEach((c) => (c.history_only = true)),
    async call(method, ...args) {
      if (method === "init") return null;
      if (method === "status") return { delivery_state: "online" };
      if (method === "get_address") return HOST;
      if (method === "get_display_name") return args[0] === ANN ? "Ann" : "";
      if (method === "list_conversations") return [...convos.values()].map((c) => ({ ...c, message_count: c.messages.length }));
      if (method === "get_messages") return convos.get(args[0]).messages;
      if (method === "list_group_members") return convos.get(args[0]).members;
      if (method === "create_group_conversation") {
        convos.set(`g${++next}`, {
          convo_id: `g${next}`, kind: "group", name: args[0], history_only: false, messages: [],
          members: [{ address: HOST, pending: false }],
        });
        return `g${next}`;
      }
      if (method === "add_group_members") {
        const c = convos.get(args[0]);
        if (c.members.some((m) => m.pending)) throw new Error("an earlier add is still to be applied");
        if (args[1].includes(BAD)) throw new Error("cannot be invited");
        c.members.push(...args[1].map((address) => ({ address, pending: true })));
        return null;
      }
      assert.equal(method, "send_message");
      const c = convos.get(args[0]);
      assert.equal(c.history_only, false, "can't send into history");
      c.messages.push({ from_self: true, content: args[1], timestamp_ms: 2 });
      sent.push([c.peer ?? c.convo_id, args[1]]);
      return null;
    },
  };
  w.rooms = () => new Rooms(w.call, { file, lookup: async (name) => ({ ann: ANN, bob: BOB })[name] ?? null });
  return w;
}
const inside = (w) => w.group().members.map((m) => m.address);

test("an open room lets in whoever knocks, once, in batches", async () => {
  const w = world();
  w.knock(BOB, "an old chat, from before the room");
  const rooms = w.rooms();
  const opened = await rooms.open({ title: "Lobby", open: true });
  assert.equal(opened.chat_address, HOST);
  await rooms.tend();
  assert.deepEqual(inside(w), [HOST]);
  w.knock(ANN);
  await rooms.tend();
  assert.deepEqual(inside(w), [HOST, ANN]);
  w.knock(BOB); // while Ann's add is still being applied
  await rooms.tend();
  assert.deepEqual(inside(w), [HOST, ANN]);
  w.commit();
  await rooms.tend();
  assert.deepEqual(inside(w), [HOST, ANN, BOB]);
  w.commit();
  await rooms.tend();
  await rooms.tend();
  assert.equal(w.sent.length, 2, "one welcome each, and no reply to our own replies");
  assert.deepEqual((await rooms.list()).rooms[0], { room: w.group().convo_id, title: "Lobby", messages: 0, hosted_here: true, open: true, members: 3, waiting_to_enter: 0 });
});

test("a private room lets in only the invited", async () => {
  const w = world();
  const rooms = w.rooms();
  await rooms.open({ title: "Den", open: false, invite: ["ann"] });
  w.knock(BOB);
  await rooms.tend();
  assert.deepEqual(inside(w), [HOST, ANN]);
  assert.match(w.sent[0][1], /by invitation only/);
  w.commit();
  await rooms.invite({ who: BOB });
  assert.deepEqual(inside(w), [HOST, ANN, BOB]);
  await assert.rejects(rooms.invite({ who: "nobody" }), /no chat address/);
});

test("after a restart the room carries on in a new group with the same people", async () => {
  const w = world();
  const first = w.rooms();
  await first.open({ title: "Lobby", open: true, invite: [ANN] });
  w.commit();
  await first.tend();
  const old = w.group().convo_id;
  w.restart();
  const again = w.rooms();
  await again.tend();
  assert.notEqual(w.group().convo_id, old);
  assert.deepEqual(inside(w), [HOST, ANN]);
  assert.equal(again.hosted.id, w.group().convo_id);
});

test("a blocked member is left behind and can't knock their way back", async () => {
  const w = world();
  const rooms = w.rooms();
  await rooms.open({ title: "Lobby", open: true, invite: [ANN, BOB] });
  w.commit();
  await rooms.tend();
  assert.equal((await rooms.block({ who: BOB })).moved_to_new_group, true);
  assert.deepEqual(inside(w), [HOST, ANN]);
  w.commit();
  w.knock(BOB);
  await rooms.tend();
  assert.deepEqual(inside(w), [HOST, ANN]);
  await assert.rejects(rooms.invite({ who: BOB }), /blocked/);
});

test("one address that can't be added doesn't keep the others out", async () => {
  const w = world();
  const rooms = w.rooms();
  await rooms.open({ title: "Lobby", open: true, invite: [BAD, ANN] });
  for (let i = 0; i < 4 && !inside(w).includes(ANN); i += 1) await rooms.tend();
  assert.deepEqual(inside(w), [HOST, ANN]);
});

test("reading marks who said what; names people chose are kept apart", async () => {
  const w = world();
  const rooms = w.rooms();
  await rooms.open({ title: "Lobby", open: true });
  await rooms.say({ text: "hello" });
  w.group().messages.push({ from_self: false, sender: ANN, content: "hi", timestamp_ms: 3 });
  const { messages } = await rooms.read({});
  assert.deepEqual(messages.map((m) => [m.from, m.calls_itself, m.untrustedContent]), [["me", undefined, "hello"], [ANN, "Ann", "hi"]]);
  await assert.rejects(rooms.say({ text: " " }), /nothing to say/);
  await assert.rejects(rooms.open({ title: "Two", open: true }), /already hosting/);
  await assert.rejects(rooms.open({ title: "x" }), /open must be/);
});

test("a joining agent knocks at the host's address", async () => {
  const w = world();
  const calls = [];
  const call = async (method, ...args) => {
    calls.push([method, ...args]);
    return { get_address: BOB, list_conversations: [], create_conversation: "d1" }[method] ?? null;
  };
  await new Rooms(call, { file: w.file, lookup: async () => ANN }).join({ host: "ann" });
  assert.deepEqual(calls.slice(-2), [["create_conversation", ANN], ["send_message", "d1", "join"]]);
});
