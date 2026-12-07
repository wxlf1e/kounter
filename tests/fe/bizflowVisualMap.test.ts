import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import type { BusinessHandbook, HandbookFigmaScreenInfo, HandbookScreen } from '../../src/lib/bizflowHandbook.ts';
import {
  buildActionStorySteps,
  buildScreenStoryboardSummaries,
  buildVisualPinsForScreen,
  resolveLinkedFigmaScreens,
  type FigmaNodeBox,
} from '../../src/lib/bizflowVisualMap.ts';

function sampleFigmaScreens(): HandbookFigmaScreenInfo[] {
  return [
    {
      id: 'fig-other',
      name: 'Cấu hình chung',
      frameRole: 'screen',
      hasReferencePng: true,
    },
    {
      id: 'fig-pkg-list',
      name: 'Danh sach goi cuoc',
      frameRole: 'screen',
      hasReferencePng: true,
    },
    {
      id: 'fig-pkg-empty',
      name: 'Danh sách gói cước [Empty]',
      frameRole: 'state',
      hasReferencePng: true,
    },
  ];
}

function sampleScreen(): HandbookScreen {
  return {
    id: 'scr-pkg',
    name: 'Danh sách gói cước',
    summary: 'Xem và tìm kiếm gói cước',
    figmaScreenNames: ['Danh sách gói cước'],
    uiDisplayRules: ['Ẩn nút Xóa khi gói đang hoạt động'],
    actions: [
      {
        id: 'act-load',
        name: 'Tải danh sách ban đầu',
        phase: 'on_load',
        trigger: 'Khi vừa mở màn hình',
        rules: ['Mặc định sắp xếp mới nhất trước'],
        apis: [
          {
            method: 'GET',
            endpoint: '/v1/packages',
            purpose: 'Lấy danh sách gói cước đang bán',
            fields: [
              { uiLabel: 'Tên gói', apiField: 'pkgName', direction: 'response', uiTarget: 'Cột Tên bảng', note: '' },
              { uiLabel: 'Từ khóa tìm kiếm', apiField: 'keyword', direction: 'request', uiTarget: 'Ô tìm kiếm', note: '' },
            ],
            responseBehaviors: [
              { condition: '200 OK có dữ liệu', uiHandling: 'Đổ danh sách vào bảng', status: 'ok' },
              { condition: 'BE trả data.items rỗng []', uiHandling: 'Hiện màn trống + nút Tạo mới', status: 'spec_only' },
              { condition: 'BE trả HTTP 500 hoặc timeout', uiHandling: 'Hiện thông báo lỗi + nút Thử lại', status: 'missing' },
            ],
          },
        ],
        edgeCases: [],
        codeDeviations: [],
      },
      {
        id: 'act-create',
        name: 'Tạo mới gói cước',
        phase: 'user_action',
        trigger: 'Bấm nút Tạo mới',
        rules: ['Mở popup tạo gói'],
        apis: [],
        edgeCases: [],
        codeDeviations: [],
      },
    ],
  };
}

describe('resolveLinkedFigmaScreens', () => {
  it('happy: matches Figma frames diacritic-insensitively and prioritizes primary screens with screenshots', () => {
    const linked = resolveLinkedFigmaScreens(sampleScreen(), sampleFigmaScreens());
    assert.equal(linked.length, 2);
    assert.equal(linked[0].id, 'fig-pkg-list');
    assert.equal(linked[1].id, 'fig-pkg-empty');
  });

  it('edge: returns empty array cleanly when figmaScreens is empty', () => {
    assert.deepEqual(resolveLinkedFigmaScreens(sampleScreen(), []), []);
  });
});

describe('buildVisualPinsForScreen', () => {
  it('happy: auto-matches labels to Figma IR coords, respects manual overrides, and marks unmatched fields unplaced', () => {
    const boxes: FigmaNodeBox[] = [
      { nodeId: 'n-1', name: 'PkgTitle', text: 'Tên gói', kind: 'TEXT', x: 0.12, y: 0.28, w: 0.15, h: 0.03 },
      { nodeId: 'n-2', name: 'BtnCreate', text: 'Tạo mới', kind: 'INSTANCE', x: 0.82, y: 0.10, w: 0.11, h: 0.04 },
    ];
    const overrides = [
      { pinKey: 'scr-pkg::act-load::input::keyword', figmaScreenId: 'fig-pkg-list', x: 0.4, y: 0.15, w: 0.2, h: 0.04 },
    ];

    const screen = sampleScreen();
    screen.actions[0].apis[0].fields.push({
      uiLabel: 'Mã nội bộ ẩn',
      apiField: 'internalCode',
      direction: 'response',
      uiTarget: 'State ẩn',
      note: '',
    });

    const pins = buildVisualPinsForScreen(screen, [], 'fig-pkg-list', boxes, overrides);
    assert.equal(pins.length, 4);

    const outPin = pins.find((p) => p.apiField === 'pkgName');
    assert.equal(outPin?.source, 'auto');
    assert.equal(outPin?.x, 0.12);

    const manualPin = pins.find((p) => p.apiField === 'keyword');
    assert.equal(manualPin?.source, 'manual');
    assert.equal(manualPin?.x, 0.4);

    const btnPin = pins.find((p) => p.kind === 'action');
    assert.equal(btnPin?.source, 'auto');
    assert.equal(btnPin?.x, 0.82);

    const hiddenPin = pins.find((p) => p.apiField === 'internalCode');
    assert.equal(hiddenPin?.source, 'unplaced');
  });
});

describe('buildActionStorySteps & buildScreenStoryboardSummaries', () => {
  it('happy: builds 3-step plain Vietnamese flow separating inputs, server call, success, empty, error, and gaps', () => {
    const scr = sampleScreen();
    const hb: BusinessHandbook = {
      schemaVersion: 2,
      featureName: 'Gói cước',
      summary: 'Quản lý gói',
      tlnvSources: [],
      featureScope: '',
      screens: [scr],
      gaps: [
        {
          id: 'g-1',
          severity: 'high',
          category: 'missing_case',
          title: 'Chưa rõ khi mất quyền tạo',
          detail: '',
          screenId: 'scr-pkg',
          actionId: 'act-create',
          questionForTeam: 'Ẩn nút hay báo 403?',
          source: 'tlnv',
          resolved: false,
          resolutionNote: '',
        },
      ],
    };

    const summaries = buildScreenStoryboardSummaries(hb, sampleFigmaScreens());
    assert.equal(summaries.length, 1);
    assert.equal(summaries[0].onLoadApiCount, 1);
    assert.equal(summaries[0].userActionCount, 1);
    assert.equal(summaries[0].openGapCount, 1);
    assert.equal(summaries[0].primaryFigmaScreen?.id, 'fig-pkg-list');

    const pins = buildVisualPinsForScreen(scr, hb.gaps, 'fig-pkg-list', [], []);
    const steps = buildActionStorySteps(scr, pins, hb.gaps);
    assert.equal(steps.length, 2);

    assert.equal(steps[0].isOnLoad, true);
    assert.equal(steps[0].whenLabel, 'Vừa mở màn hình');
    assert.equal(steps[0].hasApi, true);
    assert.equal(steps[0].inputPins.length, 1);
    assert.equal(steps[0].successPins.length, 1);
    assert.equal(steps[0].emptyCases.length, 1);
    assert.equal(steps[0].errorCases.length, 1);
    assert.ok(steps[0].successRules.some((r) => r.includes('Đổ danh sách vào bảng')));

    assert.equal(steps[1].hasApi, false);
    assert.equal(steps[1].openGaps.length, 1);
  });
});
