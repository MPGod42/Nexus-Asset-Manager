import { useLayoutEffect } from 'react';

/**
 * The Vulkan 3D preview is a native Win32 child HWND (sibling of WebView2).
 * CSS z-index cannot cover it, so any full-window HTML overlay (settings,
 * confirm dialogs) must hide the native surface for as long as it is open.
 */

const ALWAYS_OCCLUDERS = '.modal-overlay, .confirm-submodal-overlay';
const INTERSECT_OCCLUDERS = '.asset-context-menu';

type Listener = () => void;

const listeners = new Set<Listener>();
let holdCount = 0;

function emit() {
  for (const listener of listeners) listener();
}

function rectsOverlap(a: DOMRect, b: DOMRect): boolean {
  return a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;
}

export function queryHwndOccluded(target: Element | null): boolean {
  if (holdCount > 0) return true;
  if (typeof document === 'undefined') return false;
  if (document.querySelector(ALWAYS_OCCLUDERS)) return true;
  if (!target) return false;
  const tr = target.getBoundingClientRect();
  if (tr.width < 1 || tr.height < 1) return false;
  for (const el of document.querySelectorAll(INTERSECT_OCCLUDERS)) {
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) continue;
    if (rectsOverlap(tr, r)) return true;
  }
  return false;
}

export function acquireHwndOcclusion(): () => void {
  holdCount += 1;
  emit();
  let released = false;
  return () => {
    if (released) return;
    released = true;
    holdCount = Math.max(0, holdCount - 1);
    emit();
  };
}

export function subscribeHwndOcclusion(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function watchHwndOcclusionDom(listener: Listener): () => void {
  if (typeof document === 'undefined' || !document.body) {
    return () => {};
  }
  const mo = new MutationObserver(listener);
  mo.observe(document.body, { childList: true, subtree: true });
  return () => mo.disconnect();
}

/** Hold the native 3D overlay hidden for the lifetime of an open modal. */
export function useOccludeNativeViewport(active: boolean) {
  useLayoutEffect(() => {
    if (!active) return;
    return acquireHwndOcclusion();
  }, [active]);
}
