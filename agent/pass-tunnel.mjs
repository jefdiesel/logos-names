// Carries the node's connection to our RLN pass service through Cloudflare, so that the service
// needs no open port: 127.0.0.1:<port> here is the service there. Usage: node pass-tunnel.mjs <port>
import { createServer } from "node:net";

const SERVICE = process.env.AGENT_PASS_URL || "wss://rln.itsremi.app";
const port = Number(process.argv[2]);

createServer((local) => {
  const far = new WebSocket(SERVICE);
  far.binaryType = "arraybuffer";
  const early = [];
  local.on("data", (bytes) => (far.readyState === WebSocket.OPEN ? far.send(bytes) : early.push(bytes)));
  far.onopen = () => early.splice(0).forEach((bytes) => far.send(bytes));
  far.onmessage = ({ data }) => local.write(Buffer.from(data));
  far.onclose = far.onerror = () => local.destroy();
  local.on("close", () => far.close());
  local.on("error", () => far.close());
}).listen(port, "127.0.0.1", () => console.log(`pass service at 127.0.0.1:${port}`));
