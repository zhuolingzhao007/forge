import { describe, expect, test } from "nsh/test";
import { findModel, modelValue, parseModelValue, resolveProviderId } from "../../src/lib/models";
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
});
