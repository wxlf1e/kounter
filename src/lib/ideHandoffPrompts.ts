import type { Task, TlgpConfig } from './types';

export type TaskSummary = Pick<Task, 'id' | 'title' | 'repoPath'>;

function taskTag(task: TaskSummary): string {
  const title = (task.title || 'Feature').trim();
  const repo = (task.repoPath || '').trim();
  const repoPart = repo ? `, repo: "${repo}"` : '';
  return `"${title}" (taskId: "${task.id}"${repoPart})`;
}

export function buildTlgpMcpPrompt(
  task: TaskSummary,
  cfg: TlgpConfig,
  action: 'plan' | 'compile',
): string {
  const isUpgrade = cfg.tlgpMode === 'upgrade';
  const modeLabel = isUpgrade ? 'Nâng cấp' : 'Tạo mới';
  const verb = action === 'plan' ? 'lập kế hoạch' : 'thực hiện';
  const lines = [
    `Dùng MCP kounter_tlgp để ${verb} TLGP chế độ ${modeLabel} cho ${taskTag(task)}.`,
    `1. Gọi kounter_tlgp(action: "preview_prompt", taskId: "${task.id}") để lấy đúng cấu hình & chỉ dẫn mới nhất từ Kounter.`,
    `2. Thực thi trọn gói bằng engine Rust native của Kounter (figma-agy-studio tlgp-auto-generate) — không dùng script Python.`,
  ];
  const targetDocUrl = (cfg.targetDocUrl || '').trim();
  if (isUpgrade && targetDocUrl) {
    lines.push(
      `3. Đẩy thẳng lên Google Docs đích (${targetDocUrl}) — tự chèn ngay trên "Chi tiết các nghiệp vụ ảnh hưởng", nối đúng chỉ mục, bảng rộng chuẩn và tự tải lại Mục lục.`,
    );
  }
  return lines.join('\n');
}

export function buildBugfixMcpPrompt(
  task: TaskSummary,
  bugIds: string[],
  strategy: string,
): string {
  const cleanIds = bugIds.map((id) => id.trim()).filter(Boolean);
  const ids = cleanIds.map((id) => `"${id}"`).join(', ');
  const isTrace = strategy === 'trace';
  const isPlan = strategy === 'plan-only' || isTrace;
  const countLabel = cleanIds.length > 0 ? `${cleanIds.length} bug [${ids}]` : 'các bug đang mở';
  const promptArg = cleanIds.length > 0 ? `, bugIds: [${ids}]` : '';

  let goal = 'sửa';
  if (isTrace) {
    goal = 'soi luồng xác định lỗi FE hay BE cho';
  } else if (isPlan) {
    goal = 'phân tích nguyên nhân & lập phương án sửa';
  }

  let step2 = `2. Tạo checkpoint trước khi sửa bằng kounter_checkpoint(action: "capture", taskId: "${task.id}"), sửa code trong repo, rồi gọi kounter_bugfix_record_fix để chạy kiểm tra kiểu và cập nhật kết quả + câu trả lời tester về Kounter.`;
  if (isTrace) {
    step2 =
      '2. Lần vết theo code-graph & API call để kết luận rõ lỗi thuộc FE hay BE, nêu bằng chứng (file/dòng/payload) và soạn sẵn câu trả lời cho tester (chưa sửa file).';
  } else if (isPlan) {
    step2 =
      '2. Phân tích rõ lỗi thuộc FE hay BE, nguyên nhân gốc và đề xuất hướng sửa chi tiết (chưa sửa file).';
  }

  return [
    `Dùng MCP kounter_studio để ${goal} ${countLabel} trong ${taskTag(task)}.`,
    `1. Gọi kounter_bugfix_prompt(taskId: "${task.id}"${promptArg}) để lấy ngữ cảnh, đồ thị code và ảnh lỗi.`,
    step2,
  ].join('\n');
}

export function buildFigmaCodeMcpPrompt(
  task: TaskSummary,
  mode: string,
  extraPrompt?: string,
): string {
  const isPlan = mode === 'plan';
  const verb = isPlan ? 'lập kế hoạch triển khai' : 'code giao diện từ Figma';
  const promptMode = isPlan ? 'plan' : 'code';
  const step2 = isPlan
    ? '2. Trả về kế hoạch component, state, API và file cần tạo/sửa.'
    : `2. Gọi kounter_checkpoint(action: "capture", taskId: "${task.id}") trước khi sửa code, triển khai xong chạy kounter_typecheck và kounter_checkpoint(action: "finalize") để đồng bộ về Kounter.`;
  const lines = [
    `Dùng MCP kounter_studio để ${verb} cho ${taskTag(task)}.`,
    `1. Gọi kounter_get_task(taskId: "${task.id}", includePromptMode: "${promptMode}") để lấy thiết kế Design IR, ảnh màn hình và TLNV.`,
    step2,
  ];
  const note = (extraPrompt || '').trim();
  if (note) {
    lines.push(`Yêu cầu thêm: ${note}`);
  }
  return lines.join('\n');
}

export function buildBizflowMcpPrompt(
  task: TaskSummary,
  kind: 'summarize' | 'map-code',
  scopeDir = '',
): string {
  if (kind === 'map-code') {
    const cleanScope = scopeDir.trim();
    const scopeNote = cleanScope ? ` (ưu tiên thư mục "${cleanScope}")` : '';
    return `Dùng MCP kounter_bizflow(action: "get", taskId: "${task.id}") để đọc Sổ tay nghiệp vụ của ${taskTag(task)}, sau đó quét code FE${scopeNote} để đối chiếu màn hình ↔ API ↔ trường dữ liệu và cập nhật các điểm lệch/thiếu.`;
  }
  return `Dùng MCP kounter_bizflow(action: "get", taskId: "${task.id}") và kounter_get_task(taskId: "${task.id}") để tổng hợp TLNV, API và màn hình Figma thành Sổ tay nghiệp vụ cho ${taskTag(task)}.`;
}

export function buildLiveAuditMcpPrompt(
  task: TaskSummary,
  scopeLabel?: string,
  feedbackNote?: string,
): string {
  const scope = (scopeLabel || '').trim();
  const scopeSuffix = scope ? ` (${scope})` : '';
  const lines = [
    `Dùng MCP kounter_live_audit để sửa các điểm lệch CSS so với Figma${scopeSuffix} cho ${taskTag(task)}.`,
    `1. Gọi kounter_live_audit(action: "prompt", taskId: "${task.id}") để lấy danh sách lỗi lệch CSS đã đo.`,
    `2. Gọi kounter_checkpoint(action: "capture", taskId: "${task.id}") trước khi sửa, áp dụng fix CSS/HTML rồi gọi kounter_typecheck và kounter_checkpoint(action: "finalize").`,
  ];
  const note = (feedbackNote || '').trim();
  if (note) {
    lines.push(`Ghi chú thêm: ${note}`);
  }
  return lines.join('\n');
}

export function buildChatMcpPrompt(
  task: TaskSummary | null,
  prompt: string,
  contextLabel?: string,
): string {
  const trimmed = prompt.trim();
  const cleanCtx = (contextLabel || '').trim();
  const parts: string[] = [];
  if (cleanCtx) parts.push(cleanCtx);
  if (task) parts.push(taskTag(task));
  if (parts.length === 0) return trimmed;
  return `[Kounter · ${parts.join(' · ')}]\n${trimmed}`;
}
