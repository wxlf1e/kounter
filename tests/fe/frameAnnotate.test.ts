import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  buildBatchFrameUpdates,
  collectComponentPresets,
  collectDisplayConditions,
  collectStatePresets,
  findSameRawNameIds,
  getScreenGroupNote,
  mergeFrameNotes,
  removeScreenGroupNote,
  renameScreenGroupNote,
  withScreenGroupNote,
} from '../../src/lib/frameAnnotate.ts';
import { formatStructuredFrameTitle } from '../../src/lib/frameTree.ts';
import type { Screen } from '../../src/lib/types.ts';

function makeScreen(partial: Partial<Screen> & { id: string; name: string }): Screen {
  return {
    ...partial,
    meta: partial.meta ?? { nodeName: partial.name },
  };
}

describe('frameAnnotate screenGroupNotes helpers', () => {
  it('gets, sets, deletes, and renames screen group notes case-insensitively', () => {
    let map = withScreenGroupNote(undefined, '  Quản Lý Nhân Sự ', 'Chỉ Admin được sửa');
    assert.equal(getScreenGroupNote(map, 'quản lý nhân sự'), 'Chỉ Admin được sửa');
    assert.equal(getScreenGroupNote(map, 'QUẢN LÝ NHÂN SỰ'), 'Chỉ Admin được sửa');

    const renamed = renameScreenGroupNote(map, 'Quản lý nhân sự', 'Danh sách nhân viên');
    assert.ok(renamed);
    assert.equal(getScreenGroupNote(renamed, 'Quản lý nhân sự'), '');
    assert.equal(getScreenGroupNote(renamed, 'danh sách nhân viên'), 'Chỉ Admin được sửa');

    const unchangedRename = renameScreenGroupNote(renamed, 'Không tồn tại', 'Mới');
    assert.equal(unchangedRename, null);

    map = withScreenGroupNote(renamed, 'Danh sách nhân viên', '   ');
    assert.equal(getScreenGroupNote(map, 'Danh sách nhân viên'), '');

    const removed = removeScreenGroupNote({ 'Màn Hình A': 'Ghi chú' }, 'màn hình a');
    assert.deepEqual(removed, {});
  });
});

describe('frameAnnotate preset collectors & mergeFrameNotes', () => {
  it('collects component presets sorted by frequency and keeps first non-empty condition', () => {
    assert.deepEqual(collectComponentPresets([]), []);

    const screens: Screen[] = [
      makeScreen({ id: '1', name: 'F1', componentName: 'Modal Xóa' }),
      makeScreen({ id: '2', name: 'F2', componentName: 'modal xóa', displayCondition: 'Khi bấm Xóa' }),
      makeScreen({ id: '3', name: 'F3', componentName: 'Modal Upload', displayCondition: 'Khi bấm Import' }),
      makeScreen({ id: '4', name: 'F4', componentName: 'Modal Upload' }),
      makeScreen({ id: '5', name: 'F5', componentName: 'Modal Upload' }),
    ];

    const presets = collectComponentPresets(screens);
    assert.equal(presets.length, 2);
    assert.equal(presets[0].componentName, 'Modal Upload');
    assert.equal(presets[0].count, 3);
    assert.equal(presets[0].displayCondition, 'Khi bấm Import');
    assert.equal(presets[1].componentName, 'Modal Xóa');
    assert.equal(presets[1].count, 2);
    assert.equal(presets[1].displayCondition, 'Khi bấm Xóa');
  });

  it('collects state presets and deduplicates defaults vs custom labels within cap', () => {
    const screens: Screen[] = [
      makeScreen({ id: '1', name: 'F1', stateLabel: 'mặc định' }),
      makeScreen({ id: '2', name: 'F2', stateLabel: 'Đang tải' }),
      makeScreen({ id: '3', name: 'F3', stateLabel: 'Mất quyền' }),
      makeScreen({ id: '4', name: 'F4', stateLabel: 'Dư thừa' }),
      makeScreen({ id: '5', name: 'F5', stateLabel: 'Extra' }),
    ];

    const presets = collectStatePresets(screens, 8);
    assert.equal(presets.length, 8);
    assert.equal(presets[0], 'Mặc định');
    assert.ok(presets.includes('Đang tải'));
    assert.ok(presets.includes('Mất quyền'));
    assert.ok(!presets.includes('Extra'));
    assert.equal(presets.filter((p) => p.toLowerCase() === 'mặc định').length, 1);

    assert.deepEqual(
      collectDisplayConditions([
        makeScreen({ id: '1', name: 'A', displayCondition: 'Khi bấm Thêm' }),
        makeScreen({ id: '2', name: 'B', displayCondition: 'khi bấm thêm' }),
        makeScreen({ id: '3', name: 'C', displayCondition: 'Khi hover' }),
      ]),
      ['Khi bấm Thêm', 'Khi hover'],
    );
  });

  it('merges notes without duplicating identical lines in append mode and supports replace', () => {
    assert.equal(mergeFrameNotes('', 'Ghi chú A', 'append'), 'Ghi chú A');
    assert.equal(mergeFrameNotes('Cũ', 'Mới', 'append'), 'Cũ\nMới');
    assert.equal(mergeFrameNotes('Cũ\nMới', 'Mới', 'append'), 'Cũ\nMới');
    assert.equal(mergeFrameNotes('Cũ', 'Thay thế', 'replace'), 'Thay thế');
    assert.equal(mergeFrameNotes('Giữ nguyên', '   ', 'replace'), 'Giữ nguyên');
  });

  it('finds frames sharing the same raw Figma frame name', () => {
    assert.deepEqual(findSameRawNameIds([], 'Upload'), []);
    const screens = [
      makeScreen({ id: 's1', name: 'Màn hình: A', meta: { nodeName: 'Upload file excel' } }),
      makeScreen({ id: 's2', name: 'Quản lý nhân sự' }),
      makeScreen({ id: 's3', name: 'upload file excel', meta: { nodeName: 'upload file excel' } }),
    ];
    assert.deepEqual(findSameRawNameIds(screens, 'Upload file excel'), ['s1', 's3']);
  });
});

describe('buildBatchFrameUpdates', () => {
  it('assigns Component + displayCondition + notes across multiple selected frames', () => {
    const screens: Screen[] = [
      makeScreen({
        id: 'root-1',
        name: 'Màn hình: Quản lý nhân sự - Mặc định',
        screenName: 'Quản lý nhân sự',
        frameRole: 'screen',
      }),
      makeScreen({
        id: 'mod-1',
        name: 'Upload file excel',
        notes: 'Max 5MB',
      }),
      makeScreen({
        id: 'mod-2',
        name: 'Upload file excel - Lỗi',
      }),
    ];

    const updates = buildBatchFrameUpdates(
      screens,
      new Set(['mod-1', 'mod-2']),
      {
        screenName: 'Quản lý nhân sự',
        routeHint: '/oa/staff',
        applyAsComp: true,
        componentName: 'Modal Upload Excel',
        displayCondition: 'Khi bấm Import Excel',
        stateLabel: '',
        notes: 'Chỉ nhận .xlsx',
        notesMode: 'append',
      },
      formatStructuredFrameTitle,
    );

    assert.equal(updates.length, 2);
    assert.equal(updates[0].frameRole, 'component');
    assert.equal(updates[0].parentScreenId, 'root-1');
    assert.equal(updates[0].componentName, 'Modal Upload Excel');
    assert.equal(updates[0].displayCondition, 'Khi bấm Import Excel');
    assert.equal(updates[0].notes, 'Max 5MB\nChỉ nhận .xlsx');
    assert.equal(updates[0].stateLabel, '');
    assert.equal(updates[0].name, 'Màn hình Quản lý nhân sự - Component Modal Upload Excel');
    assert.equal(updates[1].stateLabel, 'Lỗi');
    assert.equal(updates[1].notes, 'Chỉ nhận .xlsx');
    assert.equal(updates[1].name, 'Màn hình Quản lý nhân sự - Component Modal Upload Excel - Lỗi');
  });

  it('does not self-parent when converting an existing root frame into a component', () => {
    const screens: Screen[] = [
      makeScreen({
        id: 'root-1',
        name: 'Modal Upload',
        screenName: 'Quản lý nhân sự',
        frameRole: 'screen',
      }),
      makeScreen({ id: 'mod-2', name: 'Modal Upload - Lỗi' }),
    ];

    const updates = buildBatchFrameUpdates(
      screens,
      new Set(['root-1', 'mod-2']),
      {
        screenName: 'Quản lý nhân sự',
        routeHint: '/oa/staff',
        applyAsComp: true,
        componentName: 'Modal Upload',
        displayCondition: 'Khi bấm Import',
        stateLabel: 'Mở',
        notes: '',
        notesMode: 'append',
      },
      formatStructuredFrameTitle,
    );

    assert.equal(updates[0].frameRole, 'shared-component');
    assert.equal(updates[0].parentScreenId, '');
    assert.equal(updates[0].stateLabel, 'Mở');
    assert.equal('notes' in updates[0], false);
  });

  it('assigns primary screen + states when applyAsComp is false', () => {
    const screens: Screen[] = [
      makeScreen({ id: 'a1', name: 'Quản lý nhân sự' }),
      makeScreen({ id: 'a2', name: 'Quản lý nhân sự - Trống' }),
    ];

    const updates = buildBatchFrameUpdates(
      screens,
      new Set(['a1', 'a2']),
      {
        screenName: 'Quản lý nhân sự',
        routeHint: '/oa/staff',
        applyAsComp: false,
        componentName: '',
        displayCondition: '',
        stateLabel: '',
        notes: 'Áp dụng chung',
        notesMode: 'replace',
      },
      formatStructuredFrameTitle,
    );

    assert.equal(updates[0].frameRole, 'screen');
    assert.equal(updates[0].parentScreenId, '');
    assert.equal(updates[0].stateLabel, 'Mặc định');
    assert.equal(updates[1].frameRole, 'state');
    assert.equal(updates[1].parentScreenId, 'a1');
    assert.equal(updates[1].stateLabel, 'Trống');
    assert.equal(updates[1].notes, 'Áp dụng chung');
  });
});
