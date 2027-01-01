module.exports = function forgeDelivery(pi) {
  const z = pi.zod;

  async function invoke(action, params, ctx, signal, reportProgress) {
    const args = ["scripts/delivery.py", action];
    if (params.pr !== undefined) args.push("--pr", String(params.pr));
    if (action === "publish") {
      if (!params.title || !params.bodyFile) throw new Error("publish requires title and bodyFile");
      args.push("--title", params.title, "--body-file", params.bodyFile);
    }
    if (action === "track") {
      if (params.pr === undefined) throw new Error("track requires pr");
      if (params.merge) args.push("--merge");
      if (params.cleanup) args.push("--cleanup");
    }
    const output = await pi.exec("python3", args, { cwd: ctx.cwd, signal });
    if (output.stderr) reportProgress?.(output.stderr);
    let state;
    try {
      state = JSON.parse(output.stdout);
    } catch {
      throw new Error(output.stderr || output.stdout || "Delivery returned no state");
    }
    if (output.code !== 0) {
      throw new Error(state.error || JSON.stringify(state));
    }
    return state;
  }

  async function launch(action, params, ctx, signal) {
    const run = async (jobSignal, reportProgress) => {
      let state;
      do {
        jobSignal?.throwIfAborted();
        state = await invoke(action, params, ctx, jobSignal, reportProgress);
        reportProgress?.(JSON.stringify(state));
      } while (action === "watch" && state.status === "pending");
      return JSON.stringify(state, null, 2);
    };
    if ((action === "verify" || action === "watch") && ctx.startAsyncJob) {
      const id = ctx.startAsyncJob("Forge delivery " + action, ({ signal, reportProgress }) => run(signal, reportProgress));
      return "Forge delivery job " + id + ". Use wait to collect its result.";
    }
    return run(signal);
  }

  pi.registerTool({
    name: "forge_delivery",
    label: "Forge delivery",
    description: "Validate local source before publishing a PR, track CI and resume delivery. " +
      "Use verify before publish. track records an existing PR. Set merge or cleanup on track " +
      "only when the user has authorized that action for this task. watch waits for the tracked CI result.",
    parameters: z.object({
      action: z.enum(["verify", "publish", "track", "status", "watch", "merge", "cleanup"]),
      pr: z.number().int().positive().optional(),
      title: z.string().optional(),
      bodyFile: z.string().optional(),
      merge: z.boolean().optional(),
      cleanup: z.boolean().optional(),
    }),
    async execute(_id, params, signal, _onUpdate, ctx) {
      try {
        return { content: [{ type: "text", text: await launch(params.action, params, ctx, signal) }] };
      } catch (error) {
        return { content: [{ type: "text", text: String(error) }], isError: true };
      }
    },
  });

  pi.registerCommand("forge-delivery", {
    description: "Run verify, status or watch for the current Forge task",
    async handler(args, ctx) {
      const action = args.trim() || "status";
      if (!["verify", "status", "watch"].includes(action)) {
        ctx.ui.notify("Use /forge-delivery verify, status or watch", "warning");
        return;
      }
      try {
        ctx.ui.notify(await launch(action, {}, ctx), "info");
      } catch (error) {
        ctx.ui.notify(String(error), "error");
      }
    },
  });
};
