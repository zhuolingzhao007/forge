/**
 * Pure hex color mixing inspired by beautiful-mermaid's derived color hierarchy
 * (surface/header tints from bg+fg, muted connector strokes, crisp arrow fills).
 * Zero runtime imports so it stays pure and unit-testable.
 */

function parseHex(hex: string): [number, number, number] | null {
  const s = hex.trim();
  if (!s.startsWith("#")) return null;
  if (s.length === 4) {
    const r = parseInt(s[1] + s[1], 16);
    const g = parseInt(s[2] + s[2], 16);
    const b = parseInt(s[3] + s[3], 16);
    return Number.isNaN(r + g + b) ? null : [r, g, b];
  }
  if (s.length === 7) {
    const r = parseInt(s.slice(1, 3), 16);
    const g = parseInt(s.slice(3, 5), 16);
    const b = parseInt(s.slice(5, 7), 16);
    return Number.isNaN(r + g + b) ? null : [r, g, b];
  }
  return null;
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
  return mixHex(colors.foreground, colors.background, 0.82);
}
