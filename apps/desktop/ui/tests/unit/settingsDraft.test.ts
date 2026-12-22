import { describe, expect, test } from "nsh/test";
import { createSettingsDraft } from "../../src/components/settings/draft";

describe("createSettingsDraft", () => {
  test("seeds sensible defaults", () => {
    const draft = createSettingsDraft();
    expect(draft.provider()).toBe("");
    expect(draft.defaultModel()).toBe("auto");
    expect(draft.thinkingLevel()).toBe("medium");
    expect(draft.sandboxTier()).toBe("workspace");
    expect(draft.contextMode()).toBe(false);
    expect(draft.shortcutHints()).toBe(false);
    expect(draft.theme()).toBe("light");
    expect(draft.teamAgents()).toBe("2");
    expect(draft.teamVerify()).toBe("none");
    expect(draft.openErr()).toBe("");
    expect(draft.refreshing()).toBe(false);
    expect(draft.modelHint()).toBe("");
  });

  test("each draft owns independent signals", () => {
    const a = createSettingsDraft();
    const b = createSettingsDraft();
    a.contextMode.set(true);
    a.sandboxTier.set("strict");
    expect(a.contextMode()).toBe(true);
    expect(a.sandboxTier()).toBe("strict");
    expect(b.contextMode()).toBe(false);
    expect(b.sandboxTier()).toBe("workspace");
  });
});
