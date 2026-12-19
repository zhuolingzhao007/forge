import { createInterface } from "node:readline";

export class RpcError extends Error {
  constructor(
    public readonly code: number,
    message: string,
  ) {
    super(message);
  }
}

type RequestHandler = (method: string, params: any) => Promise<unknown>;

type Pending = {
  resolve: (value: any) => void;
  reject: (error: Error) => void;
};

/** Line-delimited JSON-RPC 2.0 peer over stdio. stdout is reserved for protocol messages. */
export class RpcPeer {
  private pending = new Map<string, Pending>();
  private nextId = 0;
  private handler?: RequestHandler;

  onRequest(handler: RequestHandler): void {
    this.handler = handler;
  }

  notify(method: string, params: unknown): void {
    process.stdout.write(JSON.stringify({ jsonrpc: "2.0", method, params }) + "\n");
  }

  request(method: string, params: unknown): Promise<any> {
    const id = `pi-${++this.nextId}`;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
    });
  }

  listen(): void {
    const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });
    rl.on("line", (line) => {
      const trimmed = line.trim();
      if (!trimmed) return;
      let message: any;
      try {
        message = JSON.parse(trimmed);
      } catch (err) {
        console.error(`[runtime] invalid json on stdin: ${String(err)}`);
        return;
      }
      void this.dispatch(message);
    });
    rl.on("close", () => {
      for (const [, pending] of this.pending) {
        pending.reject(new Error("rpc connection closed"));
      }
      this.pending.clear();
      process.exit(0);
    });
  }

  private async dispatch(message: any): Promise<void> {
    if (typeof message.method === "string") {
      if (message.id === undefined) return; // notifications from Rust are not used in v1
      const id = message.id;
      try {
        if (!this.handler) throw new RpcError(-32601, "no request handler registered");
        const result = await this.handler(message.method, message.params ?? {});
        this.respond({ jsonrpc: "2.0", id, result: result ?? {} });
      } catch (err) {
        const code = err instanceof RpcError ? err.code : -32603;
        this.respond({
          jsonrpc: "2.0",
          id,
          error: { code, message: err instanceof Error ? err.message : String(err) },
        });
      }
      return;
    }

    const pending = this.pending.get(message.id);
    if (!pending) return;
    this.pending.delete(message.id);
    if (message.error) {
      pending.reject(new RpcError(message.error.code ?? -32603, message.error.message ?? "rpc error"));
    } else {
      pending.resolve(message.result);
    }
  }

  private respond(response: unknown): void {
    process.stdout.write(JSON.stringify(response) + "\n");
  }
}
