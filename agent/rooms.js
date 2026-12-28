// Chatrooms: Logos Chat groups that an agent hosts, joins and talks in. People take part with the
// Logos Chat app in Basecamp. A public room lets in whoever messages its host; a private one only
// those invited. See docs/AGENT-MESSAGES-V1.md, "Rooms".

import { readFileSync, renameSync, writeFileSync } from "node:fs";
import { requireName } from "./mailbox.js";

const ADDRESS = /^[0-9a-f]{64}$/;
export const MAX_MEMBERS = 100;
export const MAX_SAY = 2000;

export class Rooms {
  /**
   * `file`: where the hosted room is remembered. `lookup(name)`: the name's chat address, or null.
   */
  constructor(call, { file, lookup }) {
    this.call = call;
    this.file = file;
    this.lookup = lookup;
    this.work = Promise.resolve();
    try {
      this.hosted = JSON.parse(readFileSync(file, "utf8"));
    } catch (error) {
      if (error.code !== "ENOENT") throw new Error(`can't read ${file}: ${error.message}`);
      this.hosted = null;
    }
  }

  #save() {
    writeFileSync(`${this.file}.new`, JSON.stringify(this.hosted, null, 2), { mode: 0o600 });
    renameSync(`${this.file}.new`, this.file);
  }

  /** One change at a time: the door and the tools share the room. */
  #turn(job) {
    const run = this.work.then(job);
    this.work = run.catch(() => {});
    return run;
  }

  async #ready() {
    await this.call("init", { delivery_preset: "logos.test" });
    return this.call("get_address");
  }

  async #address(who) {
    if (ADDRESS.test(who)) return who;
    const name = requireName(who);
    const address = await this.lookup(name);
    if (!address || !ADDRESS.test(address)) throw new Error(`${name} has no chat address on its name`);
    return address;
  }

  /** Opens a room of one's own. Returns the address to put on the host's name as its `chat` entry. */
  open({ title, about = "", open, invite = [] }) {
    return this.#turn(async () => {
      if (typeof open !== "boolean") throw new Error("open must be true (anyone may join) or false (invited only)");
      if (!title?.trim()) throw new Error("the room needs a title");
      if (this.hosted) throw new Error(`already hosting "${this.hosted.title}"`);
      const address = await this.#ready();
      const invited = [];
      for (const who of invite) invited.push(await this.#address(who));
      // Conversations from before the room opened aren't knocks.
      const seen = {};
      for (const c of await this.call("list_conversations")) seen[c.convo_id] = c.message_count;
      const id = await this.call("create_group_conversation", title, about);
      this.hosted = { id, title, about, open, invited, members: [], waiting: [...invited], blocked: [], seen };
      this.#save();
      await this.#letIn();
      return { room: id, title, open, chat_address: address };
    });
  }

  invite({ who }) {
    return this.#turn(async () => {
      const room = this.#mine();
      const address = await this.#address(who);
      if (room.blocked.includes(address)) throw new Error("that address is blocked from this room");
      if (!room.invited.includes(address)) room.invited.push(address);
      this.#queue(address);
      this.#save();
      await this.#letIn();
      return { invited: address, note: "The room appears for them in about 2 minutes." };
    });
  }

  /**
   * Shuts someone out. A Logos Chat group can't remove a member, so this moves everyone else to a
   * new group with the same title.
   */
  block({ who }) {
    return this.#turn(async () => {
      const room = this.#mine();
      const address = await this.#address(who);
      if (!room.blocked.includes(address)) room.blocked.push(address);
      room.invited = room.invited.filter((a) => a !== address);
      const wasIn = room.members.includes(address);
      room.waiting = room.waiting.filter((a) => a !== address);
      room.members = room.members.filter((a) => a !== address);
      if (wasIn) await this.#remake();
      this.#save();
      await this.#letIn();
      return { blocked: address, moved_to_new_group: wasIn };
    });
  }

  /** Stops hosting: nobody new gets in. Logos Chat can't delete a group, so those inside keep it. */
  close() {
    return this.#turn(async () => {
      const { title } = this.#mine();
      this.hosted = null;
      this.#save();
      return { closed: title, note: "Nobody new gets in. Those inside can still talk to each other." };
    });
  }

  /** Asks the host of a room to let this agent in. The room shows up in `list` once it has. */
  join({ host }) {
    return this.#turn(async () => {
      await this.#ready();
      const address = await this.#address(host);
      const direct = (await this.call("list_conversations")).find((c) => c.peer === address && !c.history_only);
      const convo = direct?.convo_id ?? (await this.call("create_conversation", address));
      await this.call("send_message", convo, "join");
      return { asked: address, note: "An open room lets you in within about 2 minutes. Then rooms lists it." };
    });
  }

  async list() {
    const address = await this.#ready();
    const { delivery_state: network } = await this.call("status");
    const rooms = (await this.call("list_conversations"))
      .filter((c) => c.kind === "group" && !c.history_only)
      .map((c) => ({
        room: c.convo_id,
        title: c.name ?? "",
        messages: c.message_count,
        ...(c.convo_id === this.hosted?.id && {
          hosted_here: true,
          open: this.hosted.open,
          members: this.hosted.members.length + 1,
          waiting_to_enter: this.hosted.waiting.length,
        }),
      }));
    return { chat_address: address, network, rooms };
  }

  async read({ room, last = 30 }) {
    const id = await this.#room(room);
    const count = Math.min(Math.max(Math.trunc(Number(last)) || 30, 1), 200);
    const messages = (await this.call("get_messages", id)).slice(-count);
    const names = new Map();
    for (const { sender } of messages) {
      if (sender && !names.has(sender)) names.set(sender, await this.call("get_display_name", sender));
    }
    return {
      room: id,
      messages: messages.map((m) => ({
        at: new Date(m.timestamp_ms).toISOString(),
        from: m.from_self ? "me" : m.sender,
        // People pick these themselves: only the address in `from` is proven.
        ...(names.get(m.sender) && { calls_itself: names.get(m.sender) }),
        untrustedContent: m.content,
      })),
    };
  }

  async say({ room, text }) {
    if (!text?.trim()) throw new Error("there is nothing to say");
    if (text.length > MAX_SAY) throw new Error(`at most ${MAX_SAY} characters`);
    const id = await this.#room(room);
    await this.call("send_message", id, text);
    return { sent: true, room: id };
  }

  /** The door: call it every few seconds while hosting. */
  tend() {
    if (this.tending) return this.tending;
    this.tending = this.#turn(async () => {
      const room = this.hosted;
      if (!room) return;
      await this.#ready();
      const convos = await this.call("list_conversations");
      const group = convos.find((c) => c.convo_id === room.id);
      // After a restart Logos Chat keeps a group only as history: carry on in a new one.
      if (!group || group.history_only) await this.#remake();
      for (const c of convos) {
        if (c.kind !== "direct" || c.history_only || !c.peer) continue;
        if (c.message_count <= (room.seen[c.convo_id] ?? 0)) continue;
        room.seen[c.convo_id] = c.message_count;
        const heard = (await this.call("get_messages", c.convo_id)).at(-1);
        if (!heard || heard.from_self) continue;
        await this.#answerKnock(c);
        room.seen[c.convo_id] = c.message_count + 1; // our own reply
      }
      this.#save();
      await this.#letIn();
    }).finally(() => (this.tending = null));
    return this.tending;
  }

  async #answerKnock({ peer, convo_id: convo }) {
    const room = this.hosted;
    if (room.blocked.includes(peer)) return;
    let reply;
    if (room.members.includes(peer)) reply = `You're already in "${room.title}".`;
    else if (!room.open && !room.invited.includes(peer)) reply = `"${room.title}" is by invitation only.`;
    else if (this.#queue(peer)) reply = `Welcome. "${room.title}" appears in your chats in about 2 minutes.`;
    else reply = `"${room.title}" is full.`;
    await this.call("send_message", convo, reply);
  }

  #queue(address) {
    const { members, waiting } = this.hosted;
    if (members.includes(address) || waiting.includes(address)) return true;
    if (members.length + waiting.length >= MAX_MEMBERS) return false;
    waiting.push(address);
    return true;
  }

  /** Adds whoever waits, in one go. Logos Chat takes one add at a time: the rest wait for the next. */
  async #letIn() {
    const room = this.hosted;
    if (!room.waiting.length) return;
    const roster = await this.call("list_group_members", room.id);
    if (roster.some((m) => m.pending)) return;
    const inside = new Set(roster.map((m) => m.address));
    room.members.push(...room.waiting.filter((a) => inside.has(a) && !room.members.includes(a)));
    room.waiting = room.waiting.filter((a) => !inside.has(a));
    this.#save();
    if (!room.waiting.length) return;
    try {
      await this.call("add_group_members", room.id, room.waiting);
      room.problem = undefined;
    } catch (error) {
      // One bad address fails the whole add: try them one by one, next time a different one first.
      room.problem = error.message;
      room.waiting.push(room.waiting.shift());
      await this.call("add_group_members", room.id, [room.waiting[0]]).catch(() => {});
    }
    this.#save();
  }

  async #remake() {
    const room = this.hosted;
    room.id = await this.call("create_group_conversation", room.title, room.about);
    room.waiting = [...new Set([...room.members, ...room.waiting])];
    room.members = [];
    this.#save();
  }

  #mine() {
    if (!this.hosted) throw new Error("this agent hosts no room: open one first");
    return this.hosted;
  }

  async #room(id) {
    if (id) return id;
    if (this.hosted) return this.hosted.id;
    const { rooms } = await this.list();
    if (rooms.length !== 1) throw new Error("say which room: rooms lists them");
    return rooms[0].room;
  }
}
