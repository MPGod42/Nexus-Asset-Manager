import { useState, useEffect, useCallback } from 'react';
import { ViewMode } from '../types/asset';
import { IStorageAdapter } from '../lib/types';

export interface UIState {
  viewMode: ViewMode;
  cardSize: number;
  sidebarWidth: number;
  inspectorWidth: number;
  isResizingSidebar: boolean;
  isResizingInspector: boolean;
}

interface UIStateActions {
  setViewMode: (mode: ViewMode) => void;
  setCardSize: (size: number) => void;
  setSidebarWidth: (width: number) => void;
  setInspectorWidth: (width: number) => void;
  setIsResizingSidebar: (resizing: boolean) => void;
  setIsResizingInspector: (resizing: boolean) => void;
}

const DEFAULT_UI_STATE: UIState = {
  viewMode: 'grid',
  cardSize: 190,
  sidebarWidth: 250,
  inspectorWidth: 380,
  isResizingSidebar: false,
  isResizingInspector: false
};

/**
 * Hook for managing UI layout state
 * Persists to storage
 */
export function useUIState(storage?: IStorageAdapter): UIState & UIStateActions {
  const [state, setState] = useState<UIState>(() => {
    if (storage) {
      const saved = storage.get<Partial<UIState>>('ui_state');
      if (saved) {
        // isResizingSidebar/isResizingInspector are transient drag-interaction state,
        // not a setting — never trust a persisted value for them (a previous session
        // quit/crashed mid-drag would otherwise reload with phantom resize listeners
        // stuck active until the next click).
        return { ...DEFAULT_UI_STATE, ...saved, isResizingSidebar: false, isResizingInspector: false };
      }
    }
    return DEFAULT_UI_STATE;
  });

  // Persist state changes (excluding the transient resize-drag flags — see above).
  // Skip writes while a splitter is dragged; localStorage on every mousemove
  // makes the inspector (and the 3D overlay tracking it) lag the cursor.
  useEffect(() => {
    if (!storage || state.isResizingSidebar || state.isResizingInspector) return;
    const { isResizingSidebar: _sb, isResizingInspector: _ins, ...persisted } = state;
    storage.set('ui_state', persisted);
  }, [state, storage]);

  const setViewMode = useCallback((mode: ViewMode) => {
    setState(prev => ({ ...prev, viewMode: mode }));
  }, []);

  const setCardSize = useCallback((size: number) => {
    setState(prev => ({ ...prev, cardSize: size }));
  }, []);

  const setSidebarWidth = useCallback((width: number) => {
    setState(prev => ({ ...prev, sidebarWidth: width }));
  }, []);

  const setInspectorWidth = useCallback((width: number) => {
    setState(prev => ({ ...prev, inspectorWidth: width }));
  }, []);

  const setIsResizingSidebar = useCallback((resizing: boolean) => {
    setState(prev => ({ ...prev, isResizingSidebar: resizing }));
  }, []);

  const setIsResizingInspector = useCallback((resizing: boolean) => {
    setState(prev => ({ ...prev, isResizingInspector: resizing }));
  }, []);

  return {
    ...state,
    setViewMode,
    setCardSize,
    setSidebarWidth,
    setInspectorWidth,
    setIsResizingSidebar,
    setIsResizingInspector
  };
}
