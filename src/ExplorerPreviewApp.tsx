import React, { useEffect, useState } from 'react';
import { explorerWebView, parseExplorerMessage, postExplorerMessage } from './explorer/bridge';
import { loadPreviewPlugin, type ExplorerPreviewPlugin } from './explorer/loadPreviewPlugin';
import { isModelExtension, previewKindForExtension } from './explorer/previewKind';
import type { Asset } from './types/asset';

function sourceFromLocation() {
  const params = new URLSearchParams(window.location.search);
  return {
    path: params.get('path') || '',
    file: params.get('file') || '',
    fileHost: params.get('fileHost') || 'nexus-file.local',
    version: params.get('v') || '',
    warmup: params.get('warmup') === '1'
  };
}

function stopAllDomMedia(): void {
  const mediaEls = document.querySelectorAll('audio, video');
  mediaEls.forEach((el) => {
    const media = el as HTMLMediaElement;
    try {
      media.pause();
      media.removeAttribute('src');
      media.load();
    } catch {
      // ignore teardown errors
    }
  });
}

export const ExplorerPreviewApp: React.FC = () => {
  const [source, setSource] = useState(sourceFromLocation);
  const [plugin, setPlugin] = useState<ExplorerPreviewPlugin | null>(null);

  const path = source.path;
  const name = path.split(/[\\/]/).pop() || source.file || 'Preview';
  const extension = name.includes('.') ? `.${name.split('.').pop() || ''}` : '';
  const kind = previewKindForExtension(extension);
  const isModelPreview = Boolean(path) && isModelExtension(extension);

  useEffect(() => {
    document.documentElement.classList.toggle('explorer-model-document', isModelPreview);
  }, [isModelPreview]);

  useEffect(() => {
    postExplorerMessage('nexus-preview', 'ready', {
      t: performance.now(),
      warmup: source.warmup
    });
    // Only announce page readiness once on initial mount.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const webview = explorerWebView();
    if (!webview?.addEventListener) return;

    const onMessage = (event: { data: unknown }) => {
      const value = parseExplorerMessage(event.data);
      if (!value || value.type !== 'nexus-preview') return;

      if (value.command === 'unload') {
        stopAllDomMedia();
        (window as unknown as { __NEXUS_EXPLORER_PREVIEW__?: { path: string; assetUrl: string } }).__NEXUS_EXPLORER_PREVIEW__ = undefined;
        setPlugin(null);
        setSource({ path: '', file: '', fileHost: 'nexus-file.local', version: '', warmup: false });
        return;
      }

      if (value.command !== 'load') return;
      const payload = (value.payload || value.value || {}) as {
        path?: string;
        file?: string;
        fileHost?: string;
        model?: boolean;
        v?: string;
      };
      if (!payload.path) return;
      stopAllDomMedia();
      const nextPath = payload.path;
      const nextFile = payload.file || nextPath.split(/[\\/]/).pop() || '';
      const nextHost = payload.fileHost || 'nexus-file.local';
      const nextVersion = payload.v || '';
      const versionSuffix = nextVersion ? `?v=${encodeURIComponent(nextVersion)}` : '';
      (window as unknown as { __NEXUS_EXPLORER_PREVIEW__?: { path: string; assetUrl: string } }).__NEXUS_EXPLORER_PREVIEW__ = {
        path: nextPath,
        assetUrl: `https://${nextHost}/${encodeURIComponent(nextFile)}${versionSuffix}`
      };
      setSource({ path: nextPath, file: nextFile, fileHost: nextHost, version: nextVersion, warmup: false });
    };

    webview.addEventListener('message', onMessage);
    return () => webview.removeEventListener?.('message', onMessage);
  }, []);

  useEffect(() => {
    let cancelled = false;
    if (!path) {
      setPlugin(null);
      if (source.warmup) {
        postExplorerMessage('nexus-preview', 'ui', { category: 'warmup', t: performance.now() });
      }
      return;
    }
    loadPreviewPlugin(extension).then((next) => {
      if (cancelled) return;
      setPlugin(next);
    });
    return () => {
      cancelled = true;
    };
  }, [extension, path, source.warmup]);

  useEffect(() => {
    if (!plugin || !path) return;
    postExplorerMessage('nexus-preview', 'ui', {
      category: plugin.kind,
      extension,
      t: performance.now()
    });
  }, [plugin, extension, path]);

  const asset: Asset = {
    id: path ? `explorer:${path}` : 'explorer-preview',
    name,
    path,
    dirPath: path.replace(/[\\/][^\\/]*$/, ''),
    extension,
    size: 0,
    createdAt: 0,
    modifiedAt: 0,
    category: kind === 'code' ? 'document' : kind,
    thumbnailStatus: 'none',
    tags: [],
    rating: 0,
    favorite: false
  };

  const Preview = plugin?.PreviewComponent;

  return (
    <main className={`explorer-preview-root ${isModelPreview ? 'explorer-model-preview-root' : ''}`}>
      {Preview && path ? <Preview key={`${path}::${source.version}`} asset={asset} /> : null}
    </main>
  );
};
