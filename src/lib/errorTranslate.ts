import type { TabId } from './types';

export interface FriendlyError {
  title: string;
  message: string;
  hint: string;
  raw: string;
  filePath?: string;
}

const TAB_LABELS: Record<TabId, string> = {
  inputs: 'Figma → Code',
  live: 'Soi Live CSS',
  bugfix: 'Fix Bug',
  code: 'Code Workbench',
  vdi: 'Đóng gói VDI',
  tlgp: 'Tài liệu TLGP',
  bizflow: 'Hiểu nghiệp vụ',
};

export function extractRawError(err: unknown): string {
  if (!err) return '';
  if (typeof err === 'string') return err.trim();
  if (err instanceof Error) return (err.message || String(err)).trim();
  if (typeof err === 'object' && 'message' in err) {
    const msg = (err as { message?: unknown }).message;
    if (typeof msg === 'string') return msg.trim();
  }
  return String(err).trim();
}

function extractFilePath(raw: string): string | undefined {
  const m = raw.match(
    /(?:on|in|for|tại|tệp|file)\s+["'`]?([A-Za-z0-9._/-]+\.[A-Za-z0-9]{1,8})["'`]?/i,
  );
  if (m?.[1]) return m[1];
  const m2 = raw.match(/\b((?:src|app|public|assets|scripts|docs)\/[A-Za-z0-9._/-]+)\b/);
  return m2?.[1];
}

function hasVietnameseDiacritics(text: string): boolean {
  return /[àáảãạăằắẳẵặâầấẩẫậèéẻẽẹêềếểễệìíỉĩịòóỏõọôồốổỗộơờớởỡợùúủũụưừứửữựỳýỷỹỵđ]/i.test(text);
}

/**
 * Translates raw technical / English errors from Rust, Git, Node, Chrome, Google Docs,
 * HTTP or Tauri into clear Vietnamese with an actionable fix hint.
 */
export function humanizeError(err: unknown): FriendlyError {
  const raw = extractRawError(err);
  if (!raw) {
    return {
      title: 'Đã xảy ra lỗi không xác định',
      message: 'Thao tác không hoàn thành được và không có chi tiết trả về.',
      hint: 'Hãy thử bấm Thử lại hoặc gửi AI để kiểm tra nhật ký hệ thống.',
      raw: '',
    };
  }

  const lower = raw.toLowerCase();
  const filePath = extractFilePath(raw);
  const fileTag = filePath ? `tệp ${filePath}` : 'một tệp trong phạm vi';

  // 1. VDI self-test content verification mismatch
  if (
    lower.includes('content verification mismatch') ||
    lower.includes('không khớp sau khi chạy thử áp bản vá')
  ) {
    return {
      title: 'Kiểm thử đóng gói VDI không khớp nội dung',
      message: `Nội dung ${fileTag} sau khi chạy thử áp bản vá khác với mã nguồn đích.`,
      hint: 'Thường xảy ra khi chọn commit rời rạc thiếu commit ở giữa, hoặc có 2 đoạn sửa trùng nhau gần nhau. Hãy chọn dải commit liền mạch hoặc bấm "Gửi AI sửa" để AI kiểm tra trực tiếp.',
      raw,
      filePath,
    };
  }

  // 2. VDI binary / SHA-256 mismatch
  if (
    lower.includes('binary verification mismatch') ||
    lower.includes('sha-256 checksum mismatch') ||
    lower.includes('reassembled binary sha-256 mismatch') ||
    lower.includes('tệp nhị phân') && lower.includes('không khớp')
  ) {
    return {
      title: 'Kiểm tra toàn vẹn tệp thất bại (SHA-256)',
      message: `Dữ liệu nhị phân của ${fileTag} không khớp mã kiểm tra SHA-256.`,
      hint: 'Tệp có thể vừa bị sửa trong lúc đóng gói. Hãy bấm Thử lại hoặc gửi AI kiểm tra tệp nguồn.',
      raw,
      filePath,
    };
  }

  // 3. VDI unmatched hunk / patch conflict / non-contiguous commits
  if (
    lower.includes('unmatched hunk') ||
    lower.includes('patch does not apply') ||
    lower.includes('commit trung gian') ||
    lower.includes('unexpected line deletion')
  ) {
    return {
      title: 'Xung đột ngữ cảnh khi áp bản vá VDI',
      message: `Không tìm thấy vị trí khớp để chèn thay đổi vào ${fileTag}.`,
      hint: 'Các commit bạn chọn đang phụ thuộc vào commit ở giữa chưa được tick. Hãy tick thêm commit trung gian trên Cây Git hoặc bấm "Gửi AI sửa".',
      raw,
      filePath,
    };
  }

  // 4. VDI idempotency check failed
  if (lower.includes('idempotency') || lower.includes('chạy lại lần 2')) {
    return {
      title: 'Kiểm thử chạy lặp VDI chưa đạt',
      message: 'Khi chạy thử bản vá lần thứ 2, script vẫn tiếp tục sửa đổi tệp thay vì giữ nguyên.',
      hint: 'Bấm "Gửi AI sửa" để kiểm tra đoạn hunk bị nhận diện trùng lặp trong bản vá.',
      raw,
      filePath,
    };
  }

  // 5. VDI EOL / colleague safety regression
  if (lower.includes('eol regression') || lower.includes('bị đổi sang crlf')) {
    return {
      title: 'Lỗi sai định dạng xuống dòng (CRLF/LF)',
      message: `Tệp JSON ${filePath ?? ''} bị chuyển sang CRLF trong bước chạy thử.`,
      hint: 'Hãy gửi AI kiểm tra cấu hình xuống dòng của tệp JSON này.',
      raw,
      filePath,
    };
  }
  if (lower.includes('colleague key missing') || lower.includes('safety regression')) {
    return {
      title: 'Đã chặn ghi để bảo vệ code đồng nghiệp',
      message: `Phát hiện nguy cơ ghi đè khóa dữ liệu của đồng nghiệp trong ${fileTag}.`,
      hint: 'Bấm "Gửi AI sửa" để xem chi tiết xung đột trước khi đóng gói lại.',
      raw,
      filePath,
    };
  }

  // 6. VDI dirty working tree / uncommitted edits
  if (lower.includes('uncommitted local edits') || lower.includes('dirty working tree')) {
    return {
      title: 'Có thay đổi chưa commit trên tệp đích',
      message: 'Tệp cần áp bản vá đang có chỉnh sửa chưa lưu (uncommitted) trên repo.',
      hint: 'Hãy commit hoặc git stash các chỉnh sửa đang dở trước khi chạy lại.',
      raw,
      filePath,
    };
  }

  // 7. VDI empty diff / nothing to pack
  if (
    lower.includes('khong co file thay doi') ||
    lower.includes('khong co noi dung diff') ||
    lower.includes('không có file thay đổi') ||
    lower.includes('no changed files')
  ) {
    return {
      title: 'Không có thay đổi nào để đóng gói',
      message: 'Phạm vi commit bạn chọn không có sự thay đổi nội dung thực tế (hoặc chỉ đổi khoảng trắng/CRLF).',
      hint: 'Hãy tick thêm commit trên Cây Git hoặc bật mục Working Tree nếu bạn có file đang sửa chưa commit.',
      raw,
      filePath,
    };
  }

  // 8. Git repo missing / invalid
  if (
    lower.includes('not a git repository') ||
    lower.includes('khong phai git repository') ||
    lower.includes('thu muc repo khong ton tai') ||
    lower.includes('chưa chọn repo')
  ) {
    return {
      title: 'Thư mục Repo không hợp lệ hoặc chưa cấu hình',
      message: 'Đường dẫn repo đích không tồn tại hoặc không phải là thư mục Git (.git).',
      hint: 'Mở Cài đặt (⌘,) → Workspace & CLI để chọn lại đúng thư mục dự án.',
      raw,
      filePath,
    };
  }

  // 9. Git revision / branch not found
  if (
    lower.includes('unknown revision') ||
    lower.includes('ambiguous argument') ||
    lower.includes('bad revision') ||
    lower.includes('not a valid object name') ||
    lower.includes('cannot resolve base')
  ) {
    return {
      title: 'Không tìm thấy nhánh hoặc commit Git',
      message: 'Nhánh gốc so sánh (Base) hoặc mã commit không tồn tại trên máy local.',
      hint: 'Hãy đổi nhánh Base ở góc trên Cây Git (VD: master / origin/master) hoặc chạy `git fetch` rồi thử lại.',
      raw,
      filePath,
    };
  }

  // 10. Chrome remote debugging / CDP connection
  if (
    lower.includes('remote debugging') ||
    lower.includes('chrome') && (lower.includes('connect') || lower.includes('9222') || lower.includes('target') || lower.includes('devtools') || lower.includes('websocket'))
  ) {
    return {
      title: 'Chưa kết nối được với trình duyệt Chrome',
      message: 'Kounter không đọc được tab đang mở từ Chrome Remote Debugging.',
      hint: 'Mở chrome://inspect/#remote-debugging trên Chrome → bật "Allow remote debugging" → quay lại bấm Kiểm tra lại.',
      raw,
      filePath,
    };
  }

  // 11. Google Docs OAuth / Auth error
  if (
    lower.includes('oauth') ||
    lower.includes('invalid_grant') ||
    lower.includes('unauthorized') ||
    lower.includes('401') ||
    lower.includes('403') && lower.includes('doc') ||
    lower.includes('unauthenticated') ||
    lower.includes('insufficient authentication scopes')
  ) {
    return {
      title: 'Lỗi xác thực hoặc thiếu quyền Google Docs',
      message: 'Phiên đăng nhập Google đã hết hạn hoặc tài khoản chưa có quyền chỉnh sửa tài liệu đích.',
      hint: 'Mở mục Google Docs → bấm Đổi TK / Đăng nhập lại và chắc chắn tài khoản có quyền Chỉnh sửa (Editor) trên file Docs.',
      raw,
      filePath,
    };
  }

  // 12. Network / Local server bridge unreachable
  if (
    lower.includes('failed to fetch') ||
    lower.includes('networkerror') ||
    lower.includes('econnrefused') ||
    lower.includes('socket hang up') ||
    lower.includes('load failed') ||
    lower.includes('connection refused')
  ) {
    return {
      title: 'Không kết nối được tới dịch vụ cục bộ',
      message: 'Yêu cầu bị gián đoạn hoặc dịch vụ nền cục bộ chưa phản hồi.',
      hint: 'Hãy bấm Thử lại. Nếu vẫn không được, khởi động lại Kounter hoặc bấm Gửi AI sửa để kiểm tra cổng kết nối.',
      raw,
      filePath,
    };
  }

  // 13. JSON parse / syntax error
  if (
    lower.includes('json.parse') ||
    lower.includes('unexpected token') ||
    lower.includes('unexpected end of json') ||
    lower.includes('expected value at line') ||
    lower.includes('invalid json')
  ) {
    return {
      title: 'Dữ liệu JSON bị lỗi cú pháp',
      message: filePath
        ? `Không đọc được định dạng JSON của tệp ${filePath}.`
        : 'Nội dung JSON không hợp lệ hoặc bị cắt giữa chừng.',
      hint: 'Kiểm tra dấu phẩy dư / ngoặc thiếu trong tệp JSON hoặc bấm "Gửi AI sửa" để AI dò đúng vị trí lỗi.',
      raw,
      filePath,
    };
  }

  // 14. Missing file / path
  if (
    lower.includes('enoent') ||
    lower.includes('no such file or directory') ||
    lower.includes('cannot find the file') ||
    lower.includes('os error 2')
  ) {
    return {
      title: 'Không tìm thấy tệp hoặc thư mục',
      message: filePath
        ? `Hệ thống không tìm thấy đường dẫn ${filePath}.`
        : 'Tệp hoặc thư mục được yêu cầu không còn tồn tại.',
      hint: 'Tệp có thể đã bị xóa, đổi tên hoặc chưa được tạo. Hãy làm mới hoặc bấm "Gửi AI sửa" để kiểm tra.',
      raw,
      filePath,
    };
  }

  // 15. Permission denied / file locked
  if (
    lower.includes('eacces') ||
    lower.includes('eperm') ||
    lower.includes('permission denied') ||
    lower.includes('os error 13') ||
    lower.includes('ebusy')
  ) {
    return {
      title: 'Không có quyền truy cập hoặc tệp đang bị khóa',
      message: filePath
        ? `Không thể đọc/ghi ${filePath} do thiếu quyền hoặc ứng dụng khác đang mở.`
        : 'Hệ điều hành từ chối quyền ghi tệp hoặc tệp đang bị khóa.',
      hint: 'Đóng Word / trình biên tập đang giữ tệp rồi thử lại, hoặc kiểm tra quyền thư mục.',
      raw,
      filePath,
    };
  }

  // 16. Timeout
  if (lower.includes('timed out') || lower.includes('timeout') || lower.includes('etimedout')) {
    return {
      title: 'Thao tác quá thời gian chờ',
      message: 'Tiến trình nền hoặc kết nối mạng phản hồi quá chậm nên đã tự hủy.',
      hint: 'Hãy bấm Thử lại. Nếu lặp lại nhiều lần, bấm "Gửi AI sửa" để kiểm tra nguyên nhân.',
      raw,
      filePath,
    };
  }

  // 17. Missing CLI / Node / Python tool
  if (
    lower.includes('command not found') ||
    lower.includes('not installed') ||
    lower.includes('node') && lower.includes('not found') ||
    lower.includes('python') && (lower.includes('not found') || lower.includes('no module named')) ||
    lower.includes('no agent cli')
  ) {
    return {
      title: 'Thiếu công cụ môi trường trên máy',
      message: 'Một công cụ cần thiết (Node.js, Python hoặc Agent CLI) chưa được cài hoặc chưa có trong PATH.',
      hint: 'Mở Cài đặt (⌘,) → Environment để xem mục còn thiếu, hoặc bấm "Gửi AI sửa" để nhận lệnh cài nhanh.',
      raw,
      filePath,
    };
  }

  // 18. Already clean Vietnamese message from backend/frontend
  if (hasVietnameseDiacritics(raw)) {
    const firstLine = raw.split('\n')[0].trim();
    return {
      title: firstLine.length <= 72 ? firstLine : 'Đã xảy ra lỗi khi xử lý',
      message: firstLine.length <= 72 ? (raw.split('\n').slice(1).join(' ').trim() || firstLine) : raw,
      hint: 'Bạn có thể bấm "Gửi AI sửa" để Antigravity phân tích và xử lý trực tiếp lỗi này.',
      raw,
      filePath,
    };
  }

  // 19. Fallback for other English / technical errors
  return {
    title: 'Đã xảy ra lỗi kỹ thuật',
    message: filePath
      ? `Hệ thống gặp lỗi khi xử lý ${filePath}. Xem chi tiết bên dưới hoặc gửi thẳng cho AI xử lý.`
      : 'Hệ thống gặp lỗi kỹ thuật khi thực hiện thao tác. Bấm "Gửi AI sửa" để AI đọc chi tiết và khắc phục.',
    hint: 'Bấm "Gửi AI sửa" để Antigravity phân tích nguyên nhân gốc rễ và hướng dẫn/sửa ngay cho bạn.',
    raw,
    filePath,
  };
}

export function buildErrorAiPrompt(
  err: unknown,
  ctx?: { area?: string; taskTitle?: string; repoPath?: string; tab?: TabId; extra?: string },
): string {
  const info = humanizeError(err);
  const areaLabel = ctx?.area || (ctx?.tab ? TAB_LABELS[ctx.tab] : 'Kounter');
  const lines = [
    `Mình đang thao tác trên Kounter (tính năng: ${areaLabel}) thì gặp lỗi sau, hãy chẩn đoán nguyên nhân gốc rễ bằng tiếng Việt dễ hiểu và hướng dẫn / sửa trực tiếp giúp mình:`,
    '',
    `- Lỗi hiển thị: ${info.title}`,
  ];
  if (info.filePath) {
    lines.push(`- Tệp liên quan: \`${info.filePath}\``);
  }
  if (ctx?.taskTitle) {
    lines.push(`- Feature: ${ctx.taskTitle}`);
  }
  if (ctx?.repoPath) {
    lines.push(`- Repo đích: \`${ctx.repoPath}\``);
  }
  if (ctx?.extra?.trim()) {
    lines.push(`- Ngữ cảnh thêm: ${ctx.extra.trim()}`);
  }
  lines.push('', 'Chi tiết lỗi kỹ thuật:', '```text', info.raw || info.message, '```');
  lines.push(
    '',
    'Yêu cầu:',
    '1. Giải thích ngắn gọn bằng tiếng Việt nguyên nhân vì sao xảy ra lỗi này.',
    '2. Đưa ra cách sửa cụ thể hoặc tự sửa trực tiếp trong mã nguồn nếu có thể.',
  );
  return lines.join('\n');
}
