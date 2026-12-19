// Headless smoke test for the Rust root mounted by nsh.json.
import { expect, open, test } from "nsh/test";

test("shows the Forge shell", async () => {
  const app = await open(".");
  expect(app.texts()).toContain("Forge");
  expect(app.texts()).toContain("Runs");
});
