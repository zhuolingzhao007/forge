export const MAP_MIN_ZOOM = 0.3;
export const MAP_MAX_ZOOM = 2.5;

export function clampMapZoom(z: number, minimum = MAP_MIN_ZOOM): number {
  if (!Number.isFinite(z)) return 1;
  return Math.min(MAP_MAX_ZOOM, Math.max(minimum, Math.round(z * 1000) / 1000));
}

/** A fitted map can be smaller than the usual manual zoom floor on narrow viewports. */
export function fitMapZoom(contentW: number, viewW: number): number {
  return contentW <= viewW ? 1 : Math.max(1, viewW - 24) / Math.max(1, contentW);
}

export type ViewportTransform = {
  zoom: number;
  /** Screen-pixel pan from content origin (left/top inside viewport = -pan when content overflows). */
  panX: number;
  panY: number;
};

export function clampMapPan(
  panX: number,
  panY: number,
  contentW: number,
  contentH: number,
  viewW: number,
  viewH: number,
  zoom: number,
): { panX: number; panY: number } {
  const mx = Math.max(0, contentW * zoom - viewW);
  const my = Math.max(0, contentH * zoom - viewH);
  return {
    panX: Math.min(Math.max(0, panX), mx),
    panY: Math.min(Math.max(0, panY), my),
  };
}

/** Content top-left position inside the viewport; centers content on axes smaller than the viewport. */
export function mapViewportOrigin(
  contentW: number,
  contentH: number,
  viewW: number,
  viewH: number,
  pan: { zoom: number; panX: number; panY: number },
): { left: number; top: number } {
  const clamped = clampMapPan(pan.panX, pan.panY, contentW, contentH, viewW, viewH, pan.zoom);
  const scaledW = contentW * pan.zoom;
  const scaledH = contentH * pan.zoom;
  return {
    left: scaledW <= viewW ? (viewW - scaledW) / 2 : -clamped.panX,
    top: scaledH <= viewH ? (viewH - scaledH) / 2 : -clamped.panY,
  };
}

/** Change zoom around a viewport-local anchor point so the world point under it stays under the cursor. */
export function zoomMapAround(
  current: ViewportTransform,
  nextZoomRaw: number,
  anchorX: number,
  anchorY: number,
  contentW: number,
  contentH: number,
  viewW: number,
  viewH: number,
): ViewportTransform {
  const zoom = clampMapZoom(nextZoomRaw, Math.min(MAP_MIN_ZOOM, fitMapZoom(contentW, viewW)));
  const prevOrigin = mapViewportOrigin(contentW, contentH, viewW, viewH, { ...current, zoom: current.zoom });
  const worldX = (anchorX - prevOrigin.left) / current.zoom;
  const worldY = (anchorY - prevOrigin.top) / current.zoom;
  const nextLeft = anchorX - worldX * zoom;
  const nextTop = anchorY - worldY * zoom;
  const clamped = clampMapPan(-nextLeft, -nextTop, contentW, contentH, viewW, viewH, zoom);
  return { zoom, panX: clamped.panX, panY: clamped.panY };
}
