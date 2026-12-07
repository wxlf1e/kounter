// Figma Development Plugin Sandbox (zero-build JS)
// Extracts: reference.png (@2x), design-ir.json, raw.html, raw.css,
// and deduplicated SVG/PNG assets with integrated SVG Export engine
// (proper Figma SVG flags, smart PNG@2x fallback for unsupported SVG effects,
//  viewBox-accurate dimensions, unique ID prefixing, and dedicated SVG Export tab).

figma.showUI(__html__, { width: 440, height: 640, themeColors: true });

const ASSET_SVG_PREFIXES = ['ic_', 'ic-', 'icon_', 'icon-', 'illu_', 'illu-', 'logo_', 'logo-'];
const ASSET_IMG_PREFIXES = ['img_', 'img-', 'image_', 'image-', 'bg_', 'bg-', 'avatar_', 'avatar-'];
const VECTOR_ONLY_TYPES = new Set([
  'VECTOR',
  'BOOLEAN_OPERATION',
  'STAR',
  'LINE',
  'ELLIPSE',
  'POLYGON',
]);
const NORMAL_BLEND_MODES = new Set(['PASS_THROUGH', 'NORMAL']);

function sanitizeSlug(name, fallback) {
  const cleaned = String(name || fallback || 'item')
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/đ/g, 'd')
    .replace(/Đ/g, 'D')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
  return cleaned || fallback || 'item';
}

function prefixedAssetBase(rawName, kind) {
  const fallback = kind === 'svg' ? 'icon' : 'image';
  let slug = sanitizeSlug(rawName, fallback);
  if (kind === 'svg') {
    slug = slug.replace(/^(?:ic|icon|img|image)-+/i, '') || 'icon';
    return `ic_${slug}`;
  }
  slug = slug.replace(/^(?:img|image|ic|icon)-+/i, '') || 'image';
  return `img_${slug}`;
}

function classifyExportCategory(rawName, isSvg, width, height) {
  if (!isSvg) return 'image';
  const lower = String(rawName || '').trim().toLowerCase();
  const imgPrefixes = [
    'img_', 'img-', 'image_', 'image-', 'bg_', 'bg-', 'banner_', 'banner-',
    'avatar_', 'avatar-', 'illu_', 'illu-',
  ];
  if (imgPrefixes.some((p) => lower.startsWith(p))) return 'image';
  const iconPrefixes = ['ic_', 'ic-', 'icon_', 'icon-'];
  if (iconPrefixes.some((p) => lower.startsWith(p))) return 'icon';
  const maxDim = Math.max(Number(width || 0), Number(height || 0));
  return maxDim > 64 ? 'image' : 'icon';
}

function uint8ToBase64(bytes) {
  if (typeof figma !== 'undefined' && typeof figma.base64Encode === 'function') {
    try {
      return figma.base64Encode(bytes);
    } catch (_) {
      // Fall back to pure JS encoder below
    }
  }
  const chars = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  const chunks = [];
  const len = bytes.length;
  for (let i = 0; i < len; i += 3) {
    const b0 = bytes[i];
    const b1 = i + 1 < len ? bytes[i + 1] : 0;
    const b2 = i + 2 < len ? bytes[i + 2] : 0;
    chunks.push(
      chars[b0 >> 2] +
        chars[((b0 & 3) << 4) | (b1 >> 4)] +
        (i + 1 < len ? chars[((b1 & 15) << 2) | (b2 >> 6)] : '=') +
        (i + 2 < len ? chars[b2 & 63] : '='),
    );
  }
  return chunks.join('');
}

function sniffImageFormat(bytes) {
  if (bytes && bytes.length >= 12) {
    if (bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
      return { ext: '.jpg', mimeType: 'image/jpeg' };
    }
    if (
      bytes[0] === 0x52 && bytes[1] === 0x49 && bytes[2] === 0x46 && bytes[3] === 0x46 &&
      bytes[8] === 0x57 && bytes[9] === 0x45 && bytes[10] === 0x42 && bytes[11] === 0x50
    ) {
      return { ext: '.webp', mimeType: 'image/webp' };
    }
    if (bytes[0] === 0x47 && bytes[1] === 0x49 && bytes[2] === 0x46) {
      return { ext: '.gif', mimeType: 'image/gif' };
    }
  }
  return { ext: '.png', mimeType: 'image/png' };
}

function safePngScale(w, h, desiredScale) {
  const maxDim = Math.max(Number(w || 0), Number(h || 0), 1);
  const capped = Math.min(desiredScale, 4096 / maxDim);
  return Math.max(0.5, Math.min(desiredScale, Math.floor(capped * 4) / 4));
}

function utf8BytesToString(bytes) {
  let out = '';
  let i = 0;
  const len = bytes.length;
  while (i < len) {
    const c = bytes[i++];
    if (c < 0x80) {
      out += String.fromCharCode(c);
    } else if (c >= 0xc0 && c < 0xe0 && i < len) {
      const c2 = bytes[i++];
      out += String.fromCharCode(((c & 0x1f) << 6) | (c2 & 0x3f));
    } else if (c >= 0xe0 && c < 0xf0 && i + 1 < len) {
      const c2 = bytes[i++];
      const c3 = bytes[i++];
      out += String.fromCharCode(((c & 0x0f) << 12) | ((c2 & 0x3f) << 6) | (c3 & 0x3f));
    } else if (c >= 0xf0 && i + 2 < len) {
      const c2 = bytes[i++];
      const c3 = bytes[i++];
      const c4 = bytes[i++];
      const cp =
        (((c & 0x07) << 18) | ((c2 & 0x3f) << 12) | ((c3 & 0x3f) << 6) | (c4 & 0x3f)) - 0x10000;
      out += String.fromCharCode(0xd800 + (cp >> 10), 0xdc00 + (cp & 0x3ff));
    }
  }
  return out;
}

function stringToUtf8Bytes(str) {
  const bytes = [];
  for (let i = 0; i < str.length; i++) {
    let cp = str.charCodeAt(i);
    if (cp >= 0xd800 && cp <= 0xdbff && i + 1 < str.length) {
      const lo = str.charCodeAt(i + 1);
      if (lo >= 0xdc00 && lo <= 0xdfff) {
        cp = ((cp - 0xd800) << 10) + (lo - 0xdc00) + 0x10000;
        i++;
      }
    }
    if (cp < 0x80) {
      bytes.push(cp);
    } else if (cp < 0x800) {
      bytes.push(0xc0 | (cp >> 6), 0x80 | (cp & 0x3f));
    } else if (cp < 0x10000) {
      bytes.push(0xe0 | (cp >> 12), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
    } else {
      bytes.push(
        0xf0 | (cp >> 18),
        0x80 | ((cp >> 12) & 0x3f),
        0x80 | ((cp >> 6) & 0x3f),
        0x80 | (cp & 0x3f),
      );
    }
  }
  return new Uint8Array(bytes);
}

function fnv1aHex(bytes) {
  let hash = 0x811c9dc5;
  for (let i = 0; i < bytes.length; i++) {
    hash ^= bytes[i];
    hash = Math.imul(hash, 0x01000193);
  }
  return (hash >>> 0).toString(16).padStart(8, '0');
}

function round2(n) {
  return Math.round(n * 100) / 100;
}

function formatNum(n) {
  const r = round2(n);
  if (Math.abs(r - Math.round(r)) < 1e-6) return String(Math.round(r));
  return r.toFixed(2).replace(/0+$/, '').replace(/\.$/, '');
}

// =========================================================================
// SVG Export Engine (mirrors Rust src-tauri/src/svg_export.rs 1-to-1)
// =========================================================================

function parseSvgDimensions(svg) {
  const openMatch = svg.match(/<svg\b[^>]*>/i);
  if (!openMatch) return { width: null, height: null, viewBox: null };
  const tag = openMatch[0];
  const vbMatch = tag.match(/\bviewBox\s*=\s*["']([^"']+)["']/i);
  const viewBox = vbMatch ? vbMatch[1].trim() : null;
  const wMatch = tag.match(/\bwidth\s*=\s*["']\s*([0-9]+(?:\.[0-9]+)?)(?:px)?\s*["']/i);
  const hMatch = tag.match(/\bheight\s*=\s*["']\s*([0-9]+(?:\.[0-9]+)?)(?:px)?\s*["']/i);
  const attrW = wMatch && Number(wMatch[1]) > 0 ? round2(Number(wMatch[1])) : null;
  const attrH = hMatch && Number(hMatch[1]) > 0 ? round2(Number(hMatch[1])) : null;
  if (attrW && attrH) {
    return { width: attrW, height: attrH, viewBox };
  }
  if (viewBox) {
    const nums = viewBox
      .split(/[\s,]+/)
      .filter(Boolean)
      .map(Number)
      .filter((n) => Number.isFinite(n));
    if (nums.length === 4 && nums[2] > 0 && nums[3] > 0) {
      return { width: attrW || round2(nums[2]), height: attrH || round2(nums[3]), viewBox };
    }
  }
  return { width: attrW, height: attrH, viewBox };
}

function isNonPaintColor(val) {
  const c = String(val || '').trim().toLowerCase();
  return !c || c === 'none' || c === 'transparent' || c === 'inherit' || c === 'currentcolor';
}

function normalizeSvgColor(raw) {
  const c = String(raw || '').trim().toLowerCase();
  if (c === '#000' || c === 'black' || c === 'rgb(0,0,0)' || c === 'rgb(0, 0, 0)') return '#000000';
  if (c === '#fff' || c === 'white' || c === 'rgb(255,255,255)' || c === 'rgb(255, 255, 255)') return '#ffffff';
  if (/^#[0-9a-f]{3}$/.test(c)) {
    return `#${c[1]}${c[1]}${c[2]}${c[2]}${c[3]}${c[3]}`;
  }
  return c;
}

function applyCurrentColorSafely(svg) {
  const nonRenderRe = /<(defs|mask|clipPath|filter|pattern|style)\b[^>]*>[\s\S]*?<\/(?:defs|mask|clipPath|filter|pattern|style)>/gi;
  const skipSpans = [];
  let m;
  while ((m = nonRenderRe.exec(svg)) !== null) {
    skipSpans.push([m.index, m.index + m[0].length]);
  }
  const renderSegs = [];
  let cur = 0;
  for (const [s, e] of skipSpans) {
    if (s > cur) renderSegs.push([cur, s]);
    cur = Math.max(cur, e);
  }
  if (cur < svg.length) renderSegs.push([cur, svg.length]);

  const styleBlockRe = /<style\b[^>]*>([\s\S]*?)<\/style>/gi;
  while ((m = styleBlockRe.exec(svg)) !== null) {
    const paintRe = /\b(?:fill|stroke|stop-color|flood-color)\s*:\s*([^;]+)/gi;
    let pm;
    while ((pm = paintRe.exec(m[1])) !== null) {
      if (!isNonPaintColor(pm[1])) return { svg, applied: false };
    }
  }

  const renderOnly = renderSegs.map(([s, e]) => svg.slice(s, e)).join('');
  const colors = new Set();
  const colorRe = /\b(fill|stroke)\s*=\s*["']([^"']+)["']/g;
  while ((m = colorRe.exec(renderOnly)) !== null) {
    const val = m[2].trim();
    if (isNonPaintColor(val)) continue;
    if (val.toLowerCase().startsWith('url(')) return { svg, applied: false };
    colors.add(normalizeSvgColor(val));
  }

  const styleAttrRe = /\bstyle\s*=\s*["']([^"']+)["']/gi;
  while ((m = styleAttrRe.exec(renderOnly)) !== null) {
    const paintRe = /\b(?:fill|stroke|stop-color|flood-color)\s*:\s*([^;]+)/gi;
    let pm;
    while ((pm = paintRe.exec(m[1])) !== null) {
      if (!isNonPaintColor(pm[1])) return { svg, applied: false };
    }
  }

  const openMatch = svg.match(/<svg\b[^>]*>/i);
  const rootFillNone = Boolean(openMatch && /\bfill\s*=\s*["']\s*none\s*["']/i.test(openMatch[0]));
  if (!rootFillNone) {
    const geomRe = /<(path|rect|circle|ellipse|polygon|polyline)\b([^>]*)\/?>/gi;
    while ((m = geomRe.exec(renderOnly)) !== null) {
      if (!/\bfill\s*=/i.test(m[2])) {
        colors.add('#000000');
      }
    }
  }

  if (colors.size !== 1) return { svg, applied: false };
  const target = Array.from(colors)[0];
  let out = '';
  let pos = 0;
  let replacedAny = false;
  for (const [s, e] of renderSegs) {
    if (s > pos) out += svg.slice(pos, s);
    out += svg.slice(s, e).replace(/\b(fill|stroke)\s*=\s*["']([^"']+)["']/g, (full, attr, val) => {
      if (!isNonPaintColor(val) && normalizeSvgColor(val) === target) {
        replacedAny = true;
        return `${attr}="currentColor"`;
      }
      return full;
    });
    pos = e;
  }
  if (pos < svg.length) out += svg.slice(pos);
  return { svg: out, applied: replacedAny };
}

function optimizeSvgString(rawSvg, _seedName, opts) {
  const options = Object.assign(
    {
      preset: 'clean',
      prefixIds: true,
      removeUnusedIds: true,
      ensureViewBox: true,
      cleanRedundant: true,
      currentColor: false,
    },
    opts || {},
  );

  const trimmed = String(rawSvg || '').trim();
  if (!/<svg\b[^>]*>/i.test(trimmed)) {
    return {
      svg: rawSvg,
      width: null,
      height: null,
      viewBox: null,
      prefixedIdCount: 0,
      currentColorApplied: false,
    };
  }

  if (String(options.preset || '').toLowerCase() === 'raw') {
    const dims = parseSvgDimensions(trimmed);
    return {
      svg: trimmed + '\n',
      width: dims.width,
      height: dims.height,
      viewBox: dims.viewBox,
      prefixedIdCount: 0,
      currentColorApplied: false,
    };
  }

  let svg = trimmed.replace(/^\s*<\?xml[^?]*\?>\s*/i, '');
  if (options.cleanRedundant) {
    svg = svg.replace(/<!--[\s\S]*?-->/g, '');
  }

  // Ensure root <svg> has viewBox="0 0 W H"
  if (options.ensureViewBox) {
    svg = svg.replace(/<svg\b[^>]*>/i, (tag) => {
      if (/\bviewBox\s*=/i.test(tag)) return tag;
      const wMatch = tag.match(/\bwidth\s*=\s*["']\s*([0-9]+(?:\.[0-9]+)?)(?:px)?\s*["']/i);
      const hMatch = tag.match(/\bheight\s*=\s*["']\s*([0-9]+(?:\.[0-9]+)?)(?:px)?\s*["']/i);
      if (!wMatch || !hMatch) return tag;
      const w = Number(wMatch[1]);
      const h = Number(hMatch[1]);
      if (!(w > 0 && h > 0)) return tag;
      const vbAttr = ` viewBox="0 0 ${formatNum(w)} ${formatNum(h)}"`;
      return tag.endsWith('/>') ? `${tag.slice(0, -2)}${vbAttr}/>` : `${tag.slice(0, -1)}${vbAttr}>`;
    });
  }

  // Collect referenced IDs in deterministic document appearance order
  const referencedIds = new Set();
  const referencedOrder = [];
  const protectedNoRename = new Set();
  const pushRef = (id) => {
    const clean = String(id || '').trim();
    if (clean && !referencedIds.has(clean)) {
      referencedIds.add(clean);
      referencedOrder.push(clean);
    }
  };
  const urlRe = /url\(\s*['"]?#([^)'"]+)['"]?\s*\)/g;
  let m;
  while ((m = urlRe.exec(svg)) !== null) pushRef(m[1]);
  const hrefRe = /\b(?:xlink:)?href\s*=\s*["']#([^"']+)["']/g;
  while ((m = hrefRe.exec(svg)) !== null) pushRef(m[1]);
  const ariaRe = /\b(?:aria-labelledby|aria-describedby)\s*=\s*["']([^"']+)["']/gi;
  while ((m = ariaRe.exec(svg)) !== null) {
    for (const tok of m[1].split(/\s+/).filter(Boolean)) {
      pushRef(tok);
      protectedNoRename.add(tok);
    }
  }
  const styleBlockRe = /<style\b[^>]*>([\s\S]*?)<\/style>/gi;
  while ((m = styleBlockRe.exec(svg)) !== null) {
    const idSelRe = /#([A-Za-z_][A-Za-z0-9_-]*)/g;
    let im;
    while ((im = idSelRe.exec(m[1])) !== null) {
      pushRef(im[1]);
      protectedNoRename.add(im[1]);
    }
  }

  // Strip unreferenced layer IDs FIRST so layer names never perturb the content hash
  if (options.removeUnusedIds) {
    svg = svg.replace(/\s+\bid\s*=\s*["']([^"']+)["']/g, (full, id) =>
      referencedIds.has(id) ? full : '',
    );
  }

  // Canonicalize all referenced IDs (e.g. Figma's random `clip0_534_15321`) into sequential
  // placeholders BEFORE hashing so identical icons across frames produce identical output & hashes
  let prefixedIdCount = 0;
  const canonicalIdRe = /^s[0-9a-f]{8}_\d+$/;
  const anyPrefixRe = /^s[0-9a-f]{8}_/;
  if (options.prefixIds) {
    const candidates = referencedOrder.filter((id) => !protectedNoRename.has(id));
    const alreadyCanonical = candidates.length > 0 && candidates.every((id) => canonicalIdRe.test(id));
    if (candidates.length > 0 && !alreadyCanonical) {
      const phMap = new Map(candidates.map((id, i) => [id, `__k${i}__`]));
      let canonical = svg.replace(/\s+\bid\s*=\s*["']([^"']+)["']/g, (full, id) =>
        phMap.has(id) ? ` id="${phMap.get(id)}"` : full,
      );
      canonical = canonical.replace(/url\(\s*['"]?#([^)'"]+)['"]?\s*\)/g, (full, id) => {
        const key = id.trim();
        return phMap.has(key) ? `url(#${phMap.get(key)})` : full;
      });
      canonical = canonical.replace(/\b((?:xlink:)?href\s*=\s*["'])#([^"']+)(["'])/g, (full, pre, id, suf) => {
        const key = id.trim();
        return phMap.has(key) ? `${pre}#${phMap.get(key)}${suf}` : full;
      });
      const prefix = `s${fnv1aHex(stringToUtf8Bytes(canonical))}_`;
      for (let i = 0; i < candidates.length; i++) {
        canonical = canonical.split(`__k${i}__`).join(`${prefix}${i}`);
        prefixedIdCount += 1;
      }
      svg = canonical;
    } else if (!options.removeUnusedIds) {
      const prefix = `s${fnv1aHex(stringToUtf8Bytes(svg))}_`;
      svg = svg.replace(/\s+\bid\s*=\s*["']([^"']+)["']/g, (full, id) => {
        if (referencedIds.has(id) || anyPrefixRe.test(id)) return full;
        prefixedIdCount += 1;
        return ` id="${prefix}${id}"`;
      });
    }
  }

  const wantCurrentColor =
    Boolean(options.currentColor) || String(options.preset || '').toLowerCase() === 'currentcolor';
  let currentColorApplied = false;
  if (wantCurrentColor) {
    const cc = applyCurrentColorSafely(svg);
    svg = cc.svg;
    currentColorApplied = cc.applied;
  }

  if (options.cleanRedundant) {
    for (let pass = 0; pass < 3; pass++) {
      const next = svg
        .replace(/<defs\b[^>]*>\s*<\/defs>/gi, '')
        .replace(/<g\b[^>]*>\s*<\/g>/gi, '');
      if (next === svg) break;
      svg = next;
    }
    if (!svg.includes('xlink:href') && !svg.includes('xlink:title')) {
      svg = svg.replace(/\s+xmlns:xlink\s*=\s*["'][^"']+["']/g, '');
    }
    svg = svg.replace(/ >/g, '>').replace(/ \/>/g, '/>');
  }

  const finalSvg = svg.trim() + '\n';
  const dims = parseSvgDimensions(finalSvg);
  return {
    svg: finalSvg,
    width: dims.width,
    height: dims.height,
    viewBox: dims.viewBox,
    prefixedIdCount,
    currentColorApplied,
  };
}

function canonicalSvgDedupHash(svgStr) {
  let s = String(svgStr || '').trim().replace(/<!--[\s\S]*?-->/g, '');
  s = s.replace(/\bs[0-9a-f]{8}_(\d+)\b/g, 'k$1');
  s = s.replace(/#[0-9A-Fa-f]{3,8}\b/g, (hex) => normalizeColor(hex));
  s = s
    .replace(/"white"|'white'/gi, '"#ffffff"')
    .replace(/"black"|'black'/gi, '"#000000"');
  s = s.replace(/-?\d+\.\d+/g, (num) => {
    const r = Math.round(Number(num) * 10) / 10;
    return Object.is(r, -0) || r === 0 ? '0' : String(r);
  });
  return fnv1aHex(stringToUtf8Bytes(s.replace(/\s+/g, ' ').trim()));
}

// =========================================================================
// Smart Figma Node Inspection & Unsupported-SVG Feature Detection
// =========================================================================

function hasVisibleImageFill(node) {
  if (!('fills' in node) || !Array.isArray(node.fills)) return false;
  return node.fills.some((f) => f && f.visible !== false && f.type === 'IMAGE' && f.imageHash);
}

let activeTreeMemos = null;

function createBatchCache() {
  return {
    visMemo: new WeakMap(),
    textMemo: new WeakMap(),
    imgMemo: new WeakMap(),
    vecMemo: new WeakMap(),
    mainCompByNodeId: new Map(),
    componentSetTemplates: new Map(),
    bgAssetByImageHash: new Map(),
    assetBySignature: new Map(),
    destNameCache: new Map(),
  };
}

async function mapWithConcurrency(items, limit, fn) {
  if (!Array.isArray(items) || items.length === 0) return [];
  const cap = Math.max(1, Math.min(limit || 6, items.length));
  const results = new Array(items.length);
  let cursor = 0;
  async function runWorker() {
    while (cursor < items.length) {
      const idx = cursor++;
      results[idx] = await fn(items[idx], idx);
    }
  }
  const workers = [];
  for (let w = 0; w < cap; w++) {
    workers.push(runWorker());
  }
  await Promise.all(workers);
  return results;
}

function hasAnyVisibleEffect(node) {
  return Boolean(
    node &&
      'effects' in node &&
      Array.isArray(node.effects) &&
      node.effects.some((e) => e && e.visible !== false),
  );
}

function hasBoundVars(node) {
  if (!node || !('boundVariables' in node) || !node.boundVariables) return false;
  for (const k in node.boundVariables) {
    if (Object.prototype.hasOwnProperty.call(node.boundVariables, k) && node.boundVariables[k] != null) {
      return true;
    }
  }
  return false;
}

function isPureLayoutContainer(node) {
  if (!node || (node.type !== 'FRAME' && node.type !== 'GROUP')) return false;
  if (hasOwnVisiblePaintOrEffect(node) || hasAnyCornerRadius(node) || hasBoundVars(node)) return false;
  if ('opacity' in node && typeof node.opacity === 'number' && node.opacity < 0.995) return false;
  if ('blendMode' in node && node.blendMode && !NORMAL_BLEND_MODES.has(node.blendMode)) return false;
  if (isRotatedOrFlipped(node)) return false;
  return true;
}

function buildPureLayoutCss(layoutInfo) {
  const out = {};
  if (typeof layoutInfo.width === 'number' && layoutInfo.width > 0) {
    out.width = `${formatNum(layoutInfo.width)}px`;
  }
  if (typeof layoutInfo.height === 'number' && layoutInfo.height > 0) {
    out.height = `${formatNum(layoutInfo.height)}px`;
  }
  if (layoutInfo.layoutMode === 'HORIZONTAL' || layoutInfo.layoutMode === 'VERTICAL') {
    out.display = 'flex';
    if (layoutInfo.layoutMode === 'VERTICAL') out['flex-direction'] = 'column';
    if (layoutInfo.layoutWrap === 'WRAP') out['flex-wrap'] = 'wrap';
    const mainAlign = {
      MIN: 'flex-start',
      CENTER: 'center',
      MAX: 'flex-end',
      SPACE_BETWEEN: 'space-between',
    }[layoutInfo.primaryAxisAlignItems];
    if (mainAlign && mainAlign !== 'flex-start') out['justify-content'] = mainAlign;
    const crossAlign = {
      MIN: 'flex-start',
      CENTER: 'center',
      MAX: 'flex-end',
      BASELINE: 'baseline',
    }[layoutInfo.counterAxisAlignItems];
    if (crossAlign) out['align-items'] = crossAlign;
    const gap = Number(layoutInfo.itemSpacing || 0);
    const crossGap = typeof layoutInfo.counterAxisSpacing === 'number' ? layoutInfo.counterAxisSpacing : gap;
    if (gap > 0 || crossGap > 0) {
      if (layoutInfo.layoutWrap === 'WRAP' && crossGap !== gap) {
        out['row-gap'] = `${formatNum(crossGap)}px`;
        out['column-gap'] = `${formatNum(gap)}px`;
      } else {
        out.gap = `${formatNum(gap)}px`;
      }
    }
    const pt = Number(layoutInfo.paddingTop || 0);
    const pr = Number(layoutInfo.paddingRight || 0);
    const pb = Number(layoutInfo.paddingBottom || 0);
    const pl = Number(layoutInfo.paddingLeft || 0);
    if (pt > 0 || pr > 0 || pb > 0 || pl > 0) {
      out.padding = `${formatNum(pt)}px ${formatNum(pr)}px ${formatNum(pb)}px ${formatNum(pl)}px`;
    }
  }
  return out;
}

function paintFingerprint(list) {
  if (!Array.isArray(list) || list.length === 0) return '';
  const parts = [];
  for (const p of list) {
    if (!p || p.visible === false) continue;
    const op = typeof p.opacity === 'number' ? round2(p.opacity) : 1;
    if (op <= 0) continue;
    if (p.type === 'SOLID') {
      parts.push(`S:${solidPaintToCss(p) || ''}:${op}`);
    } else if (p.type === 'IMAGE') {
      if (!p.imageHash) return null;
      parts.push(`I:${p.imageHash}:${op}`);
    } else {
      parts.push(`G:${p.type || ''}:${op}`);
    }
  }
  return parts.join(',');
}

function computeInstanceAssetSignature(node, kind, mainCompId, svgOpts) {
  if (!node || !mainCompId || hasAnyVisibleEffect(node)) return null;
  const visFills = paintFingerprint(node.fills);
  const visStrokes = paintFingerprint(node.strokes);
  if (visFills === null || visStrokes === null) return null;
  const parts = [
    kind,
    String(mainCompId),
    String(svgOpts.preset || 'clean'),
    svgOpts.currentColor ? 'cc1' : 'cc0',
    `${round2(node.width || 0)}x${round2(node.height || 0)}`,
    `r${round2(node.rotation || 0)}`,
    `o${typeof node.opacity === 'number' ? round2(node.opacity) : 1}`,
    String(node.blendMode || 'NORMAL'),
    visFills,
    visStrokes,
  ];
  let visited = 0;
  let aborted = false;
  function walkSig(cur, depth) {
    if (aborted || !cur) return;
    visited += 1;
    if (visited > 32 || depth > 4) {
      aborted = true;
      return;
    }
    if (cur.visible === false) {
      parts.push(`H:${depth}`);
      return;
    }
    if (cur !== node) {
      if (hasAnyVisibleEffect(cur)) {
        aborted = true;
        return;
      }
      const cf = paintFingerprint(cur.fills);
      const cs = paintFingerprint(cur.strokes);
      if (cf === null || cs === null) {
        aborted = true;
        return;
      }
      const sw = typeof cur.strokeWeight === 'number' ? round2(cur.strokeWeight) : '';
      const cr = typeof cur.cornerRadius === 'number' ? round2(cur.cornerRadius) : '';
      parts.push(`${depth}:${cur.type}:${round2(cur.width || 0)}x${round2(cur.height || 0)}:${cf}:${cs}:${sw}:${cr}`);
    }
    if ('children' in cur && Array.isArray(cur.children)) {
      for (const ch of cur.children) walkSig(ch, depth + 1);
    }
  }
  walkSig(node, 0);
  return aborted ? null : parts.join('|');
}

function hasImageDescendantOrSelf(node) {
  if (!node || node.visible === false) return false;
  if (activeTreeMemos && activeTreeMemos.imgMemo.has(node)) return activeTreeMemos.imgMemo.get(node);
  let res = false;
  if (hasVisibleImageFill(node)) {
    res = true;
  } else if ('children' in node && Array.isArray(node.children)) {
    res = node.children.some((c) => hasImageDescendantOrSelf(c));
  }
  if (activeTreeMemos) activeTreeMemos.imgMemo.set(node, res);
  return res;
}

function hasVectorDescendantOrSelf(node) {
  if (!node || node.visible === false) return false;
  if (activeTreeMemos && activeTreeMemos.vecMemo.has(node)) return activeTreeMemos.vecMemo.get(node);
  let res = false;
  if (VECTOR_ONLY_TYPES.has(node.type)) {
    res = true;
  } else if ('children' in node && Array.isArray(node.children)) {
    res = node.children.some((c) => hasVectorDescendantOrSelf(c));
  }
  if (activeTreeMemos) activeTreeMemos.vecMemo.set(node, res);
  return res;
}

function getFirstImageFillHash(node) {
  if (!('fills' in node) || !Array.isArray(node.fills)) return null;
  const fill = node.fills.find((f) => f && f.visible !== false && f.type === 'IMAGE' && f.imageHash);
  return fill ? fill.imageHash : null;
}

function hasTextDescendant(node) {
  if (!node || node.visible === false) return false;
  if (activeTreeMemos && activeTreeMemos.textMemo.has(node)) return activeTreeMemos.textMemo.get(node);
  let res = false;
  if (node.type === 'TEXT') {
    res = true;
  } else if ('children' in node && Array.isArray(node.children)) {
    res = node.children.some((child) => hasTextDescendant(child));
  }
  if (activeTreeMemos) activeTreeMemos.textMemo.set(node, res);
  return res;
}

function isGenericLayerName(name) {
  return /^(?:frame|group|rectangle|ellipse|vector|component|instance|layer|union|subtract|intersect|exclude)\s*\d*$/i.test(
    String(name || '').trim(),
  );
}

function hasOwnVisiblePaintOrEffect(node) {
  if (!node || node.visible === false) return false;
  if ('opacity' in node && node.opacity === 0) return false;
  if ('fills' in node && Array.isArray(node.fills)) {
    if (node.fills.some((f) => f && f.visible !== false && (f.opacity === undefined || f.opacity > 0))) {
      return true;
    }
  }
  if ('strokes' in node && Array.isArray(node.strokes)) {
    const sw = typeof node.strokeWeight === 'number' ? node.strokeWeight : 1;
    if (sw > 0 && node.strokes.some((s) => s && s.visible !== false && (s.opacity === undefined || s.opacity > 0))) {
      return true;
    }
  }
  if ('effects' in node && Array.isArray(node.effects)) {
    if (node.effects.some((e) => e && e.visible !== false)) {
      return true;
    }
  }
  return false;
}

function hasVisibleContent(node) {
  if (!node || node.visible === false) return false;
  if ('opacity' in node && node.opacity === 0) return false;
  if (activeTreeMemos && activeTreeMemos.visMemo.has(node)) return activeTreeMemos.visMemo.get(node);
  let res = false;
  if (
    VECTOR_ONLY_TYPES.has(node.type) ||
    node.type === 'TEXT' ||
    hasVisibleImageFill(node) ||
    hasOwnVisiblePaintOrEffect(node)
  ) {
    res = true;
  } else if ('children' in node && Array.isArray(node.children)) {
    res = node.children.some((child) => hasVisibleContent(child));
  }
  if (activeTreeMemos) activeTreeMemos.visMemo.set(node, res);
  return res;
}

function getVisibleContentChildren(node) {
  if (!node || !('children' in node) || !Array.isArray(node.children)) return [];
  return node.children.filter((c) => hasVisibleContent(c));
}

function isContainerType(type) {
  return type === 'FRAME' || type === 'GROUP' || type === 'COMPONENT' || type === 'INSTANCE';
}

function getChildMarginsInParent(parent, child) {
  const pbb = parent && parent.absoluteBoundingBox;
  const crb = (child && child.absoluteRenderBounds) || (child && child.absoluteBoundingBox);
  if (pbb && crb && pbb.width > 0 && pbb.height > 0) {
    return {
      left: crb.x - pbb.x,
      top: crb.y - pbb.y,
      right: pbb.x + pbb.width - (crb.x + crb.width),
      bottom: pbb.y + pbb.height - (crb.y + crb.height),
      cw: crb.width,
      ch: crb.height,
    };
  }
  const nw = Number(parent && parent.width ? parent.width : 0);
  const nh = Number(parent && parent.height ? parent.height : 0);
  const cx = Number(child && child.x ? child.x : 0);
  const cy = Number(child && child.y ? child.y : 0);
  const cw = Number(child && child.width ? child.width : 0);
  const ch = Number(child && child.height ? child.height : 0);
  return {
    left: cx,
    top: cy,
    right: nw - (cx + cw),
    bottom: nh - (cy + ch),
    cw,
    ch,
  };
}

function hasAnyCornerRadius(node) {
  if (!node) return false;
  if (typeof node.cornerRadius === 'number' && node.cornerRadius > 0) return true;
  for (const k of ['topLeftRadius', 'topRightRadius', 'bottomLeftRadius', 'bottomRightRadius']) {
    if (typeof node[k] === 'number' && node[k] > 0) return true;
  }
  return false;
}

function isTransformRotatedOrFlipped(t) {
  if (!Array.isArray(t) || t.length < 2 || !Array.isArray(t[0]) || !Array.isArray(t[1])) {
    return false;
  }
  const a = Number(t[0][0]);
  const b = Number(t[0][1]);
  const c = Number(t[1][0]);
  const d = Number(t[1][1]);
  return a < 0 || d < 0 || Math.abs(b) > 0.01 || Math.abs(c) > 0.01;
}

function isRotatedOrFlipped(node) {
  if (!node) return false;
  if (typeof node.rotation === 'number' && Math.abs(node.rotation) > 0.01) {
    return true;
  }
  if (isTransformRotatedOrFlipped(node.relativeTransform)) return true;
  if (isTransformRotatedOrFlipped(node.absoluteTransform)) return true;
  return false;
}

function hasActiveOverflowClip(node, visChildren) {
  if (!node || !node.clipsContent) return false;
  if (hasAnyCornerRadius(node)) return true;
  const pbb = node.absoluteBoundingBox;
  const nw = Number(node.width || 0);
  const nh = Number(node.height || 0);
  for (const child of visChildren || []) {
    if (!child) continue;
    const crb = child.absoluteRenderBounds || child.absoluteBoundingBox;
    if (pbb && crb && pbb.width > 0 && pbb.height > 0) {
      if (
        crb.x < pbb.x - 1 ||
        crb.y < pbb.y - 1 ||
        crb.x + crb.width > pbb.x + pbb.width + 1 ||
        crb.y + crb.height > pbb.y + pbb.height + 1
      ) {
        return true;
      }
    } else if (nw > 0 && nh > 0) {
      const cx = Number(child.x || 0);
      const cy = Number(child.y || 0);
      const cw = Number(child.width || 0);
      const ch = Number(child.height || 0);
      if (cx < -1 || cy < -1 || cx + cw > nw + 1 || cy + ch > nh + 1) {
        return true;
      }
    }
  }
  return false;
}

/**
 * Returns true if unwrapping `node` would lose visual state applied by `node` itself:
 * rotation/flip (e.g. flipped arrow), reduced opacity, non-normal blend mode, or active clipping.
 */
function hasVisualStateBlockingUnwrap(node, visChildren) {
  if (!node) return false;
  if (isRotatedOrFlipped(node)) return true;
  if ('opacity' in node && typeof node.opacity === 'number' && node.opacity < 0.995) return true;
  if ('blendMode' in node && node.blendMode && !NORMAL_BLEND_MODES.has(node.blendMode)) return true;
  if (hasActiveOverflowClip(node, visChildren)) return true;
  return false;
}

/**
 * Returns true if `node` is a transparent layout/padding wrapper around its child(ren)
 * rather than the actual icon box (prevents exporting e.g. an 88x36 header frame
 * around a 24x24 trash icon with 54px empty whitespace on the left).
 */
function shouldUnwrapTransparentContainer(node) {
  if (!node || !isContainerType(node.type)) return false;
  if (node.isMask || hasOwnVisiblePaintOrEffect(node)) return false;

  const vis = getVisibleContentChildren(node);
  if (vis.length === 0) return false;
  if (vis.some((c) => c && c.isMask)) return false;
  if (hasVisualStateBlockingUnwrap(node, vis)) return false;

  // Multi-item auto-layout bar (e.g. [editIcon, trashIcon]) must NOT merge into 1 SVG
  const hasAutoLayout = Boolean('layoutMode' in node && node.layoutMode && node.layoutMode !== 'NONE');
  if (
    hasAutoLayout &&
    vis.length >= 2 &&
    vis.every((c) => c.type === 'FRAME' || c.type === 'COMPONENT' || c.type === 'INSTANCE')
  ) {
    return true;
  }

  if (vis.length === 1) {
    const only = vis[0];
    const nw = Number(node.width || 0);
    const nh = Number(node.height || 0);
    const cw = Number(only.width || 0);
    const ch = Number(only.height || 0);
    const nodeIsBigger = nw > cw + 0.5 || nh > ch + 0.5;

    // Keep standard square optical icon boxes (12..48px) intact BEFORE checking inner FRAME unwrap
    const m = getChildMarginsInParent(node, only);
    const isSquareIconBox =
      !hasAutoLayout &&
      Math.abs(nw - nh) <= 1 &&
      nw >= 12 &&
      nw <= 48 &&
      Math.max(m.cw, m.ch) >= nw * 0.35;
    if (isSquareIconBox) return false;

    // Wrapping a smaller FRAME/COMPONENT/INSTANCE (e.g. 88x36 -> 24x36 -> 24x24 icon)
    if (
      (only.type === 'FRAME' || only.type === 'COMPONENT' || only.type === 'INSTANCE') &&
      nodeIsBigger
    ) {
      return true;
    }

    const horizAsym = Math.abs(m.left - m.right);
    const vertAsym = Math.abs(m.top - m.bottom);
    const hasAutoPadding =
      hasAutoLayout &&
      (Number(node.paddingLeft || 0) +
        Number(node.paddingRight || 0) +
        Number(node.paddingTop || 0) +
        Number(node.paddingBottom || 0) >
        0);

    if (horizAsym > 4 || vertAsym > 4) return true;
    if (hasAutoPadding && nodeIsBigger) return true;
    if (Math.max(nw, nh) > 48 && (m.cw < nw * 0.65 || m.ch < nh * 0.65)) return true;
  }

  return false;
}

function hasPartialBorderStroke(node) {
  if (!('strokes' in node) || !Array.isArray(node.strokes)) return false;
  const hasVisibleStroke = node.strokes.some(
    (s) => s && s.visible !== false && (s.opacity === undefined || s.opacity > 0),
  );
  if (!hasVisibleStroke) return false;
  const sides = [
    node.strokeTopWeight,
    node.strokeRightWeight,
    node.strokeBottomWeight,
    node.strokeLeftWeight,
  ].filter((v) => typeof v === 'number');
  if (sides.length === 4) {
    return sides.some((v) => v === 0) && sides.some((v) => v > 0);
  }
  return false;
}

/**
 * Detects UI layout containers (table cells, columns, icon buttons, auto-layout cards/bars)
 * even when they have background fills or borders, so we drill down to the actual icon/image
 * inside instead of exporting a huge 68x72 table cell or 68x680 column as a single asset.
 */
function isUiLayoutShell(node) {
  if (!node || !isContainerType(node.type)) return false;
  if (node.isMask) return false;
  if (matchesPrefix(node.name, ['illu_', 'illu-', 'logo_', 'logo-'])) return false;

  const vis = getVisibleContentChildren(node);
  if (vis.length === 0) return false;
  if (vis.some((c) => c && c.isMask)) return false;
  if (hasVisualStateBlockingUnwrap(node, vis)) return false;

  // Never shatter a multi-path vector icon/illustration made purely of raw vector primitives
  const hasContainerChild = vis.some((c) => isContainerType(c.type));
  if (!hasContainerChild && vis.length > 1) return false;

  const nw = Number(node.width || 0);
  const nh = Number(node.height || 0);
  const maxDim = Math.max(nw, nh);
  const hasAutoLayout = Boolean('layoutMode' in node && node.layoutMode && node.layoutMode !== 'NONE');

  // 1. Table cell / header / divider container with partial border (e.g. border-bottom only)
  if (hasPartialBorderStroke(node)) return true;

  // 2. Multi-item container of UI sub-frames/instances (table column of cells, action bar, pagination)
  if (
    vis.length >= 2 &&
    vis.every((c) => c.type === 'FRAME' || c.type === 'COMPONENT' || c.type === 'INSTANCE') &&
    (hasAutoLayout || maxDim > 64)
  ) {
    return true;
  }

  // 3. Large Auto-Layout container (> 56px) — real UI icons are <= 48px; illustrations use layoutMode=NONE
  if (hasAutoLayout && maxDim > 56) return true;

  // 4. Single-child shell wrapping a noticeably smaller icon/image child (e.g. 68x72 cell or 40x40 button -> 20x20 icon)
  if (vis.length === 1) {
    const only = vis[0];
    const cw = Number(only.width || 0);
    const ch = Number(only.height || 0);
    const isIconInstance = only.type === 'INSTANCE' || only.type === 'COMPONENT';
    if (
      isIconInstance &&
      (nw > cw * 1.35 || nh > ch * 1.35 || nw - cw >= 12 || nh - ch >= 12)
    ) {
      return true;
    }
    if (maxDim > 52 && (cw < nw * 0.55 || ch < nh * 0.55)) {
      return true;
    }
  }

  return false;
}

/**
 * Unwraps transparent or UI-layout single-child wrapper containers before direct SVG export,
 * while preserving the most meaningful layer name.
 */
function unwrapTransparentSingleChild(node, allowUiShell) {
  let cur = node;
  let bestName = node && node.name ? node.name : 'icon';
  const origW = round2(Number(node && node.width ? node.width : 0));
  const origH = round2(Number(node && node.height ? node.height : 0));
  let unwrapped = false;

  for (let depth = 0; depth < 8; depth++) {
    const canUnwrap =
      shouldUnwrapTransparentContainer(cur) || (allowUiShell !== false && isUiLayoutShell(cur));
    if (!canUnwrap) break;
    const vis = getVisibleContentChildren(cur);
    if (vis.length !== 1) break;
    const next = vis[0];
    if (!isGenericLayerName(next.name)) {
      bestName = next.name;
    } else if (isGenericLayerName(bestName) && next.name) {
      bestName = next.name;
    }
    cur = next;
    unwrapped = true;
  }

  return { node: cur, bestName, unwrapped, origW, origH };
}

/**
 * Trims dead transparent whitespace from an exported SVG's viewBox/width/height
 * using Figma's exact absoluteRenderBounds vs absoluteBoundingBox.
 * Preserves square optical icon grids (e.g. 24x24) unless `tightTrim` is true.
 */
function trimSvgViewBox(svg, targetNode, opts) {
  if (!svg || !targetNode) return { svg, trimmed: false, fromDims: null, toDims: null };
  if (isRotatedOrFlipped(targetNode)) {
    return { svg, trimmed: false, fromDims: null, toDims: null };
  }
  const tightTrim = Boolean(opts && opts.tightTrim);
  const autoTrimDeadSpace = !opts || opts.autoTrimDeadSpace !== false;
  if (!tightTrim && !autoTrimDeadSpace) {
    return { svg, trimmed: false, fromDims: null, toDims: null };
  }
  if (!tightTrim && hasOwnVisiblePaintOrEffect(targetNode)) {
    return { svg, trimmed: false, fromDims: null, toDims: null };
  }

  const bb = targetNode.absoluteBoundingBox;
  const rb = targetNode.absoluteRenderBounds;
  if (!bb || !rb || !(bb.width > 0 && bb.height > 0) || !(rb.width > 0 && rb.height > 0)) {
    return { svg, trimmed: false, fromDims: null, toDims: null };
  }

  const openMatch = svg.match(/<svg\b[^>]*>/i);
  if (!openMatch) return { svg, trimmed: false, fromDims: null, toDims: null };
  const openTag = openMatch[0];
  const dims = parseSvgDimensions(svg);

  let vbX = 0;
  let vbY = 0;
  let vbW = dims.width || bb.width;
  let vbH = dims.height || bb.height;
  if (dims.viewBox) {
    const nums = dims.viewBox
      .split(/[\s,]+/)
      .filter(Boolean)
      .map(Number)
      .filter((n) => Number.isFinite(n));
    if (nums.length === 4 && nums[2] > 0 && nums[3] > 0) {
      vbX = nums[0];
      vbY = nums[1];
      vbW = nums[2];
      vbH = nums[3];
    }
  }

  // Only trim when SVG's viewBox aligns with node.absoluteBoundingBox
  // (if Figma already expanded viewBox for outer strokes/shadows, avoid clipping).
  if (Math.abs(vbW - bb.width) > 1.5 || Math.abs(vbH - bb.height) > 1.5) {
    return { svg, trimmed: false, fromDims: null, toDims: null };
  }

  const rawRelX = vbX + (rb.x - bb.x);
  const rawRelY = vbY + (rb.y - bb.y);
  const inkX = Math.max(vbX, rawRelX);
  const inkY = Math.max(vbY, rawRelY);
  const inkRight = Math.min(vbX + vbW, rawRelX + rb.width);
  const inkBottom = Math.min(vbY + vbH, rawRelY + rb.height);
  const inkW = inkRight - inkX;
  const inkH = inkBottom - inkY;
  if (!(inkW > 0.5 && inkH > 0.5)) {
    return { svg, trimmed: false, fromDims: null, toDims: null };
  }

  const marginLeft = inkX - vbX;
  const marginTop = inkY - vbY;
  const marginRight = vbX + vbW - inkRight;
  const marginBottom = vbY + vbH - inkBottom;
  const totalMarginX = marginLeft + marginRight;
  const totalMarginY = marginTop + marginBottom;
  if (totalMarginX <= 0.75 && totalMarginY <= 0.75) {
    return { svg, trimmed: false, fromDims: null, toDims: null };
  }

  let cropX = inkX;
  let cropY = inkY;
  let cropW = inkW;
  let cropH = inkH;

  if (!tightTrim) {
    const horizAsym = Math.abs(marginLeft - marginRight);
    const vertAsym = Math.abs(marginTop - marginBottom);
    const isSquareBox = Math.abs(vbW - vbH) <= 1;
    // Never auto-crop standard optical square icon grids (12..48px, e.g. 24x24 play/chevron)
    if (isSquareBox && vbW >= 12 && vbW <= 48) {
      return { svg, trimmed: false, fromDims: null, toDims: null };
    }
    const excessivePadding = totalMarginX > vbW * 0.45 && totalMarginY > vbH * 0.45;
    const nonSquareExcess =
      !isSquareBox &&
      ((vbW > vbH + 2 && totalMarginX > 4) || (vbH > vbW + 2 && totalMarginY > 4));

    if (!(horizAsym > 3 || vertAsym > 3 || excessivePadding || nonSquareExcess)) {
      return { svg, trimmed: false, fromDims: null, toDims: null };
    }

    // If a non-square icon frame (e.g. 24x36) wraps a standard icon (e.g. 19.5x21.5),
    // snap cleanly to a centered square SxS (24x24) to preserve optical icon alignment.
    const sq = Math.min(vbW, vbH);
    if (sq <= 48 && inkW <= sq + 0.1 && inkH <= sq + 0.1 && Math.max(inkW, inkH) >= sq * 0.65) {
      const cx = inkX + inkW / 2;
      const cy = inkY + inkH / 2;
      cropW = sq;
      cropH = sq;
      cropX = Math.max(vbX, Math.min(vbX + vbW - sq, cx - sq / 2));
      cropY = Math.max(vbY, Math.min(vbY + vbH - sq, cy - sq / 2));
    }
  }

  if (Math.abs(cropW - vbW) <= 0.5 && Math.abs(cropH - vbH) <= 0.5) {
    return { svg, trimmed: false, fromDims: null, toDims: null };
  }

  const newVb = `${formatNum(cropX)} ${formatNum(cropY)} ${formatNum(cropW)} ${formatNum(cropH)}`;
  const newW = formatNum(cropW);
  const newH = formatNum(cropH);

  let updatedTag = openTag;
  if (/\bviewBox\s*=\s*["'][^"']*["']/i.test(updatedTag)) {
    updatedTag = updatedTag.replace(/\bviewBox\s*=\s*["'][^"']*["']/i, `viewBox="${newVb}"`);
  } else {
    updatedTag = updatedTag.endsWith('/>')
      ? `${updatedTag.slice(0, -2)} viewBox="${newVb}"/>`
      : `${updatedTag.slice(0, -1)} viewBox="${newVb}">`;
  }
  if (/\bwidth\s*=\s*["'][^"']*["']/i.test(updatedTag)) {
    updatedTag = updatedTag.replace(/\bwidth\s*=\s*["'][^"']*["']/i, `width="${newW}"`);
  }
  if (/\bheight\s*=\s*["'][^"']*["']/i.test(updatedTag)) {
    updatedTag = updatedTag.replace(/\bheight\s*=\s*["'][^"']*["']/i, `height="${newH}"`);
  }

  const nextSvg = svg.replace(openTag, updatedTag);
  return {
    svg: nextSvg,
    trimmed: true,
    fromDims: `${formatNum(vbW)}×${formatNum(vbH)}`,
    toDims: `${newW}×${newH}`,
  };
}

function isPureVectorTree(node) {
  if (node.visible === false) return true;
  if (node.type === 'TEXT' || hasVisibleImageFill(node)) return false;
  if (VECTOR_ONLY_TYPES.has(node.type)) return true;
  if ('children' in node && Array.isArray(node.children) && node.children.length > 0) {
    return node.children.every((child) => isPureVectorTree(child));
  }
  return false;
}

function isShapeAndVectorTree(node) {
  if (node.visible === false) return true;
  if (node.type === 'TEXT' || hasVisibleImageFill(node)) return false;
  if (VECTOR_ONLY_TYPES.has(node.type) || node.type === 'RECTANGLE') return true;
  if ('children' in node && Array.isArray(node.children) && node.children.length > 0) {
    return node.children.every((child) => isShapeAndVectorTree(child));
  }
  return false;
}

function matchesPrefix(name, list) {
  const lower = String(name || '').trim().toLowerCase();
  return list.some((p) => lower.startsWith(p));
}

function isSimpleDividerLine(node) {
  if (!node || node.visible === false) return false;
  const h = typeof node.height === 'number' ? node.height : 0;
  const w = typeof node.width === 'number' ? node.width : 0;
  const minDim = Math.min(w, h);
  const maxDim = Math.max(w, h);
  // Thin horizontal/vertical divider line (LINE or VECTOR, including dashed 1px guide lines)
  if ((node.type === 'LINE' || node.type === 'VECTOR') && minDim <= 3 && maxDim >= 16) {
    return true;
  }
  return false;
}

/**
 * Detects wide stroke-only chart series curves (e.g. 974x42, 976x186 line charts)
 * so dynamic data charts are NOT exported as static SVG files.
 */
function isDynamicChartStroke(node) {
  if (!node || node.visible === false) return false;
  if (matchesPrefix(node.name, ['logo_', 'logo-', 'illu_', 'illu-'])) return false;
  const w = typeof node.width === 'number' ? node.width : 0;
  const h = typeof node.height === 'number' ? node.height : 0;
  if (Math.max(w, h) < 220) return false;
  const checkStrokeOnly = (n) => {
    if (!n || n.visible === false) return true;
    if (n.type === 'VECTOR' || n.type === 'LINE') {
      const fills = Array.isArray(n.fills) ? n.fills.filter((f) => f && f.visible !== false && (f.opacity === undefined || f.opacity > 0)) : [];
      const strokes = Array.isArray(n.strokes) ? n.strokes.filter((s) => s && s.visible !== false && (s.opacity === undefined || s.opacity > 0)) : [];
      return fills.length === 0 && strokes.length > 0;
    }
    if ('children' in n && Array.isArray(n.children) && n.children.length > 0 && n.children.length <= 6) {
      return n.children.every((c) => checkStrokeOnly(c));
    }
    return false;
  };
  return checkStrokeOnly(node);
}

/**
 * Detects tiny concentric circle dots (e.g. 10x10 chart legend dots) that should be CSS.
 */
function isConcentricCssDotGroup(node) {
  if (!node || node.visible === false) return false;
  const w = typeof node.width === 'number' ? node.width : 0;
  const h = typeof node.height === 'number' ? node.height : 0;
  if (!(w > 0 && h > 0 && Math.max(w, h) <= 16)) return false;
  if (!('children' in node) || !Array.isArray(node.children) || node.children.length === 0) return false;
  const allEllipses = (n) => {
    if (!n || n.visible === false) return true;
    if (n.type === 'ELLIPSE') return true;
    if ('children' in n && Array.isArray(n.children) && n.children.length > 0) {
      return n.children.every((c) => allEllipses(c));
    }
    return false;
  };
  return allEllipses(node);
}

function solidPaintToCss(paint) {
  if (!paint || paint.type !== 'SOLID' || !paint.color) return null;
  const r = Math.round(Number(paint.color.r || 0) * 255);
  const g = Math.round(Number(paint.color.g || 0) * 255);
  const b = Math.round(Number(paint.color.b || 0) * 255);
  const a = paint.opacity === undefined ? 1 : Number(paint.opacity);
  if (a >= 0.995) {
    const hex = [r, g, b].map((c) => Math.max(0, Math.min(255, c)).toString(16).padStart(2, '0')).join('');
    return `#${hex.toUpperCase()}`;
  }
  return `rgba(${r}, ${g}, ${b}, ${round2(Math.max(0, Math.min(1, a)))})`;
}

function getFirstVisibleSolidColor(paints) {
  if (!Array.isArray(paints)) return null;
  for (const p of paints) {
    if (p && p.visible !== false && p.type === 'SOLID' && (p.opacity === undefined || p.opacity > 0)) {
      return solidPaintToCss(p);
    }
  }
  return null;
}

/**
 * Detects tiny solid circular status dots (e.g. 6x6 ELLIPSE inside status tags/badges)
 * so they render as pure CSS instead of spawning ic_ellipse-*.svg asset files.
 */
function isSimpleCssDot(node) {
  if (!node || node.visible === false) return false;
  const w = typeof node.width === 'number' ? node.width : 0;
  const h = typeof node.height === 'number' ? node.height : 0;
  if (!(w > 0 && h > 0 && w <= 14 && h <= 14 && Math.abs(w - h) <= 1)) return false;

  if (node.type === 'ELLIPSE') {
    if (node.arcData) {
      const sweep = Math.abs(Number(node.arcData.endingAngle || 0) - Number(node.arcData.startingAngle || 0));
      const innerR = Number(node.arcData.innerRadius || 0);
      if (innerR > 0 || (sweep > 0 && Math.abs(sweep - Math.PI * 2) > 0.05)) return false;
    }
  } else if (node.type === 'RECTANGLE') {
    const cr = typeof node.cornerRadius === 'number' ? node.cornerRadius : 0;
    if (cr < w / 2 - 0.5) return false;
  } else {
    return false;
  }

  const hasEffects =
    'effects' in node &&
    Array.isArray(node.effects) &&
    node.effects.some((e) => e && e.visible !== false);
  if (hasEffects) return false;
  const hasVisibleStroke =
    'strokes' in node &&
    Array.isArray(node.strokes) &&
    node.strokes.some((s) => s && s.visible !== false && (s.opacity === undefined || s.opacity > 0));
  if (hasVisibleStroke) return false;
  if (!('fills' in node) || !Array.isArray(node.fills)) return false;
  const visibleFills = node.fills.filter((f) => f && f.visible !== false && (f.opacity === undefined || f.opacity > 0));
  return visibleFills.length === 1 && visibleFills[0].type === 'SOLID';
}

function parseVariantPropsFromName(rawName) {
  const props = {};
  const parts = String(rawName || '').split(',');
  for (const part of parts) {
    const idx = part.indexOf('=');
    if (idx <= 0) continue;
    const k = part.slice(0, idx).trim();
    const v = part.slice(idx + 1).trim();
    if (k && v) props[k] = v;
  }
  return props;
}

function readNodeVariantProperties(node) {
  const out = {};
  try {
    if (node && node.variantProperties && typeof node.variantProperties === 'object') {
      for (const [k, v] of Object.entries(node.variantProperties)) {
        if (k && v != null && String(v).trim() !== '') out[k] = String(v).trim();
      }
    }
  } catch (_) {}
  try {
    if (node && node.componentProperties && typeof node.componentProperties === 'object') {
      for (const [rawKey, def] of Object.entries(node.componentProperties)) {
        if (!def || typeof def !== 'object') continue;
        if (def.type !== 'VARIANT' && def.type !== 'BOOLEAN' && def.type !== 'TEXT') continue;
        const cleanKey = String(rawKey).replace(/#\d+:\d+$/, '').trim();
        if (cleanKey && !(cleanKey in out) && def.value != null && String(def.value).trim() !== '') {
          out[cleanKey] = String(def.value);
        }
      }
    }
  } catch (_) {}
  if (Object.keys(out).length === 0 && node && node.name && String(node.name).includes('=')) {
    return parseVariantPropsFromName(node.name);
  }
  return out;
}

function toEnumKey(raw) {
  const cleaned = String(raw || '')
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/đ/g, 'd')
    .replace(/Đ/g, 'D')
    .replace(/([a-z0-9])([A-Z])/g, '$1_$2')
    .toUpperCase()
    .replace(/[^A-Z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '');
  if (!cleaned) return 'DEFAULT';
  return /^[0-9]/.test(cleaned) ? `TYPE_${cleaned}` : cleaned;
}

function suggestVariantEnumKey(props, sampleTexts, variantName) {
  const priorityKeys = ['status', 'type', 'state', 'variant', 'kind', 'severity', 'tone', 'color', 'theme'];
  const entries = Object.entries(props || {});
  for (const pKey of priorityKeys) {
    const found = entries.find(([k]) => k.toLowerCase() === pKey || k.toLowerCase().includes(pKey));
    if (found && found[1]) {
      const val = String(found[1]).trim();
      // If variant prop is purely a color name and we have a clear Vietnamese/business label, combine or prefer label
      const genericColors = new Set(['blue', 'green', 'red', 'yellow', 'orange', 'gray', 'grey', 'purple', 'default', 'primary', 'secondary']);
      if (genericColors.has(val.toLowerCase()) && sampleTexts && sampleTexts.length > 0) {
        return toEnumKey(sampleTexts[0]);
      }
      return toEnumKey(val);
    }
  }
  if (sampleTexts && sampleTexts.length > 0) return toEnumKey(sampleTexts[0]);
  if (entries.length > 0) return toEnumKey(entries.map(([, v]) => v).join('_'));
  return toEnumKey(variantName || 'DEFAULT');
}

function collectTextsAndDots(node, textsOut, dotsOut, iconsOut, depth) {
  if (!node || node.visible === false || depth > 6) return;
  if ('opacity' in node && node.opacity === 0) return;

  if (node.type === 'TEXT') {
    const txt = String(node.characters || '').trim();
    if (txt) textsOut.push({ node, text: txt });
    return;
  }
  if (isSimpleCssDot(node)) {
    dotsOut.push(node);
    return;
  }
  if (depth > 0 && (VECTOR_ONLY_TYPES.has(node.type) || (isContainerType(node.type) && !hasTextDescendant(node) && hasVisibleContent(node)))) {
    const w = round2(Number(node.width || 0));
    const h = round2(Number(node.height || 0));
    if (w > 0 && h > 0 && Math.max(w, h) <= 48) {
      iconsOut.push({ name: node.name, width: w, height: h });
      return;
    }
  }
  if ('children' in node && Array.isArray(node.children)) {
    for (const c of node.children) {
      collectTextsAndDots(c, textsOut, dotsOut, iconsOut, depth + 1);
    }
  }
}

async function extractVariantVisualTokens(variantNode, fallbackProps) {
  let containerCss = {};
  if (typeof variantNode.getCSSAsync === 'function') {
    try {
      containerCss = await variantNode.getCSSAsync();
    } catch (_) {
      containerCss = {};
    }
  }

  const layout = extractLayoutInfo(variantNode);
  const bg = containerCss.background || containerCss['background-color'] || getFirstVisibleSolidColor(variantNode.fills) || null;
  let border = containerCss.border || null;
  if (!border && Array.isArray(variantNode.strokes)) {
    const strokeColor = getFirstVisibleSolidColor(variantNode.strokes);
    const sw = typeof variantNode.strokeWeight === 'number' ? variantNode.strokeWeight : 1;
    if (strokeColor && sw > 0) {
      border = `${formatNum(sw)}px solid ${strokeColor}`;
    }
  }

  let borderRadius = containerCss['border-radius'] || null;
  if (!borderRadius && typeof variantNode.cornerRadius === 'number' && variantNode.cornerRadius > 0) {
    borderRadius = `${formatNum(variantNode.cornerRadius)}px`;
  }

  const padding = layout.layoutMode
    ? {
      top: round2(Number(layout.paddingTop || 0)),
      right: round2(Number(layout.paddingRight || 0)),
      bottom: round2(Number(layout.paddingBottom || 0)),
      left: round2(Number(layout.paddingLeft || 0)),
    }
    : null;

  const texts = [];
  const dots = [];
  const icons = [];
  collectTextsAndDots(variantNode, texts, dots, icons, 0);

  let dotInfo = null;
  if (dots.length > 0) {
    const d = dots[0];
    dotInfo = {
      width: round2(Number(d.width || 0)),
      height: round2(Number(d.height || 0)),
      background: getFirstVisibleSolidColor(d.fills),
      borderRadius: '9999px',
    };
  }

  let textInfo = null;
  if (texts.length > 0) {
    const tNode = texts[0].node;
    let tCss = {};
    if (typeof tNode.getCSSAsync === 'function') {
      try {
        tCss = await tNode.getCSSAsync();
      } catch (_) {
        tCss = {};
      }
    }
    textInfo = {
      color: tCss.color || getFirstVisibleSolidColor(tNode.fills) || null,
      fontFamily: tCss['font-family'] || null,
      fontSize: tCss['font-size'] || (typeof tNode.fontSize === 'number' ? `${formatNum(tNode.fontSize)}px` : null),
      fontWeight: tCss['font-weight'] || null,
      lineHeight: tCss['line-height'] || null,
      letterSpacing: tCss['letter-spacing'] || null,
    };
  }

  const parsedProps = Object.assign({}, readNodeVariantProperties(variantNode), fallbackProps || {});
  const sampleTexts = texts.map((t) => t.text);

  return {
    variantId: variantNode.id,
    variantName: variantNode.name,
    properties: parsedProps,
    suggestedEnumKey: suggestVariantEnumKey(parsedProps, sampleTexts, variantNode.name),
    sampleTexts,
    observedTexts: [],
    usedOnScreen: false,
    container: {
      width: layout.width,
      height: layout.height,
      sizingH: layout.sizingH || null,
      sizingV: layout.sizingV || null,
      padding,
      gap: layout.itemSpacing != null ? round2(Number(layout.itemSpacing)) : null,
      borderRadius,
      background: bg,
      border,
      boxShadow: containerCss['box-shadow'] || null,
    },
    dot: dotInfo,
    text: textInfo,
    icons,
  };
}

/**
 * Detects Figma fills/effects/blendModes that Figma's SVG exporter cannot faithfully render
 * (angular/diamond gradients, background blur, non-normal blend modes, heavy blur illustrations).
 */
function detectSvgUnsupportedFeatures(root) {
  let vectorCount = 0;
  let shadowOrBlurCount = 0;
  let reason = null;

  function scan(node) {
    if (!node || node.visible === false || reason) return;
    if ('opacity' in node && node.opacity === 0) return;

    if (VECTOR_ONLY_TYPES.has(node.type)) vectorCount += 1;

    if ('blendMode' in node && node.blendMode && !NORMAL_BLEND_MODES.has(node.blendMode)) {
      reason = `Blend mode "${node.blendMode}" khong on dinh trong SVG`;
      return;
    }

    if ('fills' in node && Array.isArray(node.fills)) {
      for (const fill of node.fills) {
        if (!fill || fill.visible === false) continue;
        if (fill.type === 'IMAGE' && fill.imageHash) {
          reason = 'Chua anh raster (IMAGE fill)';
          return;
        }
        if (fill.type === 'GRADIENT_ANGULAR' || fill.type === 'GRADIENT_DIAMOND') {
          reason = `Chua ${fill.type} (SVG khong ho tro chuan)`;
          return;
        }
        if (fill.blendMode && !NORMAL_BLEND_MODES.has(fill.blendMode)) {
          reason = `Fill blend mode "${fill.blendMode}" khong on dinh trong SVG`;
          return;
        }
      }
    }

    if ('strokes' in node && Array.isArray(node.strokes)) {
      for (const stroke of node.strokes) {
        if (!stroke || stroke.visible === false) continue;
        if (stroke.type === 'GRADIENT_ANGULAR' || stroke.type === 'GRADIENT_DIAMOND') {
          reason = `Stroke ${stroke.type} khong on dinh trong SVG`;
          return;
        }
      }
    }

    if ('effects' in node && Array.isArray(node.effects)) {
      for (const eff of node.effects) {
        if (!eff || eff.visible === false) continue;
        if (eff.type === 'BACKGROUND_BLUR') {
          reason = 'Chua BACKGROUND_BLUR (SVG khong ho tro)';
          return;
        }
        if (eff.type === 'LAYER_BLUR' && typeof eff.radius === 'number' && eff.radius > 8) {
          reason = `Chua LAYER_BLUR lon (${eff.radius}px)`;
          return;
        }
        if (eff.type === 'DROP_SHADOW' || eff.type === 'INNER_SHADOW' || eff.type === 'LAYER_BLUR') {
          shadowOrBlurCount += 1;
        }
      }
    }

    if ('children' in node && Array.isArray(node.children)) {
      for (const child of node.children) {
        scan(child);
        if (reason) return;
      }
    }
  }

  scan(root);
  if (!reason) {
    const maxDim = Math.max(Number(root.width || 0), Number(root.height || 0));
    if (maxDim > 96 && shadowOrBlurCount >= 3 && vectorCount >= 12) {
      reason = 'Illustration phuc tap nhieu bong/blur (nen dung PNG @2x)';
    }
  }
  return { unsupported: Boolean(reason), reason };
}

function classifyAssetNode(node, isRoot) {
  if (isRoot) return null;
  if (node.visible === false) return null;
  if ('opacity' in node && node.opacity === 0) return null;
  const w = typeof node.width === 'number' ? node.width : 0;
  const h = typeof node.height === 'number' ? node.height : 0;
  if (w <= 0 && h <= 0) return null;

  if (hasVisibleImageFill(node) && (!('children' in node) || node.children.length === 0)) {
    return 'raster';
  }
  if (isSimpleDividerLine(node) || isSimpleCssDot(node) || isConcentricCssDotGroup(node) || isDynamicChartStroke(node)) {
    return null;
  }
  if (VECTOR_ONLY_TYPES.has(node.type)) {
    return detectSvgUnsupportedFeatures(node).unsupported ? 'raster' : 'svg';
  }

  const isContainer =
    node.type === 'FRAME' ||
    node.type === 'GROUP' ||
    node.type === 'COMPONENT' ||
    node.type === 'INSTANCE';

  // Explicit artwork prefixes (logo_ / illu_ / compact ic_ badge like ic_pdf) may include stylized text
  if (
    isContainer &&
    hasVisibleContent(node) &&
    (matchesPrefix(node.name, ['logo_', 'logo-', 'illu_', 'illu-']) ||
      (matchesPrefix(node.name, ['ic_', 'ic-', 'icon_', 'icon-']) && Math.max(w, h) <= 64))
  ) {
    return detectSvgUnsupportedFeatures(node).unsupported ? 'raster' : 'svg';
  }

  if (
    isContainer &&
    'children' in node &&
    node.children.length > 0 &&
    !hasTextDescendant(node) &&
    hasVisibleContent(node)
  ) {
    // Explicit ic_/icon_ prefixes <= 96px take precedence over layout-shell heuristics
    if (matchesPrefix(node.name, ASSET_SVG_PREFIXES) && Math.max(w, h) <= 96 && !shouldUnwrapTransparentContainer(node)) {
      return detectSvgUnsupportedFeatures(node).unsupported ? 'raster' : 'svg';
    }

    // Drill down through transparent wrappers and UI layout shells (table cells, columns, buttons)
    // instead of baking cell backgrounds/borders/whitespace into oversized assets.
    if (shouldUnwrapTransparentContainer(node) || isUiLayoutShell(node)) {
      return null;
    }

    if (matchesPrefix(node.name, ASSET_IMG_PREFIXES)) return 'raster';
    if (matchesPrefix(node.name, ASSET_SVG_PREFIXES)) {
      return detectSvgUnsupportedFeatures(node).unsupported ? 'raster' : 'svg';
    }

    if (isPureVectorTree(node)) {
      return detectSvgUnsupportedFeatures(node).unsupported ? 'raster' : 'svg';
    }

    // Icon components / compact badges / vector illustrations that include bounding RECTANGLEs
    // (avoid turning 1-rect+1-ellipse UI switches/radios into static SVGs)
    if (
      !hasImageDescendantOrSelf(node) &&
      isShapeAndVectorTree(node) &&
      hasVectorDescendantOrSelf(node) &&
      Math.max(w, h) <= 360 &&
      !(Math.max(w, h) <= 64 && node.children.length <= 2 && node.children.some((c) => c.type === 'ELLIPSE') && node.children.some((c) => c.type === 'RECTANGLE'))
    ) {
      return detectSvgUnsupportedFeatures(node).unsupported ? 'raster' : 'svg';
    }

    // Masked avatars / composite thumbnails without text
    if (hasImageDescendantOrSelf(node) && Math.max(w, h) <= 480) {
      return 'raster';
    }
  }

  if (matchesPrefix(node.name, ASSET_IMG_PREFIXES) && hasVisibleImageFill(node) && !hasTextDescendant(node)) {
    return 'raster';
  }
  return null;
}

function extractLayoutInfo(node, parentHasAutoLayout, parentNode, rootOrigin) {
  const info = {
    width: typeof node.width === 'number' ? Math.round(node.width * 100) / 100 : undefined,
    height: typeof node.height === 'number' ? Math.round(node.height * 100) / 100 : undefined,
  };
  if (rootOrigin && node.absoluteBoundingBox) {
    info.rx = round2(node.absoluteBoundingBox.x - rootOrigin.x);
    info.ry = round2(node.absoluteBoundingBox.y - rootOrigin.y);
  }
  if ('layoutMode' in node && node.layoutMode && node.layoutMode !== 'NONE') {
    info.layoutMode = node.layoutMode;
    info.primaryAxisAlignItems = node.primaryAxisAlignItems;
    info.counterAxisAlignItems = node.counterAxisAlignItems;
    info.itemSpacing = node.itemSpacing;
    if (typeof node.counterAxisSpacing === 'number') info.counterAxisSpacing = node.counterAxisSpacing;
    info.paddingTop = node.paddingTop;
    info.paddingRight = node.paddingRight;
    info.paddingBottom = node.paddingBottom;
    info.paddingLeft = node.paddingLeft;
    info.layoutWrap = node.layoutWrap;
  }
  if ('layoutPositioning' in node && node.layoutPositioning === 'ABSOLUTE') {
    info.layoutPositioning = 'ABSOLUTE';
  }
  const isFreePositioned = info.layoutPositioning === 'ABSOLUTE' || parentHasAutoLayout === false;
  if (isFreePositioned) {
    if (typeof node.x === 'number') {
      const parentOffsetX = parentNode && parentNode.type === 'GROUP' ? Number(parentNode.x || 0) : 0;
      info.x = round2(node.x - parentOffsetX);
    }
    if (typeof node.y === 'number') {
      const parentOffsetY = parentNode && parentNode.type === 'GROUP' ? Number(parentNode.y || 0) : 0;
      info.y = round2(node.y - parentOffsetY);
    }
    if ('constraints' in node && node.constraints && typeof node.constraints === 'object') {
      info.constraints = {
        horizontal: node.constraints.horizontal,
        vertical: node.constraints.vertical,
      };
    }
  }
  if ('clipsContent' in node && node.clipsContent === true) {
    info.clipsContent = true;
  }
  if ('overflowDirection' in node && node.overflowDirection && node.overflowDirection !== 'NONE') {
    info.overflowDirection = node.overflowDirection;
  }
  if ('textTruncation' in node && node.textTruncation === 'ENDING') {
    info.textTruncation = 'ENDING';
    if (typeof node.maxLines === 'number') info.maxLines = node.maxLines;
  }
  if ('minWidth' in node && typeof node.minWidth === 'number') info.minWidth = round2(node.minWidth);
  if ('maxWidth' in node && typeof node.maxWidth === 'number') info.maxWidth = round2(node.maxWidth);
  if ('minHeight' in node && typeof node.minHeight === 'number') info.minHeight = round2(node.minHeight);
  if ('maxHeight' in node && typeof node.maxHeight === 'number') info.maxHeight = round2(node.maxHeight);
  if ('layoutSizingHorizontal' in node) info.sizingH = node.layoutSizingHorizontal;
  if ('layoutSizingVertical' in node) info.sizingV = node.layoutSizingVertical;
  if ('layoutAlign' in node) info.layoutAlign = node.layoutAlign;
  if ('layoutGrow' in node) info.layoutGrow = node.layoutGrow;
  return info;
}

function normalizeCssMap(cssMap, layoutInfo, parentLayoutMode) {
  const out = {};
  for (const [k, v] of Object.entries(cssMap || {})) {
    if (v == null || v === '') continue;
    out[k] = String(v);
  }
  if (parentLayoutMode === 'VERTICAL') {
    if (layoutInfo.sizingH === 'FILL') {
      delete out.width;
      out['align-self'] = 'stretch';
      out.width = '100%';
    } else if (layoutInfo.sizingH === 'HUG' && out.width) {
      out.width = 'fit-content';
    }
    if (layoutInfo.sizingV === 'FILL') {
      delete out.height;
      out.flex = out.flex || '1 1 0%';
      out['min-height'] = out['min-height'] || '0';
    } else if (layoutInfo.sizingV === 'HUG' && out.height) {
      delete out.height;
    }
  } else if (parentLayoutMode === 'HORIZONTAL') {
    if (layoutInfo.sizingH === 'FILL') {
      delete out.width;
      out.flex = out.flex || '1 1 0%';
      out['min-width'] = out['min-width'] || '0';
    } else if (layoutInfo.sizingH === 'HUG' && out.width) {
      out.width = 'fit-content';
    }
    if (layoutInfo.sizingV === 'FILL') {
      delete out.height;
      out['align-self'] = 'stretch';
    } else if (layoutInfo.sizingV === 'HUG' && out.height) {
      delete out.height;
    }
  } else {
    if (layoutInfo.sizingH === 'FILL') {
      delete out.width;
      out.width = '100%';
    } else if (layoutInfo.sizingH === 'HUG' && out.width) {
      out.width = 'fit-content';
    }
    if (layoutInfo.sizingV === 'HUG' && out.height) {
      delete out.height;
    }
  }
  if (layoutInfo.layoutPositioning === 'ABSOLUTE' || parentLayoutMode === 'NONE') {
    out.position = out.position || 'absolute';
    if (typeof layoutInfo.x === 'number' && !out.left) out.left = `${formatNum(layoutInfo.x)}px`;
    if (typeof layoutInfo.y === 'number' && !out.top) out.top = `${formatNum(layoutInfo.y)}px`;
  }
  if (layoutInfo.overflowDirection === 'HORIZONTAL_SCROLLING') {
    out['overflow-x'] = out['overflow-x'] || 'auto';
  } else if (layoutInfo.overflowDirection === 'VERTICAL_SCROLLING') {
    out['overflow-y'] = out['overflow-y'] || 'auto';
  } else if (layoutInfo.overflowDirection === 'HORIZONTAL_AND_VERTICAL_SCROLLING') {
    out.overflow = out.overflow || 'auto';
  } else if (layoutInfo.clipsContent && !out.overflow) {
    out.overflow = 'hidden';
  }
  if (typeof layoutInfo.minWidth === 'number') out['min-width'] = `${formatNum(layoutInfo.minWidth)}px`;
  if (typeof layoutInfo.maxWidth === 'number') out['max-width'] = `${formatNum(layoutInfo.maxWidth)}px`;
  if (typeof layoutInfo.minHeight === 'number') out['min-height'] = `${formatNum(layoutInfo.minHeight)}px`;
  if (typeof layoutInfo.maxHeight === 'number') out['max-height'] = `${formatNum(layoutInfo.maxHeight)}px`;
  return out;
}

function escapeHtml(str) {
  return String(str)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

async function exportSingleNodeAsset(node, opts) {
  const options = Object.assign(
    {
      preset: 'clean',
      prefixIds: true,
      removeUnusedIds: true,
      ensureViewBox: true,
      cleanRedundant: true,
      currentColor: false,
      outlineText: true,
      simplifyStroke: true,
      autoPngFallback: true,
      autoUnwrap: true,
      autoTrimDeadSpace: true,
      tightTrim: false,
      pngScale: 2,
      addPrefix: true,
    },
    opts || {},
  );

  const isRaw = String(options.preset || '').toLowerCase() === 'raw';
  let targetNode = node;
  let effectiveName = node.name;
  let trimNote = null;

  if (!isRaw && options.autoUnwrap !== false) {
    // Direct Tab 2 selection: only unwrap genuinely transparent wrappers (never strip selected badge/button backgrounds)
    const allowUiShell = options.allowUiShellUnwrap !== false;
    const unw = unwrapTransparentSingleChild(node, allowUiShell);
    if (unw.unwrapped) {
      targetNode = unw.node;
      effectiveName = unw.bestName;
      trimNote = `Bo khung thua ${unw.origW}×${unw.origH} → ${round2(targetNode.width || 0)}×${round2(targetNode.height || 0)}`;
    }
  }

  const check = detectSvgUnsupportedFeatures(targetNode);
  const usePng = Boolean(options.autoPngFallback && check.unsupported);

  if (usePng) {
    const desiredScale = options.pngScale === 3 ? 3 : 2;
    const scale = safePngScale(targetNode.width, targetNode.height, desiredScale);
    const bytes = await targetNode.exportAsync({
      format: 'PNG',
      constraint: { type: 'SCALE', value: scale },
    });
    const hash = fnv1aHex(bytes);
    const base = options.addPrefix
      ? prefixedAssetBase(effectiveName, 'raster')
      : sanitizeSlug(effectiveName, 'image');
    return {
      nodeId: targetNode.id,
      nodeName: effectiveName,
      fileName: `${base}.png`,
      dedupFileName: `${base}-${hash}.png`,
      hash,
      kind: `png@${scale}x`,
      category: 'image',
      mimeType: 'image/png',
      svg: null,
      base64: uint8ToBase64(bytes),
      rawSizeBytes: bytes.length,
      sizeBytes: bytes.length,
      width: round2(targetNode.width || 0),
      height: round2(targetNode.height || 0),
      viewBox: null,
      prefixedIdCount: 0,
      currentColorApplied: false,
      trimNote,
      warning: `Tu chuyen sang PNG @${scale}x: ${check.reason}`,
    };
  }

  const rawBytes = await targetNode.exportAsync({
    format: 'SVG',
    svgOutlineText: options.outlineText !== false,
    svgIdAttribute: false,
    svgSimplifyStroke: options.simplifyStroke !== false,
  });
  let rawSvg = utf8BytesToString(rawBytes);

  if (!isRaw) {
    const trimRes = trimSvgViewBox(rawSvg, targetNode, {
      tightTrim: Boolean(options.tightTrim),
      autoTrimDeadSpace: options.autoTrimDeadSpace !== false,
    });
    if (trimRes.trimmed) {
      rawSvg = trimRes.svg;
      trimNote = `Trim ${trimRes.fromDims} → ${trimRes.toDims}`;
    }
  }

  const preDims = parseSvgDimensions(rawSvg);
  const estW = preDims.width || round2(targetNode.width || 0);
  const estH = preDims.height || round2(targetNode.height || 0);
  const category = classifyExportCategory(effectiveName, true, estW, estH);
  const prefixKind = category === 'icon' ? 'svg' : 'raster';
  const fallbackSlug = category === 'icon' ? 'icon' : 'image';
  const base = options.addPrefix
    ? prefixedAssetBase(effectiveName, prefixKind)
    : sanitizeSlug(effectiveName, fallbackSlug);
  const opt = optimizeSvgString(rawSvg, `${base}.svg`, options);
  const finalBytes = stringToUtf8Bytes(opt.svg);
  const hash = canonicalSvgDedupHash(opt.svg);

  return {
    nodeId: targetNode.id,
    nodeName: effectiveName,
    fileName: `${base}.svg`,
    dedupFileName: `${base}-${hash}.svg`,
    hash,
    kind: 'svg',
    category,
    mimeType: 'image/svg+xml',
    svg: opt.svg,
    base64: uint8ToBase64(finalBytes),
    rawSizeBytes: rawBytes.length,
    sizeBytes: finalBytes.length,
    width: opt.width || estW,
    height: opt.height || estH,
    viewBox: opt.viewBox,
    prefixedIdCount: opt.prefixedIdCount,
    currentColorApplied: opt.currentColorApplied,
    trimNote,
    warning: check.unsupported ? `Canh bao SVG: ${check.reason}` : null,
  };
}

function collectInnerAssetNodes(root, out) {
  if (!root || root.visible === false) return;
  if ('opacity' in root && root.opacity === 0) return;
  if ('children' in root && Array.isArray(root.children)) {
    for (const child of root.children) {
      if (!child || child.visible === false) continue;
      if ('opacity' in child && child.opacity === 0) continue;
      const kind = classifyAssetNode(child, false);
      if (kind) {
        out.push(child);
      } else {
        collectInnerAssetNodes(child, out);
      }
    }
  }
}

async function extractNodeBundle(root, svgExportOptions, batchCache) {
  const cache = batchCache || createBatchCache();
  const prevMemos = activeTreeMemos;
  activeTreeMemos = cache;
  try {
    const assetsByKey = new Map();
    const usedClasses = new Set();
    const cssRules = [];
    const componentSetsByKey = new Map();
    const svgOpts = Object.assign(
      {
        preset: 'clean',
        prefixIds: true,
        removeUnusedIds: true,
        ensureViewBox: true,
        cleanRedundant: true,
        currentColor: false,
        outlineText: true,
        simplifyStroke: true,
        autoPngFallback: true,
        autoUnwrap: true,
        autoTrimDeadSpace: true,
        tightTrim: false,
        pngScale: 2,
        addPrefix: true,
      },
      svgExportOptions || {},
    );

    async function getCachedMainComponent(node) {
      if (!node || node.type !== 'INSTANCE') return null;
      if (cache.mainCompByNodeId.has(node.id)) return cache.mainCompByNodeId.get(node.id);
      let mainComp = null;
      if (typeof node.getMainComponentAsync === 'function') {
        try {
          mainComp = await node.getMainComponentAsync();
        } catch (_) {
          mainComp = null;
        }
      }
      cache.mainCompByNodeId.set(node.id, mainComp);
      return mainComp;
    }

    async function inspectComponentInstance(node) {
      if (!node || node.type !== 'INSTANCE') return null;
      const w = Number(node.width || 0);
      const h = Number(node.height || 0);
      const isUiSized = w > 0 && h > 0 && w <= 520 && h <= 180;
      const hasText = hasTextDescendant(node);

      const mainComp = await getCachedMainComponent(node);

      const parentSet = mainComp && mainComp.parent && mainComp.parent.type === 'COMPONENT_SET' ? mainComp.parent : null;
      let setId = null;
      let setName = node.name;
      if (parentSet) {
        setId = parentSet.id;
        setName = parentSet.name;
      } else if (mainComp) {
        setId = mainComp.id;
        setName = mainComp.name;
      }
      const variantName = mainComp ? mainComp.name : node.name;
      const instProps = readNodeVariantProperties(node);
      const mainProps = mainComp ? readNodeVariantProperties(mainComp) : {};
      const mergedProps = Object.assign({}, mainProps, instProps);

      const metaRef = {
        setId,
        setName,
        variantName,
        properties: mergedProps,
        _mainCompId: mainComp ? mainComp.id : null,
      };

      // Catalog multi-variant UI components (Tags, Badges, Status Pills, Chips, Buttons, etc.)
      if (!isUiSized || !hasText) {
        return metaRef;
      }

      const observedTexts = [];
      const _d = [];
      const _i = [];
      collectTextsAndDots(node, observedTexts, _d, _i, 0);
      const textValues = observedTexts.map((t) => t.text);

      if (parentSet && Array.isArray(parentSet.children) && parentSet.children.length >= 2) {
        const key = `set:${parentSet.id}`;
        let entry = componentSetsByKey.get(key);
        if (!entry) {
          let template = cache.componentSetTemplates.get(key);
          if (!template) {
            try {
              const allVis = parentSet.children.filter((c) => c && c.visible !== false);
              let visibleVariants = allVis.slice(0, 40);
              if (mainComp && !visibleVariants.some((v) => v.id === mainComp.id)) {
                const active = allVis.find((v) => v.id === mainComp.id);
                if (active) {
                  visibleVariants = [active, ...visibleVariants.slice(0, 39)];
                }
              }
              const variants = await mapWithConcurrency(visibleVariants, 8, (v) =>
                extractVariantVisualTokens(v, null),
              );
              template = {
                setId: parentSet.id,
                setName: parentSet.name,
                source: 'component_set',
                totalVariantsInFigma: allVis.length,
                variants,
              };
              cache.componentSetTemplates.set(key, template);
            } catch (_) {
              template = null;
            }
          }
          if (template) {
            entry = {
              setId: template.setId,
              setName: template.setName,
              source: template.source,
              totalVariantsInFigma: template.totalVariantsInFigma,
              variants: template.variants.map((v) => Object.assign({}, v, { usedOnScreen: false, observedTexts: [] })),
            };
            componentSetsByKey.set(key, entry);
          }
        }

        const matched = entry ? entry.variants.find((v) => mainComp && v.variantId === mainComp.id) : null;
        if (matched) {
          matched.usedOnScreen = true;
          for (const txt of textValues) {
            if (txt && !matched.observedTexts.includes(txt)) {
              matched.observedTexts.push(txt);
            }
          }
        }
      } else {
        const groupName = String(setName || node.name || 'Component').split('/')[0].trim() || setName;
        const key = `obs:${groupName.toLowerCase()}`;
        let entry = componentSetsByKey.get(key);
        if (!entry) {
          entry = {
            setId: setId || key,
            setName: groupName,
            source: 'observed_instances',
            totalVariantsInFigma: 0,
            variants: [],
          };
          componentSetsByKey.set(key, entry);
        }

        const token = await extractVariantVisualTokens(node, mergedProps);
        token.usedOnScreen = true;
        token.observedTexts = textValues.slice();
        const sig = JSON.stringify({
          variantName,
          props: mergedProps,
          bg: token.container.background,
          border: token.container.border,
          dotBg: token.dot ? token.dot.background : null,
          textColor: token.text ? token.text.color : null,
        });
        const existingVar = entry.variants.find((v) => v._sig === sig);
        if (existingVar) {
          for (const txt of textValues) {
            if (txt && !existingVar.observedTexts.includes(txt)) {
              existingVar.observedTexts.push(txt);
            }
          }
        } else if (entry.variants.length < 40) {
          token._sig = sig;
          entry.variants.push(token);
          entry.totalVariantsInFigma = entry.variants.length;
        }
      }

      return metaRef;
    }

    function uniqueClassName(baseName) {
      const slug = sanitizeSlug(baseName, 'node');
      let candidate = slug;
      let i = 2;
      while (usedClasses.has(candidate)) {
        candidate = `${slug}-${i++}`;
      }
      usedClasses.add(candidate);
      return candidate;
    }

    async function registerBackgroundFillAsset(node) {
      const imageHash = getFirstImageFillHash(node);
      if (!imageHash) return null;
      const cacheKey = `bg:${imageHash}`;
      if (assetsByKey.has(cacheKey)) return assetsByKey.get(cacheKey);
      if (cache.bgAssetByImageHash.has(cacheKey)) {
        const cloned = Object.assign({}, cache.bgAssetByImageHash.get(cacheKey));
        assetsByKey.set(cacheKey, cloned);
        return cloned;
      }
      const imageObj = figma.getImageByHash(imageHash);
      if (!imageObj) return null;
      let bytes = null;
      try {
        bytes = await imageObj.getBytesAsync();
      } catch (_) {
        return null;
      }
      if (!bytes || bytes.length === 0) return null;
      const fmt = sniffImageFormat(bytes);
      const hash = fnv1aHex(bytes);
      const key = `bg:${hash}`;
      if (assetsByKey.has(key)) return assetsByKey.get(key);
      const prefixedBase = prefixedAssetBase(node.name || 'bg', 'raster');
      const fileName = `${prefixedBase}-${hash}${fmt.ext}`;
      const entry = {
        fileName,
        category: 'image',
        mimeType: fmt.mimeType,
        kind: 'bg-image-fill',
        sizeBytes: bytes.length,
        width: round2(node.width || 0),
        height: round2(node.height || 0),
        base64: uint8ToBase64(bytes),
      };
      cache.bgAssetByImageHash.set(cacheKey, entry);
      assetsByKey.set(key, entry);
      return entry;
    }

    async function registerAsset(node, kind, mainCompId) {
      const sig =
        node.type === 'INSTANCE' && mainCompId
          ? computeInstanceAssetSignature(node, kind, mainCompId, svgOpts)
          : null;
      if (sig && cache.assetBySignature.has(sig)) {
        const cachedEntry = cache.assetBySignature.get(sig);
        assetsByKey.set(cachedEntry._assetKey, cachedEntry);
        return cachedEntry;
      }

      const prefixedBase = prefixedAssetBase(node.name, kind);

      if (kind === 'raster') {
        let bytes = null;
        const scale = safePngScale(node.width, node.height, 2);
        let assetKindLabel = scale >= 1.9 ? 'png@2x' : `png@${formatNum(scale)}x`;
        let fmt = { ext: '.png', mimeType: 'image/png' };
        const outW = round2(node.width || 0);
        const outH = round2(node.height || 0);
        try {
          bytes = await node.exportAsync({
            format: 'PNG',
            constraint: { type: 'SCALE', value: scale },
          });
        } catch (_) {
          const imageHash = getFirstImageFillHash(node);
          if (imageHash) {
            const imageObj = figma.getImageByHash(imageHash);
            if (imageObj) {
              try {
                bytes = await imageObj.getBytesAsync();
                fmt = sniffImageFormat(bytes);
                assetKindLabel = 'raster-original';
              } catch (_) {
                bytes = null;
              }
            }
          }
        }
        if (!bytes) return null;
        const hash = fnv1aHex(bytes);
        const key = `png:${hash}`;
        if (assetsByKey.has(key)) return assetsByKey.get(key);
        const fileName = `${prefixedBase}-${hash}${fmt.ext}`;
        const entry = {
          fileName,
          category: 'image',
          mimeType: fmt.mimeType,
          kind: assetKindLabel,
          sizeBytes: bytes.length,
          width: outW,
          height: outH,
          base64: uint8ToBase64(bytes),
        };
        if (sig) cache.assetBySignature.set(sig, Object.assign({ _assetKey: key }, entry));
        assetsByKey.set(key, entry);
        return entry;
      }

      let exported = null;
      try {
        exported = await exportSingleNodeAsset(node, svgOpts);
      } catch (_) {
        return null;
      }
      const key = `${exported.kind}:${exported.hash}`;
      if (assetsByKey.has(key)) return assetsByKey.get(key);
      const entry = {
        fileName: exported.dedupFileName,
        category: exported.category,
        mimeType: exported.mimeType,
        kind: exported.kind,
        sizeBytes: exported.sizeBytes,
        width: exported.width,
        height: exported.height,
        base64: exported.base64,
      };
      if (sig) cache.assetBySignature.set(sig, Object.assign({ _assetKey: key }, entry));
      assetsByKey.set(key, entry);
      return entry;
    }

    function rectsIntersect(a, b) {
      if (!a || !b) return true;
      return !(a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y);
    }

    function intersectRects(a, b) {
      if (!a) return b;
      if (!b) return a;
      const x1 = Math.max(a.x, b.x);
      const y1 = Math.max(a.y, b.y);
      const x2 = Math.min(a.x + a.width, b.x + b.width);
      const y2 = Math.min(a.y + a.height, b.y + b.height);
      return { x: x1, y: y1, width: Math.max(0, x2 - x1), height: Math.max(0, y2 - y1) };
    }

    const rootOrigin = root.absoluteBoundingBox
      ? { x: root.absoluteBoundingBox.x, y: root.absoluteBoundingBox.y }
      : null;

    async function walk(node, isRoot, parentLayoutMode, parentNode, clipRect) {
      if (node.visible === false) return null;
      if ('opacity' in node && node.opacity === 0) return null;
      if (!isRoot && clipRect) {
        const nbb = node.absoluteRenderBounds || node.absoluteBoundingBox;
        if (nbb && !rectsIntersect(nbb, clipRect)) return null;
      }

      const parentHasAutoLayout = parentLayoutMode === 'HORIZONTAL' || parentLayoutMode === 'VERTICAL';
      const className = uniqueClassName(node.name);
      const layout = extractLayoutInfo(node, isRoot ? undefined : parentHasAutoLayout, parentNode, rootOrigin);
      const assetKind = classifyAssetNode(node, isRoot);

      const cssPromise = isPureLayoutContainer(node)
        ? Promise.resolve(buildPureLayoutCss(layout))
        : typeof node.getCSSAsync === 'function'
          ? node.getCSSAsync().catch(() => ({}))
          : Promise.resolve({});

      const metaPromise = node.type === 'INSTANCE' ? inspectComponentInstance(node) : Promise.resolve(null);
      const [cssRaw, rawMeta] = await Promise.all([cssPromise, metaPromise]);
      const mainCompId = rawMeta ? rawMeta._mainCompId : null;
      const componentMeta = rawMeta
        ? {
            setId: rawMeta.setId,
            setName: rawMeta.setName,
            variantName: rawMeta.variantName,
            properties: rawMeta.properties,
          }
        : null;

      const css = normalizeCssMap(cssRaw, layout, isRoot ? null : parentLayoutMode);

      if (isSimpleCssDot(node)) {
        const dotColor = getFirstVisibleSolidColor(node.fills);
        css.width = `${formatNum(node.width)}px`;
        css.height = `${formatNum(node.height)}px`;
        css['border-radius'] = '9999px';
        if (dotColor) css.background = dotColor;
        delete css.fill;
        css['flex-shrink'] = '0';
      }

      if (assetKind) {
        const asset = await registerAsset(node, assetKind, mainCompId);
        if (asset) {
          const imgCss = {};
          for (const k of ['position', 'left', 'top', 'right', 'bottom', 'z-index', 'flex', 'align-self', 'border-radius', 'transform', 'opacity']) {
            if (css[k]) imgCss[k] = css[k];
          }
          const displayW = asset.kind === 'svg' && asset.width ? asset.width : layout.width;
          const displayH = asset.kind === 'svg' && asset.height ? asset.height : layout.height;
          if (!imgCss.width && displayW) imgCss.width = `${displayW}px`;
          if (!imgCss.height && displayH) imgCss.height = `${displayH}px`;
          imgCss['flex-shrink'] = '0';
          if (asset.kind !== 'svg') {
            imgCss['object-fit'] = asset.kind && asset.kind.startsWith('png@') ? 'contain' : 'cover';
          }
          cssRules.push({ selector: `.${className}`, declarations: imgCss });

          const assetIr = {
            id: node.id,
            name: node.name,
            type: node.type,
            className,
            asset: asset.fileName,
            layout,
            css: imgCss,
            html: `<img class="${className}" src="assets/${asset.fileName}" alt="${escapeHtml(node.name)}" />`,
            children: [],
          };
          if (componentMeta) assetIr.component = componentMeta;
          return assetIr;
        }
      }

      let backgroundAssetName = null;
      if (hasVisibleImageFill(node) && 'children' in node && Array.isArray(node.children) && node.children.length > 0) {
        const bgEntry = await registerBackgroundFillAsset(node);
        if (bgEntry) {
          backgroundAssetName = bgEntry.fileName;
          for (const k of Object.keys(css)) {
            if (typeof css[k] === 'string' && css[k].includes('<path-to-image>')) {
              css[k] = css[k].replace(/<path-to-image>/g, `assets/${bgEntry.fileName}`);
            }
          }
          if (!css['background-image'] && !(css.background && css.background.includes(bgEntry.fileName))) {
            css['background-image'] = `url("assets/${bgEntry.fileName}")`;
            css['background-size'] = css['background-size'] || 'cover';
            css['background-position'] = css['background-position'] || 'center';
          }
        }
      }

      if (node.type === 'TEXT') {
        const rawText = String(node.characters || '').replace(/\u2028/g, '\n');
        let segments = null;
        let innerHtml = escapeHtml(rawText).replace(/\n/g, '<br/>');
        if (typeof node.getStyledTextSegments === 'function') {
          try {
            const rawSegs = node.getStyledTextSegments(['fontSize', 'fontWeight', 'fills', 'textDecoration']);
            if (Array.isArray(rawSegs) && rawSegs.length > 1) {
              segments = rawSegs.map((s) => ({
                text: String(s.characters || '').replace(/\u2028/g, '\n'),
                fontSize: s.fontSize,
                fontWeight: s.fontWeight,
                color: getFirstVisibleSolidColor(s.fills),
                textDecoration: s.textDecoration && s.textDecoration !== 'NONE' ? s.textDecoration : undefined,
              }));
              innerHtml = segments
                .map((s) => {
                  const st = [];
                  if (s.color) st.push(`color:${s.color}`);
                  if (s.fontWeight) st.push(`font-weight:${s.fontWeight}`);
                  if (s.fontSize) st.push(`font-size:${s.fontSize}px`);
                  const body = escapeHtml(s.text).replace(/\n/g, '<br/>');
                  return st.length ? `<span style="${st.join(';')}">${body}</span>` : body;
                })
                .join('');
            }
          } catch (_) {}
        }
        if (Object.keys(css).length > 0) {
          cssRules.push({ selector: `.${className}`, declarations: css });
        }
        const textIr = {
          id: node.id,
          name: node.name,
          type: 'TEXT',
          className,
          text: rawText,
          layout,
          css,
          html: `<span class="${className}">${innerHtml}</span>`,
          children: [],
        };
        if (segments) textIr.segments = segments;
        return textIr;
      }

      const thisLayoutMode = layout.layoutMode || 'NONE';
      let nextClipRect = clipRect;
      if (
        node.clipsContent === true &&
        (!node.overflowDirection || node.overflowDirection === 'NONE') &&
        node.absoluteBoundingBox
      ) {
        nextClipRect = intersectRects(clipRect, node.absoluteBoundingBox);
      }

      const rawChildren = 'children' in node && Array.isArray(node.children) ? node.children : [];
      const childResults = await mapWithConcurrency(rawChildren, 6, (child) =>
        walk(child, false, thisLayoutMode, node, nextClipRect),
      );
      const childIrs = childResults.filter(Boolean);

      const hasAbsoluteChild = childIrs.some((c) => c.css && c.css.position === 'absolute');
      if (hasAbsoluteChild && !css.position) {
        css.position = 'relative';
      }
      if (Object.keys(css).length > 0) {
        cssRules.push({ selector: `.${className}`, declarations: css });
      }

      const childrenHtml = childIrs.map((c) => c.html).join('\n');
      const html = childrenHtml
        ? `<div class="${className}">\n${childrenHtml
          .split('\n')
          .map((l) => '  ' + l)
          .join('\n')}\n</div>`
        : `<div class="${className}"></div>`;

      const irNode = {
        id: node.id,
        name: node.name,
        type: node.type,
        className,
        layout,
        css,
        html,
        children: childIrs,
      };
      if (backgroundAssetName) irNode.backgroundAsset = backgroundAssetName;
      if (componentMeta) irNode.component = componentMeta;
      return irNode;
    }

    async function collectPrototypeLinks(rootNode) {
      const links = [];
      const seen = new Set();
      const stack = [rootNode];
      let visited = 0;
      const MAX_VISIT = 1500;
      const destNameCache = cache.destNameCache;

      async function resolveDestName(destId) {
        if (destNameCache.has(destId)) return destNameCache.get(destId);
        let dName = '';
        try {
          let dest = null;
          if (typeof figma.getNodeByIdAsync === 'function') {
            dest = await figma.getNodeByIdAsync(destId);
          } else if (typeof figma.getNodeById === 'function') {
            dest = figma.getNodeById(destId);
          }
          if (dest && typeof dest.name === 'string') {
            dName = dest.name.trim();
          }
        } catch (_) {
          dName = '';
        }
        destNameCache.set(destId, dName);
        return dName;
      }

      while (stack.length > 0 && visited < MAX_VISIT) {
        const cur = stack.pop();
        if (!cur || cur.visible === false) continue;
        visited += 1;

        if ('reactions' in cur && Array.isArray(cur.reactions) && cur.reactions.length > 0) {
          for (const r of cur.reactions) {
            const trigType = r && r.trigger && r.trigger.type ? String(r.trigger.type) : 'ON_CLICK';
            const acts = Array.isArray(r && r.actions)
              ? r.actions
              : r && r.action
                ? [r.action]
                : [];
            for (const act of acts) {
              if (!act || act.type !== 'NODE' || !act.destinationId) continue;
              const destId = String(act.destinationId);
              if (destId === rootNode.id) continue;
              const nav = act.navigation ? String(act.navigation) : 'NAVIGATE';
              const trigText = extractFirstTriggerText(cur, 0);
              const trigName = String(cur.name || '').trim();
              const key = `${trigName}|${trigText}|${nav}|${destId}`;
              if (seen.has(key)) continue;
              seen.add(key);
              const destName = await resolveDestName(destId);
              links.push({
                triggerNodeId: cur.id,
                triggerNodeName: trigName,
                triggerText: trigText,
                triggerType: trigType,
                navigation: nav,
                destinationNodeId: destId,
                destinationNodeName: destName,
              });
            }
          }
        }

        if ('children' in cur && Array.isArray(cur.children)) {
          for (let i = cur.children.length - 1; i >= 0; i--) {
            stack.push(cur.children[i]);
          }
        }
      }
      return links;
    }

    async function exportReferencePng() {
      try {
        const refScale = safePngScale(root.width, root.height, 2);
        return await root.exportAsync({
          format: 'PNG',
          constraint: { type: 'SCALE', value: refScale },
        });
      } catch (_) {
        try {
          return await root.exportAsync({ format: 'PNG' });
        } catch (_) {
          return null;
        }
      }
    }

    const [irTree, referenceBytes, prototypeLinks] = await Promise.all([
      walk(root, true, null, null, null),
      exportReferencePng(),
      collectPrototypeLinks(root),
    ]);

    const rawHtml = irTree ? irTree.html : '';
    function stripIrHtml(n) {
      if (!n || typeof n !== 'object') return;
      delete n.html;
      if (Array.isArray(n.children)) {
        for (const ch of n.children) stripIrHtml(ch);
      }
    }
    stripIrHtml(irTree);

    const rawCss = cssRules
      .map(({ selector, declarations }) => {
        const body = Object.entries(declarations)
          .map(([k, v]) => `  ${k}: ${v};`)
          .join('\n');
        return `${selector} {\n${body}\n}`;
      })
      .join('\n\n');

    const componentVariants = Array.from(componentSetsByKey.values())
      .filter((entry) => entry.variants.length >= 2)
      .map((entry) => ({
        setId: entry.setId,
        setName: entry.setName,
        source: entry.source,
        totalVariantsInFigma: entry.totalVariantsInFigma,
        variants: entry.variants.map((v) => {
          const clean = Object.assign({}, v);
          delete clean._sig;
          return clean;
        }),
      }));

    function findEnclosingSection(node) {
      let cur = node && node.parent ? node.parent : null;
      while (cur && cur.type !== 'PAGE' && cur.type !== 'DOCUMENT') {
        if (cur.type === 'SECTION') {
          const sName = String(cur.name || '').trim();
          if (sName) {
            return { sectionId: cur.id, sectionName: sName };
          }
        }
        cur = cur.parent || null;
      }
      return null;
    }

    function extractFirstTriggerText(node, depth) {
      if (!node || depth > 5) return '';
      if (node.visible === false) return '';
      if (node.type === 'TEXT' && typeof node.characters === 'string') {
        const clean = node.characters.replace(/\s+/g, ' ').trim();
        if (clean) return clean.slice(0, 80);
      }
      if ('children' in node && Array.isArray(node.children)) {
        for (const ch of node.children) {
          const t = extractFirstTriggerText(ch, depth + 1);
          if (t) return t;
        }
      }
      return '';
    }

    const enclosingSection = findEnclosingSection(root);
    const absBox = root.absoluteBoundingBox;
    const canvasPos = {
      x: Math.round(absBox && typeof absBox.x === 'number' ? absBox.x : root.x || 0),
      y: Math.round(absBox && typeof absBox.y === 'number' ? absBox.y : root.y || 0),
    };

    const bundleMeta = {
      nodeId: root.id,
      nodeName: root.name,
      fileKey: figma.fileKey || '',
      fileName: figma.root.name,
      pageName: figma.currentPage.name,
      width: Math.round(root.width || 0),
      height: Math.round(root.height || 0),
      canvasPos,
      extractedAt: new Date().toISOString(),
    };
    if (enclosingSection) {
      bundleMeta.sectionId = enclosingSection.sectionId;
      bundleMeta.sectionName = enclosingSection.sectionName;
    }
    if (prototypeLinks.length > 0) {
      bundleMeta.prototypeLinks = prototypeLinks;
    }

    const assets = Array.from(assetsByKey.values()).map((a) => {
      if (!a || !Object.prototype.hasOwnProperty.call(a, '_assetKey')) return a;
      const clean = Object.assign({}, a);
      delete clean._assetKey;
      return clean;
    });
    return {
      meta: bundleMeta,
      svgExportOptions: svgOpts,
      referencePngBase64: referenceBytes ? uint8ToBase64(referenceBytes) : null,
      rawHtml,
      rawCss,
      ir: irTree,
      componentVariants,
      assets,
    };
  } finally {
    activeTreeMemos = prevMemos;
  }
}

function sendSelectionStatus() {
  const sel = figma.currentPage.selection;
  if (!sel || sel.length === 0) {
    figma.ui.postMessage({ type: 'selection', items: [] });
    return;
  }
  const items = sel.map((n) => ({
    id: n.id,
    name: n.name,
    type: n.type,
    variantCount:
      n.type === 'COMPONENT_SET' && Array.isArray(n.children)
        ? n.children.filter((c) => c.visible !== false).length
        : 0,
    width: Math.round(n.width || 0),
    height: Math.round(n.height || 0),
  }));
  figma.ui.postMessage({ type: 'selection', items });
}

figma.on('selectionchange', sendSelectionStatus);
sendSelectionStatus();

function cleanVariantLabel(rawName, fallback) {
  const s = String(rawName || '').trim();
  if (!s) return fallback;
  const parts = s
    .split(',')
    .map((p) => {
      const eq = p.indexOf('=');
      return (eq >= 0 ? p.slice(eq + 1) : p).trim();
    })
    .filter(Boolean);
  return parts.length ? parts.join(' · ') : s;
}

const pendingBundleAcks = new Map();

function settlePendingBundleAck(index, result) {
  const entry = pendingBundleAcks.get(index);
  if (!entry) return;
  pendingBundleAcks.delete(index);
  if (entry.timer) clearTimeout(entry.timer);
  entry.resolve(result);
}

function clearPendingBundleAcks(reason) {
  for (const [idx, entry] of pendingBundleAcks.entries()) {
    if (entry.timer) clearTimeout(entry.timer);
    entry.resolve({ ok: false, error: reason || 'Hủy tác vụ cũ.' });
    pendingBundleAcks.delete(idx);
  }
}

function waitBundleAck(index, timeoutMs = 120000) {
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      settlePendingBundleAck(index, {
        ok: false,
        error: 'Quá thời gian chờ Desktop App phản hồi (timeout).',
      });
    }, timeoutMs);
    pendingBundleAcks.set(index, { resolve, timer });
  });
}

figma.ui.onmessage = async (msg) => {
  if (msg.type === 'bundle-ack') {
    settlePendingBundleAck(msg.index, { ok: msg.ok !== false, error: msg.error || '' });
    return;
  }

  if (msg.type === 'extract') {
    clearPendingBundleAcks('Bắt đầu phiên trích xuất mới.');
    const batchCache = createBatchCache();
    try {
      const sel = figma.currentPage.selection;
      if (!sel || sel.length === 0) {
        throw new Error('Hay chon it nhat 1 Frame hoac Component trong Figma.');
      }

      const queue = [];
      for (const node of sel) {
        if (node.type === 'COMPONENT_SET' && Array.isArray(node.children)) {
          let variants = node.children.filter((c) => c.visible !== false);
          if (variants.length > 0) {
            const defVar = node.defaultVariant && node.defaultVariant.visible !== false ? node.defaultVariant : variants[0];
            if (defVar && defVar.id !== variants[0].id) {
              variants = [defVar, ...variants.filter((v) => v.id !== defVar.id)];
            }
            const baseNode = variants[0];
            for (let vi = 0; vi < variants.length; vi++) {
              const v = variants[vi];
              queue.push({
                node: v,
                displayName:
                  vi === 0
                    ? node.name
                    : `${node.name} (${cleanVariantLabel(v.name, 'State ' + (vi + 1))})`,
                stateLabel: cleanVariantLabel(v.name, vi === 0 ? 'Mặc định' : `Trạng thái ${vi + 1}`),
                variantOfNodeId: vi === 0 ? '' : baseNode.id,
              });
            }
            continue;
          }
        }
        queue.push({
          node,
          displayName: node.name,
          stateLabel: '',
          variantOfNodeId: '',
        });
      }

      if (msg.asStatesOfFirst && queue.length > 1 && !msg.targetParentScreenId) {
        const firstId = queue[0].node.id;
        if (!queue[0].stateLabel) queue[0].stateLabel = 'Mặc định';
        for (let qi = 1; qi < queue.length; qi++) {
          if (!queue[qi].variantOfNodeId) queue[qi].variantOfNodeId = firstId;
          if (!queue[qi].stateLabel) queue[qi].stateLabel = queue[qi].displayName;
        }
      }

      figma.ui.postMessage({ type: 'batch-start', total: queue.length, autoSend: !!msg.autoSend });

      let inFlightAckPromise = null;
      let abortedByUi = false;
      for (let i = 0; i < queue.length; i++) {
        const entry = queue[i];
        figma.ui.postMessage({
          type: 'status',
          busy: true,
          text: `Đang trích xuất (${i + 1}/${queue.length}): ${entry.displayName}...`,
        });
        const bundle = await extractNodeBundle(entry.node, msg.svgExportOptions, batchCache);
        bundle.meta.nodeName = entry.displayName;
        if (entry.stateLabel) bundle.meta.stateLabel = entry.stateLabel;
        if (entry.variantOfNodeId) bundle.meta.variantOfNodeId = entry.variantOfNodeId;
        if (msg.targetParentScreenId) {
          bundle.meta.stateOfScreenId = msg.targetParentScreenId;
          if (!bundle.meta.stateLabel) bundle.meta.stateLabel = entry.displayName;
        }

        if (inFlightAckPromise) {
          const prevAck = await inFlightAckPromise;
          inFlightAckPromise = null;
          if (!prevAck.ok) {
            abortedByUi = true;
            break;
          }
        }

        const ackPromise = waitBundleAck(i);
        figma.ui.postMessage({
          type: 'bundle-item',
          index: i,
          total: queue.length,
          autoSend: !!msg.autoSend,
          bundle,
        });

        if (i === 0) {
          const firstAck = await ackPromise;
          if (!firstAck.ok) {
            abortedByUi = true;
            break;
          }
        } else {
          inFlightAckPromise = ackPromise;
        }
      }

      if (!abortedByUi && inFlightAckPromise) {
        const lastAck = await inFlightAckPromise;
        if (!lastAck.ok) abortedByUi = true;
      }

      figma.ui.postMessage({
        type: 'batch-done',
        total: queue.length,
        autoSend: !!msg.autoSend,
        aborted: abortedByUi,
      });
    } catch (err) {
      clearPendingBundleAcks(err && err.message ? err.message : String(err));
      figma.ui.postMessage({
        type: 'error',
        text: err && err.message ? err.message : String(err),
      });
    }
  } else if (msg.type === 'export-svg') {
    try {
      const sel = figma.currentPage.selection;
      if (!sel || sel.length === 0) {
        throw new Error('Hay chon it nhat 1 icon, layer hoac Frame trong Figma.');
      }

      const opts = msg.options || {};
      const targets = [];
      if (opts.extractInnerIcons) {
        for (const node of sel) {
          const found = [];
          collectInnerAssetNodes(node, found);
          if (found.length > 0) {
            for (const f of found) targets.push(f);
          } else {
            targets.push(node);
          }
        }
      } else {
        for (const node of sel) targets.push(node);
      }

      const results = [];
      const seenHashes = new Set();
      const usedFileNames = new Set();
      for (let i = 0; i < targets.length; i++) {
        const node = targets[i];
        figma.ui.postMessage({
          type: 'svg-export-status',
          busy: true,
          text: `Dang export (${i + 1}/${targets.length}): ${node.name}...`,
        });
        const exportOpts = Object.assign({}, opts, {
          allowUiShellUnwrap: Boolean(opts.extractInnerIcons),
        });
        const item = await exportSingleNodeAsset(node, exportOpts);
        if (opts.extractInnerIcons) {
          const dedupKey = `${item.kind}:${item.hash}`;
          if (seenHashes.has(dedupKey)) continue;
          seenHashes.add(dedupKey);
        }
        // Ensure unique fileName in batch
        let candidate = item.fileName;
        if (usedFileNames.has(candidate)) {
          const dot = candidate.lastIndexOf('.');
          const stem = dot >= 0 ? candidate.slice(0, dot) : candidate;
          const ext = dot >= 0 ? candidate.slice(dot) : '';
          let idx = 2;
          while (usedFileNames.has(`${stem}-${idx}${ext}`)) idx += 1;
          candidate = `${stem}-${idx}${ext}`;
          item.fileName = candidate;
        }
        usedFileNames.add(candidate);
        results.push(item);
      }

      figma.ui.postMessage({ type: 'svg-export-result', items: results });
    } catch (err) {
      figma.ui.postMessage({
        type: 'svg-export-error',
        text: err && err.message ? err.message : String(err),
      });
    }
  } else if (msg.type === 'ready') {
    sendSelectionStatus();
  } else if (msg.type === 'notify') {
    figma.notify(msg.text || 'Done');
  }
};
