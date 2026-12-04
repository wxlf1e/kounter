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
