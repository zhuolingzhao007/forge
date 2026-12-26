import { describe, expect, test } from "nsh/test";
import { iconColorClass, normalizeIconPack, resolveFileIcon } from "../../src/lib/fileIcons";

const RAW = {
  version: 1,
  folders: { open: "folder-open", closed: "folder" },
  default: { icon: "file", color: "faint" },
  groups: [
    { id: "code", icon: "file-code", color: "accent", extensions: ["rs", "TS"] },
    { id: "docs", icon: "file-text", color: "muted", extensions: ["md"] },
  ],
  filenames: { Makefile: { icon: "file-terminal", color: "success" } },
  icons: {
    "file-code": "<svg><path/></svg>",
    "file-text": "<svg></svg>",
    "file-terminal": "<svg></svg>",
    bad: "not markup",
  },
};

describe("file icon resource pack", () => {
  test("normalizeIconPack tolerates missing fields and filters invalid icons", () => {
    const empty = normalizeIconPack({});
    expect(empty.default).toEqual({ icon: "file", color: "faint" });
    expect(empty.groups).toEqual([]);
    expect(empty.filenames).toEqual({});
    expect(empty.icons).toEqual({});
    expect(empty.folders).toEqual({ open: "folder-open", closed: "folder" });
    expect(resolveFileIcon(empty, "main.rs")).toEqual({ icon: "file", color: "faint" });
    expect(resolveFileIcon(null, "main.rs")).toEqual({ icon: "file", color: "faint" });
  });

  test("resolveFileIcon matches exact filenames, extensions case-insensitively, then default", () => {
    const pack = normalizeIconPack(RAW);
    expect(Object.keys(pack.icons)).toEqual(["file-code", "file-text", "file-terminal"]);
    expect(resolveFileIcon(pack, "Makefile")).toEqual({ icon: "file-terminal", color: "success" });
    expect(resolveFileIcon(pack, "MAKEFILE")).toEqual({ icon: "file-terminal", color: "success" });
    expect(resolveFileIcon(pack, "src/main.RS")).toEqual({ icon: "file-code", color: "accent" });
    expect(resolveFileIcon(pack, "README.md")).toEqual({ icon: "file-text", color: "muted" });
    expect(resolveFileIcon(pack, "LICENSE")).toEqual({ icon: "file", color: "faint" });
  });

  test("iconColorClass maps manifest tokens to text classes with a faint fallback", () => {
    expect(iconColorClass("accent")).toBe("text-accent");
    expect(iconColorClass("warning")).toBe("text-warning");
    expect(iconColorClass("muted")).toBe("text-muted-foreground");
    expect(iconColorClass("success")).toBe("text-success");
    expect(iconColorClass("unknown")).toBe("text-faint");
    expect(iconColorClass(undefined)).toBe("text-faint");
  });
});
