import { describe, expect, open, test } from "nsh/test";
import { createForgeMock } from "../support/forgeMock";

describe("Workflow motion and interaction identity", () => {
  for (const reducedMotion of [false, true]) {
    test("retains the selected draft and in-flight guard when unrelated approvals arrive (reduced motion: " + reducedMotion + ")", async () => {
      const mock = createForgeMock();
      const app = await open("../fixtures/motionWorkflow.tsx", { width: 1100, height: 850, modules: mock.modules, clock: {}, reducedMotion });
      await app.type("id:approval-panel-feedback", "不要改公开接口");
      await app.press("id:inbox-fail-A");
      expect(app.enabled("id:inbox-fail-A")).toBe(false);
      await app.press("id:workflow-unrelated-inbox");
      expect(app.value("id:approval-panel-feedback")).toBe("不要改公开接口");
      expect(app.enabled("id:inbox-fail-A")).toBe(false);
      expect(app.count("text:请求次数：1")).toBe(1);
      await app.press("id:workflow-fail-request");
      await app.clock!.runFor(350);
      expect(app.count("text:提交失败：离线")).toBe(1);
      expect(app.value("id:approval-panel-feedback")).toBe("不要改公开接口");
      expect(app.enabled("id:inbox-fail-A")).toBe(true);
    });

    test("reveals plan and result content and updates result state without replacing cards (reduced motion: " + reducedMotion + ")", async () => {
      const mock = createForgeMock();
      const app = await open("../fixtures/motionWorkflow.tsx", { width: 1000, height: 850, modules: mock.modules, clock: {}, reducedMotion });
      await app.press("id:workflow-cards");
      const planHeight = app.layout("id:plan-card-reveal")!.height;
      const resultHeight = app.layout("id:workflow-outcome")!.height;
      await app.press("id:plan-card-toggle");
      await app.press("id:outcome-toggle");
      await app.clock!.runFor(350);
      expect(app.layout("id:plan-card-reveal")!.height < planHeight).toBe(true);
      expect(app.layout("id:workflow-outcome")!.height < resultHeight).toBe(true);
      await app.press("id:workflow-result-fail");
      expect(app.count("id:workflow-outcome")).toBe(1);
      expect(app.count("text:验证失败")).toBe(1);
      await app.press("id:plan-card-toggle");
      await app.press("id:outcome-toggle");
      await app.clock!.runFor(350);
      expect(app.layout("id:plan-card-reveal")!.height).toBe(planHeight);
      expect(app.layout("id:workflow-outcome")!.height).toBe(resultHeight);
    });
  }
});
