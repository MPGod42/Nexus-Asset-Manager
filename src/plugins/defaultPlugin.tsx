import React from 'react';
import { Asset } from '../types/asset';
import { File, FileQuestion, HardDrive, Hash, Clock, Layers } from 'lucide-react';

export const DefaultPreview: React.FC<{ asset: Asset }> = ({ asset }) => {
  const formatSize = (bytes: number) => {
    if (bytes === 0) return '0 B';
    const k = 1024;
    const sizes = ['B', 'KB', 'MB', 'GB', 'TB'];
    const i = Math.floor(Math.log(bytes) / Math.log(k));
    return parseFloat((bytes / Math.pow(k, i)).toFixed(2)) + ' ' + sizes[i];
  };

  return (
    <div className="preview-default-container">
      <div className="preview-default-hero">
        <div className="preview-default-icon-wrap">
          <FileQuestion className="preview-default-icon" size={48} />
        </div>
        <h3 className="preview-default-title">{asset.name}</h3>
        <span className="preview-default-badge">{asset.extension.toUpperCase().replace('.', '')} File</span>
      </div>

      <div className="preview-info-grid">
        <div className="preview-info-card">
          <HardDrive size={16} className="info-icon" />
          <div className="info-text">
            <span className="info-label">File Size</span>
            <span className="info-value">{formatSize(asset.size)}</span>
          </div>
        </div>
        <div className="preview-info-card">
          <Clock size={16} className="info-icon" />
          <div className="info-text">
            <span className="info-label">Modified</span>
            <span className="info-value">{new Date(asset.modifiedAt).toLocaleDateString()}</span>
          </div>
        </div>
        <div className="preview-info-card">
          <Hash size={16} className="info-icon" />
          <div className="info-text">
            <span className="info-label">Path</span>
            <span className="info-value path-value" title={asset.path}>{asset.path}</span>
          </div>
        </div>
        <div className="preview-info-card">
          <Layers size={16} className="info-icon" />
          <div className="info-text">
            <span className="info-label">Category</span>
            <span className="info-value capitalize">{asset.category}</span>
          </div>
        </div>
      </div>
    </div>
  );
};
