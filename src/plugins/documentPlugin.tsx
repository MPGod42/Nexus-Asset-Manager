import React, { useState, useEffect, useRef, useCallback, useMemo } from 'react';
import { getAssetAPI } from '../lib/assetApi';
import { useVirtualizer } from '@tanstack/react-virtual';
import { Asset, AssetMetadata } from '../types/asset';
import { toAssetUrl } from '../utils/assetUrl';
import { postExplorerMessage } from '../explorer/bridge';
import { 
  Copy, 
  Check, 
  ExternalLink, 
  FolderOpen, 
  AlignLeft, 
  AlertCircle,
  FileText
} from 'lucide-react';

interface DocPreviewProps {
  asset: Asset;
  onUpdateMetadata?: (updates: Partial<AssetMetadata>) => void;
}

interface DecodedDocument {
  text: string;
  encoding: string;
}

/**
 * Detects file encoding from initial bytes for streaming text files.
 * Handles UTF-8 (with BOM), UTF-16 LE/BE (with/without BOM), XML Prologue, etc.
 */
function detectEncodingFromBytes(bytes: Uint8Array): string {
  if (bytes.length === 0) return 'utf-8';

  // 1. Check Byte Order Marks (BOM)
  // UTF-8 BOM: EF BB BF
  if (bytes.length >= 3 && bytes[0] === 0xEF && bytes[1] === 0xBB && bytes[2] === 0xBF) {
    return 'utf-8';
  }

  // UTF-32 LE BOM: FF FE 00 00
  if (bytes.length >= 4 && bytes[0] === 0xFF && bytes[1] === 0xFE && bytes[2] === 0x00 && bytes[3] === 0x00) {
    return 'utf-32le';
  }

  // UTF-16 LE BOM: FF FE
  if (bytes.length >= 2 && bytes[0] === 0xFF && bytes[1] === 0xFE) {
    return 'utf-16le';
  }

  // UTF-16 BE BOM: FE FF
  if (bytes.length >= 2 && bytes[0] === 0xFE && bytes[1] === 0xFF) {
    return 'utf-16be';
  }

  // 2. Heuristic for UTF-16 without BOM (common in Windows XML & registry exports)
  if (bytes.length >= 4) {
    if (bytes[1] === 0x00 && bytes[3] === 0x00) {
      return 'utf-16le';
    } else if (bytes[0] === 0x00 && bytes[2] === 0x00) {
      return 'utf-16be';
    }
  }

  // 3. Inspect XML Prologue declaration: <?xml ... encoding="..."?>
  const headerSample = String.fromCharCode(...Array.from(bytes.subarray(0, Math.min(300, bytes.length))));
  const xmlEncMatch = headerSample.match(/<\?xml[^>]+encoding=["']([^"']+)["']/i);
  if (xmlEncMatch && xmlEncMatch[1]) {
    return xmlEncMatch[1].trim().toLowerCase();
  }

  return 'utf-8';
}

/**
 * Backward-compatible helper to decode full document buffers.
 */
function decodeDocumentBuffer(buffer: ArrayBuffer, forcedEncoding?: string): DecodedDocument {
  const bytes = new Uint8Array(buffer);
  if (bytes.length === 0) {
    return { text: '', encoding: 'UTF-8' };
  }

  if (forcedEncoding && forcedEncoding !== 'auto') {
    try {
      const decoder = new TextDecoder(forcedEncoding);
      return { text: decoder.decode(buffer), encoding: forcedEncoding.toUpperCase() };
    } catch (e) {
      // Fallback
    }
  }

  const detected = detectEncodingFromBytes(bytes);
  try {
    const decoder = new TextDecoder(detected, { fatal: true });
    return { text: decoder.decode(buffer), encoding: detected.toUpperCase() };
  } catch (e) {
    try {
      const winDecoder = new TextDecoder('windows-1252');
      return { text: winDecoder.decode(buffer), encoding: 'Windows-1252' };
    } catch (err) {
      const fallbackDecoder = new TextDecoder('utf-8');
      return { text: fallbackDecoder.decode(buffer), encoding: 'UTF-8' };
    }
  }
}

function formatBytes(bytes: number): string {
  if (bytes === 0) return '0 B';
  const k = 1024;
  const sizes = ['B', 'KB', 'MB', 'GB'];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return parseFloat((bytes / Math.pow(k, i)).toFixed(1)) + ' ' + sizes[i];
}

const MAX_PREVIEW_BYTES = 10 * 1024 * 1024;
const MAX_PREVIEW_LINES = 150_000;

export const DocumentPreview: React.FC<DocPreviewProps> = ({ asset, onUpdateMetadata }) => {
  const [lines, setLines] = useState<string[]>([]);
  const [detectedEncoding, setDetectedEncoding] = useState<string>('UTF-8');
  const [selectedEncoding, setSelectedEncoding] = useState<string>('auto');
  const [isStreaming, setIsStreaming] = useState<boolean>(false);
  const [isTruncated, setIsTruncated] = useState<boolean>(false);
  const [bytesLoaded, setBytesLoaded] = useState<number>(0);
  const [copied, setCopied] = useState(false);
  const [wrapLines, setWrapLines] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const abortControllerRef = useRef<AbortController | null>(null);
  const rafIdRef = useRef<number | null>(null);

  const ext = asset.extension.toLowerCase().replace('.', '');
  const isPdf = ext === 'pdf';

  const baseFileUrl = toAssetUrl(asset.path);

  const fileUrl = `${baseFileUrl}${baseFileUrl.includes('?') ? '&' : '?'}stream=1`;

  // TanStack Virtualizer for high-performance non-blocking rendering of 100k+ lines
  const virtualizer = useVirtualizer({
    count: lines.length,
    getScrollElement: () => scrollContainerRef.current,
    estimateSize: () => 20,
    overscan: 25,
  });

  // Dynamic line number gutter width based on line count
  const gutterWidth = useMemo(() => {
    return Math.max(34, String(lines.length).length * 8 + 14);
  }, [lines.length]);

  // Re-measure dynamic heights when wrap mode changes or line count changes
  useEffect(() => {
    virtualizer.measure();
  }, [wrapLines, virtualizer]);

  // Non-blocking dynamic streaming reader
  useEffect(() => {
    if (isPdf) return;

    if (abortControllerRef.current) {
      abortControllerRef.current.abort();
    }

    const controller = new AbortController();
    abortControllerRef.current = controller;

    setError(null);
    setLines([]);
    setBytesLoaded(0);
    setIsTruncated(false);
    setIsStreaming(true);

    const streamDocument = async () => {
      try {
        const response = await fetch(fileUrl, {
          signal: controller.signal,
          headers: { Range: `bytes=0-${MAX_PREVIEW_BYTES - 1}` }
        });
        if (!response.ok && response.status !== 206) {
          throw new Error(`Failed to load file (${response.status} ${response.statusText})`);
        }

        let hitLimit = false;
        const contentRange = response.headers.get('content-range');
        if (contentRange) {
          const totalMatch = contentRange.match(/\/(\d+)$/);
          if (totalMatch && Number(totalMatch[1]) > MAX_PREVIEW_BYTES) {
            hitLimit = true;
          }
        }

        if (!response.body) {
          const buffer = await response.arrayBuffer();
          if (controller.signal.aborted) return;
          const sliced = buffer.byteLength > MAX_PREVIEW_BYTES ? buffer.slice(0, MAX_PREVIEW_BYTES) : buffer;
          if (buffer.byteLength > MAX_PREVIEW_BYTES) hitLimit = true;
          const decoded = decodeDocumentBuffer(sliced, selectedEncoding === 'auto' ? undefined : selectedEncoding);
          let parsedLines = decoded.text.split(/\r\n|\r|\n/);
          if (parsedLines.length > MAX_PREVIEW_LINES) {
            parsedLines = parsedLines.slice(0, MAX_PREVIEW_LINES);
            hitLimit = true;
          }
          setLines(parsedLines);
          setDetectedEncoding(decoded.encoding);
          setBytesLoaded(sliced.byteLength);
          setIsTruncated(hitLimit);
          setIsStreaming(false);
          return;
        }

        const reader = response.body.getReader();
        let decoder: TextDecoder | null = null;
        let pendingText = '';
        let totalBytes = 0;
        const accumulatedLines: string[] = [];
        let firstChunk = true;
        let lastPaintTime = performance.now();
        let paintedInitial = false;

        while (true) {
          const { done, value } = await reader.read();
          if (controller.signal.aborted) return;
          if (done) break;
          if (!value || value.length === 0) continue;

          let chunk = value;
          if (totalBytes + chunk.length > MAX_PREVIEW_BYTES) {
            const remaining = Math.max(0, MAX_PREVIEW_BYTES - totalBytes);
            chunk = chunk.subarray(0, remaining);
            hitLimit = true;
          }
          totalBytes += chunk.length;

          if (firstChunk) {
            firstChunk = false;
            let encToUse = 'utf-8';
            if (selectedEncoding !== 'auto') {
              encToUse = selectedEncoding;
              setDetectedEncoding(selectedEncoding.toUpperCase());
            } else {
              encToUse = detectEncodingFromBytes(chunk);
              setDetectedEncoding(encToUse.toUpperCase());
            }
            try {
              decoder = new TextDecoder(encToUse, { fatal: false });
            } catch (e) {
              decoder = new TextDecoder('utf-8', { fatal: false });
            }
          }

          if (!decoder) {
            decoder = new TextDecoder('utf-8', { fatal: false });
          }

          const chunkText = decoder.decode(chunk, { stream: true });
          const combined = pendingText + chunkText;
          const parts = combined.split(/\r\n|\r|\n/);
          pendingText = parts.pop() || '';

          for (let i = 0; i < parts.length; i++) {
            accumulatedLines.push(parts[i]);
            if (accumulatedLines.length >= MAX_PREVIEW_LINES) {
              hitLimit = true;
              break;
            }
          }

          if (hitLimit) {
            reader.cancel().catch(() => {});
            break;
          }

          if (!paintedInitial && accumulatedLines.length > 0) {
            paintedInitial = true;
            setLines([...accumulatedLines]);
            setBytesLoaded(totalBytes);
            await new Promise((resolve) => setTimeout(resolve, 0));
          } else {
            const now = performance.now();
            if (now - lastPaintTime > 80) {
              setLines([...accumulatedLines]);
              setBytesLoaded(totalBytes);
              lastPaintTime = now;
              await new Promise((resolve) => setTimeout(resolve, 0));
            }
          }
        }

        // Flush remainder
        if (!hitLimit) {
          if (decoder) {
            const finalFlush = decoder.decode();
            const remainder = pendingText + finalFlush;
            if (remainder.length > 0 || accumulatedLines.length === 0) {
              accumulatedLines.push(remainder);
            }
          } else if (accumulatedLines.length === 0) {
            accumulatedLines.push('');
          }
        }

        if (!controller.signal.aborted) {
          setLines([...accumulatedLines]);
          setBytesLoaded(totalBytes);
          setIsTruncated(hitLimit);
          setIsStreaming(false);

          if (onUpdateMetadata) {
            const snippet = accumulatedLines.slice(0, 10).join('\n').slice(0, 200);
            let wordCount = 0;
            const sampleCount = Math.min(accumulatedLines.length, 500);
            for (let i = 0; i < sampleCount; i++) {
              wordCount += accumulatedLines[i].trim().split(/\s+/).filter(Boolean).length;
            }
            const estimatedWordCount = sampleCount < accumulatedLines.length
              ? Math.round((wordCount / sampleCount) * accumulatedLines.length)
              : wordCount;

            onUpdateMetadata({
              document: {
                lineCount: accumulatedLines.length,
                wordCount: estimatedWordCount,
                snippet
              }
            });
          }
        }
      } catch (err: any) {
        if (controller.signal.aborted || err.name === 'AbortError') return;
        console.error('Error streaming document preview:', err);
        const msg = err.message || 'Unable to read text document';
        postExplorerMessage('nexus-preview', 'error', { message: `document load: ${msg}`, url: fileUrl, path: asset.path });
        setError(msg);
        setIsStreaming(false);
      }
    };

    streamDocument();

    return () => {
      controller.abort();
    };
  }, [fileUrl, selectedEncoding, isPdf]);

  const handleCopy = useCallback(() => {
    if (lines.length === 0) return;
    const fullText = lines.join('\n');
    navigator.clipboard.writeText(fullText);
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  }, [lines]);

  const handleOpenExternal = () => {
    const api = getAssetAPI();
    if (api?.openExternal) {
      api.openExternal(asset.path);
    }
  };

  const handleOpenInExplorer = () => {
    const api = getAssetAPI();
    if (api?.openInExplorer) {
      api.openInExplorer(asset.path);
    }
  };

  if (isPdf) {
    return (
      <div className="preview-pdf-container">
        <div className="preview-pdf-toolbar">
          <div className="flex items-center gap-2">
            <span className="doc-type-badge">PDF</span>
            <span className="text-xs font-semibold text-slate-300 truncate max-w-[200px]" title={asset.name}>
              {asset.name}
            </span>
          </div>
          <div className="flex items-center gap-1">
            <button className="sidebar-action-btn" onClick={handleOpenExternal} title="Open in System PDF Viewer">
              <ExternalLink size={13} />
              <span>Open Reader</span>
            </button>
            <button className="sidebar-action-btn" onClick={handleOpenInExplorer} title="Show in Folder">
              <FolderOpen size={13} />
            </button>
          </div>
        </div>
        <iframe
          src={fileUrl}
          className="preview-pdf-iframe"
          title={asset.name}
        />
      </div>
    );
  }

  return (
    <div className="preview-doc-container">
      {/* Doc Toolbar */}
      <div className="preview-doc-toolbar">
        <div className="toolbar-group">
          <span className="doc-type-badge">{ext.toUpperCase()}</span>
          {!error && (
            <div className="doc-stats">
              <span>
                {lines.length.toLocaleString()} lines
                {bytesLoaded > 0 && ` • ${formatBytes(bytesLoaded)}`}
              </span>
              {isStreaming && (
                <span className="streaming-pill" title="Streaming text asynchronously">
                  <span className="pulse-dot" />
                  <span>Streaming...</span>
                </span>
              )}
              {!isStreaming && isTruncated && (
                <span className="streaming-pill" title="Large file preview capped for performance. Open in Editor to view the entire file.">
                  <span>Preview capped ({formatBytes(bytesLoaded)})</span>
                </span>
              )}
            </div>
          )}
        </div>

        <div className="toolbar-group">
          {/* Detected Encoding Badge / Selector */}
          {!error && (
            <select
              className="toolbar-select text-[11px]"
              value={selectedEncoding}
              onChange={(e) => setSelectedEncoding(e.target.value)}
              title={`Detected encoding: ${detectedEncoding}. Click to switch.`}
            >
              <option value="auto">Auto ({detectedEncoding})</option>
              <option value="utf-8">UTF-8</option>
              <option value="utf-16le">UTF-16 LE</option>
              <option value="utf-16be">UTF-16 BE</option>
              <option value="windows-1252">Windows-1252 (ANSI)</option>
              <option value="iso-8859-1">ISO-8859-1 (Latin-1)</option>
              <option value="shift-jis">Shift-JIS</option>
              <option value="gbk">GBK (Chinese)</option>
            </select>
          )}

          <button 
            className={`toolbar-icon-btn ${wrapLines ? 'active' : ''}`}
            onClick={() => setWrapLines(!wrapLines)}
            title="Toggle Word Wrap"
          >
            <AlignLeft size={14} />
          </button>
          <button 
            className="toolbar-btn"
            onClick={handleCopy}
            title="Copy all file content"
            disabled={lines.length === 0 || !!error}
          >
            {copied ? <Check size={13} className="text-green-400" /> : <Copy size={13} />}
            <span>{copied ? 'Copied' : 'Copy'}</span>
          </button>
        </div>
      </div>

      {/* Doc Content / Non-blocking Virtualized Code Lines */}
      <div className="preview-doc-content-wrap" ref={scrollContainerRef}>
        {error && (
          <div className="preview-error-overlay">
            <AlertCircle size={28} className="text-red-400" />
            <p>{error}</p>
            <div className="flex gap-2 mt-2">
              <button className="header-primary-action-btn" onClick={handleOpenExternal}>
                <ExternalLink size={13} />
                <span>Open in Editor</span>
              </button>
              <button className="sidebar-action-btn" onClick={handleOpenInExplorer}>
                <FolderOpen size={13} />
                <span>Show in Explorer</span>
              </button>
            </div>
          </div>
        )}

        {!error && lines.length === 0 && !isStreaming && (
          <div className="preview-doc-empty">
            <FileText size={28} className="opacity-30" />
            <span>Empty document</span>
          </div>
        )}

        {!error && lines.length > 0 && (
          <div
            className="preview-code-block"
            style={{
              height: `${virtualizer.getTotalSize()}px`,
              position: 'relative',
            }}
          >
            {virtualizer.getVirtualItems().map((virtualRow) => {
              const line = lines[virtualRow.index];
              return (
                <div
                  key={virtualRow.index}
                  ref={wrapLines ? virtualizer.measureElement : undefined}
                  data-index={virtualRow.index}
                  className="code-line"
                  style={{
                    position: 'absolute',
                    top: 0,
                    left: 0,
                    width: '100%',
                    transform: `translateY(${virtualRow.start}px)`,
                  }}
                >
                  <span className="line-num" style={{ width: `${gutterWidth}px` }}>
                    {virtualRow.index + 1}
                  </span>
                  <span
                    className="line-text"
                    style={{
                      whiteSpace: wrapLines ? 'pre-wrap' : 'pre',
                      wordBreak: wrapLines ? 'break-all' : 'normal',
                    }}
                  >
                    {line || ' '}
                  </span>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
};
