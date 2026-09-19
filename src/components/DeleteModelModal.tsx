import React, { useState } from 'react';
import { AlertTriangle, Trash2, HardDrive, RefreshCw, X, Check } from 'lucide-react';
import { useOccludeNativeViewport } from '../utils/hwndOcclusion';

interface DeleteModelModalProps {
  isOpen: boolean;
  modelName: string;
  diskSizeFormatted: string;
  onConfirmDelete: () => Promise<void>;
  onKeepModel: () => void;
  onCancel: () => void;
}

export const DeleteModelModal: React.FC<DeleteModelModalProps> = ({
  isOpen,
  modelName,
  diskSizeFormatted,
  onConfirmDelete,
  onKeepModel,
  onCancel
}) => {
  const [isDeleting, setIsDeleting] = useState(false);
  useOccludeNativeViewport(isOpen);

  if (!isOpen) return null;

  const handleDelete = async () => {
    try {
      setIsDeleting(true);
      await onConfirmDelete();
    } finally {
      setIsDeleting(false);
    }
  };

  return (
    <div className="modal-overlay" onClick={!isDeleting ? onCancel : undefined}>
      <div 
        className="modal-container confirm-modal-container"
        onClick={(e) => e.stopPropagation()}
        style={{ width: '480px' }}
      >
        <div className="modal-header">
          <div className="modal-title-group">
            <div className="confirm-icon-danger">
              <AlertTriangle size={18} className="text-amber-400" />
            </div>
            <div>
              <h3 className="modal-title">Disable Local AI</h3>
              <p className="modal-subtitle">Manage downloaded AI model storage</p>
            </div>
          </div>
          {!isDeleting && (
            <button className="modal-close-btn" onClick={onCancel} title="Cancel">
              <X size={16} />
            </button>
          )}
        </div>

        <div className="modal-body" style={{ padding: '20px' }}>
          <p className="text-slate-300" style={{ marginBottom: '14px', fontSize: '13px', lineHeight: '1.6' }}>
            You are disabling Local AI. Would you like to delete the local <strong>{modelName}</strong> model files to reclaim disk space?
          </p>

          <div 
            style={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              padding: '12px 16px',
              backgroundColor: 'rgba(30, 41, 59, 0.5)',
              border: '1px solid rgba(255, 255, 255, 0.08)',
              borderRadius: '8px',
              marginBottom: '16px'
            }}
          >
            <div className="flex items-center gap-3">
              <HardDrive size={18} className="text-blue-400" />
              <div>
                <div style={{ fontWeight: 600, color: '#f1f5f9' }}>Model Storage Footprint</div>
                <div style={{ fontSize: '12px', color: '#94a3b8' }}>Quantized Vision-Language weights</div>
              </div>
            </div>
            <div 
              style={{
                fontFamily: 'var(--font-mono)',
                fontSize: '14px',
                fontWeight: 700,
                color: '#38bdf8',
                backgroundColor: 'rgba(56, 189, 248, 0.1)',
                padding: '4px 10px',
                borderRadius: '6px',
                border: '1px solid rgba(56, 189, 248, 0.25)'
              }}
            >
              {diskSizeFormatted || '~2.45 GB'}
            </div>
          </div>

          <div style={{ fontSize: '12px', color: '#94a3b8', lineHeight: '1.5' }}>
            • <strong>Keep Model:</strong> Disables the feature without deleting files so you won't need to re-download later.<br />
            • <strong>Delete Model:</strong> Removes all model weights and completely frees up {diskSizeFormatted || 'disk space'}.
          </div>
        </div>

        <div className="modal-footer" style={{ display: 'flex', justifyContent: 'flex-end', gap: '8px', padding: '14px 20px' }}>
          <button
            className="modal-btn-secondary"
            onClick={onCancel}
            disabled={isDeleting}
          >
            Cancel
          </button>
          
          <button
            className="modal-btn-secondary"
            onClick={onKeepModel}
            disabled={isDeleting}
            style={{ borderColor: '#3b82f6', color: '#93c5fd' }}
          >
            <Check size={14} style={{ marginRight: '5px' }} />
            <span>Keep Model on Disk</span>
          </button>

          <button
            className="modal-btn-danger"
            onClick={handleDelete}
            disabled={isDeleting}
          >
            {isDeleting ? (
              <>
                <RefreshCw size={14} className="spin-anim" />
                <span>Deleting Model...</span>
              </>
            ) : (
              <>
                <Trash2 size={14} />
                <span>Delete Model ({diskSizeFormatted || '~2.45 GB'})</span>
              </>
            )}
          </button>
        </div>
      </div>
    </div>
  );
};
