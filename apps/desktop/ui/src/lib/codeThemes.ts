import { msgKey } from "../i18n";
/** Code (syntax highlighting) theme presets for NSH's TextView code blocks, Editor and DiffView. */

export type SyntaxKey = "comment" | "keyword" | "string" | "number" | "title" | "attribute" | "type" | "operator";

export type SyntaxStyle = { color?: string; font_style?: "italic" | "normal"; font_weight?: number };
export type SyntaxPalette = Record<SyntaxKey, SyntaxStyle>;

export type CodeTheme = {
  id: string;
  label: string;
  description: string;
  /** Empty palettes keep NSH's built-in highlighting (the default theme). */
  light: Partial<SyntaxPalette>;
  dark: Partial<SyntaxPalette>;
};

export type AppThemeJson = {
  cssVars: {
    theme?: Record<string, any>;
    light?: Record<string, any>;
    dark?: Record<string, any>;
  };
};

export const SYNTAX_KEYS: SyntaxKey[] = [
  "comment",
  "keyword",
  "string",
  "number",
  "title",
  "attribute",
  "type",
  "operator",
];

export const DEFAULT_CODE_THEME_ID = "default";

export const CODE_THEMES: CodeTheme[] = [
  {
    id: DEFAULT_CODE_THEME_ID,
    label: msgKey("common.default"),
    description: msgKey("settings.nshSyntaxColors"),
    light: {},
    dark: {},
  },
  {
    id: "github",
    label: "GitHub",
    description: "GitHub Light / Dark",
    light: {
      comment: { color: "#6e7781" },
      keyword: { color: "#cf222e" },
      string: { color: "#0a3069" },
      number: { color: "#0550ae" },
      title: { color: "#8250df" },
      attribute: { color: "#0550ae" },
      type: { color: "#953800" },
      operator: { color: "#cf222e" },
    },
    dark: {
      comment: { color: "#8b949e" },
      keyword: { color: "#ff7b72" },
      string: { color: "#a5d6ff" },
      number: { color: "#79c0ff" },
      title: { color: "#d2a8ff" },
      attribute: { color: "#79c0ff" },
      type: { color: "#ffa657" },
      operator: { color: "#ff7b72" },
    },
  },
  {
    id: "one",
    label: "One",
    description: "Atom One Light / Dark",
    light: {
      comment: { color: "#a0a1a7", font_style: "italic" },
      keyword: { color: "#a626a4" },
      string: { color: "#50a14f" },
      number: { color: "#986801" },
      title: { color: "#4078f2" },
      attribute: { color: "#986801" },
      type: { color: "#c18401" },
      operator: { color: "#0184bc" },
    },
    dark: {
      comment: { color: "#5c6370", font_style: "italic" },
      keyword: { color: "#c678dd" },
      string: { color: "#98c379" },
      number: { color: "#d19a66" },
      title: { color: "#61afef" },
      attribute: { color: "#d19a66" },
      type: { color: "#e5c07b" },
      operator: { color: "#56b6c2" },
    },
  },
  {
    id: "solarized",
    label: "Solarized",
    description: "Solarized Light / Dark",
    light: {
      comment: { color: "#93a1a1", font_style: "italic" },
      keyword: { color: "#859900" },
      string: { color: "#2aa198" },
      number: { color: "#d33682" },
      title: { color: "#268bd2" },
      attribute: { color: "#b58900" },
      type: { color: "#cb4b16" },
      operator: { color: "#859900" },
    },
    dark: {
      comment: { color: "#586e75", font_style: "italic" },
      keyword: { color: "#859900" },
      string: { color: "#2aa198" },
      number: { color: "#d33682" },
      title: { color: "#268bd2" },
      attribute: { color: "#b58900" },
      type: { color: "#cb4b16" },
      operator: { color: "#859900" },
    },
  },
  {
    id: "tokyo-night",
    label: "Tokyo Night",
    description: "Tokyo Night Day / Night",
    light: {
      comment: { color: "#848cb5", font_style: "italic" },
      keyword: { color: "#9854f1" },
      string: { color: "#587539" },
      number: { color: "#b15c00" },
      title: { color: "#2e7de9" },
      attribute: { color: "#007197" },
      type: { color: "#007197" },
      operator: { color: "#007197" },
    },
    dark: {
      comment: { color: "#565f89", font_style: "italic" },
      keyword: { color: "#bb9af7" },
      string: { color: "#9ece6a" },
      number: { color: "#ff9e64" },
      title: { color: "#7aa2f7" },
      attribute: { color: "#73daca" },
      type: { color: "#2ac3de" },
      operator: { color: "#89ddff" },
    },
  },
  {
    id: "monokai",
    label: "Monokai",
    description: msgKey("settings.monokaiTheme"),
    light: {
      comment: { color: "#7a7570", font_style: "italic" },
      keyword: { color: "#d63384" },
      string: { color: "#2e7d32" },
      number: { color: "#7c3aed" },
      title: { color: "#1d4ed8" },
      attribute: { color: "#b45309" },
      type: { color: "#0e7490" },
      operator: { color: "#d63384" },
    },
    dark: {
      comment: { color: "#75715e", font_style: "italic" },
      keyword: { color: "#f92672" },
      string: { color: "#e6db74" },
      number: { color: "#ae81ff" },
      title: { color: "#a6e22e" },
      attribute: { color: "#a6e22e" },
      type: { color: "#66d9ef" },
      operator: { color: "#f92672" },
    },
  },
  {
    id: "dracula",
    label: "Dracula",
    description: "Dracula / Alucard",
    light: {
      comment: { color: "#6c664b", font_style: "italic" },
      keyword: { color: "#a3144d" },
      string: { color: "#14710a" },
      number: { color: "#644ac9" },
      title: { color: "#036a96" },
      attribute: { color: "#a34d14" },
      type: { color: "#846e15" },
      operator: { color: "#a3144d" },
    },
    dark: {
      comment: { color: "#6272a4", font_style: "italic" },
      keyword: { color: "#ff79c6" },
      string: { color: "#f1fa8c" },
      number: { color: "#bd93f9" },
      title: { color: "#50fa7b" },
      attribute: { color: "#50fa7b" },
      type: { color: "#8be9fd" },
      operator: { color: "#ff79c6" },
    },
  },
  {
    id: "nord",
    label: "Nord",
    description: msgKey("settings.appearance.nordThemeDesc"),
    light: {
      comment: { color: "#7b88a1", font_style: "italic" },
      keyword: { color: "#5e81ac" },
      string: { color: "#4a7c59" },
      number: { color: "#8a5fa8" },
      title: { color: "#3b7ea1" },
      attribute: { color: "#5e81ac" },
      type: { color: "#2e7d8f" },
      operator: { color: "#5e81ac" },
    },
    dark: {
      comment: { color: "#616e88", font_style: "italic" },
      keyword: { color: "#81a1c1" },
      string: { color: "#a3be8c" },
      number: { color: "#b48ead" },
      title: { color: "#88c0d0" },
      attribute: { color: "#8fbcbb" },
      type: { color: "#8fbcbb" },
      operator: { color: "#81a1c1" },
    },
  },
];

/** Presets laid out two per row for the settings grid. */
export const CODE_THEME_ROWS: CodeTheme[][] = CODE_THEMES.reduce<CodeTheme[][]>((rows, theme, i) => {
  if (i % 2 === 0) rows.push([theme]);
  else rows[rows.length - 1].push(theme);
  return rows;
}, []);

/** Looks up a preset; unknown or unset ids fall back to the built-in default theme. */
export function codeThemeById(id: string | null | undefined): CodeTheme {
  return CODE_THEMES.find((t) => t.id === id) || CODE_THEMES[0];
}

/** Palette colors shown as swatches on a theme card for the current appearance. */
export function paletteSwatches(theme: CodeTheme, dark: boolean): string[] {
  const palette = dark ? theme.dark : theme.light;
  return SYNTAX_KEYS.map((k) => palette[k]?.color || "").filter(Boolean);
}

/** Builds the app theme (theme.json's cssVars) with the preset's syntax colors in both appearances. */
export function buildThemedAppTheme(base: AppThemeJson, theme: CodeTheme): AppThemeJson {
  return {
    cssVars: {
      theme: base.cssVars.theme || {},
      light: { ...(base.cssVars.light || {}), syntax: theme.light },
      dark: { ...(base.cssVars.dark || {}), syntax: theme.dark },
    },
  };
}

/** Fenced Markdown snippet exercising comment / keyword / string / number / title / attribute / type / operator. */
export const CODE_PREVIEW_MARKDOWN = [
  "```ts",
  "// Forge code theme preview: comments, keywords, strings, and types",
  "interface Task {",
  "  id: string;",
  "  retries: number;",
  "}",
  "",
  "export function run(task: Task): boolean {",
  "  const label = `task:${task.id}`;",
  "  return task.retries > 0 && label.length > 0;",
  "}",
  "```",
].join("\n");
