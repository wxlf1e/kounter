import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import {
  buildBizflowMcpPrompt,
  buildBugfixMcpPrompt,
  buildChatMcpPrompt,
  buildFigmaCodeMcpPrompt,
  buildLiveAuditMcpPrompt,
  buildTlgpMcpPrompt,
} from '../../src/lib/ideHandoffPrompts.ts';
import type { TlgpConfig } from '../../src/lib/types.ts';

const TASK = {
  id: 'feat-abc-123',
  title: 'Quản lý nhân viên',
  repoPath: '/Users/ait/ViettelOA/viettel-oa-frontend',
};

const BASE_TLGP_CFG: TlgpConfig = {
  targetDocUrl: '',
  targetTabId: '',
  insertMode: 'append-end',
  insertHeading: '',
  tlgpMode: 'full',
  moduleTitle: '',
  sectionPrefix: '1.4',
  numberHeadings: false,
  docScope: 'all',
  detailMode: 'fast',
  extraBranches: '',
  codeDir: '',
  liveUrl: '',
  liveNote: '',
  refFiles: [],
  docxPath: '',
  imageScope: 'all',
  useLiveBrowser: false,
};

describe('ideHandoffPrompts', () => {
  it('buildTlgpMcpPrompt: upgrade mode includes target Google Doc URL and Rust native rule', () => {
    const prompt = buildTlgpMcpPrompt(
      TASK,
      {
        ...BASE_TLGP_CFG,
        tlgpMode: 'upgrade',
        targetDocUrl: 'https://docs.google.com/document/d/doc123/edit',
      },
      'compile',
    );
    assert.match(prompt, /kounter_tlgp\(action: "preview_prompt", taskId: "feat-abc-123"\)/);
    assert.match(prompt, /chế độ Nâng cấp/);
    assert.match(prompt, /không dùng script Python/);
    assert.match(prompt, /https:\/\/docs\.google\.com\/document\/d\/doc123\/edit/);
  });

  it('buildTlgpMcpPrompt: full mode omits target doc push step', () => {
    const prompt = buildTlgpMcpPrompt(TASK, BASE_TLGP_CFG, 'plan');
    assert.match(prompt, /lập kế hoạch TLGP chế độ Tạo mới/);
    assert.doesNotMatch(prompt, /Google Docs đích/);
  });

  it('buildBugfixMcpPrompt: supports fix, plan-only, trace, and empty bug list', () => {
    const fix = buildBugfixMcpPrompt(TASK, ['BUG-01', 'BUG-02'], 'fast');
    assert.match(fix, /kounter_bugfix_prompt\(taskId: "feat-abc-123", bugIds: \["BUG-01", "BUG-02"\]\)/);
    assert.match(fix, /kounter_checkpoint\(action: "capture"/);
    assert.match(fix, /kounter_bugfix_record_fix/);

    const plan = buildBugfixMcpPrompt(TASK, ['BUG-03'], 'plan-only');
    assert.match(plan, /chưa sửa file/);
    assert.doesNotMatch(plan, /kounter_checkpoint/);

    const trace = buildBugfixMcpPrompt(TASK, ['BUG-04'], 'trace');
    assert.match(trace, /soi luồng xác định lỗi FE hay BE/);
    assert.match(trace, /chưa sửa file/);

    const empty = buildBugfixMcpPrompt(TASK, [], 'fast');
    assert.match(empty, /các bug đang mở/);
    assert.match(empty, /kounter_bugfix_prompt\(taskId: "feat-abc-123"\)/);
  });

  it('buildFigmaCodeMcpPrompt: switches between plan and code and appends extra prompt', () => {
    const plan = buildFigmaCodeMcpPrompt(TASK, 'plan', 'Tách component filter riêng');
    assert.match(plan, /includePromptMode: "plan"/);
    assert.match(plan, /Yêu cầu thêm: Tách component filter riêng/);

    const code = buildFigmaCodeMcpPrompt(TASK, 'accept-edits');
    assert.match(code, /includePromptMode: "code"/);
    assert.match(code, /kounter_typecheck/);
    assert.match(code, /kounter_checkpoint\(action: "finalize"\)/);
  });

  it('buildBizflowMcpPrompt: summarize vs map-code with optional scopeDir', () => {
    const sum = buildBizflowMcpPrompt(TASK, 'summarize');
    assert.match(sum, /kounter_bizflow\(action: "get", taskId: "feat-abc-123"\)/);
    assert.match(sum, /kounter_get_task/);

    const map = buildBizflowMcpPrompt(TASK, 'map-code', 'src/app/features/employee');
    assert.match(map, /ưu tiên thư mục "src\/app\/features\/employee"/);
  });

  it('buildLiveAuditMcpPrompt: includes scope and feedback note when present', () => {
    const prompt = buildLiveAuditMcpPrompt(TASK, 'Màn danh sách', 'Kiểm tra padding nút');
    assert.match(prompt, /kounter_live_audit\(action: "prompt", taskId: "feat-abc-123"\)/);
    assert.match(prompt, /\(Màn danh sách\)/);
    assert.match(prompt, /Ghi chú thêm: Kiểm tra padding nút/);
  });

  it('buildChatMcpPrompt: handles task, contextLabel, and bare prompt', () => {
    assert.equal(buildChatMcpPrompt(null, '  hello  '), 'hello');
    assert.equal(
      buildChatMcpPrompt(null, 'Giải thích hàm này', 'Code'),
      '[Kounter · Code]\nGiải thích hàm này',
    );
    assert.match(
      buildChatMcpPrompt(TASK, 'Kiểm tra API', 'BizFlow'),
      /^\[Kounter · BizFlow · "Quản lý nhân viên" \(taskId: "feat-abc-123", repo: "\/Users\/ait\/ViettelOA\/viettel-oa-frontend"\)\]\nKiểm tra API$/,
    );
  });
});
