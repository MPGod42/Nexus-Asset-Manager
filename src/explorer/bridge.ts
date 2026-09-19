type ExplorerWebView = {
  postMessage?: (message: unknown) => void;
  addEventListener?: (type: 'message', listener: (event: { data: unknown }) => void) => void;
  removeEventListener?: (type: 'message', listener: (event: { data: unknown }) => void) => void;
};

export function explorerWebView(): ExplorerWebView | undefined {
  return (window as unknown as { chrome?: { webview?: ExplorerWebView } }).chrome?.webview;
}

export function postExplorerMessage(type: 'nexus-preview' | 'nexus-3d', command: string, value?: unknown): void {
  const webview = explorerWebView();
  if (!webview?.postMessage) return;
  const message = value === undefined ? { type, command } : { type, command, value };
  try {
    webview.postMessage(message);
  } catch {
    webview.postMessage(JSON.stringify(message));
  }
}

export function parseExplorerMessage(data: unknown): { type?: string; command?: string; value?: unknown; payload?: Record<string, unknown> } | null {
  let message = data;
  if (typeof message === 'string') {
    try {
      message = JSON.parse(message);
    } catch {
      return null;
    }
  }
  if (!message || typeof message !== 'object') return null;
  return message as { type?: string; command?: string; value?: unknown; payload?: Record<string, unknown> };
}
