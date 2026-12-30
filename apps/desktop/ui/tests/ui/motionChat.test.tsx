import { describe, expect, open, test } from "nsh/test";

describe("Chat content motion", () => {
  for (const reducedMotion of [false, true]) {
    test("baselines history, retains streaming blocks and handles rapid disclosure changes (reduced motion: " + reducedMotion + ")", async () => {
      const app = await open("../fixtures/motionChat.tsx", { width: 960, height: 640, clock: {}, reducedMotion });
      await app.clock!.pause();
      await app.press("id:motion-first-snapshot");
      expect(app.viewStyle("id:flow-block-history:b0:thinking")!.effectiveOpacity).toBe(1);
      await app.clock!.runFor(240);
      expect(app.viewStyle("id:flow-block-fresh:b0:thinking")!.effectiveOpacity).toBe(1);
      await app.press("id:motion-stream-text");
      expect(app.count("id:flow-block-history:b0:thinking")).toBe(1);
      expect(app.count("id:flow-block-fresh:b0:thinking")).toBe(1);
      expect(app.viewStyle("id:flow-block-fresh:b0:thinking")!.effectiveOpacity).toBe(1);
      await app.press("id:motion-finish");
      await app.press("id:thinking-fresh-0");
      await app.press("id:thinking-fresh-0");
      await app.clock!.runFor(300);
      expect(app.viewStyle("id:flow-block-fresh:b0:thinking")!.effectiveOpacity).toBe(1);
    });

    test("stops pending tool and compaction indicators when cancelled (reduced motion: " + reducedMotion + ")", async () => {
      const app = await open("../fixtures/motionChat.tsx", { width: 900, height: 700, platform: "macos", clock: {}, reducedMotion });
      await app.press("id:motion-start-tools");
      expect(app.count("id:tool-running-active-tool")).toBe(2);
      expect(app.count("text:正在压缩上下文…")).toBe(2);
      await app.press("id:motion-finish");
      await app.clock!.runFor(300);
      expect(app.count("id:tool-running-active-tool")).toBe(0);
      expect(app.count("text:正在压缩上下文…")).toBe(0);
      expect(app.count("text:上下文压缩已取消")).toBe(2);
    });
  }
});
