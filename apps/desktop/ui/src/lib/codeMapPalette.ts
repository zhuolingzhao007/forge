/**
 * Pure hex color mixing inspired by beautiful-mermaid's derived color hierarchy
 * (surface/header tints from bg+fg, muted connector strokes, crisp arrow fills).
 * Zero runtime imports so it stays pure and unit-testable.
 */

function parseHex(hex: string): [number, number, number] | null {
  const s = hex.trim();
  if (!/^#(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(s)) return null;
  // NSH tokens include an alpha channel. Derived opaque paints use their RGB channels.
  const rgb = s.length <= 5
    ? s.slice(1, 4).split("").map((digit) => digit + digit).join("")
    : s.slice(1, 7);
  return [parseInt(rgb.slice(0, 2), 16), parseInt(rgb.slice(2, 4), 16), parseInt(rgb.slice(4, 6), 16)];
}

const clamp255 = (n: number) => Math.min(255, Math.max(0, Math.round(n)));
const toHex2 = (n: number) => clamp255(n).toString(16).padStart(2, "0");

/** Mix `b` into `a` by weight `t` (0 = a, 1 = b). Returns `#rrggbb`; non-hex inputs fall back to `a`. */
export function mixHex(a: string, b: string, t: number): string {
  const ca = parseHex(a);
  const cb = parseHex(b);
  if (!ca || !cb) return a;
  const k = Math.min(1, Math.max(0, t));
  return (
    "#" +
    toHex2(ca[0] + (cb[0] - ca[0]) * k) +
    toHex2(ca[1] + (cb[1] - ca[1]) * k) +
    toHex2(ca[2] + (cb[2] - ca[2]) * k)
  );
}

/** Translucent CSS rgba string (used on `<Canvas>` paints). */
export function alphaHex(hex: string, alpha: number): string {
  const c = parseHex(hex);
  if (!c) return hex;
  return `rgba(${c[0]}, ${c[1]}, ${c[2]}, ${Math.min(1, Math.max(0, alpha)).toFixed(3)})`;
}

export type CodeMapBaseColors = {
  background: string;
  card: string;
  foreground: string;
  mutedForeground: string;
  border: string;
  accent: string;
  series: string[]; // layer accent palette (chart-1..chart-5)
};

export function layerAccentColor(colors: CodeMapBaseColors, layer: number): string {
  const list = colors.series.length > 0 ? colors.series : [colors.accent];
  return list[((layer % list.length) + list.length) % list.length];
}

export function laneFill(colors: CodeMapBaseColors, layer: number): string {
  return mixHex(colors.card, colors.background, 0.38);
}

export function laneHeaderFill(colors: CodeMapBaseColors, layer: number): string {
  return mixHex(laneFill(colors, layer), layerAccentColor(colors, layer), 0.075);
}

export function laneBorder(colors: CodeMapBaseColors): string {
  return mixHex(colors.border, colors.foreground, 0.2);
}

export function laneDivider(colors: CodeMapBaseColors): string {
  return mixHex(colors.border, colors.foreground, 0.16);
}

export function cardBorderColor(
  colors: CodeMapBaseColors,
  state: { selected: boolean; neighbor: boolean },
): string {
  if (state.selected) return colors.accent;
  if (state.neighbor) return mixHex(colors.border, colors.accent, 0.5);
  return mixHex(colors.border, colors.foreground, 0.12);
}

export function cardDividerColor(colors: CodeMapBaseColors): string {
  return mixHex(colors.border, colors.foreground, 0.12);
}

export function badgeBg(colors: CodeMapBaseColors, layer: number): string {
  return mixHex(colors.card, layerAccentColor(colors, layer), 0.1);
}

export function lineColor(colors: CodeMapBaseColors, kind: "import" | "bridge", highlighted: boolean): string {
  if (highlighted) return colors.accent;
  return mixHex(colors.foreground, colors.background, kind === "bridge" ? 0.44 : 0.48);
}

export function arrowFillColor(colors: CodeMapBaseColors, kind: "import" | "bridge", highlighted: boolean): string {
  if (highlighted) return colors.accent;
  return mixHex(colors.background, colors.foreground, 0.85);
}
