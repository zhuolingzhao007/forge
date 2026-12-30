import { describe, expect, test } from "nsh/test";
import { createEntryTracker } from "../../src/ui/motionEntry";

describe("motion entry identity", () => {
  test("only new identities enter, not streaming updates or live-to-history replacement", () => {
    const update = createEntryTracker("view-1", ["turn-1"]);
    expect([...update("view-1", ["turn-1"])]).toEqual([]);
    expect([...update("view-1", ["turn-1", "turn-2"])]).toEqual(["turn-2"]);
    expect([...update("view-1", ["turn-1", "turn-2"])]).toEqual([]);
    expect([...update("view-2", ["history-1", "live-reopened"])]).toEqual([]);
    expect([...update("view-2", ["history-1", "live-reopened", "turn-3"])]).toEqual(["turn-3"]);
  });

  test("an empty historical flow waits for its first content snapshot", () => {
    const update = createEntryTracker("worker-1", [], true);
    expect([...update("worker-1", [])]).toEqual([]);
    expect([...update("worker-1", ["old-text", "old-tool"])]).toEqual([]);
    expect([...update("worker-1", ["old-text", "old-tool", "new-tool"])]).toEqual(["new-tool"]);
    expect([...update("worker-2", [])]).toEqual([]);
    expect([...update("worker-2", ["other-history"])]).toEqual([]);
  });

  test("a newly sent turn can animate its first streamed block", () => {
    const update = createEntryTracker("new-turn", []);
    expect([...update("new-turn", [])]).toEqual([]);
    expect([...update("new-turn", ["thinking"])]).toEqual(["thinking"]);
    expect([...update("new-turn", ["thinking"])]).toEqual([]);
  });
});
