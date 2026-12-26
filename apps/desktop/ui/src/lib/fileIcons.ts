/** Material Icon Theme resource-pack types and resolution (pure; loading lives in state/fileIcons.ts). */

export type FileIconPack = {
  defaults: { file: string; folder: string; folderExpanded: string };
  fileNames: Record<string, string>;
  fileExtensions: Record<string, string>;
  folderNames: Record<string, string>;
  folderNamesExpanded: Record<string, string>;
  icons: Record<string, string>;
};

const DEFAULT_IDS = { file: "file", folder: "folder", folderExpanded: "folder-open" };

function lowerMap(value: any): Record<string, string> {
  const out: Record<string, string> = {};
  if (value && typeof value === "object") {
    for (const [key, id] of Object.entries(value)) {
      if (typeof id === "string" && id.trim()) out[key.toLowerCase()] = id.trim();
    }
  }
  return out;
}

function iconId(value: any, fallback: string): string {
  return typeof value === "string" && value.trim() ? value.trim() : fallback;
}

/** Own-property lookup so names like `constructor` don't hit Object.prototype. */
function own(map: Record<string, string>, key: string): string | undefined {
  return Object.prototype.hasOwnProperty.call(map, key) ? map[key] : undefined;
}

/** Normalizes the raw `/file-icons` response (Material Icon Theme pack) into a safe shape. */
export function normalizeIconPack(raw: any): FileIconPack {
  const icons: Record<string, string> = {};
  if (raw?.icons && typeof raw.icons === "object") {
    for (const [id, svg] of Object.entries(raw.icons)) {
      if (typeof svg === "string" && svg.includes("<svg")) icons[id] = svg;
    }
  }
  return {
    defaults: {
      file: iconId(raw?.defaults?.file, DEFAULT_IDS.file),
      folder: iconId(raw?.defaults?.folder, DEFAULT_IDS.folder),
      folderExpanded: iconId(raw?.defaults?.folderExpanded, DEFAULT_IDS.folderExpanded),
    },
    fileNames: lowerMap(raw?.fileNames),
    fileExtensions: lowerMap(raw?.fileExtensions),
    folderNames: lowerMap(raw?.folderNames),
    folderNamesExpanded: lowerMap(raw?.folderNamesExpanded),
    icons,
  };
}

/** Resolves a file name to an icon definition id: exact name → exact dotted key → longest suffix → default. */
export function resolveFileIcon(pack: FileIconPack | null, name: string): string | null {
  if (!pack) return null;
  const lower = name.toLowerCase();
  const byName = own(pack.fileNames, lower);
  if (byName) return byName;
  const exactExt = own(pack.fileExtensions, lower);
  if (exactExt) return exactExt;
  for (let i = lower.indexOf("."); i >= 0; i = lower.indexOf(".", i + 1)) {
    const suffix = lower.slice(i + 1);
    if (!suffix) continue;
    const byExt = own(pack.fileExtensions, suffix);
    if (byExt) return byExt;
  }
  return pack.defaults.file;
}

/** Resolves a folder name to an icon definition id (expanded vs collapsed maps). */
export function resolveFolderIcon(pack: FileIconPack | null, name: string, expanded: boolean): string | null {
  if (!pack) return null;
  const lower = name.toLowerCase();
  const hit = own(expanded ? pack.folderNamesExpanded : pack.folderNames, lower);
  if (hit) return hit;
  return expanded ? pack.defaults.folderExpanded : pack.defaults.folder;
}

/** SVG markup for an icon id, falling back to the pack's default file icon. */
export function iconMarkup(pack: FileIconPack | null, id: string | null): string {
  if (!pack) return "";
  return (id ? own(pack.icons, id) : undefined) || own(pack.icons, pack.defaults.file) || "";
}
