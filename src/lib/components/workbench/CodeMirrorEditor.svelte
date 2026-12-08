<script lang="ts">
  import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
  import { HighlightStyle, bracketMatching, indentOnInput, syntaxHighlighting } from '@codemirror/language';
  import { highlightSelectionMatches, search, searchKeymap } from '@codemirror/search';
  import {
    Compartment,
    EditorState,
    RangeSet,
    RangeSetBuilder,
    StateEffect,
    StateField,
    type Extension,
  } from '@codemirror/state';
  import {
    EditorView,
    GutterMarker,
    drawSelection,
    gutter,
    highlightActiveLine,
    highlightActiveLineGutter,
    keymap,
    lineNumbers,
  } from '@codemirror/view';
  import { tags as t } from '@lezer/highlight';
  import { onDestroy, onMount } from 'svelte';
  import { computeLineDiff, type DiffHunk, type LineDiffKind } from '../../lineDiff';
  import { ui } from '../../stores/ui.svelte';

  export interface EditorDiffSummary {
    hunkCount: number;
    added: number;
    modified: number;
    deleted: number;
  }

  export interface EditorSelectionSnippet {
    startLine: number;
    endLine: number;
    text: string;
  }

  interface Props {
    /** Unique document identity (`relPath#reloadSeq`) — preserves undo/cursor per tab via EditorState cache. */
    docKey: string;
    initialValue: string;
    savedValue: string;
    /** Git HEAD baseline (or initial opened content if non-git folder) for live Git Diff Gutter. */
    diffBaseline: string;
    language: string;
    readonly?: boolean;
    targetLine?: number;
    targetLineSeq?: number;
    autoJumpFirstChange?: boolean;
    onDirtyChange?: (dirty: boolean) => void;
    onDiffSummary?: (summary: EditorDiffSummary) => void;
    onSelectionChange?: (sel: EditorSelectionSnippet | null) => void;
    onSave?: () => void;
  }

  let {
    docKey,
    initialValue,
    savedValue,
    diffBaseline,
    language,
    readonly = false,
    targetLine,
    targetLineSeq = 0,
    autoJumpFirstChange = false,
    onDirtyChange,
    onDiffSummary,
    onSelectionChange,
    onSave,
  }: Props = $props();

  // --- Native CodeMirror 6 Git Diff Gutter markers ---
  class GitBarMarker extends GutterMarker {
    kind: LineDiffKind;
    constructor(kind: LineDiffKind) {
      super();
      this.kind = kind;
    }
    toDOM(): HTMLElement {
      const el = document.createElement('div');
      el.className = `cm-git-bar cm-git-bar-${this.kind}`;
      if (this.kind === 'added') {
        el.title = 'Dòng mới thêm so với Git HEAD';
      } else if (this.kind === 'modified') {
        el.title = 'Dòng đã sửa so với Git HEAD';
      } else {
        el.title = 'Có dòng đã xóa tại đây so với Git HEAD';
      }
      return el;
    }
  }

  class GitSpacerMarker extends GutterMarker {
    toDOM(): HTMLElement {
      const el = document.createElement('div');
      el.className = 'cm-git-bar cm-git-bar-spacer';
      return el;
    }
  }

  const ADDED_MARKER = new GitBarMarker('added');
  const MODIFIED_MARKER = new GitBarMarker('modified');
  const DELETED_MARKER = new GitBarMarker('deleted');
  const SPACER_MARKER = new GitSpacerMarker();

  const setGitMarkersEffect = StateEffect.define<RangeSet<GutterMarker>>();

  const gitGutterField = StateField.define<RangeSet<GutterMarker>>({
    create: () => RangeSet.empty,
    update(markers, tr) {
      let next = markers.map(tr.changes);
      for (const eff of tr.effects) {
        if (eff.is(setGitMarkersEffect)) {
          next = eff.value;
        }
      }
      return next;
    },
  });

  const gitGutterExtension: Extension = [
    gitGutterField,
    gutter({
      class: 'cm-git-gutter',
      markers: (v) => v.state.field(gitGutterField),
      initialSpacer: () => SPACER_MARKER,
    }),
  ];

  let hostEl = $state<HTMLDivElement | null>(null);
  let view: EditorView | null = null;
  let activeKey = '';
  let lastReportedDirty = false;
  let savedBaseline = '';
  let currentDiffBaseline = '';
  let currentHunks: DiffHunk[] = [];
  let hunkCursor = -1;
  let diffTimer: ReturnType<typeof setTimeout> | null = null;
  let selTimer: ReturnType<typeof setTimeout> | null = null;

  // Per-tab EditorState cache (capped at 16 tabs so RAM stays strictly bounded)
  const MAX_STATE_CACHE = 16;
  const stateCache = new Map<string, EditorState>();

  const langCompartment = new Compartment();
  const themeCompartment = new Compartment();
  const readonlyCompartment = new Compartment();
  const langCache = new Map<string, Extension>();
  let langSeq = 0;

  async function loadLanguageExtension(lang: string): Promise<Extension> {
    const cached = langCache.get(lang);
    if (cached) return cached;
    let ext: Extension = [];
    switch (lang) {
      case 'typescript': {
        const { javascript } = await import('@codemirror/lang-javascript');
        ext = javascript({ typescript: true, jsx: false });
        break;
      }
      case 'tsx': {
        const { javascript } = await import('@codemirror/lang-javascript');
        ext = javascript({ typescript: true, jsx: true });
        break;
      }
      case 'javascript': {
        const { javascript } = await import('@codemirror/lang-javascript');
        ext = javascript({ typescript: false, jsx: false });
        break;
      }
      case 'jsx': {
        const { javascript } = await import('@codemirror/lang-javascript');
        ext = javascript({ typescript: false, jsx: true });
        break;
      }
      case 'html': {
        const { html } = await import('@codemirror/lang-html');
        ext = html();
        break;
      }
      case 'css': {
        const { css } = await import('@codemirror/lang-css');
        ext = css();
        break;
      }
      case 'json': {
        const { json } = await import('@codemirror/lang-json');
        ext = json();
        break;
      }
      case 'rust': {
        const { rust } = await import('@codemirror/lang-rust');
        ext = rust();
        break;
      }
      case 'markdown': {
        const { markdown } = await import('@codemirror/lang-markdown');
        ext = markdown();
        break;
      }
      default:
        return [];
    }
    langCache.set(lang, ext);
    return ext;
  }

  function ensureLanguageLoaded(lang: string, expectedKey: string): void {
    if (!lang || langCache.has(lang)) return;
    const seq = ++langSeq;
    void loadLanguageExtension(lang)
      .then((ext) => {
        if (!view || seq !== langSeq || activeKey !== expectedKey) return;
        view.dispatch({ effects: langCompartment.reconfigure(ext) });
      })
      .catch(() => {
        // Plain-text editing still works if grammar chunk fails
      });
  }

  function buildThemeExtension(isDark: boolean): Extension {
    const baseTheme = EditorView.theme(
      {
        '&': {
          height: '100%',
          backgroundColor: 'var(--bg)',
          color: 'var(--fg)',
          fontFamily: 'var(--font-mono)',
          fontSize: '12.5px',
          lineHeight: '1.55',
        },
        '.cm-scroller': {
          overflow: 'auto',
          fontFamily: 'var(--font-mono)',
        },
        '.cm-content': {
          caretColor: 'var(--fg-strong)',
          padding: '10px 0 60px 0',
        },
        '.cm-cursor, .cm-dropCursor': {
          borderLeftColor: 'var(--fg-strong)',
          borderLeftWidth: '2px',
        },
        '&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection': {
          backgroundColor: 'var(--surface-3)',
        },
        '.cm-gutters': {
          backgroundColor: 'var(--bg)',
          color: 'var(--fg-muted)',
          borderRight: '1px solid var(--line)',
          minWidth: '52px',
        },
        '.cm-git-gutter': {
          width: '8px',
          minWidth: '8px',
          paddingLeft: '2px',
        },
        '.cm-git-bar': {
          width: '3px',
          height: '100%',
          borderRadius: '1px',
        },
        '.cm-git-bar-spacer': {
          opacity: '0',
        },
        '.cm-git-bar-added': {
          backgroundColor: 'var(--success)',
        },
        '.cm-git-bar-modified': {
          backgroundColor: 'var(--warning)',
        },
        '.cm-git-bar-deleted': {
          backgroundColor: 'transparent',
          borderBottom: '3px solid var(--danger)',
          width: '6px',
          borderRadius: '0',
        },
        '.cm-activeLineGutter': {
          backgroundColor: 'var(--surface)',
          color: 'var(--fg-strong)',
        },
        '.cm-activeLine': {
          backgroundColor: 'color-mix(in srgb, var(--surface-2) 55%, transparent)',
        },
        '.cm-panels': {
          backgroundColor: 'var(--surface)',
          color: 'var(--fg)',
          borderBottom: '1px solid var(--line)',
        },
        '.cm-searchMatch': {
          backgroundColor: 'color-mix(in srgb, var(--warning) 28%, transparent)',
        },
        '.cm-searchMatch.cm-searchMatch-selected': {
          backgroundColor: 'color-mix(in srgb, var(--warning) 55%, transparent)',
        },
        '.cm-textfield': {
          backgroundColor: 'var(--bg)',
          color: 'var(--fg-strong)',
          border: '1px solid var(--line)',
          borderRadius: '4px',
        },
        '.cm-button': {
          backgroundImage: 'none',
          backgroundColor: 'var(--surface-2)',
          color: 'var(--fg-strong)',
          border: '1px solid var(--line)',
          borderRadius: '4px',
        },
      },
      { dark: isDark },
    );

    const hlStyle = HighlightStyle.define(
      isDark
        ? [
            { tag: [t.comment, t.lineComment, t.blockComment], color: '#7a7a7a', fontStyle: 'italic' },
            { tag: [t.keyword, t.controlKeyword, t.operatorKeyword, t.definitionKeyword], color: '#c4a7e7' },
            { tag: [t.string, t.special(t.string), t.attributeValue], color: '#9ccfd8' },
            { tag: [t.number, t.bool, t.null, t.atom], color: '#f6c177' },
            { tag: [t.typeName, t.className, t.tagName], color: '#ebbcba' },
            { tag: [t.propertyName, t.attributeName], color: '#c6d0f5' },
            { tag: [t.function(t.variableName), t.definition(t.variableName)], color: '#e6e6e6' },
            { tag: [t.punctuation, t.bracket, t.operator], color: '#9c9c9c' },
          ]
        : [
            { tag: [t.comment, t.lineComment, t.blockComment], color: '#737373', fontStyle: 'italic' },
            { tag: [t.keyword, t.controlKeyword, t.operatorKeyword, t.definitionKeyword], color: '#7c3aed' },
            { tag: [t.string, t.special(t.string), t.attributeValue], color: '#0f766e' },
            { tag: [t.number, t.bool, t.null, t.atom], color: '#b45309' },
            { tag: [t.typeName, t.className, t.tagName], color: '#be123c' },
            { tag: [t.propertyName, t.attributeName], color: '#1d4ed8' },
            { tag: [t.function(t.variableName), t.definition(t.variableName)], color: '#111827' },
            { tag: [t.punctuation, t.bracket, t.operator], color: '#525252' },
          ],
    );

    return [baseTheme, syntaxHighlighting(hlStyle)];
  }

  function applyGitGutterNow(jumpFirst = false): void {
    if (!view) return;
    const docText = view.state.doc.toString();
    const res = computeLineDiff(currentDiffBaseline, docText);
    currentHunks = res.hunks;
    if (hunkCursor >= currentHunks.length) hunkCursor = -1;

    const builder = new RangeSetBuilder<GutterMarker>();
    const totalLines = view.state.doc.lines;
    const sortedLines = Array.from(res.markers.entries()).sort((a, b) => a[0] - b[0]);
    for (const [ln, kind] of sortedLines) {
      if (ln < 1 || ln > totalLines) continue;
      const lineFrom = view.state.doc.line(ln).from;
      const marker =
        kind === 'added' ? ADDED_MARKER : kind === 'modified' ? MODIFIED_MARKER : DELETED_MARKER;
      builder.add(lineFrom, lineFrom, marker);
    }
    view.dispatch({ effects: setGitMarkersEffect.of(builder.finish()) });
    onDiffSummary?.({
      hunkCount: res.hunks.length,
      added: res.added,
      modified: res.modified,
      deleted: res.deleted,
    });
    if (jumpFirst && res.hunks.length > 0) {
      hunkCursor = 0;
      jumpToLine(res.hunks[0].startLine);
    }
  }

  function scheduleGitGutterUpdate(): void {
    if (diffTimer) clearTimeout(diffTimer);
    diffTimer = setTimeout(() => {
      diffTimer = null;
      applyGitGutterNow(false);
    }, 180);
  }

  function emitSelection(state: EditorState): void {
    const sel = state.selection.main;
    if (sel.empty || sel.to - sel.from < 2) {
      onSelectionChange?.(null);
      return;
    }
    const startLine = state.doc.lineAt(sel.from).number;
    const endLine = state.doc.lineAt(sel.to).number;
    const text = state.sliceDoc(sel.from, Math.min(sel.to, sel.from + 4000));
    if (!text.trim()) {
      onSelectionChange?.(null);
      return;
    }
    onSelectionChange?.({ startLine, endLine, text });
  }

  function createState(docText: string, lang: string, isDark: boolean, ro: boolean): EditorState {
    const saveKeymap = keymap.of([
      {
        key: 'Mod-s',
        run: () => {
          onSave?.();
          return true;
        },
      },
    ]);

    return EditorState.create({
      doc: docText,
      extensions: [
        lineNumbers(),
        gitGutterExtension,
        highlightActiveLineGutter(),
        highlightActiveLine(),
        drawSelection(),
        history(),
        bracketMatching(),
        indentOnInput(),
        search({ top: true }),
        highlightSelectionMatches(),
        saveKeymap,
        keymap.of([indentWithTab, ...defaultKeymap, ...historyKeymap, ...searchKeymap]),
        langCompartment.of(langCache.get(lang) ?? []),
        themeCompartment.of(buildThemeExtension(isDark)),
        readonlyCompartment.of(EditorState.readOnly.of(ro)),
        EditorView.updateListener.of((upd) => {
          if (upd.docChanged) {
            // O(1) fast-path: avoid `doc.toString()` on every keystroke!
            let dirty: boolean;
            if (upd.state.doc.length !== savedBaseline.length) {
              dirty = true;
            } else {
              dirty = upd.state.doc.toString() !== savedBaseline;
            }
            if (dirty !== lastReportedDirty) {
              lastReportedDirty = dirty;
              onDirtyChange?.(dirty);
            }
            scheduleGitGutterUpdate();
          }
          if (upd.selectionSet || upd.docChanged) {
            if (selTimer) clearTimeout(selTimer);
            const st = upd.state;
            selTimer = setTimeout(() => {
              selTimer = null;
              emitSelection(st);
            }, 60);
          }
        }),
      ],
    });
  }

  function jumpToLine(ln: number | undefined): void {
    if (!view || !ln || ln < 1) return;
    const clamped = Math.min(ln, view.state.doc.lines);
    const lineInfo = view.state.doc.line(clamped);
    view.dispatch({
      selection: { anchor: lineInfo.from },
      effects: EditorView.scrollIntoView(lineInfo.from, { y: 'center' }),
    });
    view.focus();
  }

  /** Jumps to next/previous changed Git hunk and returns 1-based hunk index (or 0 if none). */
  export function jumpToChange(dir: 1 | -1 | 'first'): number {
    if (!view || currentHunks.length === 0) return 0;
    if (dir === 'first') {
      hunkCursor = 0;
    } else if (hunkCursor < 0) {
      const curLine = view.state.doc.lineAt(view.state.selection.main.head).number;
      if (dir === 1) {
        const idx = currentHunks.findIndex((h) => h.startLine > curLine);
        hunkCursor = idx >= 0 ? idx : 0;
      } else {
        let idx = -1;
        for (let i = currentHunks.length - 1; i >= 0; i -= 1) {
          if (currentHunks[i].startLine < curLine) {
            idx = i;
            break;
          }
        }
        hunkCursor = idx >= 0 ? idx : currentHunks.length - 1;
      }
    } else {
      hunkCursor = (hunkCursor + dir + currentHunks.length) % currentHunks.length;
    }
    jumpToLine(currentHunks[hunkCursor].startLine);
    return hunkCursor + 1;
  }

  /** Reads full document content ONLY when caller explicitly saves or switches to Diff view. */
  export function getContent(): string {
    return view ? view.state.doc.toString() : initialValue;
  }

  /** Updates the saved baseline after ⌘S without resetting undo history or cursor. */
  export function markSaved(savedText: string, nextDiffBaseline?: string): void {
    savedBaseline = savedText;
    lastReportedDirty = false;
    if (nextDiffBaseline !== undefined) {
      currentDiffBaseline = nextDiffBaseline;
    }
    applyGitGutterNow(false);
  }

  /** Releases cached EditorState when a tab is closed so RAM stays clean. */
  export function evictKeyPrefix(relPath: string): void {
    const prefix = `${relPath}#`;
    for (const k of stateCache.keys()) {
      if (k === relPath || k.startsWith(prefix)) {
        stateCache.delete(k);
      }
    }
  }

  function storeCurrentState(): void {
    if (!view || !activeKey) return;
    stateCache.delete(activeKey);
    stateCache.set(activeKey, view.state);
    while (stateCache.size > MAX_STATE_CACHE) {
      const oldest = stateCache.keys().next().value;
      if (oldest !== undefined) stateCache.delete(oldest);
      else break;
    }
  }

  onMount(() => {
    if (!hostEl) return;
    activeKey = docKey;
    savedBaseline = savedValue;
    currentDiffBaseline = diffBaseline;
    lastReportedDirty = initialValue !== savedValue;
    const state = createState(initialValue, language, ui.theme === 'dark', readonly);
    view = new EditorView({ state, parent: hostEl });
    ensureLanguageLoaded(language, activeKey);
    const shouldAutoJump = autoJumpFirstChange && (!targetLine || targetLine <= 1);
    applyGitGutterNow(shouldAutoJump);
    if (targetLine && targetLine > 1) {
      jumpToLine(targetLine);
    }
  });

  onDestroy(() => {
    if (diffTimer) clearTimeout(diffTimer);
    if (selTimer) clearTimeout(selTimer);
    stateCache.clear();
    view?.destroy();
    view = null;
  });

  // Switch EditorState cleanly when changing tabs or reverting/reloading from disk
  $effect(() => {
    const nextKey = docKey;
    const nextInit = initialValue;
    const nextSaved = savedValue;
    const nextDiffBase = diffBaseline;
    const nextLang = language;
    const nextRo = readonly;
    const isDark = ui.theme === 'dark';
    const shouldAutoJump = autoJumpFirstChange && (!targetLine || targetLine <= 1);
    if (!view) return;
    if (nextKey === activeKey) {
      savedBaseline = nextSaved;
      if (currentDiffBaseline !== nextDiffBase) {
        currentDiffBaseline = nextDiffBase;
        applyGitGutterNow(false);
      }
      return;
    }

    storeCurrentState();
    activeKey = nextKey;
    savedBaseline = nextSaved;
    currentDiffBaseline = nextDiffBase;
    hunkCursor = -1;
    onSelectionChange?.(null);

    const cached = stateCache.get(nextKey);
    if (cached) {
      view.setState(cached);
      view.dispatch({
        effects: [
          themeCompartment.reconfigure(buildThemeExtension(isDark)),
          readonlyCompartment.reconfigure(EditorState.readOnly.of(nextRo)),
        ],
      });
      const isDirty =
        cached.doc.length !== nextSaved.length || cached.doc.toString() !== nextSaved;
      lastReportedDirty = isDirty;
    } else {
      const fresh = createState(nextInit, nextLang, isDark, nextRo);
      view.setState(fresh);
      lastReportedDirty = nextInit !== nextSaved;
    }
    ensureLanguageLoaded(nextLang, nextKey);
    applyGitGutterNow(shouldAutoJump);
  });

  // Sync dark/light theme without recreating state
  $effect(() => {
    const isDark = ui.theme === 'dark';
    if (!view) return;
    view.dispatch({ effects: themeCompartment.reconfigure(buildThemeExtension(isDark)) });
  });

  // Sync readonly flag
  $effect(() => {
    const ro = readonly;
    if (!view) return;
    view.dispatch({ effects: readonlyCompartment.reconfigure(EditorState.readOnly.of(ro)) });
  });

  // Jump to requested target line
  $effect(() => {
    void targetLineSeq;
    const ln = targetLine;
    if (ln && ln > 0) {
      jumpToLine(ln);
    }
  });
</script>

<div bind:this={hostEl} class="h-full w-full overflow-hidden bg-bg"></div>
