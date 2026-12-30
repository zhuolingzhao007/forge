import { describe, expect, open, test } from "nsh/test";

describe("Motion playback", () => {
  test("selection motion changes native hit geometry during playback and preserves drafts", async () => {
    const app = await open("../fixtures/motionPlayback.tsx", { width: 800, height: 600, clock: {}, reducedMotion: false });
    app.clock!.pause();
    await app.type("id:playback-draft", "保留未提交草稿");
    await expect(() => app.press("id:playback-near")).rejects.toMatchObject({ code: "ERR_NSH_TEST_COVERED" });
    await app.press("id:playback-switch");
    await app.clock!.runFor(500);
    await app.press("id:playback-near");
    expect(app.shows("Pressed: near")).toBe(true);
    await expect(() => app.press("id:playback-far")).rejects.toMatchObject({ code: "ERR_NSH_TEST_COVERED" });
    await app.clock!.runFor(550);
    await app.press("id:playback-far");
    expect(app.shows("Pressed: far")).toBe(true);
    expect(app.value("id:playback-draft")).toBe("保留未提交草稿");
  });

  for (const reducedMotion of [false, true]) {
    test("entry transform plays through native geometry (reduced motion: " + reducedMotion + ")", async () => {
      const app = await open("../fixtures/motionPlayback.tsx", { width: 800, height: 600, clock: {}, reducedMotion });
      app.clock!.pause();
      await app.press("id:playback-entry");
      if (!reducedMotion) {
        await app.press("id:playback-far");
        await app.clock!.runFor(500);
        await app.press("id:playback-near");
        await expect(() => app.press("id:playback-far")).rejects.toMatchObject({ code: "ERR_NSH_TEST_COVERED" });
        await app.clock!.runFor(550);
      }
      await expect(() => app.press("id:playback-near")).rejects.toMatchObject({ code: "ERR_NSH_TEST_COVERED" });
    });
  }
});
