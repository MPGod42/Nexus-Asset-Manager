#!/usr/bin/env node
/**
 * Generates the app's placeholder icon set: a flat, text-free isometric-cube glyph
 * (fitting for a 3D/multi-format asset manager) on a rounded dark backplate, in the
 * app's own accent purple (matches the AI-feature accent used throughout the UI —
 * see src/styles/index.css / the '#8b5cf6' / '#c084fc' accents used elsewhere).
 *
 * No external image libraries are used (none were already a dependency) — this writes
 * raw PNG bytes directly (IHDR/IDAT/IEND via Node's built-in zlib for the deflate
 * stream + a hand-rolled CRC32). Each requested size is rendered directly at that
 * resolution (not downsampled from the 1024 master) with 4x4 supersampling for
 * anti-aliased edges, so small sizes stay crisp rather than blurry.
 *
 * Outputs:
 *   src-tauri/icons/icon.png — 1024x1024 master used by the Tauri bundle.
 *   public/icons/*.png       — runtime copies (index.html favicon), shipped through
 *                              Vite's public/ -> dist/ copy.
 *
 * Run with: node scripts/generate-icons.js
 */
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

// ---- flat color palette (matches the app's existing purple AI/accent tones) ----
const BACKDROP = [15, 17, 26, 255]; // #0f111a-ish, close to the app's window backgroundColor
const TOP_FACE = [196, 181, 253, 255]; // light lavender — #c4b5fd
const LEFT_FACE = [139, 92, 246, 255]; // base accent purple — #8b5cf6
const RIGHT_FACE = [91, 33, 182, 255]; // darker purple — #5b21b6

const SS = 4; // supersample factor per axis (4x4 = 16 samples/pixel)

function lerp(a, b, t) {
  return a + (b - a) * t;
}

function blend(dst, src, alpha) {
  // src over dst, alpha in [0,1]
  return [
    Math.round(lerp(dst[0], src[0], alpha)),
    Math.round(lerp(dst[1], src[1], alpha)),
    Math.round(lerp(dst[2], src[2], alpha)),
    Math.round(lerp(dst[3], src[3], alpha))
  ];
}

// Even-odd / cross-product point-in-convex-quad check.
function inQuad(px, py, quad) {
  let sign = 0;
  for (let i = 0; i < 4; i++) {
    const [x1, y1] = quad[i];
    const [x2, y2] = quad[(i + 1) % 4];
    const cross = (x2 - x1) * (py - y1) - (y2 - y1) * (px - x1);
    const s = cross > 0 ? 1 : cross < 0 ? -1 : 0;
    if (s === 0) continue;
    if (sign === 0) sign = s;
    else if (s !== sign) return false;
  }
  return true;
}

function inRoundedRect(px, py, x0, y0, x1, y1, r) {
  const cx = Math.min(Math.max(px, x0 + r), x1 - r);
  const cy = Math.min(Math.max(py, y0 + r), y1 - r);
  if (px >= x0 + r && px <= x1 - r) return py >= y0 && py <= y1;
  if (py >= y0 + r && py <= y1 - r) return px >= x0 && px <= x1;
  const dx = px - cx;
  const dy = py - cy;
  return dx * dx + dy * dy <= r * r;
}

/** Renders the icon glyph at `size`x`size` and returns an RGBA Buffer (size*size*4). */
function renderIcon(size) {
  const cx = size / 2;
  const cy = size / 2;
  const pad = size * 0.09;
  const radius = size * 0.22;
  const s = size * 0.30; // cube "radius" (center to hexagon vertex)

  // Hexagon vertices around the cube's center point, top-first, clockwise.
  const hex = [0, 1, 2, 3, 4, 5].map((i) => {
    const angle = (Math.PI / 180) * (-90 + i * 60);
    return [cx + s * Math.cos(angle), cy + s * Math.sin(angle) * 1.02];
  });
  const [V0, V1, V2, V3, V4, V5] = hex;
  const topFace = [V5, V0, V1, [cx, cy]];
  const rightFace = [V1, V2, V3, [cx, cy]];
  const leftFace = [[cx, cy], V3, V4, V5];

  const out = Buffer.alloc(size * size * 4);

  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      let r = 0, g = 0, b = 0, a = 0;
      // Supersample this pixel on an SSxSS grid for anti-aliased edges.
      for (let sy = 0; sy < SS; sy++) {
        for (let sx = 0; sx < SS; sx++) {
          const px = x + (sx + 0.5) / SS;
          const py = y + (sy + 0.5) / SS;

          let color = [0, 0, 0, 0]; // transparent
          if (inRoundedRect(px, py, pad, pad, size - pad, size - pad, radius)) {
            color = BACKDROP;
          }
          if (inQuad(px, py, topFace)) color = TOP_FACE;
          else if (inQuad(px, py, leftFace)) color = LEFT_FACE;
          else if (inQuad(px, py, rightFace)) color = RIGHT_FACE;

          r += color[0]; g += color[1]; b += color[2]; a += color[3];
        }
      }
      const n = SS * SS;
      const off = (y * size + x) * 4;
      out[off] = Math.round(r / n);
      out[off + 1] = Math.round(g / n);
      out[off + 2] = Math.round(b / n);
      out[off + 3] = Math.round(a / n);
    }
  }

  return out;
}

// ---- minimal PNG encoder (RGBA, no filtering, deflate via zlib) ----
const CRC_TABLE = (() => {
  const table = new Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(buf) {
  let crc = 0xffffffff;
  for (let i = 0; i < buf.length; i++) crc = (crc >>> 8) ^ CRC_TABLE[(crc ^ buf[i]) & 0xff];
  return (crc ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const typeBuf = Buffer.from(type, 'ascii');
  const body = Buffer.concat([typeBuf, data]);
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(body), 0);
  return Buffer.concat([len, body, crcBuf]);
}

function encodePNG(width, height, rgba) {
  // Raw scanlines, filter byte 0 (None) per row.
  const raw = Buffer.alloc(height * (1 + width * 4));
  for (let y = 0; y < height; y++) {
    const rowOff = y * (1 + width * 4);
    raw[rowOff] = 0;
    rgba.copy(raw, rowOff + 1, y * width * 4, (y + 1) * width * 4);
  }
  const idat = zlib.deflateSync(raw, { level: 9 });

  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // color type: RGBA
  ihdr[10] = 0; // compression
  ihdr[11] = 0; // filter
  ihdr[12] = 0; // interlace

  const signature = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  return Buffer.concat([
    signature,
    chunk('IHDR', ihdr),
    chunk('IDAT', idat),
    chunk('IEND', Buffer.alloc(0))
  ]);
}

function writeIconPNG(size, outPath) {
  const rgba = renderIcon(size);
  const png = encodePNG(size, size, rgba);
  fs.mkdirSync(path.dirname(outPath), { recursive: true });
  fs.writeFileSync(outPath, png);
  console.log(`Wrote ${outPath} (${size}x${size}, ${(png.length / 1024).toFixed(1)} KB)`);
}

const rootDir = path.resolve(__dirname, '..');

writeIconPNG(1024, path.join(rootDir, 'src-tauri', 'icons', 'icon.png'));

// Runtime copies: index.html favicon. Shipped via Vite's public/ -> dist/ copy.
for (const size of [16, 32, 48, 64, 128, 256, 512]) {
  writeIconPNG(size, path.join(rootDir, 'public', 'icons', `icon-${size}.png`));
}

console.log('Done.');
