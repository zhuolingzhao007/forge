import type { api } from "../../src/api";
import type { ForgeMock } from "./forgeMock";

// Checked by nsh check. Every directive must match an actual type error.
function checkContracts(request: typeof api, mock: ForgeMock) {
  // @ts-expect-error Unknown route.
  request("/mission/paus");
  // @ts-expect-error The wire field is run_id.
  request("/events", { runId: "r1" });
  // @ts-expect-error Mission commands need a mission ID.
  request("/mission/pause", { reason: "later" });
  // @ts-expect-error The route takes no payload.
  request("/agents", { limit: 1 });
  // @ts-expect-error Project MCP operations need the selected workspace.
  request("/mcp/toggle", { scope: "project", name: "fs", enabled: false });
  // @ts-expect-error A code proposal requires its replacement files.
  request("/evolution/code/propose", { summary: "update", hypothesis: "faster" });
  // @ts-expect-error The native service rejects empty file lists.
  request("/evolution/code/propose", { summary: "update", hypothesis: "faster", files: [] });
  // @ts-expect-error Mock responses use the same contract as the bridge.
  mock.set("/live", { runs: 42 });
  // @ts-expect-error Handler responses must also match the route.
  mock.set("/mission/list", () => ({ missions: ["m1"] }));
  // @ts-expect-error An unchanged mission response echoes the sequence cursor.
  mock.set("/mission/detail", { changed: false });
}
