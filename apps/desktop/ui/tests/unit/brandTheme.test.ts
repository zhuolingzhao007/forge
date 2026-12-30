import { describe, expect, test } from "nsh/test";
import themeJson from "../../theme.json";

const BRAND = "#4f46e5";

describe("Forge brand color tokens", () => {
  test("primary actions use one solid Forge Indigo in both light and dark", () => {
    for (const scheme of [themeJson.cssVars.light, themeJson.cssVars.dark]) {
      expect(scheme.primary).toBe(BRAND);
      expect(scheme["primary-foreground"]).toBe("#ffffff");
      expect(scheme["sidebar-primary"]).toBe(BRAND);
      expect(scheme["sidebar-primary-foreground"]).toBe("#ffffff");
      expect("brand-end" in scheme).toBe(false);
    }
  });

  test("interactive accents, focus rings and tinted surfaces share the indigo scale", () => {
    const light = themeJson.cssVars.light as Record<string, string>;
    const dark = themeJson.cssVars.dark as Record<string, string>;
    expect(light.accent).toBe(BRAND);
    expect(light.ring).toBe(BRAND);
    expect(light["accent-weak"]).toBe("#eef2ff");
    expect(light["sidebar-accent"]).toBe(light["accent-weak"]);
    expect(light["sidebar-accent-foreground"]).toBe(BRAND);
    expect(dark.accent).toBe("#a5b4fc");
    expect(dark["accent-weak"]).toBe("#232046");
    expect(dark["sidebar-accent"]).toBe(dark["accent-weak"]);
    expect(dark["sidebar-accent-foreground"]).toBe(dark.accent);
  });
});
