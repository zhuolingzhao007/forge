import { signal } from "nsh";
import { t } from "../i18n";
import { api } from "../api";
import type { ProjectContext } from "./core";
import type { PublicState } from "./publicState";
import type { FabricSnapshot, LayerDiffResponse, WorkspaceLayer } from "../types";

export async function listSnapshots(projectId: string | undefined, limit: number): Promise<FabricSnapshot[]> {
  const res = await api("/fabric/snapshots", { project_id: projectId, limit });
  return res.snapshots || [];
}

export function createFabric(core: ProjectContext) {
  const snapshots = signal<FabricSnapshot[]>([]);
  const layers = signal<WorkspaceLayer[]>([]);
  const selectedLayerId = signal<string | null>(null);
  const layerDiff = signal<LayerDiffResponse | null>(null);
  const fabricBusy = signal(false);
  let listSeq = 0;
  let diffSeq = 0;

  const clearSelection = () => {
    diffSeq++;
    layerDiff.set(null);
    selectedLayerId.set(null);
  };

  const resetFabric = () => {
    listSeq++;
    clearSelection();
    snapshots.set([]);
    layers.set([]);
  };

  const loadFabric = async () => {
    const seq = ++listSeq;
    const projectId = core.project()?.id;
    try {
      const [items, layerRes] = await Promise.all([
        listSnapshots(projectId, 100),
        api("/fabric/layers", { limit: 100 }),
      ]);
      if (seq !== listSeq || core.project()?.id !== projectId) return;
      snapshots.set(items);
      layers.set(layerRes.layers || []);
      const selected = selectedLayerId();
      if (selected && !layers().some((layer) => layer.id === selected)) clearSelection();
    } catch (err) {
      if (seq === listSeq) core.setNotice(t("error.loadFabricFailed") + String(err));
    }
  };

  const captureSnapshot = async () => {
    const projectId = core.project()?.id;
    if (!projectId || fabricBusy()) return;
    fabricBusy.set(true);
    try {
      const { snapshot } = await api("/fabric/capture", { project_id: projectId });
      if (core.project()?.id !== projectId) return;
      const skipped = (snapshot.metadata?.skipped_large?.length || 0)
        + (snapshot.metadata?.skipped_unreadable?.length || 0) + (snapshot.metadata?.skipped_non_utf8 || 0);
      core.setNotice(t("project.snapshotCaptured") + snapshot.id.slice(0, 8) + (skipped ? t("verify.skippedFiles", { n: skipped }) : ""));
      await loadFabric();
    } catch (err) {
      if (core.project()?.id === projectId) core.setNotice(t("error.snapshotFailed") + String(err));
    } finally {
      fabricBusy.set(false);
    }
  };

  const selectLayer = async (layerId: string) => {
    const seq = ++diffSeq;
    layerDiff.set(null);
    selectedLayerId.set(layerId);
    try {
      const res = await api("/fabric/layer/diff", { layer_id: layerId });
      if (seq !== diffSeq) return;
      layerDiff.set(res);
    } catch (err) {
      if (seq === diffSeq) core.setNotice(t("error.loadLayerDiffFailed") + String(err));
    }
  };

  const forkLayer = async (snapshotId: string) => {
    if (fabricBusy()) return;
    const selection = diffSeq;
    fabricBusy.set(true);
    try {
      const res = await api("/fabric/layer/fork", { snapshot_id: snapshotId, owner: "ui" });
      if (res.layer && res.layer.id) {
        await loadFabric();
        if (selection === diffSeq) await selectLayer(res.layer.id);
        core.setNotice(t("git.workspaceLayerCreated") + String(res.layer.id).slice(0, 8));
      }
    } catch (err) {
      core.setNotice(t("error.createLayerFailed") + String(err));
    } finally {
      fabricBusy.set(false);
    }
  };

  const writeLayerFile = async (layerId: string, path: string, content: string) => {
    if (fabricBusy()) return;
    fabricBusy.set(true);
    try {
      await api("/fabric/layer/write", { layer_id: layerId, path, content });
      await loadFabric();
      if (selectedLayerId() === layerId) await selectLayer(layerId);
      core.setNotice(t("lab.layerFileWrittenPrefix") + path);
    } catch (err) {
      core.setNotice(t("error.writeLayerFileFailed") + String(err));
    } finally {
      fabricBusy.set(false);
    }
  };

  const materializeLayer = async (layerId: string) => {
    if (fabricBusy()) return;
    fabricBusy.set(true);
    try {
      const res = await api("/fabric/materialize", { layer_id: layerId });
      const root = res.materialized ? res.materialized.root : "";
      core.setNotice(t("common.materializedToPrefix") + root);
      await loadFabric();
    } catch (err) {
      core.setNotice(t("error.materializeFailed") + String(err));
    } finally {
      fabricBusy.set(false);
    }
  };

  return {
    snapshots, layers, selectedLayerId, layerDiff, fabricBusy,
    resetFabric, loadFabric, captureSnapshot, forkLayer, selectLayer, writeLayerFile, materializeLayer,
  };
}

export type FabricState = PublicState<Omit<ReturnType<typeof createFabric>, "resetFabric">>;
