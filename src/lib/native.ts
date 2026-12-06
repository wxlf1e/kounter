import { isTauri } from './api';

/** Native pickers are only available inside Tauri. */
export const hasNativeDialogs = isTauri;

export async function pickDirectory(defaultPath?: string): Promise<string | null> {
  if (!isTauri) return null;
  const { open } = await import('@tauri-apps/plugin-dialog');
  const picked = await open({ directory: true, multiple: false, defaultPath: defaultPath || undefined });
  return typeof picked === 'string' ? picked : null;
}

export interface PickFilesOptions {
  multiple?: boolean;
  defaultPath?: string;
  filters?: { name: string; extensions: string[] }[];
}

export async function pickFiles(options: PickFilesOptions = {}): Promise<string[]> {
  if (!isTauri) return [];
  const { open } = await import('@tauri-apps/plugin-dialog');
  const picked = await open({
    multiple: options.multiple ?? true,
    directory: false,
    defaultPath: options.defaultPath || undefined,
    filters: options.filters,
  });
  if (!picked) return [];
  return Array.isArray(picked) ? picked : [picked];
}

export async function pickSaveFile(defaultPath?: string): Promise<string | null> {
  if (!isTauri) return null;
  const { save } = await import('@tauri-apps/plugin-dialog');
  const picked = await save({
    defaultPath: defaultPath || undefined,
    filters: [{ name: 'Word', extensions: ['docx'] }],
  });
  return picked || null;
}

export async function copyText(text: string): Promise<void> {
  if (isTauri) {
    const { writeText } = await import('@tauri-apps/plugin-clipboard-manager');
    await writeText(text);
    return;
  }
  await navigator.clipboard.writeText(text);
}

/** Copies an HTMLCanvasElement as PNG to clipboard (Tauri native RGBA clipboard with browser download fallback). */
export async function copyCanvasPng(
  canvas: HTMLCanvasElement,
  fallbackFilename = 'so-do-nghiep-vu.png',
): Promise<'clipboard' | 'downloaded'> {
  if (isTauri) {
    const ctx = canvas.getContext('2d');
    if (ctx) {
      let tauriImg: { close: () => Promise<void> } | null = null;
      try {
        const [{ Image }, { writeImage }] = await Promise.all([
          import('@tauri-apps/api/image'),
          import('@tauri-apps/plugin-clipboard-manager'),
        ]);
        const imgData = ctx.getImageData(0, 0, canvas.width, canvas.height);
        const created = await Image.new(new Uint8Array(imgData.data.buffer), canvas.width, canvas.height);
        tauriImg = created;
        await writeImage(created);
        return 'clipboard';
      } catch {
        // Fall through to PNG download fallback if native image clipboard is unavailable
      } finally {
        if (tauriImg) {
          await tauriImg.close().catch(() => {});
        }
      }
    }
  }

  const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, 'image/png'));
  if (!blob) {
    throw new Error('Không tạo được ảnh PNG từ sơ đồ.');
  }

  if (!isTauri && typeof navigator !== 'undefined' && navigator.clipboard && typeof ClipboardItem !== 'undefined') {
    try {
      await navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })]);
      return 'clipboard';
    } catch {
      // Fall through to PNG download fallback
    }
  }

  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = fallbackFilename;
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
  return 'downloaded';
}

export async function openExternal(url: string): Promise<void> {
  if (isTauri) {
    const { openUrl } = await import('@tauri-apps/plugin-opener');
    await openUrl(url);
    return;
  }
  window.open(url, '_blank', 'noopener');
}

export function readFileAsBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = String(reader.result || '');
      resolve(result.split(',')[1] || '');
    };
    reader.onerror = () => reject(reader.error ?? new Error('Không đọc được file'));
    reader.readAsDataURL(file);
  });
}

/** Opens an HTML file chooser (works in Tauri's webview and in browsers) and resolves the chosen Files. */
export function chooseBrowserFiles(accept = '', multiple = true): Promise<File[]> {
  return new Promise((resolve) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.multiple = multiple;
    if (accept) input.accept = accept;
    input.style.display = 'none';
    input.addEventListener('change', () => {
      resolve(Array.from(input.files ?? []));
      input.remove();
    });
    input.addEventListener('cancel', () => {
      resolve([]);
      input.remove();
    });
    document.body.appendChild(input);
    input.click();
  });
}

export const JSON_ACCEPT = '.json,application/json';
