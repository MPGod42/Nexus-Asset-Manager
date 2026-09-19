import { IAssetPlugin } from './types';
import { Model3DPreview } from './model3DPlugin';
import { ImagePreview } from './imagePlugin';
import { DocumentPreview } from './documentPlugin';
import { AudioPreview } from './audioPlugin';
import { VideoPreview } from './videoPlugin';
import { FontPreview } from './fontPlugin';
import { DefaultPreview } from './defaultPlugin';

const model3DPlugin: IAssetPlugin = {
  id: 'model-3d-plugin',
  name: '3D Geometry & Model Handler',
  category: '3d',
  extensions: ['glb', 'gltf', 'obj', 'fbx', 'stl', 'ply', '3mf', 'dae', 'blend', 'usd', 'usdz', 'max', 'c4d', 'mb', 'ma'],
  description: 'Interactive Vulkan 3D model viewer with PBR shading, wireframe inspection, lighting, and stats',
  canHandle: (ext: string) => ['glb', 'gltf', 'obj', 'fbx', 'stl', 'ply', '3mf', 'dae', 'blend', 'usd', 'usdz', 'max', 'c4d', 'mb', 'ma'].includes(ext.toLowerCase()),
  PreviewComponent: Model3DPreview
};

const imagePlugin: IAssetPlugin = {
  id: 'image-plugin',
  name: 'High-Resolution Image & Texture Handler',
  category: 'image',
  extensions: ['png', 'apng', 'jpg', 'jpeg', 'jpe', 'jfif', 'pjpeg', 'pjp', 'webp', 'gif', 'svg', 'bmp', 'dib', 'ico', 'avif', 'tiff', 'tif', 'tga', 'hdr', 'exr', 'psd', 'heic', 'heif'],
  description: 'Deep zoom image inspector with pixel magnification, color channels, aspect ratios, and EXIF tools',
  canHandle: (ext: string) => ['png', 'apng', 'jpg', 'jpeg', 'jpe', 'jfif', 'pjpeg', 'pjp', 'webp', 'gif', 'svg', 'bmp', 'dib', 'ico', 'avif', 'tiff', 'tif', 'tga', 'hdr', 'exr', 'psd', 'heic', 'heif'].includes(ext.toLowerCase()),
  PreviewComponent: ImagePreview
};

const documentPlugin: IAssetPlugin = {
  id: 'document-plugin',
  name: 'Document & Source Code Handler',
  category: 'document',
  extensions: ['pdf', 'txt', 'md', 'json', 'yaml', 'yml', 'xml', 'csv', 'tsv', 'js', 'ts', 'tsx', 'jsx', 'py', 'c', 'cpp', 'h', 'hpp', 'cs', 'rs', 'go', 'html', 'css', 'scss', 'glsl', 'hlsl', 'shader', 'env', 'ini', 'toml', 'log', 'sql', 'bat', 'sh', 'ps1'],
  description: 'Document and code reader with syntax viewing, automatic XML & charset detection, copy utilities, and PDF support',
  canHandle: (ext: string) => ['pdf', 'txt', 'md', 'json', 'yaml', 'yml', 'xml', 'csv', 'tsv', 'js', 'ts', 'tsx', 'jsx', 'py', 'c', 'cpp', 'h', 'hpp', 'cs', 'rs', 'go', 'html', 'css', 'scss', 'glsl', 'hlsl', 'shader', 'env', 'ini', 'toml', 'log', 'sql', 'bat', 'sh', 'ps1'].includes(ext.toLowerCase()),
  PreviewComponent: DocumentPreview
};

const audioPlugin: IAssetPlugin = {
  id: 'audio-plugin',
  name: 'Audio & Sound FX Handler',
  category: 'audio',
  extensions: ['mp3', 'wav', 'wave', 'ogg', 'oga', 'opus', 'flac', 'aac', 'm4a', 'aiff', 'aif', 'wma'],
  description: 'Audio track player with linear, logarithmic, dB scale, and STFT spectrogram visualizers',
  canHandle: (ext: string) => ['mp3', 'wav', 'wave', 'ogg', 'oga', 'opus', 'flac', 'aac', 'm4a', 'aiff', 'aif', 'wma'].includes(ext.toLowerCase()),
  PreviewComponent: AudioPreview
};

const videoPlugin: IAssetPlugin = {
  id: 'video-plugin',
  name: 'Video & Animation Handler',
  category: 'video',
  extensions: ['mp4', 'webm', 'mov', 'mkv', 'avi', 'wmv', 'm4v', 'flv', 'ogv'],
  description: 'Native hardware-accelerated video player and inspector',
  canHandle: (ext: string) => ['mp4', 'webm', 'mov', 'mkv', 'avi', 'wmv', 'm4v', 'flv', 'ogv'].includes(ext.toLowerCase()),
  PreviewComponent: VideoPreview
};

const fontPlugin: IAssetPlugin = {
  id: 'font-plugin',
  name: 'Typography & Font Handler',
  category: 'font',
  extensions: ['ttf', 'otf', 'woff', 'woff2'],
  description: 'Interactive typography tester, glyph inspection, and waterfall previewer',
  canHandle: (ext: string) => ['ttf', 'otf', 'woff', 'woff2'].includes(ext.toLowerCase()),
  PreviewComponent: FontPreview
};

const defaultPlugin: IAssetPlugin = {
  id: 'default-plugin',
  name: 'Generic File Handler',
  category: 'other',
  extensions: [],
  description: 'Default preview handler for generic or unknown file formats',
  canHandle: () => true,
  PreviewComponent: DefaultPreview
};

class AssetPluginRegistry {
  private plugins: Map<string, IAssetPlugin> = new Map();
  private extensionMap: Map<string, IAssetPlugin> = new Map();

  constructor() {
    // Register default built-in format plugins
    this.register(model3DPlugin);
    this.register(imagePlugin);
    this.register(documentPlugin);
    this.register(audioPlugin);
    this.register(videoPlugin);
    this.register(fontPlugin);
  }

  public register(plugin: IAssetPlugin): void {
    this.plugins.set(plugin.id, plugin);
    for (const ext of plugin.extensions) {
      const normalized = ext.toLowerCase().replace(/^\./, '');
      this.extensionMap.set(normalized, plugin);
    }
  }

  public getPluginForExtension(extension: string): IAssetPlugin {
    const cleanExt = extension.toLowerCase().replace(/^\./, '');
    const plugin = this.extensionMap.get(cleanExt);
    if (plugin) {
      return plugin;
    }
    // Dynamic match fallback
    for (const p of this.plugins.values()) {
      if (p.canHandle(cleanExt)) {
        return p;
      }
    }
    return defaultPlugin;
  }

  public getAllPlugins(): IAssetPlugin[] {
    return Array.from(this.plugins.values());
  }

  public getSupportedExtensions(): string[] {
    return Array.from(this.extensionMap.keys());
  }
}

export const pluginRegistry = new AssetPluginRegistry();
