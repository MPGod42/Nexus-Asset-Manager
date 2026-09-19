/** Split-pane floors. The center grid must never collapse below MIN_CENTER_WIDTH. */
export const MIN_SIDEBAR_WIDTH = 180;
export const MIN_INSPECTOR_WIDTH = 280;
export const MIN_CENTER_WIDTH = 280;
export const PANE_RESIZER_WIDTH = 4;
export const PANE_RESIZER_COUNT = 2;

export function clamp(n: number, min: number, max: number): number {
  return Math.max(min, Math.min(n, max));
}

export function paneChromeWidth(): number {
  return PANE_RESIZER_WIDTH * PANE_RESIZER_COUNT;
}

/**
 * Fit sidebar + inspector into the window while leaving at least MIN_CENTER_WIDTH
 * for the asset grid. Inspector shrinks first (it is usually the largest pane);
 * sidebar follows if still over budget. Preferred widths are restored when the
 * window grows again — this function does not mutate stored preferences.
 */
export function fitPaneWidths(
  windowWidth: number,
  sidebarWidth: number,
  inspectorWidth: number
): { sidebarWidth: number; inspectorWidth: number } {
  const chrome = paneChromeWidth();
  const minAll = MIN_SIDEBAR_WIDTH + MIN_INSPECTOR_WIDTH + MIN_CENTER_WIDTH + chrome;
  if (windowWidth < minAll) {
    return { sidebarWidth: MIN_SIDEBAR_WIDTH, inspectorWidth: MIN_INSPECTOR_WIDTH };
  }

  const maxSides = windowWidth - chrome - MIN_CENTER_WIDTH;
  let sidebar = clamp(sidebarWidth, MIN_SIDEBAR_WIDTH, maxSides - MIN_INSPECTOR_WIDTH);
  let inspector = clamp(inspectorWidth, MIN_INSPECTOR_WIDTH, maxSides - sidebar);
  const overflow = sidebar + inspector - maxSides;
  if (overflow > 0) {
    const shrinkInspector = Math.min(overflow, inspector - MIN_INSPECTOR_WIDTH);
    inspector -= shrinkInspector;
    const remaining = overflow - shrinkInspector;
    if (remaining > 0) {
      sidebar = Math.max(MIN_SIDEBAR_WIDTH, sidebar - remaining);
    }
  }
  return { sidebarWidth: sidebar, inspectorWidth: inspector };
}

export function maxSidebarWidth(windowWidth: number, inspectorWidth: number): number {
  const fitMax =
    windowWidth - inspectorWidth - paneChromeWidth() - MIN_CENTER_WIDTH;
  return Math.max(MIN_SIDEBAR_WIDTH, Math.min(Math.floor(windowWidth * 0.45), fitMax));
}

export function maxInspectorWidth(windowWidth: number, sidebarWidth: number): number {
  return Math.max(
    MIN_INSPECTOR_WIDTH,
    windowWidth - sidebarWidth - paneChromeWidth() - MIN_CENTER_WIDTH
  );
}
