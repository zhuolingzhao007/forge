import { expect, open, test } from "nsh/test";

test("shows the Forge workbench", async () => {
  const app = await open(".");
  expect(app.texts()).toContain("Forge");
  expect(app.texts()).toContain("今天想让 Forge 做什么？");
});
