import assert from 'node:assert/strict';
import test from 'node:test';

import { foldVi, searchSettingsCatalog, SETTINGS_CATALOG } from '../../src/lib/settingsSearch.ts';

test('foldVi normalizes Vietnamese accents and whitespace cleanly', () => {
  assert.equal(foldVi('  Quyền & Đã duyệt  '), 'quyen & da duyet');
});

test('searchSettingsCatalog returns empty on blank query and matches multi-token queries', () => {
  assert.equal(searchSettingsCatalog('').length, 0);
  assert.equal(searchSettingsCatalog('   ').length, 0);

  const permHits = searchSettingsCatalog('quyen');
  assert.ok(permHits.some((x) => x.section === 'permissions'));

  const autoApproveHits = searchSettingsCatalog('auto approve');
  assert.ok(autoApproveHits.length >= 1);
  assert.ok(autoApproveHits.every((x) => x.section === 'permissions'));

  const mcpHits = searchSettingsCatalog('mcp');
  assert.ok(mcpHits.some((x) => x.section === 'extensions'));

  const sandboxHits = searchSettingsCatalog('sandbox');
  assert.ok(sandboxHits.some((x) => x.id === 'perm-sandbox'));

  const themeHits = searchSettingsCatalog('giao dien');
  assert.ok(themeHits.some((x) => x.section === 'appearance'));
  assert.ok(SETTINGS_CATALOG.length >= 15);
});
