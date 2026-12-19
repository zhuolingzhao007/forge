import { RpcPeer } from "./rpc.js";
import { PiRuntimeAdapter } from "./runtime.js";

const peer = new RpcPeer();
const adapter = new PiRuntimeAdapter(peer);

peer.onRequest(async (method, params) => {
  const result = await adapter.handle(method, params);
  if (method === "runtime.shutdown") {
    // respond first, then exit once stdout has flushed
    setTimeout(() => process.exit(0), 20);
  }
  return result;
});

process.on("uncaughtException", (err) => {
  console.error(`[runtime] uncaught exception: ${err.stack ?? String(err)}`);
  process.exit(1);
});
process.on("unhandledRejection", (err) => {
  console.error(`[runtime] unhandled rejection: ${String(err)}`);
});

peer.listen();
