// Calls the modules of a logosctl session: the agent's own node, never a person's Basecamp.

import { execFile } from "node:child_process";

/** The only methods agents can reach: none of them signs, pays or changes a name. */
const METHODS = {
  names: ["msg_status", "msg_start", "msg_conversations", "msg_read", "msg_send"],
  chat_module: [
    "init", "status", "get_address", "get_display_name", "set_display_name", "create_conversation",
    "create_group_conversation", "add_group_members", "list_conversations", "list_group_members",
    "get_messages", "send_message",
  ],
};
/** Asking for these twice could do them twice. */
const ONCE = new Set(["msg_send", "send_message", "create_conversation", "create_group_conversation", "add_group_members"]);

/** No answer came back, so the call may or may not have worked. */
export class NoReply extends Error {}

/** A caller for one module: `call(method, ...args)`; text goes as text, anything else as JSON. */
export function moduleCaller(module, { logosctl, session, timeoutMs = 60_000 }) {
  const once = (method, args) => {
    if (!METHODS[module]?.includes(method)) throw new Error(`agents may not call ${module}.${method}`);
    return new Promise((resolve, reject) => {
      const typed = args.map((arg) => (typeof arg === "string" ? `str:${arg}` : `json:${JSON.stringify(arg)}`));
      const argv = ["--config-dir", session, "call", module, method, ...typed];
      // logosctl gives up after 20 s by itself; a busy computer needs longer.
      const env = { ...process.env, LOGOSCTL_TIMEOUT: String(timeoutMs - 5000) };
      execFile(logosctl, argv, { env, timeout: timeoutMs, maxBuffer: 32 * 1024 * 1024 }, (error, stdout, stderr) => {
        let answer;
        try {
          answer = JSON.parse(stdout).result;
          // The Names module answers with JSON text; the chat module with values.
          if (module === "names") answer = JSON.parse(answer);
        } catch {
          answer = undefined;
        }
        if (answer === undefined || (module === "names" && typeof answer?.success !== "boolean")) {
          const why = (stderr || stdout || error?.message || "").trim().slice(0, 300);
          reject(new NoReply(`the agent's node gave no answer to ${method}: ${why}`));
        } else if (typeof answer?.success !== "boolean") resolve(answer);
        else if (answer.success) resolve(answer.value);
        else reject(new Error(answer.error || `${method} was refused`));
      });
    });
  };
  return async (method, ...args) => {
    try {
      return await once(method, args);
    } catch (error) {
      if (ONCE.has(method) || !(error instanceof NoReply)) throw error;
      return once(method, args);
    }
  };
}
