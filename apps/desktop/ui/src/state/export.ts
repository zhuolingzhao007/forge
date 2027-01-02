import { signal } from "nsh";
import { t } from "../i18n";
import { api } from "../api";
import type { ExportResult } from "../types";
import type { StoreCore } from "./core";

/** Task export dialog state: load Markdown/JSON content, save a copy into the data dir. */
export function createExport(core: Pick<StoreCore, "setNotice">) {
  const exportOpen = signal(false);
  const exportData = signal<ExportResult | null>(null);
  const exportBusy = signal(false);
  let taskId: string | null = null;
  let seq = 0;

  const loadExport = async (id: string, format: "markdown" | "json", save = false): Promise<void> => {
    const my = ++seq;
    exportBusy.set(true);
    try {
      const res = await api("/task/export", { taskId: id, format, save });
      if (my !== seq) return;
      exportData.set(res);
      if (save && res.path) core.setNotice(t("common.exportedTo", { path: res.path }));
    } catch (err) {
      if (my === seq) core.setNotice(t("error.exportFailed") + String(err));
    } finally {
      if (my === seq) exportBusy.set(false);
    }
  };

  const openExport = async (id: string): Promise<void> => {
    taskId = id;
    exportOpen.set(true);
    exportData.set(null);
    await loadExport(id, "markdown");
  };

  const setExportFormat = async (format: "markdown" | "json"): Promise<void> => {
    if (!taskId) return;
    await loadExport(taskId, format);
  };

  const saveExport = async (): Promise<void> => {
    if (!taskId) return;
    const format = exportData()?.format || "markdown";
    await loadExport(taskId, format, true);
  };

  const closeExport = (): void => {
    seq += 1;
    taskId = null;
    exportOpen.set(false);
    exportData.set(null);
    exportBusy.set(false);
  };

  return { exportOpen, exportData, exportBusy, openExport, setExportFormat, saveExport, closeExport };
}

export type ExportState = ReturnType<typeof createExport>;
