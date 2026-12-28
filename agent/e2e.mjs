// Live check: two agent servers on two Names nodes, over the real messaging network.
// node agent/e2e.mjs <logosctl> <session A> <name A> <session B> <name B>
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

const [logosctl, sessionA, nameA, sessionB, nameB] = process.argv.slice(2);
const server = fileURLToPath(new URL("../mcp/agent-server.js", import.meta.url));
const started = Date.now();
const note = (text) => console.log(`${((Date.now() - started) / 1000).toFixed(1).padStart(6)}s  ${text}`);

function agent(session, allow) {
  const child = spawn(process.execPath, [server], {
    env: { ...process.env, AGENT_LOGOSCTL: logosctl, AGENT_SESSION: session, AGENT_ALLOW: allow },
    stdio: ["pipe", "pipe", "inherit"],
  });
  const waiting = new Map();
  createInterface({ input: child.stdout }).on("line", (line) => {
    const { id, result, error } = JSON.parse(line);
    waiting.get(id)(error ? { isError: true, content: [{ text: error.message }] } : result);
  });
  let next = 0;
  const tool = (name, args = {}) =>
    new Promise((resolve, reject) => {
      const id = ++next;
      waiting.set(id, ({ isError, content }) =>
        isError ? reject(new Error(content[0].text)) : resolve(JSON.parse(content[0].text)));
      child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method: "tools/call", params: { name, arguments: args } }) + "\n");
    });
  return { tool, stop: () => child.stdin.end() };
}

const A = agent(sessionA, nameB);
const B = agent(sessionB, nameA);
const pause = () => new Promise((done) => setTimeout(done, 2000));
async function until(what, seconds, check) {
  const end = Date.now() + seconds * 1000;
  for (;;) {
    const got = await check();
    if (got) return got;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await pause();
  }
}

try {
  for (const [agentOf, name] of [[A, nameA], [B, nameB]]) {
    const s = await until(`${name} online`, 90, async () => {
      const now = await agentOf.tool("agent_status");
      return now.online && now;
    });
    assert.equal(s.name, name);
    note(`${name} online; pass: ${s.messaging_pass}; problems: ${JSON.stringify(s.problems)}`);
  }
  const body = `What is 6 times 7? (${new Date().toISOString()})`;
  const { request, state } = await A.tool("agent_ask", { to: nameB, body });
  note(`${nameA} asked: ${state}`);
  const id = request.split("/")[1];
  const got = await until("the request arriving", 60, async () => {
    const { requests } = await B.tool("agent_inbox");
    return requests.find((r) => r.request === `${nameA}/${id}`);
  });
  assert.equal(got.untrustedContent, body);
  note(`${nameB} has the request, verified as ${got.from}`);
  await B.tool("agent_answer", { request: got.request, ok: true, body: "42" });
  note(`${nameB} answered`);
  const answer = await until("the answer arriving", 60, async () => {
    const r = await A.tool("agent_result", { request, wait_seconds: 20 });
    return r.state === "done" && r;
  });
  assert.equal(answer.untrustedContent, "42");
  note(`${nameA} has the answer: ${answer.untrustedContent}`);
  await assert.rejects(B.tool("agent_answer", { request: got.request, ok: true, body: "43" }), /already answered/);
  note("a second answer was refused");
  console.log("PASS");
} catch (error) {
  console.log(`FAIL ${error.message}`);
  process.exitCode = 1;
} finally {
  A.stop();
  B.stop();
}
