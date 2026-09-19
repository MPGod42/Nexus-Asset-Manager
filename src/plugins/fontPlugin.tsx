import React, { useState, useEffect } from 'react';
import { Asset } from '../types/asset';
import { toAssetUrl } from '../utils/assetUrl';
import { Type, Sliders } from 'lucide-react';

export const FontPreview: React.FC<{ asset: Asset }> = ({ asset }) => {
  const [sampleText, setSampleText] = useState('Sphinx of black quartz, judge my vow. 0123456789');
  const [fontSize, setFontSize] = useState(36);
  const [fontLoaded, setFontLoaded] = useState(false);

  const fontName = `CustomFont_${asset.id.replace(/[^a-zA-Z0-9]/g, '')}`;
  const fileUrl = toAssetUrl(asset.path);

  useEffect(() => {
    try {
      const fontFace = new FontFace(fontName, `url("${fileUrl}")`);
      fontFace.load().then((loaded) => {
        (document.fonts as any).add(loaded);
        setFontLoaded(true);
      });
    } catch (e) {
      console.warn('Font loading fallback:', e);
    }
  }, [asset.id, fileUrl]);

  return (
    <div className="preview-font-container">
      <div className="preview-font-toolbar">
        <input
          type="text"
          value={sampleText}
          onChange={(e) => setSampleText(e.target.value)}
          placeholder="Type sample sentence..."
          className="font-sample-input"
        />
        <div className="font-size-slider-wrap">
          <span className="text-xs text-slate-400">{fontSize}px</span>
          <input
            type="range"
            min={12}
            max={96}
            value={fontSize}
            onChange={(e) => setFontSize(parseInt(e.target.value))}
            className="font-slider"
          />
        </div>
      </div>

      <div className="preview-font-waterfall">
        <div className="waterfall-row" style={{ fontFamily: fontName, fontSize: `${fontSize}px` }}>
          {sampleText}
        </div>
        <div className="waterfall-row" style={{ fontFamily: fontName, fontSize: `${Math.round(fontSize * 0.75)}px` }}>
          {sampleText}
        </div>
        <div className="waterfall-row" style={{ fontFamily: fontName, fontSize: `${Math.round(fontSize * 0.5)}px` }}>
          {sampleText}
        </div>

        <div className="font-alphabet-grid" style={{ fontFamily: fontName }}>
          {'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!@#$%^&*()_+-=[]{}|;:,.<>?'.split('').map((char, i) => (
            <div key={i} className="glyph-card">
              <span className="glyph-char">{char}</span>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
};
