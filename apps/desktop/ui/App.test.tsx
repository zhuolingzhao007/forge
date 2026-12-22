import { expect, test } from "nsh/test";
import { createForgeMock, openForge, textIncludes, waitText } from "./tests/support/forgeMock";

test("shows the Forge workbench with an isolated backend", async () => {
  const mock = createForgeMock();
  const app = await openForge(mock, {}, ".");
  await waitText(app, "今天想让 Forge 做什么？");
  expect(app.texts()).toContain("Forge");
  expect(app.texts()).toContain("工作台");
  expect(textIncludes(app, "后端未连接")).toBe(false);
  expect(mock.count("/bootstrap")).toBe(1);
  expect(mock.count("/agents")).toBe(1);
  expect(mock.count("/skills")).toBe(1);
});
