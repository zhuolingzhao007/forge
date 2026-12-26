import { describe, expect, test } from "nsh/test";
import { iconMarkup, normalizeIconPack, resolveFileIcon, resolveFolderIcon } from "../../src/lib/fileIcons";

const RAW = {
  defaults: { file: "file", folder: "folder", folderExpanded: "folder-open" },
  fileNames: { "package.json": "nodejs", Dockerfile: "docker" },
  fileExtensions: {
    ts: "typescript",
    tsx: "react_ts",
    "route.tsx": "routing",
    md: "markdown",
    ".ncurc.json": "ncurc",
  },
  folderNames: { src: "folder-src", components: "folder-components" },
  folderNamesExpanded: { src: "folder-src-open", components: "folder-components-open" },
  icons: {
    file: "<svg>file</svg>",
    typescript: "<svg>ts</svg>",
    routing: "<svg>routing</svg>",
    markdown: "<svg>md</svg>",
    "folder-src": "<svg>folder</svg>",
    bad: "not markup",
  },
};

describe("Material icon resource pack", () => {
  test("normalizeIconPack tolerates missing fields and filters invalid icons", () => {
    const empty = normalizeIconPack({});
    expect(empty.defaults).toEqual({ file: "file", folder: "folder", folderExpanded: "folder-open" });
    expect(empty.fileNames).toEqual({});
    expect(empty.fileExtensions).toEqual({});
    expect(empty.folderNames).toEqual({});
    expect(empty.folderNamesExpanded).toEqual({});
    expect(empty.icons).toEqual({});
    expect(resolveFileIcon(empty, "main.rs")).toBe("file");
    expect(resolveFileIcon(null, "main.rs")).toBeNull();
    expect(resolveFolderIcon(null, "src", true)).toBeNull();
    expect(iconMarkup(null, "file")).toBe("");
  });

  test("resolveFileIcon matches exact filenames, longest extension suffix, then default", () => {
    const pack = normalizeIconPack(RAW);
    expect(Object.keys(pack.icons)).toEqual(["file", "typescript", "routing", "markdown", "folder-src"]);
    expect(resolveFileIcon(pack, "package.json")).toBe("nodejs");
    expect(resolveFileIcon(pack, "Dockerfile")).toBe("docker");
    expect(resolveFileIcon(pack, "dockerfile")).toBe("docker");
    expect(resolveFileIcon(pack, "src/main.TSX")).toBe("react_ts");
    expect(resolveFileIcon(pack, "app.route.tsx")).toBe("routing");
    expect(resolveFileIcon(pack, "README.md")).toBe("markdown");
    expect(resolveFileIcon(pack, ".ncurc.json")).toBe("ncurc");
    expect(resolveFileIcon(pack, ".NCURC.JSON")).toBe("ncurc");
    expect(resolveFileIcon(pack, "LICENSE")).toBe("file");
  });

  test("prototype member names do not resolve through Object.prototype", () => {
    const pack = normalizeIconPack(RAW);
    expect(resolveFileIcon(pack, "constructor")).toBe("file");
    expect(resolveFolderIcon(pack, "constructor", false)).toBe("folder");
    expect(resolveFolderIcon(pack, "toString", true)).toBe("folder-open");
    expect(iconMarkup(pack, "constructor")).toBe("<svg>file</svg>");
    expect(iconMarkup(pack, "toString")).toBe("<svg>file</svg>");
  });

  test("resolveFolderIcon picks expanded or collapsed mapping with default fallback", () => {
    const pack = normalizeIconPack(RAW);
    expect(resolveFolderIcon(pack, "src", false)).toBe("folder-src");
    expect(resolveFolderIcon(pack, "src", true)).toBe("folder-src-open");
    expect(resolveFolderIcon(pack, "SRC", true)).toBe("folder-src-open");
    expect(resolveFolderIcon(pack, "components", false)).toBe("folder-components");
    expect(resolveFolderIcon(pack, "components", true)).toBe("folder-components-open");
    expect(resolveFolderIcon(pack, "unknown", false)).toBe("folder");
    expect(resolveFolderIcon(pack, "unknown", true)).toBe("folder-open");
  });

  test("iconMarkup resolves ids and falls back to the default file icon", () => {
    const pack = normalizeIconPack(RAW);
    expect(iconMarkup(pack, "typescript")).toBe("<svg>ts</svg>");
    expect(iconMarkup(pack, "missing")).toBe("<svg>file</svg>");
    expect(iconMarkup(pack, null)).toBe("<svg>file</svg>");
  });
});
