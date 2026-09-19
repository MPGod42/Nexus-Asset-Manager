import React from 'react';
import ReactDOM from 'react-dom/client';
import { ExplorerPreviewApp } from './ExplorerPreviewApp';
import './styles/index.css';

const params = new URLSearchParams(window.location.search);
const path = params.get('path') || '';
const file = params.get('file') || path.split(/[\\/]/).pop() || '';
const fileHost = params.get('fileHost') || 'nexus-file.local';

(window as unknown as { __NEXUS_EXPLORER_PREVIEW__?: { path: string; assetUrl: string } }).__NEXUS_EXPLORER_PREVIEW__ = {
  path,
  assetUrl: `https://${fileHost}/${encodeURIComponent(file)}`
};

if (params.get('model') === '1') {
  document.documentElement.classList.add('explorer-model-document');
}

ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
  <ExplorerPreviewApp />
);
