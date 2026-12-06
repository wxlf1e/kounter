/**
 * Lightweight, zero-dependency, XSS-safe Markdown AST parser for Antigravity Chat.
 * Supports headings, paragraphs, fenced code blocks (including streaming unclosed fences),
 * bullet/ordered lists, blockquotes, horizontal rules, GFM tables, inline bold/italic/code/strike,
 * web URLs, and clickable `file://` links.
 */

export type InlineToken =
  | { kind: 'text'; text: string }
  | { kind: 'code'; text: string }
  | { kind: 'bold'; children: InlineToken[] }
  | { kind: 'italic'; children: InlineToken[] }
  | { kind: 'strike'; children: InlineToken[] }
  | { kind: 'link'; label: string; href: string }
  | { kind: 'file'; label: string; absPath: string; href: string };

export type MdBlock =
  | { kind: 'heading'; level: 1 | 2 | 3 | 4; tokens: InlineToken[] }
  | { kind: 'paragraph'; tokens: InlineToken[] }
  | { kind: 'code'; lang: string; code: string; incomplete?: boolean }
  | { kind: 'quote'; lines: InlineToken[][] }
  | { kind: 'callout'; alertKind: string; lines: InlineToken[][] }
  | { kind: 'hr' }
  | { kind: 'list'; items: { ordered: boolean; marker?: string; tokens: InlineToken[]; indent: number }[] }
  | { kind: 'table'; headers: InlineToken[][]; rows: InlineToken[][][] };

function decodeFileUriToPath(uri: string): string {
  let raw = uri.replace(/^file:\/\//i, '');
  // Drop optional #L10-L20 anchor
  const hashIdx = raw.indexOf('#');
  if (hashIdx >= 0) raw = raw.slice(0, hashIdx);
  try {
    raw = decodeURIComponent(raw);
  } catch {
    // keep raw if malformed percent sequence
  }
  return raw;
}

const INLINE_RE_SOURCE =
  '(`[^`\\n]+`|\\[[^\\]]+\\]\\([^)\\s]+\\)|\\*\\*(?!\\s)(?:(?!\\*\\*)[^\\n])+?(?<!\\s)\\*\\*|~~[^~\\n]+?~~|\\*(?!\\s)[^*\\n]+?(?<!\\s)\\*|https?:\\/\\/[^\\s<>()]+|file:\\/\\/[^\\s<>()]+)';

export function parseInline(text: string, depth = 0): InlineToken[] {
  if (!text) return [];
  if (depth > 3) return [{ kind: 'text', text }];

  const out: InlineToken[] = [];
  let lastIdx = 0;
  // IMPORTANT: Create a fresh RegExp per call so recursive calls (bold/italic/strike)
  // never clobber the outer loop's `lastIndex`.
  const re = new RegExp(INLINE_RE_SOURCE, 'g');

  let m: RegExpExecArray | null;
  while ((m = re.exec(text)) !== null) {
    if (m.index > lastIdx) {
      out.push({ kind: 'text', text: text.slice(lastIdx, m.index) });
    }
    const raw = m[0];
    if (!raw) {
      re.lastIndex++;
      continue;
    }
    if (raw.startsWith('`') && raw.endsWith('`') && raw.length >= 2) {
      out.push({ kind: 'code', text: raw.slice(1, -1) });
    } else if (raw.startsWith('[') && raw.includes('](') && raw.endsWith(')')) {
      const split = raw.indexOf('](');
      const rawLabel = raw.slice(1, split);
      const label = rawLabel.replace(/^`(.+)`$/, '$1');
      const href = raw.slice(split + 2, -1);
      if (/^file:\/\//i.test(href)) {
        out.push({ kind: 'file', label: label || decodeFileUriToPath(href).split('/').pop() || href, absPath: decodeFileUriToPath(href), href });
      } else if (/^https?:\/\//i.test(href)) {
        out.push({ kind: 'link', label: label || href, href });
      } else {
        out.push({ kind: 'text', text: label || raw });
      }
    } else if (raw.startsWith('**') && raw.endsWith('**') && raw.length > 4) {
      out.push({ kind: 'bold', children: parseInline(raw.slice(2, -2), depth + 1) });
    } else if (raw.startsWith('~~') && raw.endsWith('~~') && raw.length > 4) {
      out.push({ kind: 'strike', children: parseInline(raw.slice(2, -2), depth + 1) });
    } else if (raw.startsWith('*') && raw.endsWith('*') && raw.length > 2) {
      out.push({ kind: 'italic', children: parseInline(raw.slice(1, -1), depth + 1) });
    } else if (/^file:\/\//i.test(raw)) {
      const cleaned = raw.replace(/[.,;:!?]+$/, '');
      const trail = raw.slice(cleaned.length);
      const absPath = decodeFileUriToPath(cleaned);
      const base = absPath.split('/').filter(Boolean).pop() || absPath;
      out.push({ kind: 'file', label: base, absPath, href: cleaned });
      if (trail) out.push({ kind: 'text', text: trail });
    } else if (/^https?:\/\//i.test(raw)) {
      const cleaned = raw.replace(/[.,;:!?]+$/, '');
      const trail = raw.slice(cleaned.length);
      out.push({ kind: 'link', label: cleaned, href: cleaned });
      if (trail) out.push({ kind: 'text', text: trail });
    } else {
      out.push({ kind: 'text', text: raw });
    }
    lastIdx = m.index + raw.length;
  }

  if (lastIdx < text.length) {
    out.push({ kind: 'text', text: text.slice(lastIdx) });
  }
  return out;
}

function isTableSeparator(line: string): boolean {
  const t = line.trim();
  if (!t.includes('|') || !t.includes('-')) return false;
  const cells = splitTableRow(t);
  return cells.length > 0 && cells.every((c) => /^:?-{2,}:?$/.test(c.trim()));
}

function splitTableRow(line: string): string[] {
  let t = line.trim();
  if (t.startsWith('|')) t = t.slice(1);
  if (t.endsWith('|')) t = t.slice(0, -1);
  return t.split('|').map((c) => c.trim());
}

const UL_RE = /^(\s*)[-*+•]\s+(.*)$/;
const OL_RE = /^(\s*)(\d+)\.\s+(.*)$/;
const HEADING_RE = /^(#{1,4})\s+(.*)$/;
const HR_RE = /^\s*(?:-{3,}|\*{3,}|_{3,})\s*$/;

export function parseMarkdown(source: string): MdBlock[] {
  if (!source) return [];
  const lines = source.replace(/\r\n/g, '\n').split('\n');
  const blocks: MdBlock[] = [];
  let i = 0;

  while (i < lines.length) {
    const startI = i;
    const line = lines[i];
    const trimmed = line.trim();

    if (!trimmed) {
      i++;
      continue;
    }

    // 1. Fenced code block (```lang ... ```)
    const fenceMatch = /^(`{3,}|~{3,})\s*([A-Za-z0-9_+-]*)\s*$/.exec(trimmed);
    if (fenceMatch) {
      const fenceChar = fenceMatch[1][0];
      const fenceLen = fenceMatch[1].length;
      const lang = fenceMatch[2] || '';
      const codeLines: string[] = [];
      let closed = false;
      i++;
      while (i < lines.length) {
        const cur = lines[i].trim();
        if (cur.startsWith(fenceChar.repeat(fenceLen)) && cur.replaceAll(fenceChar, '').trim() === '') {
          closed = true;
          i++;
          break;
        }
        codeLines.push(lines[i]);
        i++;
      }
      blocks.push({ kind: 'code', lang, code: codeLines.join('\n'), incomplete: !closed });
      continue;
    }

    // 2. Horizontal rule
    if (HR_RE.test(trimmed)) {
      blocks.push({ kind: 'hr' });
      i++;
      continue;
    }

    // 3. Heading
    const hm = HEADING_RE.exec(trimmed);
    if (hm) {
      const level = Math.min(4, Math.max(1, hm[1].length)) as 1 | 2 | 3 | 4;
      blocks.push({ kind: 'heading', level, tokens: parseInline(hm[2].trim()) });
      i++;
      continue;
    }

    // 4. Blockquote & LearnHarness Key-Idea Callout (> [!IMPORTANT], > [!NOTE], ...)
    if (trimmed.startsWith('>')) {
      const rawQuoteLines: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith('>')) {
        const content = lines[i].trim().replace(/^>\s?/, '');
        rawQuoteLines.push(content);
        i++;
      }
      const firstNonEmptyIdx = rawQuoteLines.findIndex((l) => l.trim().length > 0);
      const alertMatch =
        firstNonEmptyIdx >= 0
          ? /^\[!(note|tip|important|warning|caution)\]\s*(.*)$/i.exec(rawQuoteLines[firstNonEmptyIdx].trim())
          : null;
      if (alertMatch) {
        const alertKind = alertMatch[1].toLowerCase();
        const trailing = alertMatch[2].trim();
        const bodyLines: InlineToken[][] = [];
        if (trailing) bodyLines.push(parseInline(trailing));
        for (let qi = firstNonEmptyIdx + 1; qi < rawQuoteLines.length; qi++) {
          const c = rawQuoteLines[qi].trim();
          if (c) bodyLines.push(parseInline(c));
        }
        if (bodyLines.length > 0) {
          blocks.push({ kind: 'callout', alertKind, lines: bodyLines });
        }
      } else {
        const qLines = rawQuoteLines
          .map((c) => c.trim())
          .filter((c) => c.length > 0)
          .map((c) => parseInline(c));
        if (qLines.length > 0) blocks.push({ kind: 'quote', lines: qLines });
      }
      continue;
    }

    // 5. Table
    if (trimmed.includes('|') && i + 1 < lines.length && isTableSeparator(lines[i + 1])) {
      const headerCells = splitTableRow(trimmed).map((c) => parseInline(c));
      i += 2;
      const rows: InlineToken[][][] = [];
      while (i < lines.length) {
        const r = lines[i].trim();
        if (!r || !r.includes('|')) break;
        rows.push(splitTableRow(r).map((c) => parseInline(c)));
        i++;
      }
      blocks.push({ kind: 'table', headers: headerCells, rows });
      continue;
    }

    // 6. Unordered or Ordered List (supports nested/mixed sub-bullets cleanly)
    const ulFirst = UL_RE.exec(line);
    const olFirst = OL_RE.exec(line);
    if (ulFirst || olFirst) {
      const items: { ordered: boolean; marker?: string; tokens: InlineToken[]; indent: number }[] = [];
      while (i < lines.length) {
        const cur = lines[i];
        const olM = OL_RE.exec(cur);
        const ulM = olM ? null : UL_RE.exec(cur);
        if (olM) {
          const indent = Math.min(3, Math.floor(olM[1].length / 2));
          items.push({ ordered: true, marker: olM[2], tokens: parseInline(olM[3]), indent });
          i++;
        } else if (ulM) {
          const indent = Math.min(3, Math.floor(ulM[1].length / 2));
          items.push({ ordered: false, tokens: parseInline(ulM[2]), indent });
          i++;
        } else if (cur.trim() === '') {
          // Allow single blank line between list items if next line continues a list
          const next = lines[i + 1] ?? '';
          if (OL_RE.test(next) || UL_RE.test(next)) {
            i++;
          } else {
            break;
          }
        } else if (/^\s{2,}\S/.test(cur) && items.length > 0) {
          // Continuation line of previous list item
          const prev = items[items.length - 1];
          prev.tokens = [...prev.tokens, { kind: 'text', text: ' ' }, ...parseInline(cur.trim())];
          i++;
        } else {
          break;
        }
      }
      blocks.push({ kind: 'list', items });
      continue;
    }

    // 7. Paragraph (consume until blank line or structural block)
    const paraLines: string[] = [];
    while (i < lines.length) {
      const cur = lines[i];
      const t = cur.trim();
      if (
        !t ||
        /^(`{3,}|~{3,})/.test(t) ||
        HEADING_RE.test(t) ||
        HR_RE.test(t) ||
        t.startsWith('>') ||
        UL_RE.test(cur) ||
        OL_RE.test(cur) ||
        (t.includes('|') && i + 1 < lines.length && isTableSeparator(lines[i + 1]))
      ) {
        break;
      }
      paraLines.push(t);
      i++;
    }
    if (paraLines.length > 0) {
      blocks.push({ kind: 'paragraph', tokens: parseInline(paraLines.join('\n')) });
    } else if (i === startI) {
      i++;
    }
  }

  return blocks;
}
