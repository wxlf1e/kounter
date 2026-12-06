import hljs from 'highlight.js/lib/core';
import bash from 'highlight.js/lib/languages/bash';
import css from 'highlight.js/lib/languages/css';
import dart from 'highlight.js/lib/languages/dart';
import diff from 'highlight.js/lib/languages/diff';
import java from 'highlight.js/lib/languages/java';
import javascript from 'highlight.js/lib/languages/javascript';
import json from 'highlight.js/lib/languages/json';
import markdown from 'highlight.js/lib/languages/markdown';
import powershell from 'highlight.js/lib/languages/powershell';
import python from 'highlight.js/lib/languages/python';
import rust from 'highlight.js/lib/languages/rust';
import scss from 'highlight.js/lib/languages/scss';
import sql from 'highlight.js/lib/languages/sql';
import typescript from 'highlight.js/lib/languages/typescript';
import xml from 'highlight.js/lib/languages/xml';
import yaml from 'highlight.js/lib/languages/yaml';

hljs.registerLanguage('typescript', typescript);
hljs.registerLanguage('javascript', javascript);
hljs.registerLanguage('css', css);
hljs.registerLanguage('scss', scss);
hljs.registerLanguage('xml', xml);
hljs.registerLanguage('json', json);
hljs.registerLanguage('rust', rust);
hljs.registerLanguage('bash', bash);
hljs.registerLanguage('python', python);
hljs.registerLanguage('sql', sql);
hljs.registerLanguage('yaml', yaml);
hljs.registerLanguage('diff', diff);
hljs.registerLanguage('markdown', markdown);
hljs.registerLanguage('java', java);
hljs.registerLanguage('dart', dart);
hljs.registerLanguage('powershell', powershell);

const LANG_ALIAS: Record<string, string> = {
  ts: 'typescript',
  tsx: 'typescript',
  mts: 'typescript',
  js: 'javascript',
  jsx: 'javascript',
  mjs: 'javascript',
  html: 'xml',
  svelte: 'xml',
  svg: 'xml',
  vue: 'xml',
  sh: 'bash',
  shell: 'bash',
  zsh: 'bash',
  rs: 'rust',
  py: 'python',
  yml: 'yaml',
  md: 'markdown',
  ps1: 'powershell',
  patch: 'diff',
};

function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

const MAX_HL_CACHE = 100;
const MAX_HL_CACHE_CODE_LEN = 12_000;
const hlCache = new Map<string, string>();

/**
 * Synchronously syntax-highlights code using tree-shaken highlight.js core,
 * backed by a bounded LRU cache so streaming/scrolling never re-highlights old turns.
 * Safe against XSS: highlight.js escapes HTML entities in all output spans.
 */
export function highlightCode(code: string, lang: string): string {
  if (!code) return '';
  if (code.length > 28_000) return escapeHtml(code);
  const norm = lang.trim().toLowerCase();
  const resolved = LANG_ALIAS[norm] ?? norm;
  if (!resolved || !hljs.getLanguage(resolved)) {
    return escapeHtml(code);
  }

  const cacheable = code.length <= MAX_HL_CACHE_CODE_LEN;
  const cacheKey = cacheable ? `${resolved}\0${code}` : '';
  if (cacheable) {
    const hit = hlCache.get(cacheKey);
    if (hit !== undefined) {
      // Refresh LRU recency
      hlCache.delete(cacheKey);
      hlCache.set(cacheKey, hit);
      return hit;
    }
  }

  try {
    const html = hljs.highlight(code, { language: resolved, ignoreIllegals: true }).value;
    if (cacheable) {
      if (hlCache.size >= MAX_HL_CACHE) {
        const oldest = hlCache.keys().next().value;
        if (oldest !== undefined) hlCache.delete(oldest);
      }
      hlCache.set(cacheKey, html);
    }
    return html;
  } catch {
    return escapeHtml(code);
  }
}
