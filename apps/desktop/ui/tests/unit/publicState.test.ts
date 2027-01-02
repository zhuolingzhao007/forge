import { signal } from "nsh";
import { describe, expect, test } from "nsh/test";
import { createStateCommands, toPublicState } from "../../src/state/publicState";

describe("public state boundary", () => {
  test("readers track updates while writable capabilities stay on the owner", () => {
    const raw = { count: signal(1) };
    const view = toPublicState(raw);
    const commands = createStateCommands(raw);

    expect(view.count()).toBe(1);
    expect("set" in view.count).toBe(false);
    expect("update" in view.count).toBe(false);

    commands.count.update((value) => value + 2);
    expect(view.count()).toBe(3);
    expect(raw.count()).toBe(3);
  });
});
