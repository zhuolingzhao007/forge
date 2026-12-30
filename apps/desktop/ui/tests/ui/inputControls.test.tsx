import { describe, expect, open, test } from "nsh/test";

describe("Shared input controls", () => {
  test("shadcn fields preserve controlled changes, multiline text and submission", async () => {
    const app = await open("../fixtures/inputControls.tsx", { platform: "macos", width: 1000, height: 900, clock: {} });
    const foreground = app.spanStyle("id:button-foreground >> text:前景").color;
    const accent = app.spanStyle("id:button-accent >> text:选中前景").color;
    await app.clock!.pause();
    await app.hover("id:shared-native-replace");
    await app.clock!.runFor(180);
    expect(app.spanStyle("id:shared-native-replace >> text:替换选区").color).toBe(foreground);
    for (const sample of ["suggest", "pill", "pill-active", "nav", "nav-active", "item", "item-active"]) {
      await app.hover("id:button-" + sample);
      await app.clock!.runFor(180);
      expect(app.spanStyle("id:button-" + sample + " >> text:" + sample).color).toBe(sample.endsWith("-active") ? accent : foreground);
    }
    await app.clock!.resume();
    await app.type("id:shared-input", "draft");
    await app.submit("id:shared-input");
    expect(app.texts().includes("draft")).toBe(true);
    await app.press("id:shared-input-reset");
    expect(app.value("id:shared-input")).toBe("reset");
    expect(app.value("id:shared-textarea")).toBe("first\nsecond");
    expect(app.value("id:shared-password")).toBe("new-secret");
    await app.type("id:shared-textarea", "\nthird");
    expect(app.value("id:shared-textarea")!.includes("\nthird")).toBe(true);
  });

  test("native editing keeps InputRef selection, paste reporting and IME events", async () => {
    const app = await open("../fixtures/inputControls.tsx");
    await app.press("id:shared-input-reset");
    await app.press("id:shared-native-replace");
    expect(app.value("id:shared-native-input")).toBe("aZc");
    await app.paste("id:shared-native-input", { text: "blocked" });
    expect(app.value("id:shared-native-input")).toBe("aZc");
    expect(app.texts().includes("1")).toBe(true);
    await app.compose("id:shared-native-input", "ni");
    expect(app.texts().includes("true")).toBe(true);
    await app.compose("id:shared-native-input", "");
    expect(app.texts().includes("false")).toBe(true);
  });
});
