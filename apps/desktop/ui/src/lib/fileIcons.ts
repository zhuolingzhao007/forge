/** File icon resource-pack types and resolution (pure; loading lives in state/fileIcons.ts). */

export type FileIconSpec = { icon: string; color: string };
export type FileIconGroup = FileIconSpec & { id: string; extensions: string[] };
export type FileIconPack = {
  folders: { open: string; closed: string };
  default: FileIconSpec;
  groups: FileIconGroup[];
  filenames: Record<string, FileIconSpec>;
  icons: Record<string, string>;
};

const COLOR_CLASSES: Record<string, string> = {
  accent: "text-accent",
  warning: "text-warning",
  success: "text-success",
  danger: "text-danger",
  muted: "text-muted-foreground",
  faint: "text-faint",
  foreground: "text-foreground",
};

const DEFAULT_SPEC: FileIconSpec = { icon: "file", color: "faint" };

/** Maps a manifest color token to the matching Tailwind text class. */
export function iconColorClass(token: string | undefined): string {
  return (token && COLOR_CLASSES[token]) || COLOR_CLASSES.faint;
}

function normalizeSpec(value: any, fallback: FileIconSpec): FileIconSpec {
  if (typeof value === "string" && value.trim()) return { icon: value.trim(), color: fallback.color };
  if (value && typeof value === "object" && typeof value.icon === "string" && value.icon.trim()) {
    return {
      icon: value.icon.trim(),
      color: typeof value.color === "string" && value.color.trim() ? value.color.trim() : fallback.color,
    };
  }
  return fallback;
}

/** Normalizes the raw `/file-icons` resource-pack response into a safe shape. */
export function normalizeIconPack(raw: any): FileIconPack {
  const def = normalizeSpec(raw?.default, DEFAULT_SPEC);
  const groups: FileIconGroup[] = Array.isArray(raw?.groups)
    ? raw.groups.map((g: any, i: number) => ({
        id: String(g?.id ?? i),
        ...normalizeSpec(g, def),
        extensions: Array.isArray(g?.extensions)
          ? g.extensions.filter((e: any) => typeof e === "string").map((e: string) => e.toLowerCase())
          : [],
      }))
    : [];
  const filenames: Record<string, FileIconSpec> = {};
  if (raw?.filenames && typeof raw.filenames === "object") {
    for (const [name, value] of Object.entries(raw.filenames)) {
      filenames[name.toLowerCase()] = normalizeSpec(value, def);
    }
  }
  const icons: Record<string, string> = {};
  if (raw?.icons && typeof raw.icons === "object") {
    for (const [name, value] of Object.entries(raw.icons)) {
      if (typeof value === "string" && value.includes("<svg")) icons[name] = value;
    }
  }
  return {
    folders: {
      open: typeof raw?.folders?.open === "string" && raw.folders.open.trim() ? raw.folders.open.trim() : "folder-open",
      closed: typeof raw?.folders?.closed === "string" && raw.folders.closed.trim() ? raw.folders.closed.trim() : "folder",
    },
    default: def,
    groups,
    filenames,
    icons,
  };
}

/** Resolves a file name through the pack: exact filename → extension group → default. */
export function resolveFileIcon(pack: FileIconPack | null, name: string): FileIconSpec {
  if (!pack) return DEFAULT_SPEC;
  const lower = name.toLowerCase();
  const byName = pack.filenames[lower];
  if (byName) return byName;
  const dot = lower.lastIndexOf(".");
  const ext = dot >= 0 ? lower.slice(dot + 1) : "";
  if (ext) {
    const group = pack.groups.find((g) => g.extensions.includes(ext));
    if (group) return { icon: group.icon, color: group.color };
  }
  return pack.default;
}
