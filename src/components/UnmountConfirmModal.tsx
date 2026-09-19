import React from 'react';
import { AlertTriangle, Folder, X, Trash2 } from 'lucide-react';
import { LibraryFolder } from '../types/asset';
import { useOccludeNativeViewport } from '../utils/hwndOcclusion';

interface UnmountConfirmModalProps {
  folder: LibraryFolder | null;
  isOpen: boolean;
  onClose: () => void;
  onConfirm: () => void;
}

export const UnmountConfirmModal: React.FC<UnmountConfirmModalProps> = ({
  folder,
  isOpen,
  onClose,
  onConfirm
}) => {
  useOccludeNativeViewport(isOpen && Boolean(folder));
  if (!isOpen || !folder) return null;

  return (
    <div className="modal-overlay" onClick={onClose}>
      <div 
        className="modal-container confirm-modal-container"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="confirm-modal-header">
          <div className="confirm-icon-danger">
            <AlertTriangle size={20} className="text-amber-400" />
          </div>
          <div>
            <h3 className="confirm-title">Unmount Folder?</h3>
            <p className="confirm-desc">Remove folder from your active library catalog</p>
          </div>
          <button className="modal-close-btn" onClick={onClose}>
            <X size={15} />
          </button>
        </div>

        <div className="confirm-modal-body">
          <div className="confirm-folder-preview">
            <Folder size={18} className="text-amber-400 flex-shrink-0" />
            <div className="min-w-0">
              <span className="confirm-folder-name">{folder.name}</span>
              <span className="confirm-folder-path truncate">{folder.path}</span>
            </div>
            {folder.assetCount > 0 && (
              <span className="sidebar-count">{folder.assetCount} items</span>
            )}
          </div>

          <p className="confirm-warning-text">
            Unmounting this folder will remove its indexed assets from the library view.
            <br />
            <span className="text-emerald-400 font-medium">Your original files on disk will NOT be deleted or changed.</span>
          </p>
        </div>

        <div className="confirm-modal-footer">
          <button className="modal-btn-secondary" onClick={onClose}>
            Cancel
          </button>
          <button 
            className="modal-btn-danger"
            onClick={() => {
              onConfirm();
              onClose();
            }}
          >
            <Trash2 size={13} />
            <span>Unmount Folder</span>
          </button>
        </div>
      </div>
    </div>
  );
};
