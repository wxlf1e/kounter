import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { humanizeError } from '../../src/lib/errorTranslate.ts';

describe('humanizeError', () => {
  it('matches the same rule for accented and legacy unaccented backend messages', () => {
    const accented = humanizeError('Không có file thay đổi nào trong phạm vi "master (abc)".');
    const legacy = humanizeError('Khong co file thay doi nao trong pham vi "master (abc)".');
    assert.equal(accented.title, 'Không có thay đổi nào để đóng gói');
    assert.equal(legacy.title, accented.title);
  });

  it('shows an accented Vietnamese backend message as-is instead of a generic technical error', () => {
    const info = humanizeError('Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.');
    assert.notEqual(info.title, 'Đã xảy ra lỗi kỹ thuật');
    assert.match(`${info.title} ${info.message}`, /Chưa chọn thư mục Repo đích/);
  });
});
