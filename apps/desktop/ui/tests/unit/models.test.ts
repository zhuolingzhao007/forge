import { describe, expect, test } from "nsh/test";
import {
  buildDefaultModelSelectItems,
  filterModelsByQuery,
  filterProvidersByQuery,
  findModel,
  matchesModelQuery,
  modelValue,
  parseModelValue,
  resolveProviderId,
} from "../../src/lib/models";
import type { ModelInfo, ProviderInfo } from "../../src/types";

const model = (provider: string, id: string): ModelInfo => ({ provider, id } as ModelInfo);

describe("models", () => {
  test("modelValue joins provider and id with ::", () => {
    expect(modelValue(model("magpie", "mistral/flash"))).toBe("magpie::mistral/flash");
  });

  test("parseModelValue returns null for auto, empty and malformed values", () => {
    expect(parseModelValue(null)).toBeNull();
    expect(parseModelValue(undefined)).toBeNull();
    expect(parseModelValue("")).toBeNull();
    expect(parseModelValue("auto")).toBeNull();
    expect(parseModelValue("no-separator")).toBeNull();
    expect(parseModelValue("::missing-provider")).toBeNull();
  });

  test("parseModelValue keeps :: inside the model id", () => {
    expect(parseModelValue("provider::model::variant")).toEqual({
      provider: "provider",
      id: "model::variant",
    });
  });

  test("findModel matches by provider::id and misses cleanly", () => {
    const models = [model("a", "one"), model("b", "two")];
    expect(findModel(models, "b::two")?.id).toBe("two");
    expect(findModel(models, "b::missing")).toBeUndefined();
  });

  test("resolveProviderId prefers the current provider and falls back to the first", () => {
    const providers = [{ id: "p1" } as ProviderInfo, { id: "p2" } as ProviderInfo];
    expect(resolveProviderId("p2::m", providers)).toBe("p2");
    expect(resolveProviderId("unknown::m", providers)).toBe("p1");
    expect(resolveProviderId("auto", providers)).toBe("p1");
    expect(resolveProviderId("p2::m", [])).toBe("p2");
    expect(resolveProviderId("auto", [])).toBe("");
  });

  test("matchesModelQuery supports case-insensitive multi-token AND over id and name", () => {
    expect(matchesModelQuery("mistral/deepseek-v4-1-flash", "DeepSeek V4.1 Flash", "DeepSeek v4")).toBe(true);
    expect(matchesModelQuery("mistral/deepseek-v4-1-flash", "DeepSeek V4.1 Flash", "flash mistral")).toBe(true);
    expect(matchesModelQuery("mistral/deepseek-v4-1-flash", "DeepSeek V4.1 Flash", "deepseek gpt")).toBe(false);
    expect(matchesModelQuery("model-by-name", "Vision Pro 2025", "pro vision")).toBe(true);
    expect(matchesModelQuery("anything", undefined, "   ")).toBe(true);
  });

  test("filterModelsByQuery narrows large lists and returns all for blank query", () => {
    const models = [
      { id: "gpt-4o-mini", name: "GPT-4o mini" },
      { id: "gpt-4o", name: "GPT-4o" },
      { id: "deepseek-v4-flash", name: "DeepSeek Flash" },
      { id: "claude-sonnet", name: "Claude Sonnet" },
    ];
    expect(filterModelsByQuery(models, "gpt-4o mini").map((m) => m.id)).toEqual(["gpt-4o-mini"]);
    expect(filterModelsByQuery(models, "v4").map((m) => m.id)).toEqual(["deepseek-v4-flash"]);
    expect(filterModelsByQuery(models, "zzzz")).toEqual([]);
    expect(filterModelsByQuery(models, " ").length).toBe(4);
  });

  test("filterProvidersByQuery matches provider id/name or hosted model ids", () => {
    const providers = [
      { id: "magpie", name: "magpie" },
      { id: "arena", name: "Arena" },
      { id: "mistral", name: "Mistral AI" },
    ];
    const hosted: Record<string, { id: string; name?: string }[]> = {
      magpie: [{ id: "kimi-k3", name: "Kimi K3" }],
      arena: [{ id: "gpt-4o", name: "GPT-4o" }],
      mistral: [{ id: "codestral", name: "Codestral" }],
    };
    const lookup = (p: { id: string }) => hosted[p.id] || [];
    expect(filterProvidersByQuery(providers, "arena").map((p) => p.id)).toEqual(["arena"]);
    expect(filterProvidersByQuery(providers, "kimi", lookup).map((p) => p.id)).toEqual(["magpie"]);
    expect(filterProvidersByQuery(providers, "zz-nope", lookup)).toEqual([]);
    expect(filterProvidersByQuery(providers, "", lookup).length).toBe(3);
  });

  test("buildDefaultModelSelectItems groups models by provider with Auto first and no duplicates", () => {
    const providers = [
      { id: "p1", name: "Provider One" },
      { id: "p2", name: "p2" },
    ];
    const models = [
      { provider: "p2", id: "m2", name: "M2" },
      { provider: "p1", id: "m1", name: "M1" },
      { provider: "p1", id: "m1", name: "Duplicate" },
      { provider: "orphan", id: "mo", name: "Orphan" },
    ];
    const items = buildDefaultModelSelectItems(providers, models);
    expect(items[0]).toEqual({ value: "auto", title: "Auto（按路由自动选择）", group: "自动选择" });
    expect(items.slice(1).map((i) => [i.value, i.group])).toEqual([
      ["p1::m1", "Provider One（p1）"],
      ["p2::m2", "p2"],
      ["orphan::mo", "orphan"],
    ]);
    expect(items[1].title).toBe("p1/m1");
  });
});
