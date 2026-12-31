import { describe, expect, test } from "nsh/test";
import { currentLocale, isMessageKey, normalizeLocale, pluralCategory, setLocale, t, type MessageKey } from "../../src/i18n";
import { zh } from "../../src/i18n/locales/zh";
import { en } from "../../src/i18n/locales/en";

function placeholders(s: string): string[] {
  return Array.from(s.matchAll(/\{(\w+)\}/g)).map((m) => m[1]).sort();
}

describe("typed i18n catalog and runtime", () => {
  test("locale negotiation, key guard, and zh/en lookup with interpolation", () => {
    setLocale("zh");
    expect(currentLocale()).toBe("zh");
    expect(t("nav.chat")).toBe("对话");
    expect(isMessageKey("nav.chat")).toBe(true);
    expect(isMessageKey("nav.notReal")).toBe(false);

    setLocale("en-US");
    expect(currentLocale()).toBe("en");
    expect(normalizeLocale("zh-Hans-CN")).toBe("zh");
    expect(normalizeLocale(undefined)).toBe("zh");

    expect(t("nav.chat")).toBe("Chat");
    expect(pluralCategory("en", 1)).toBe("one");
    expect(pluralCategory("en", 2)).toBe("other");
    expect(pluralCategory("zh", 1)).toBe("other");
    setLocale("zh");
  });

  test("zh and en key sets and placeholders stay aligned", () => {
    const zhKeys = Object.keys(zh).sort();
    const enKeys = Object.keys(en).sort();
    expect(enKeys).toEqual(zhKeys);

    const typedZh: Record<string, string> = zh;
    const typedEn: Record<string, string> = en;
    for (const key of zhKeys) {
      expect(typeof typedEn[key]).toBe("string");
      expect(typedEn[key].trim().length).toBeGreaterThan(0);
      expect(placeholders(typedEn[key])).toEqual(placeholders(typedZh[key]));
    }
  });

  test("plural count selects _one/_other in English and base form in Chinese", () => {
    const pair = Object.keys(zh).find((k) => `${k}_one` in zh && `${k}_other` in zh);
    expect(pair !== undefined).toBe(true);
    if (!pair) return;
    const key = pair as MessageKey;
    setLocale("en");
    const one = t(key, { count: 1 });
    const many = t(key, { count: 3 });
    expect(one !== many).toBe(true);
    expect(one.includes("1")).toBe(true);
    expect(many.includes("3")).toBe(true);

    setLocale("zh");
    expect(t(key, { count: 1 })).toBe(t(key, { n: 1 }));
    expect(t(key, { count: 1 })).toContain("1");
    setLocale("zh");
  });
});
