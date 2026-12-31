import { signal } from "nsh";
import { zh } from "./locales/zh";
import { en } from "./locales/en";

export type Locale = "zh" | "en";
/** Every message key in the canonical catalog. `t()` accepts only these keys. */
export type MessageKey = keyof typeof zh;

const localeState = signal<Locale>("zh");
const keySet = new Set<string>(Object.keys(zh));

/** Normalize tags such as `en-US`, `zh-CN`, `en`, `zh`; unknown values fall back to Chinese. */
export function normalizeLocale(value: unknown): Locale {
  if (typeof value !== "string") return "zh";
  const tag = value.trim().toLowerCase().replace("_", "-");
  if (tag === "en" || tag.startsWith("en-")) return "en";
  if (tag === "zh" || tag.startsWith("zh-")) return "zh";
  return "zh";
}

export function setLocale(value: unknown): void {
  const next = normalizeLocale(value);
  if (localeState() !== next) localeState.set(next);
}

/** Current UI language; reading it inside JSX/getters subscribes to language changes. */
export function currentLocale(): Locale {
  return localeState();
}

/** Preserve the literal type of a message key when assigning values into option/label maps. */
export function msgKey<K extends MessageKey>(key: K): K {
  return key;
}

export function isMessageKey(value: string): value is MessageKey {
  return keySet.has(value);
}

/** CLDR plural category for supported locales (Chinese uses `other` for every count). */
export function pluralCategory(locale: Locale, count: number): "one" | "other" {
  if (locale === "en") return count === 1 ? "one" : "other";
  return "other";
}

function interpolate(template: string, params?: Record<string, unknown>): string {
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (match, name: string) =>
    Object.prototype.hasOwnProperty.call(params, name) ? String(params[name]) : match,
  );
}

/**
 * Translate a message key in the active locale and interpolate `{name}` parameters.
 * When `count` (or `n`) is provided and `key_one`/`key_other` entries exist, selects by CLDR plural category.
 * Call inside JSX expressions, props, getters, helper functions, or event handlers (never at module top level).
 */
export function t(key: MessageKey, params?: Record<string, unknown>): string {
  const locale = localeState();
  const table: Record<string, string> = locale === "en" ? en : zh;
  let text = table[key] ?? (zh as Record<string, string>)[key];
  if (params && ("count" in params || "n" in params)) {
    const raw = "count" in params ? params.count : params.n;
    const count = typeof raw === "number" ? raw : Number(raw);
    if (Number.isFinite(count)) {
      const pluralKey = `${key}_${pluralCategory(locale, count)}`;
      const pluralText = table[pluralKey];
      if (pluralText !== undefined) text = pluralText;
    }
  }
  if (!params) return text;
  const merged: Record<string, unknown> = { ...params };
  if (!("n" in merged) && "count" in merged) merged.n = merged.count;
  if (!("count" in merged) && "n" in merged) merged.count = merged.n;
  return interpolate(text, merged);
}
