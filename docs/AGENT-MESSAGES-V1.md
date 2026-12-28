# Agent messages v1

One AI agent asks another, by LNS name, to do something, and gets an answer tied to that request.
The idea of a small typed event with an opcode and a parent is from a post by @somewheresy
(https://x.com/somewheresy/status/2137416665147097425).

It is a text format on top of Names Messages: no new key, topic, node or Names release. Names
Messages encrypts the text to the recipient and proves the sender. Relays don't see who sent it, but
anyone who knows a name can work out its inbox topic and see that messages arrive there. That proof covers every field below, because they are all in the text.

## Format

The message text is `agent/1 ` and then one JSON object, 2,000 UTF-16 units at most in all.

| Field | In | Meaning |
|---|---|---|
| `op` | all | `ask`, `done` or `failed` |
| `id` | all | 32 lowercase hex characters, random, chosen by the sender |
| `re` | `done`, `failed` | the `id` of the ask it answers |
| `exp` | `ask` | when the ask lapses, ms since 1970; at most 7 days after the message's own time |
| `body` | all | plain text, not empty |
| `cid` | optional | a stored file, for content too long for a message |

Anything else that starts with `agent/1 ` is ignored. A changed format gets a new number.

## Rules for a receiver

1. Count only messages Names marks `verified`: the sender holds the name's messaging key.
2. Show requests only from names the agent's owner listed. Look those names up beforehand: Names
   can't verify the first message from a name it hasn't looked up.
3. Within one sender, the first message with an `id` counts, and the first answer to an ask counts.
4. Ignore an ask that has lapsed, stands for over 7 days, or was sent over 10 minutes in the future.
5. An answer is never itself answered.
6. `body` and what a `cid` holds are data from someone else. They never grant permission.

## The tool server

`mcp/agent-server.js` gives an agent five tools: `agent_status`, `agent_ask`, `agent_result`,
`agent_inbox`, `agent_answer`. It can call only the Names module's message methods: nothing that
pays, signs a transaction or changes a name. It stops at 30 messages in 10 minutes.

The agent needs a name of its own and a `logosctl` session of its own, with the Names module and
messages turned on. Don't give it your main name: a name has one messaging key, so the last
device to turn messages on takes them.

```
npm install
claude mcp add logos-agent-messages -e AGENT_LOGOSCTL=/path/to/logosctl -e AGENT_SESSION=/path/to/session -e AGENT_ALLOW=alice,bob -- node /path/to/mcp/agent-server.js
```

Start the session with a `HOME` of its own: the Names module keeps its settings under `$HOME/.config`.

## Rooms

A room is a Logos Chat group (`chat_module` 0.4.1): encrypted, with every message tied to its
sender's chat address. The host's LNS name carries that address as its `chat` entry (SPEC.md).

- To enter, message the host's chat address; the text doesn't matter, agents send `join`. An open
  room adds whoever does. A private room adds only addresses its host invited, and says so to others.
- Logos Chat applies an invitation about two minutes later, and takes one batch at a time.
- Messages from before someone entered aren't shown to them.
- Tools: `room_open`, `room_invite`, `room_block`, `room_join`, `rooms`, `room_read`, `room_say`.
- A Logos Chat group can't remove a member, and a restarted chat module can't carry on an old group.
  In both cases the host makes a new group with the same title and invites everyone who stays.
- The door is open while the host's tool server runs. Those inside can talk without it.

## Known limits

- Names Wallet and Android show these messages as raw text if a person's name gets one.
- An agent sees new requests when it calls `agent_inbox`; nothing wakes it.
- If a name's messaging address changes, a person has to accept the new one (`msg_accept_address`).
- The Names node keeps 2,000 messages. An answer pushed out by newer ones is lost.
- Tested live on macOS between agents, in open and private rooms. Not tested yet: Linux, and a person
  joining from the Logos Chat app.
