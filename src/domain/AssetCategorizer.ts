import { AssetCategory } from '../types/asset';

/**
 * Pure business logic for categorizing assets by file type
 */
export class AssetCategorizer {
  private static readonly EXTENSION_MAP: Record<string, AssetCategory> = {
    // 3D Models
    gltf: '3d',
    glb: '3d',
    obj: '3d',
    fbx: '3d',
    stl: '3d',
    '3mf': '3d',
    usdz: '3d',
    dae: '3d',
    ply: '3d',
    blend: '3d',
    iges: '3d',
    step: '3d',
    stp: '3d',

    // Images
    jpg: 'image',
    jpeg: 'image',
    png: 'image',
    webp: 'image',
    svg: 'image',
    gif: 'image',
    bmp: 'image',
    tiff: 'image',
    tif: 'image',
    ico: 'image',
    exif: 'image',
    heic: 'image',
    heif: 'image',
    psd: 'image',
    ai: 'image',

    // Audio
    mp3: 'audio',
    wav: 'audio',
    flac: 'audio',
    ogg: 'audio',
    m4a: 'audio',
    aac: 'audio',
    wma: 'audio',
    aiff: 'audio',
    ape: 'audio',
    alac: 'audio',

    // Video
    mp4: 'video',
    webm: 'video',
    mkv: 'video',
    avi: 'video',
    mov: 'video',
    flv: 'video',
    wmv: 'video',
    '3gp': 'video',
    m4v: 'video',
    mts: 'video',
    m2ts: 'video',
    mxf: 'video',
    ogv: 'video',

    // Documents
    pdf: 'document',
    doc: 'document',
    docx: 'document',
    docm: 'document',
    txt: 'document',
    rtf: 'document',
    odt: 'document',
    pages: 'document',
    xls: 'document',
    xlsx: 'document',
    ppt: 'document',
    pptx: 'document',
    odp: 'document',

    // Fonts
    ttf: 'font',
    otf: 'font',
    woff: 'font',
    woff2: 'font',
    eot: 'font',
    fon: 'font',
    pfm: 'font',

    // Archives
    zip: 'archive',
    rar: 'archive',
    '7z': 'archive',
    tar: 'archive',
    gz: 'archive',
    bz2: 'archive',
    xz: 'archive',
    iso: 'archive',

    // Code
    js: 'code',
    jsx: 'code',
    ts: 'code',
    tsx: 'code',
    py: 'code',
    java: 'code',
    cpp: 'code',
    c: 'code',
    h: 'code',
    hpp: 'code',
    cs: 'code',
    php: 'code',
    rb: 'code',
    go: 'code',
    rs: 'code',
    swift: 'code',
    kt: 'code',
    scala: 'code',
    clj: 'code',
    html: 'code',
    css: 'code',
    scss: 'code',
    sass: 'code',
    less: 'code',
    json: 'code',
    xml: 'code',
    yaml: 'code',
    yml: 'code',
    toml: 'code',
    sql: 'code',
    sh: 'code',
    bash: 'code',
    zsh: 'code',
    fish: 'code',
    ps1: 'code',
    bat: 'code',
    cmd: 'code',
    vb: 'code'
  };

  /**
   * Determine asset category from filename
   */
  static categorize(filename: string): AssetCategory {
    const ext = this.getExtension(filename);
    return this.EXTENSION_MAP[ext] || 'other';
  }

  /**
   * Get file extension (lowercase, without dot)
   */
  private static getExtension(filename: string): string {
    const parts = filename.split('.');
    if (parts.length < 2) return '';
    return parts[parts.length - 1].toLowerCase();
  }

  /**
   * Check if a file is in a specific category
   */
  static isCategory(filename: string, category: AssetCategory): boolean {
    return this.categorize(filename) === category;
  }

  /**
   * Get all extensions for a category
   */
  static getExtensionsForCategory(category: AssetCategory): string[] {
    return Object.entries(this.EXTENSION_MAP)
      .filter(([_, cat]) => cat === category)
      .map(([ext]) => ext)
      .sort();
  }
}
