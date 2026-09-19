export type NameFormatStyle = 'camelCase' | 'PascalCase' | 'snake_case' | 'kebab-case' | 'Title Case';

export interface NameFormatOption {
  id: NameFormatStyle;
  label: string;
  example: string;
  description: string;
}

export const NAME_FORMAT_OPTIONS: NameFormatOption[] = [
  {
    id: 'camelCase',
    label: 'camelCase',
    example: 'cyberHoverDrone.glb',
    description: 'First word lowercase, subsequent words capitalized'
  },
  {
    id: 'PascalCase',
    label: 'PascalCase',
    example: 'CyberHoverDrone.glb',
    description: 'Every word capitalized without separators'
  },
  {
    id: 'snake_case',
    label: 'snake_case',
    example: 'cyber_hover_drone.glb',
    description: 'All words lowercase separated by underscores'
  },
  {
    id: 'kebab-case',
    label: 'kebab-case',
    example: 'cyber-hover-drone.glb',
    description: 'All words lowercase separated by hyphens'
  },
  {
    id: 'Title Case',
    label: 'Title Case',
    example: 'Cyber Hover Drone.glb',
    description: 'Every word capitalized separated by spaces'
  }
];

/**
 * Split any string into words regardless of its current casing or delimiters
 */
export function extractWords(input: string): string[] {
  if (!input) return [];

  // Remove file extension if present at end of string
  const clean = input.replace(/\.[a-zA-Z0-9]{2,8}$/, '');

  // Replace punctuation / underscores / dashes / symbols with spaces
  // and handle camelCase transitions (e.g. cyberDrone -> cyber Drone)
  const expanded = clean
    .replace(/([a-z\d])([A-Z])/g, '$1 $2')
    .replace(/([A-Z]+)([A-Z][a-z\d]+)/g, '$1 $2')
    .replace(/[^a-zA-Z0-9]+/g, ' ')
    .trim();

  return expanded
    .split(/\s+/)
    .filter((w) => w.length > 0)
    .map((w) => w.toLowerCase());
}

// Common filler words and phrases to discard from vision descriptions
const FILLER_STOP_WORDS = new Set([
  '3d', '3_d', 'model', 'models', 'mesh', 'meshes', 'object', 'objects',
  'rendering', 'render', 'rendered', 'screenshot', 'screenshots', 'view', 'views',
  'photo', 'photograph', 'picture', 'image', 'images', 'showing', 'shows',
  'with', 'for', 'and', 'of', 'a', 'an', 'the', 'in', 'on', 'at', 'by', 'to', 'from',
  'background', 'white', 'black', 'grey', 'gray', 'dark', 'light', 'bright',
  'isolated', 'transparent', 'item', 'asset', 'file', 'close', 'up', 'closeup',
  'featuring', 'containing', 'holding', 'placed', 'sitting', 'set', 'consisting',
  'illustration', 'graphic', 'design', 'style', 'stylized', 'detailed', 'high', 'quality'
]);

/**
 * Extract clean, concise asset keywords (1 to 3 words max) from raw AI vision descriptions.
 * Strips conversational fluff like "3D model of a...", prepositional clauses ("with compartments for..."), and filler words.
 */
export function extractCleanAssetWords(input: string, maxWords: number = 3): string[] {
  if (!input) return [];

  let text = input.trim();

  // 1. Remove common conversational vision prefixes
  text = text.replace(/^(a\s+|an\s+|the\s+)?(3d\s+|three\s+dimensional\s+)?(model|rendering|render|mesh|photo|picture|image|screenshot|illustration)\s+(of\s+(a\s+|an\s+|the\s+)?)?/i, '');
  text = text.replace(/^(a\s+|an\s+|the\s+)?(close[- ]?up\s+(view\s+)?of\s+(a\s+|an\s+|the\s+)?)?/i, '');
  text = text.replace(/^(a\s+|an\s+|the\s+)/i, '');

  // 2. Cut off long descriptive clauses starting with prepositions or descriptive connectors
  // e.g. "food tray with compartments for food and drinks" -> "food tray"
  // e.g. "vintage camera placed on a wooden table" -> "vintage camera"
  const clauseSplitRegex = /\b(with|featuring|containing|for|holding|placed on|sitting on|isolated on|against a|on a|in a|made of)\b/i;
  const clauseMatch = text.search(clauseSplitRegex);
  if (clauseMatch > 0) {
    const preClause = text.slice(0, clauseMatch).trim();
    if (preClause.length > 2) {
      text = preClause;
    }
  }

  // 3. Extract words and filter out filler stop words
  const rawWords = extractWords(text);
  const meaningfulWords = rawWords.filter(
    (w) => !FILLER_STOP_WORDS.has(w.toLowerCase()) && w.length > 1
  );

  // If all words were filtered, fallback to non-numeric raw words
  const finalWords = meaningfulWords.length > 0
    ? meaningfulWords
    : rawWords.filter((w) => isNaN(Number(w)));

  // 4. Return at most maxWords (default 3, e.g. ["food", "tray"])
  return finalWords.slice(0, maxWords);
}

/**
 * Capitalize first letter of a word
 */
function capitalize(word: string): string {
  if (!word) return '';
  return word.charAt(0).toUpperCase() + word.slice(1).toLowerCase();
}

/**
 * Format a word list into the target casing style
 */
export function formatWords(words: string[], style: NameFormatStyle = 'camelCase'): string {
  if (!words || words.length === 0) return 'untitled_asset';

  switch (style) {
    case 'camelCase': {
      return words
        .map((w, idx) => (idx === 0 ? w.toLowerCase() : capitalize(w)))
        .join('');
    }
    case 'PascalCase': {
      return words.map((w) => capitalize(w)).join('');
    }
    case 'snake_case': {
      return words.map((w) => w.toLowerCase()).join('_');
    }
    case 'kebab-case': {
      return words.map((w) => w.toLowerCase()).join('-');
    }
    case 'Title Case': {
      return words.map((w) => capitalize(w)).join(' ');
    }
    default:
      return words.join('_');
  }
}

/**
 * Format a full file name according to a casing style, strictly preserving the original extension.
 */
export function formatFileName(
  rawNameOrWords: string | string[],
  style: NameFormatStyle = 'camelCase',
  originalExtension = ''
): string {
  const words = Array.isArray(rawNameOrWords) ? rawNameOrWords : extractWords(rawNameOrWords);
  const formattedBase = formatWords(words, style);

  // Normalize extension
  let cleanExt = originalExtension.trim();
  if (cleanExt && !cleanExt.startsWith('.')) {
    cleanExt = '.' + cleanExt;
  }

  // If original extension was empty, try extracting from input if it was string
  if (!cleanExt && typeof rawNameOrWords === 'string') {
    const dotIdx = rawNameOrWords.lastIndexOf('.');
    if (dotIdx > 0 && dotIdx < rawNameOrWords.length - 1) {
      cleanExt = rawNameOrWords.slice(dotIdx);
    }
  }

  return `${formattedBase}${cleanExt}`;
}
