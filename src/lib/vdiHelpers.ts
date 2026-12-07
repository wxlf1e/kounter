import type {
  GitGraphCommit,
  GitGraphFile,
  GitGraphResponse,
  VdiAutoFollowMode,
} from './types';

const RASTER_IMAGE_EXTS = ['.png', '.jpg', '.jpeg', '.webp', '.gif', '.ico', '.bmp'] as const;
export const VDI_CLIPBOARD_LIMIT_BYTES = 145 * 1024;

export interface CommitGraphRowMeta {
  sha: string;
  lane: 0 | 1;
  zone: 'unpacked' | 'packed' | 'base';
  showCheckpointDividerAbove: boolean;
  showBaseDividerAbove: boolean;
  isForkCurveRow: boolean;
  imageCount: number;
  imageBytes: number;
}

export interface CommitGraphLayout {
  hasFork: boolean;
  lastPackedIdx: number;
  rows: CommitGraphRowMeta[];
}

export interface SmartSelectionResult {
  shas: string[];
  includeWt: boolean;
  mode: VdiAutoFollowMode;
  reason: 'incremental' | 'up-to-date' | 'first-pack' | 'checkpoint-out-of-window';
}

export interface SelectionAssetSummary {
  totalFiles: number;
  imageCount: number;
  imageBytes: number;
  imagePaths: string[];
}

export interface VdiRelayStep {
  id: string;
  index: number;
  total: number;
  fileName: string;
  absPath: string;
  sizeBytes: number;
  kind: 'code' | 'code-part' | 'asset';
  title: string;
  subtitle: string;
  withinLimit: boolean;
}

/** Matches `vdi-packager`'s `RASTER_IMAGE_EXTENSIONS`. */
export function isRasterImagePath(filePath: string): boolean {
  const lower = filePath.trim().toLowerCase();
  if (!lower) return false;
  return RASTER_IMAGE_EXTS.some((ext) => lower.endsWith(ext));
}

/** Summarizes non-deleted unique raster images inside a single commit or file list. */
export function summarizeCommitImages(files: GitGraphFile[]): { count: number; totalBytes: number } {
  if (!Array.isArray(files) || files.length === 0) {
    return { count: 0, totalBytes: 0 };
  }
  const seen = new Set<string>();
  let count = 0;
  let totalBytes = 0;
  for (const f of files) {
    if (!f?.path || f.status?.toUpperCase() === 'D') continue;
    if (!isRasterImagePath(f.path)) continue;
    if (seen.has(f.path)) continue;
    seen.add(f.path);
    count += 1;
    if (typeof f.sizeBytes === 'number' && Number.isFinite(f.sizeBytes) && f.sizeBytes > 0) {
      totalBytes += f.sizeBytes;
    }
  }
  return { count, totalBytes };
}

/** Aggregates unique changed files & non-deleted raster images across selected commits and Working Tree. */
export function summarizeSelectionAssets(
  commits: GitGraphCommit[],
  selectedShas: string[],
  includeWorkingTree: boolean,
  wtFiles: GitGraphFile[],
): SelectionAssetSummary {
  const picked = new Set(selectedShas);
  const allFilePaths = new Set<string>();
  const imageSizes = new Map<string, number>();
  const deletedImages = new Set<string>();

  for (const c of commits) {
    if (!picked.has(c.sha)) continue;
    for (const f of c.files ?? []) {
      if (!f?.path) continue;
      allFilePaths.add(f.path);
      if (!isRasterImagePath(f.path)) continue;
      if (f.status?.toUpperCase() === 'D') {
        deletedImages.add(f.path);
        imageSizes.delete(f.path);
      } else {
        deletedImages.delete(f.path);
        if (!imageSizes.has(f.path) || (typeof f.sizeBytes === 'number' && f.sizeBytes > 0)) {
          imageSizes.set(f.path, typeof f.sizeBytes === 'number' ? f.sizeBytes : 0);
        }
      }
    }
  }

  if (includeWorkingTree) {
    for (const f of wtFiles ?? []) {
      if (!f?.path) continue;
      allFilePaths.add(f.path);
      if (!isRasterImagePath(f.path)) continue;
      if (f.status?.toUpperCase() === 'D') {
        deletedImages.add(f.path);
        imageSizes.delete(f.path);
      } else {
        deletedImages.delete(f.path);
        if (typeof f.sizeBytes === 'number' && f.sizeBytes > 0) {
          imageSizes.set(f.path, f.sizeBytes);
        } else if (!imageSizes.has(f.path)) {
          imageSizes.set(f.path, 0);
        }
      }
    }
  }

  const imagePaths = Array.from(imageSizes.keys());
  let imageBytes = 0;
  for (const bytes of imageSizes.values()) {
    if (Number.isFinite(bytes) && bytes > 0) imageBytes += bytes;
  }

  return {
    totalFiles: allFilePaths.size,
    imageCount: imagePaths.length,
    imageBytes,
    imagePaths,
  };
}

/**
 * Computes default initial selection per user habit:
 * - Already packed on this branch before -> only newer commits since checkpoint (+ dirty WT).
 * - First time on this branch -> full branch commits (+ dirty WT), falling back to HEAD if on base branch.
 */
export function computeSmartInitialSelection(graph: GitGraphResponse): SmartSelectionResult {
  const commits = graph.commits ?? [];
  const wtDirty = !graph.workingTree?.clean;
  const lastPackedIdx = commits.findIndex((c) => c.isLastPacked);

  if (lastPackedIdx >= 0) {
    const newer = commits.slice(0, lastPackedIdx).filter((c) => !c.isPacked).map((c) => c.sha);
    if (newer.length > 0 || wtDirty) {
      return {
        shas: newer,
        includeWt: wtDirty,
        mode: 'since-last-pack',
        reason: 'incremental',
      };
    }
    return {
      shas: [],
      includeWt: false,
      mode: 'since-last-pack',
      reason: 'up-to-date',
    };
  }

  if (graph.lastPackedSha && commits.length > 0) {
    const unpackedWindowShas = commits.filter((c) => c.inBranch && !c.isPacked).map((c) => c.sha);
    return {
      shas: unpackedWindowShas,
      includeWt: wtDirty,
      mode: 'since-last-pack',
      reason: 'checkpoint-out-of-window',
    };
  }

  const branchShas = commits.filter((c) => c.inBranch && !c.isPacked).map((c) => c.sha);
  if (branchShas.length > 0 || wtDirty) {
    return {
      shas: branchShas,
      includeWt: wtDirty,
      mode: 'branch',
      reason: 'first-pack',
    };
  }

  return {
    shas: commits[0] && !commits[0].isPacked ? [commits[0].sha] : [],
    includeWt: false,
    mode: 'head',
    reason: 'first-pack',
  };
}

/** Computes lane assignment, visual zones, checkpoint divider, and fork curve placement for the SVG graph. */
export function buildCommitGraphLayout(graph: GitGraphResponse): CommitGraphLayout {
  const commits = graph.commits ?? [];
  if (commits.length === 0) {
    return { hasFork: false, lastPackedIdx: -1, rows: [] };
  }

  const lastPackedIdx = commits.findIndex((c) => c.isLastPacked);
  const firstBaseIdx = commits.findIndex((c) => c.isBase);
  const hasFork = commits.some((c) => c.inBranch) && firstBaseIdx >= 0;

  const rows: CommitGraphRowMeta[] = commits.map((c, idx) => {
    const lane: 0 | 1 = hasFork && c.inBranch ? 1 : 0;

    let zone: 'unpacked' | 'packed' | 'base' = 'unpacked';
    if (firstBaseIdx >= 0 && idx >= firstBaseIdx) {
      zone = 'base';
    } else if (!c.inBranch && !c.isHead) {
      zone = 'base';
    } else if (lastPackedIdx >= 0 && idx >= lastPackedIdx) {
      zone = 'packed';
    }

    const { count: imageCount, totalBytes: imageBytes } = summarizeCommitImages(c.files ?? []);
    const isForkCurveRow = hasFork && c.isBase && idx > 0 && Boolean(commits[idx - 1]?.inBranch);

    return {
      sha: c.sha,
      lane,
      zone,
      showCheckpointDividerAbove: lastPackedIdx >= 0 && idx === lastPackedIdx,
      showBaseDividerAbove: c.isBase && idx > 0,
      isForkCurveRow,
      imageCount,
      imageBytes,
    };
  });

  return { hasFork, lastPackedIdx, rows };
}

function classifyRelayFile(fileName: string): { kind: VdiRelayStep['kind']; order: number; partNumber: number } {
  const lower = fileName.toLowerCase();
  if (lower === 'vdi-apply.ps1') {
    return { kind: 'code', order: 0, partNumber: 1 };
  }
  const partMatch = /^vdi-apply-part-(\d+)\.ps1$/i.exec(fileName);
  if (partMatch) {
    const n = Number.parseInt(partMatch[1], 10);
    return { kind: 'code-part', order: 100 + n, partNumber: n };
  }
  const assetMatch = /^vdi-apply-assets-(\d+)\.ps1$/i.exec(fileName);
  if (assetMatch) {
    const n = Number.parseInt(assetMatch[1], 10);
    return { kind: 'asset', order: 1000 + n, partNumber: n };
  }
  return { kind: 'code-part', order: 5000, partNumber: 1 };
}

/** Builds ordered transfer-relay step cards for the right pane. */
export function buildRelaySteps(
  files: Array<{ fileName: string; absPath?: string; sizeBytes: number }>,
): VdiRelayStep[] {
  if (!Array.isArray(files) || files.length === 0) return [];

  const sorted = [...files]
    .filter((f) => Boolean(f?.fileName))
    .map((f) => ({ item: f, meta: classifyRelayFile(f.fileName) }))
    .sort((a, b) => {
      if (a.meta.order !== b.meta.order) return a.meta.order - b.meta.order;
      return a.item.fileName.localeCompare(b.item.fileName);
    });

  const assetTotal = sorted.filter((s) => s.meta.kind === 'asset').length;
  const codePartTotal = sorted.filter((s) => s.meta.kind === 'code-part').length;
  const total = sorted.length;

  return sorted.map(({ item, meta }, idx) => {
    let title = 'Script áp dụng code';
    let subtitle = '4-Tier Non-Destructive';
    if (meta.kind === 'code') {
      title = codePartTotal > 0 ? 'Code & patch (phần 1)' : 'Code & patch 4-Tier';
      subtitle = 'Bảo toàn code đồng nghiệp, giữ CRLF gốc';
    } else if (meta.kind === 'code-part') {
      title = `Code & patch (phần ${meta.partNumber})`;
      subtitle = 'Mảnh code chia nhỏ ≤ 145 KB';
    } else {
      const ratio = assetTotal > 1 ? ` — mảnh ${meta.partNumber}/${assetTotal}` : '';
      title = `Ảnh & file gốc (SHA-256)${ratio}`;
      subtitle = 'Nguyên gốc 100% từng byte, không nén';
    }

    return {
      id: item.fileName,
      index: idx + 1,
      total,
      fileName: item.fileName,
      absPath: item.absPath ?? '',
      sizeBytes: item.sizeBytes ?? 0,
      kind: meta.kind,
      title,
      subtitle,
      withinLimit: (item.sizeBytes ?? 0) <= VDI_CLIPBOARD_LIMIT_BYTES,
    };
  });
}

/** Builds a pure 7-bit ASCII PowerShell command running all steps in order and deleting them on success. */
export function buildChainedPowerShellCommand(fileNames: string[]): string {
  const clean = (fileNames ?? []).map((n) => n.trim()).filter(Boolean);
  if (clean.length === 0) {
    return 'powershell -ExecutionPolicy Bypass -File .\\vdi-apply.ps1; if ($LASTEXITCODE -eq 0) { Remove-Item .\\vdi-apply.ps1 -Force }';
  }
  if (clean.length === 1) {
    const f = clean[0];
    return `powershell -ExecutionPolicy Bypass -File .\\${f}; if ($LASTEXITCODE -eq 0) { Remove-Item .\\${f} -Force }`;
  }
  const quoted = clean.map((f) => `'${f.replace(/'/g, "''")}'`).join(',');
  const removeList = clean.map((f) => `.\\${f}`).join(',');
  return `$ok=$true; @(${quoted}) | ForEach-Object { if ($ok) { powershell -ExecutionPolicy Bypass -File ".\\$_"; if ($LASTEXITCODE -ne 0) { $ok=$false } } }; if ($ok) { Remove-Item ${removeList} -Force }`;
}
