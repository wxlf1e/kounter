export type SettingsSectionId =
  | 'agent'
  | 'permissions'
  | 'extensions'
  | 'workspace'
  | 'appearance'
  | 'environment'
  | 'keyboard';

export interface SettingsCatalogItem {
  id: string;
  section: SettingsSectionId;
  sectionLabel: string;
  title: string;
  description: string;
  keywords: string[];
}

export const SETTINGS_CATALOG: SettingsCatalogItem[] = [
  {
    id: 'agent-account',
    section: 'agent',
    sectionLabel: 'Agent & Model',
    title: 'Tài khoản, Quota & Đăng nhập agy',
    description: 'Kiểm tra phiên bản Antigravity, quota 5 giờ/tuần và đăng nhập tài khoản Google nguyên bản.',
    keywords: ['account', 'login', 'quota', 'usage', 'dang nhap', 'tai khoan', 'agy'],
  },
  {
    id: 'agent-remote',
    section: 'agent',
    sectionLabel: 'Agent & Model',
    title: 'Remote Control Antigravity',
    description: 'Bật/tắt điều khiển phiên Antigravity từ xa và mở URL trực tiếp.',
    keywords: ['remote', 'control', 'dieu khien tu xa', 'url'],
  },
  {
    id: 'agent-model',
    section: 'agent',
    sectionLabel: 'Agent & Model',
    title: 'Model mặc định & ghi đè Feature',
    description: 'Chọn Model AI mặc định (Gemini, Claude...) cho Feature mới hoặc ghi đè riêng theo Feature.',
    keywords: ['model', 'gemini', 'claude', 'gpt', 'mac dinh', 'ghi de', 'override'],
  },
  {
    id: 'agent-effort',
    section: 'agent',
    sectionLabel: 'Agent & Model',
    title: 'Mức suy luận (Effort)',
    description: 'Điều chỉnh độ sâu suy nghĩ của Agent (low, medium, high, xhigh, max).',
    keywords: ['effort', 'thought', 'suy luan', 'thinking', 'high', 'xhigh'],
  },
  {
    id: 'agent-transport',
    section: 'agent',
    sectionLabel: 'Agent & Model',
    title: 'Giao thức kết nối & Custom Agent (--agent)',
    description: 'Chọn ACP Server phiên ấm hoặc Headless CLI, kèm tùy chọn Custom Agent chuyên trách.',
    keywords: ['acp', 'headless', 'transport', 'giao thuc', 'custom agent', 'agent'],
  },
  {
    id: 'perm-policy',
    section: 'permissions',
    sectionLabel: 'Quyền & An toàn',
    title: 'Chính sách duyệt quyền (Always Proceed / Request Review)',
    description: 'Tự động duyệt sửa file, lệnh terminal, công cụ MCP hoặc yêu cầu hỏi duyệt trước khi chạy.',
    keywords: ['auto', 'auto approve', 'always proceed', 'request review', 'quyen', 'duyet', 'permission', 'mcp'],
  },
  {
    id: 'perm-feature-override',
    section: 'permissions',
    sectionLabel: 'Quyền & An toàn',
    title: 'Áp dụng hàng loạt & ghi đè Auto-approve theo Feature',
    description: 'Bật/tắt Auto riêng cho Feature đang mở hoặc đồng bộ xuống toàn bộ Feature hiện có.',
    keywords: ['feature', 'bulk', 'hang loat', 'dong bo', 'override', 'accept'],
  },
  {
    id: 'perm-sandbox',
    section: 'permissions',
    sectionLabel: 'Quyền & An toàn',
    title: 'Terminal Sandbox (--sandbox)',
    description: 'Cô lập lệnh shell của Agent trong sandbox hệ điều hành để tăng an toàn.',
    keywords: ['sandbox', 'terminal', 'shell', 'co lap', 'an toan', 'bao mat'],
  },
  {
    id: 'ext-mcp',
    section: 'extensions',
    sectionLabel: 'Plugins & MCP',
    title: 'MCP Servers (`agy mcp list`)',
    description: 'Bật hoặc tắt trực tiếp từng Model Context Protocol server đã cài trong Antigravity.',
    keywords: ['mcp', 'server', 'tools', 'agy-fast', 'toggle'],
  },
  {
    id: 'ext-plugins',
    section: 'extensions',
    sectionLabel: 'Plugins & MCP',
    title: 'Plugins & Skills (`agy plugins list`)',
    description: 'Quản lý plugins, skills, agents, rules và hooks đang bật trong Antigravity.',
    keywords: ['plugin', 'extension', 'skill', 'rule', 'hook', 'superpowers'],
  },
  {
    id: 'ws-repo',
    section: 'workspace',
    sectionLabel: 'Workspace & Repo',
    title: 'Thư mục Repo mặc định & Repo đích của Feature',
    description: 'Cấu hình đường dẫn mã nguồn mặc định dùng chung cho Figma → Code, VDI, TLGP và Fix Bug.',
    keywords: ['repo', 'directory', 'thu muc', 'du an', 'workspace', 'folder', 'finder'],
  },
  {
    id: 'ws-git',
    section: 'workspace',
    sectionLabel: 'Workspace & Repo',
    title: 'Tự chuyển Feature theo nhánh Git',
    description: 'Khi đổi sang nhánh Git đã gắn sẵn Feature, Kounter tự mở Feature đó ngay lập tức.',
    keywords: ['git', 'branch', 'nhanh', 'auto switch', 'tu chuyen'],
  },
  {
    id: 'ws-system-dirs',
    section: 'workspace',
    sectionLabel: 'Workspace & Repo',
    title: 'Thư mục Tasks & Figma Plugin manifest.json',
    description: 'Mở nhanh thư mục lưu Feature hoặc copy đường dẫn manifest.json của plugin Figma.',
    keywords: ['tasks', 'figma', 'plugin', 'manifest', 'json', 'system'],
  },
  {
    id: 'ws-cli',
    section: 'workspace',
    sectionLabel: 'Workspace & Repo',
    title: 'CLI thực thi & Đường dẫn Python TLGP / Custom CLI',
    description: 'Chọn provider CLI (agy, claude, codex, gemini, custom) và cấu hình binary thủ công.',
    keywords: ['cli', 'provider', 'claude', 'codex', 'gemini', 'python', 'tlgp', 'custom'],
  },
  {
    id: 'app-theme',
    section: 'appearance',
    sectionLabel: 'Giao diện',
    title: 'Theme Presets (Dark / Light)',
    description: 'Chọn bộ màu giao diện Dark / Light tuyển chọn áp dụng toàn bộ Kounter.',
    keywords: ['theme', 'dark', 'light', 'giao dien', 'mau sac', 'toi', 'sang'],
  },
  {
    id: 'app-accent',
    section: 'appearance',
    sectionLabel: 'Giao diện',
    title: 'Custom Accent Color',
    description: 'Tùy chỉnh màu nhấn cho nút chính, toggle và trạng thái đang chọn.',
    keywords: ['accent', 'color', 'hex', 'mau nhan', 'picker'],
  },
  {
    id: 'app-typo',
    section: 'appearance',
    sectionLabel: 'Giao diện',
    title: 'Typography & Density',
    description: 'Chỉnh phông chữ Serif, danh sách Feature gọn (Compact) và giảm hiệu ứng chuyển động.',
    keywords: ['serif', 'font', 'compact', 'reduce motion', 'mat do', 'chu'],
  },
  {
    id: 'env-diag',
    section: 'environment',
    sectionLabel: 'Chẩn đoán',
    title: 'Kiểm tra môi trường (System Diagnostics)',
    description: 'Kiểm tra trạng thái agy, node, ngc/tsc, python-docx, Chrome CDP, Git, Figma bridge và MCP plugin.',
    keywords: ['env', 'environment', 'diagnostics', 'chan doan', 'chrome', 'git', 'node', 'mcp', 'ngc', 'cdp', 'preflight', 'python-docx'],
  },
  {
    id: 'kbd-shortcuts',
    section: 'keyboard',
    sectionLabel: 'Phím tắt',
    title: 'Phím tắt bàn phím toàn cục',
    description: 'Danh sách phím tắt chuyển tab, mở Antigravity Chat, Terminal và Command Palette.',
    keywords: ['keyboard', 'shortcut', 'phim tat', 'cmd', 'hotkey'],
  },
];

export function foldVi(raw: string): string {
  return String(raw || '')
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/đ/g, 'd')
    .replace(/Đ/g, 'd')
    .toLowerCase()
    .replace(/\s+/g, ' ')
    .trim();
}

export function searchSettingsCatalog(query: string): SettingsCatalogItem[] {
  const folded = foldVi(query);
  if (!folded) return [];
  const tokens = folded.split(' ').filter(Boolean);
  if (tokens.length === 0) return [];

  return SETTINGS_CATALOG.filter((item) => {
    const haystack = foldVi(
      `${item.sectionLabel} ${item.title} ${item.description} ${item.keywords.join(' ')}`,
    );
    return tokens.every((tok) => haystack.includes(tok));
  });
}
