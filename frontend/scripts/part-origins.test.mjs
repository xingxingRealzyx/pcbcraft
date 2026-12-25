// Fixed IPC replies exercise missing and invalid models without changing a user's libraries.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { engine } from './design-engine.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const repository = 'https://github.com/xingxingRealzyx/pcbcraft-library';
const commit = '1'.repeat(40);
const nextCommit = '2'.repeat(40);
const modelKey = 'a'.repeat(64);
const library = { library_id: 'passives', revision: 'v3.0', sha256: '5'.repeat(64) };
const sourceHash = 'b'.repeat(64);
const resourceHash = 'c'.repeat(64);
const origin = {
  kind: 'integrated',
  library_sha256: library.sha256,
  status: 'unreviewed',
  baseline: true,
  library_id: 'passives',
  revision: 'v3.0',
  part_id: 'R_0603',
  footprint: '0603',
  definition: 'passives.json',
  facets: {
    symbol: { status: 'ready', provenance: 'PCBCraft', sha256: resourceHash },
    land: {
      status: 'ready',
      provenance: 'Imported geometry',
      source_file: 'R.kicad_mod',
      source_sha256: sourceHash,
      sha256: resourceHash,
    },
    body: { status: 'missing' },
    time: { status: 'missing' },
    freq: { status: 'missing' },
  },
};
const items = [
  { id: 'one', reference: 'R1', value: '10k', model_key: modelKey, origin },
  {
    id: 'two',
    reference: 'U2',
    value: 'AFE',
    model_key: 'd'.repeat(64),
    origin: {
      kind: 'generated',
      status: 'changed',
      baseline: false,
      manufacturer: 'Acme',
      mpn: 'AD123',
      evidence: 'Acme AN10 p.8',
      reason: 'invalid_resource',
      facets: { land: { status: 'invalid', sha256: resourceHash } },
    },
  },
  {
    id: 'three',
    reference: 'J3',
    value: 'USB',
    origin: { kind: 'unbound', status: 'unbound', baseline: false, facets: {} },
  },
  {
    id: 'four',
    reference: 'U4',
    value: 'ADC',
    model_key: 'e'.repeat(64),
    origin: { kind: 'imported', status: 'unknown', baseline: false, facets: {} },
  },
];
const audit = {
  total: items.length,
  counts: { baseline: 1, unreviewed: 1, changed: 1, unknown: 1, unbound: 1 },
  items,
};
const part = {
  part_id: 'R_0603',
  name: 'Resistor',
  value: '10k',
  footprint: 'R-0603',
  symbol_kind: 'resistor',
  pin_count: 1,
  pad_count: 1,
  builtin: false,
  origin,
  model_key: modelKey,
  x: 0,
  y: 0,
  reference: 'R2',
  notes: [],
  outline_size_mm: [1.5, 0.9],
  pins: [{ id: '1', name: 'end', electrical_type: 'passive' }],
  pads: [{ id: '1', shape: 'rect', size_mm: [0.4, 0.3], xy_mm: [0, 0], mount: 'smd' }],
};

async function workbench(
  t,
  {
    kind,
    language,
    theme,
    configured = true,
    stale = false,
    managed = 'local',
    offline = false,
    records = items,
    objects,
    catalogItems = [part],
    previewPart,
    arrayPlacements,
    live,
  },
) {
  const server = await createServer({
    root,
    logLevel: 'error',
    server: { host: '127.0.0.1', hmr: false, port: 0, strictPort: false },
  });
  await server.listen();
  t.after(() => server.close());
  const browser = await chromium.launch({ executablePath: process.env.PCBC_CHROMIUM || undefined });
  t.after(() => browser.close());
  const page = await browser.newPage({ viewport: { width: 1360, height: 820 } });
  const errors = [];
  const calls = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.setDefaultTimeout(6500);
  const doc = {
    kind,
    id: 'fixture-' + kind,
    name: 'Demo',
    revision: 8,
    dirty: false,
    read_only: kind === 'intlib',
    path: kind === 'intlib' ? '/demo/Library.IntLib' : null,
    data: {
      objects: objects ?? items.map((o, i) => ({
        id: o.id,
        type: kind === 'pcb' ? 'footprint' : 'component',
        name: o.reference,
        x: i * 5_000_000,
        y: 0,
        w: 1_500_000,
        h: 900_000,
        model_key: o.model_key,
        layer: kind === 'pcb' ? 'Top Layer' : undefined,
      })),
    },
  };
  let fail = kind === 'pcb';
  let synced = false;
  const catalog = () => ({
    library: configured || synced ? library : null,
    items: configured || synced ? catalogItems : [],
    managed_by: managed,
    ...(managed === 'github' && { repository, commit: synced ? nextCommit : commit }),
  });
  await page.exposeFunction('invokeFixture', async (cmd, { method, params } = {}) => {
    if (cmd === 'file_dialog') return '/demo/Library.IntLib';
    if (cmd !== 'design_request') return 1;
    calls.push({ method, params });
    if (live && !['system.info', 'agent.proposals'].includes(method)) return live(method, params);
    switch (method) {
      case 'workspace.get':
        return { active: doc.id, documents: [doc] };
      case 'system.info':
        return { stickhub: false };
      case 'agent.proposals':
        return { proposals: [] };
      case 'board.connectivity':
        return {
          document_id: doc.id,
          revision: doc.revision,
          unconnected_count: 0,
          airwires: [],
          nets: [],
        };
      case 'parts.audit':
        if (fail) throw Error('audit failed');
        return { ...audit, items: records, library: configured ? library : null };
      case 'board.array_placements':
        return arrayPlacements(params);
      case 'parts.list':
        return catalog();
      case 'parts.sync':
        if (offline) throw Error('offline');
        synced = true;
        return catalog();
      case 'parts.inspect':
        if (stale) return { ...part, origin: { ...origin, library_sha256: '4'.repeat(64) } };
        return catalogItems.find((item) => item.part_id === params.part_id) ?? part;
      case 'parts.import':
        if (previewPart) return previewPart(params);
        if (!params.symbol_name) return { symbol_names: ['SENSOR', 'SENSOR_ALT'] };
        return {
          ...part,
          part_id: params.part_id,
          origin: { ...origin, kind: 'imported', baseline: false, source_format: 'easyeda-pro' },
        };
      case 'parts.place':
        return { active: doc.id, documents: [doc] };
      case 'library.inspect':
        return { components: [{ name: 'Resistor', id: 'R_0603' }], diagnostics: [] };
      case 'parts.install':
        if (stale && !params.preview) throw Error('library changed');
        return {
          ...library,
          current_sha256: configured ? '8'.repeat(64) : 'none',
          total: 1,
          installed: !params.preview,
          diagnostics: [],
        };
      case 'component.get':
        return { name: 'Model from R1' };
      default:
        throw Error('Unexpected IPC: ' + method);
    }
  });
  await page.addInitScript(
    ({ language, theme }) => {
      localStorage.setItem(
        'pcbcraft.workbench.v1',
        JSON.stringify({ language, theme, snapshots: false }),
      );
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
      window.__TAURI_INTERNALS__ = {
        invoke: (cmd, args) => window.invokeFixture(cmd, args),
        transformCallback: () => 1,
        unregisterCallback() {},
      };
    },
    { language, theme },
  );
  await page.goto(server.resolvedUrls.local[0]);
  await page.locator('.inspector').waitFor();
  assert.equal(await page.locator('html').getAttribute('data-theme'), theme);
  const button = (scope, name) => scope.getByRole('button', { name, exact: true });
  const dialog = page.getByRole('dialog');
  const menu = async (command) => {
    await button(page.locator('.menubar'), language === 'zh' ? '设计' : 'Design').click();
    await button(page.getByRole('menu'), command).click();
  };
  return {
    page,
    dialog,
    menu,
    button,
    calls,
    errors,
    recover: () => {
      fail = false;
    },
  };
}

test('原理图从菜单查看来源，筛选、定位并从检查器回到同一位号', async (t) => {
  const { page, dialog, menu, button, calls, errors } = await workbench(t, {
    kind: 'sch',
    language: 'zh',
    theme: 'light',
  });
  await menu('器件来源…');
  const details = dialog.locator('.part-origin-item');
  await details.getByText(/内容与自有库一致/).waitFor();
  assert.equal(await dialog.locator('.part-array-export').count(), 0);
  assert.equal(await details.locator('.part-origin-resource').count(), 5);
  assert.equal(await details.locator('.part-origin-status').textContent(), '匹配自有库');
  await details.getByText('待复核', { exact: true }).waitFor();
  await details.locator('summary').filter({ hasText: '2D 封装' }).click();
  await details.getByText('R.kicad_mod').waitFor();
  await details.getByText(sourceHash, { exact: true }).waitFor();
  await details.getByText(resourceHash, { exact: true }).filter({ visible: true }).waitFor();
  await details.getByText('文档模型标识').click();
  await details.getByText(modelKey).waitFor();
  const list = dialog.locator('.part-origin-list button');
  const filters = dialog.locator('.part-origin-filters');
  await filters.getByRole('button', { name: /匹配自有库/ }).click();
  assert.equal(await list.count(), 1);
  assert.equal(await list.locator('.part-origin-status').getAttribute('data-status'), 'baseline');
  await filters.getByRole('button', { name: /^库外/ }).click();
  assert.equal(await list.count(), 3);
  assert.equal(await list.locator('[data-status=baseline]').count(), 0);
  await filters.getByRole('button', { name: /^待复核/ }).click();
  assert.equal(await list.count(), 0);
  assert(await button(dialog, '定位').isDisabled());
  await dialog.getByRole('button', { name: /^全部/ }).click();
  const query = dialog.getByRole('searchbox');
  await query.fill('passives R1 0603');
  assert.equal(await list.count(), 1);
  await query.fill('ad123');
  await details.getByText('Acme AN10 p.8').waitFor();
  await details.getByText(/模型资源校验失败/).waitFor();
  assert.equal(await details.getByText('无效').count(), 1);
  await query.fill('nothing');
  await dialog.getByText('没有匹配的器件').waitFor();
  assert.ok(await button(dialog, '定位').isDisabled());
  await query.fill('U2');
  await button(dialog, '定位').click();
  await button(page.locator('.inspector'), '器件来源').click();
  await details.getByRole('heading', { name: /U2/ }).waitFor();
  const audits = calls.filter((c) => c.method === 'parts.audit');
  assert.ok(audits.length >= 2);
  for (const call of audits)
    assert.deepEqual(call.params, { document_id: 'fixture-sch', expected_revision: 8 });
  await list.filter({ hasText: 'R1' }).click();
  await button(dialog, '查看器件模型').click();
  await page.getByRole('heading', { name: 'Model from R1' }).waitFor();
  assert.equal(calls.findLast((c) => c.method === 'component.get').params.instance_id, 'one');
  assert.deepEqual(errors, []);
});

test('PCB inspector reads the selected footprint in dark mode and recovers from a failed request', async (t) => {
  const { page, dialog, button, calls, errors, recover } = await workbench(t, {
    kind: 'pcb',
    language: 'en',
    theme: 'dark',
  });
  await button(page.locator('.sidebar'), 'Objects').click();
  await button(page.locator('.sidebar'), 'J3').click();
  await button(page.locator('.inspector'), 'Part sources').click();
  await dialog
    .getByRole('alert')
    .getByText(/audit failed/)
    .waitFor();
  recover();
  await button(dialog, 'Retry').click();
  await dialog.getByRole('heading', { name: /J3/ }).waitFor();
  assert.ok(await button(dialog, 'View component model').isDisabled());
  await dialog.locator('.part-origin-filters button').filter({ hasText: 'Unknown source' }).click();
  await dialog.getByRole('heading', { name: /U4/ }).waitFor();
  await page.setViewportSize({ width: 510, height: 750 });
  assert.ok(await dialog.evaluate((d) => d.scrollWidth <= d.clientWidth + 1));
  await dialog.locator('.part-origin-filters button').filter({ hasText: 'In my library' }).click();
  await button(dialog, 'View component model').click();
  await page.getByRole('heading', { name: 'Model from R1' }).waitFor();
  assert.equal(calls.findLast((c) => c.method === 'component.get').params.facet, 'land');
  assert.deepEqual(errors, []);
});

test('PCB 阵列贴装由明确选中的料号导出，核验失败、取消或重选不复用旧结果', async (t) => {
  const board = {
    format: 'pcbcraft.array-placements/1',
    revision: 8,
    part_id: 'R_0603',
    mpn: 'TEST-ONLY',
    board_sha256: '7'.repeat(64),
    library_sha256: library.sha256,
    library_revision: 1,
    thickness_nm: 1600000,
    placements: [
      {
        reference: 'R1',
        model_key: modelKey,
        origin_nm: [0, -1234567],
        side: 'top',
        rotation_deg: 90,
      },
      {
        reference: 'R3',
        model_key: modelKey,
        origin_nm: [10000000, 0],
        side: 'bottom',
        rotation_deg: 0,
      },
    ],
    dnp: ['R2'],
  };
  let mode = 'error',
    finish;
  const { page, dialog, menu, button, calls, errors, recover } = await workbench(t, {
    kind: 'pcb',
    language: 'zh',
    theme: 'light',
    arrayPlacements: () => {
      if (mode === 'error') throw Error('请在叠层中明确设置板厚');
      if (mode === 'delayed')
        return new Promise((resolve) => {
          finish = () => resolve(board);
        });
      if (mode === 'stale') return { ...board, revision: 9 };
      return board;
    },
  });
  await page.evaluate(() => {
    const ipc = window.__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    window.isTauri = true;
    window.saves = [];
    ipc.invoke = async (cmd, args, options) => {
      if (cmd !== 'studio_save') return invoke(cmd, args, options);
      window.saves.push(JSON.parse(new TextDecoder().decode(args)));
      return window.cancelSave ? null : '/demo/Demo-R_0603.json';
    };
  });
  recover();
  await menu('器件来源…');
  const action = button(dialog, '导出阵列贴装');
  const info = dialog.locator('.part-array-export');
  const pick = (ref) => dialog.locator('.part-origin-list button').filter({ hasText: ref }).click();
  assert(await action.isDisabled());
  await pick('R1');
  assert(await action.isEnabled());
  await info.getByText(/ArrayCraft.*WAV/).waitFor();
  await action.click();
  await info.getByRole('alert').filter({ hasText: '明确设置板厚' }).waitFor();
  assert.deepEqual(calls.findLast((c) => c.method === 'board.array_placements').params, {
    document_id: 'fixture-pcb',
    expected_revision: 8,
    part_id: 'R_0603',
  });
  mode = 'stale';
  await action.click();
  await info.getByRole('alert').filter({ hasText: '板图版本不符' }).waitFor();
  mode = 'delayed';
  await action.click();
  await button(dialog, '正在导出…').waitFor();
  await pick('J3');
  assert(await action.isDisabled());
  finish();
  await pick('R1');
  mode = 'success';
  await action.click();
  await info
    .getByRole('status')
    .filter({ hasText: /Demo-R_0603.json.*2 个已装.*1 个未装.*1.6 mm/ })
    .waitFor();
  assert.deepEqual(await page.evaluate(() => window.saves), [board]);
  await page.evaluate(() => {
    window.cancelSave = true;
  });
  await action.click();
  await info.getByText('已取消保存', { exact: true }).waitFor();
  await page.setViewportSize({ width: 856, height: 610 });
  assert(await info.evaluate((d) => d.scrollWidth <= d.clientWidth + 1));
  await pick('J3');
  assert.equal(await info.getByRole('status').count(), 0);
  await dialog.getByRole('searchbox').fill('R1');
  assert(await action.isDisabled());
  assert.deepEqual(errors, []);
});

test('Live PCB array export preserves verified footprint origins, layer and DNP', async (t) => {
  const live = engine(t);
  const path = join(live.dir, 'Test.IntLib');
  const symbol = join(live.dir, 'Mic.kicad_sym');
  const footprint = join(live.dir, 'Mic.kicad_mod');
  writeFileSync(
    symbol,
    `(kicad_symbol_lib (version 20231120)
    (symbol "MIC" (property "Reference" "M") (symbol "MIC_1_1"
    (pin passive line (name "OUT") (number "1"))
    (pin passive line (name "GND") (number "2")))))`,
  );
  writeFileSync(
    footprint,
    `(footprint "MIC"
    (pad "1" smd rect (at 1 0) (size 0.5 0.5) (layers "F.Cu" "F.Mask"))
    (pad "2" smd rect (at -1 0) (size 0.5 0.5) (layers "F.Cu" "F.Mask")))`,
  );
  const lib = await live('parts.build', {
    path,
    library_id: 'Fixtures',
    items: [
      {
        part_id: 'TEST-MIC',
        format: 'kicad',
        symbol_path: symbol,
        footprint_path: footprint,
        origin: { library_id: 'Array', revision: '1', mpn: 'TEST-ONLY' },
      },
    ],
  });
  await live('parts.install', {
    path,
    expected_current: 'none',
    expected_sha256: lib.sha256,
    preview: false,
  });
  await live('document.new', { kind: 'sch' });
  for (const reference of ['M3', 'M2', 'M1'])
    await live('parts.place', { reference, part_id: 'TEST-MIC' });
  await live('sheet.to_pcb');
  await live('board.set_stackup', { board_thickness_nm: 1200000 });
  const { data } = await live('document.get');
  for (const [name, changes] of [
    ['M3', { dnp: true }],
    ['M2', { x: -1200003, y: 8000009, rotation: -90, layer: 'Bottom Layer' }],
  ]) {
    const { id } = data.objects.find((o) => o.type === 'footprint' && o.name === name);
    await live('object.update', { id, changes });
  }
  const { page, dialog, menu, button, errors } = await workbench(t, {
    kind: 'pcb',
    language: 'en',
    theme: 'dark',
    live,
  });
  await menu('Part sources…');
  await dialog.locator('.part-origin-list button').filter({ hasText: 'M2' }).click();
  const download = page.waitForEvent('download');
  await button(dialog, 'Export array placements').click();
  const file = await download;
  assert.match(file.suggestedFilename(), /-TEST-MIC\.json$/);
  const board = JSON.parse(readFileSync(await file.path(), 'utf8'));
  assert.deepEqual(board, await live('board.array_placements', { part_id: 'TEST-MIC' }));
  assert.deepEqual(board.placements[1].origin_nm, [-1200003, 8000009]);
  assert.equal(board.placements[1].side, 'bottom');
  assert.deepEqual(board.dnp, ['M3']);
  await dialog
    .locator('.part-array-export [role=status]')
    .filter({ hasText: /2 placed.*1 DNP.*1.2 mm/ })
    .waitFor();
  if (process.env.PCBC_UI_SCREENSHOTS)
    await page.screenshot({ path: join(process.env.PCBC_UI_SCREENSHOTS, 'pcb-array-export.png') });
  assert.deepEqual(errors, []);
});

test('放置器件只显示自有库，按预览模型标识提交', async (t) => {
  const { page, dialog, menu, button, calls, errors } = await workbench(t, {
    kind: 'sch',
    language: 'zh',
    theme: 'light',
  });
  await button(page.locator('.toolbar'), '放置器件').click();
  await dialog.getByText(/仅使用自有库/).waitFor();
  await dialog.locator('summary').filter({ hasText: '集成库' }).click();
  await dialog.getByText('passives.json').waitFor();
  await dialog.locator('.part-origin-key summary').click();
  await dialog.getByText(modelKey).waitFor();
  assert.equal(await dialog.getByText('导入符号与封装').count(), 0);
  await button(dialog, '放置器件').click();
  await dialog.waitFor({ state: 'hidden' });
  assert.equal(
    calls.findLast((c) => c.method === 'parts.place').params.expected_model_key,
    modelKey,
  );
  await menu('从集成库放置器件…');
  await dialog.getByText(/仅使用自有库/).waitFor();
  assert.equal(await dialog.locator('select').count(), 0);
  assert.deepEqual(errors, []);
});

test('选件器可跨分类、封装、参数和厂商型号搜索并兼容旧库', async (t) => {
  const { dialog, menu, calls, errors } = await workbench(t, {
    kind: 'sch',
    language: 'zh',
    theme: 'light',
    catalogItems: [
      { ...part, category: '无源器件/电阻', manufacturer: 'Acme', mpn: 'RX1002' },
      { ...part, part_id: 'R_OLD', name: 'Legacy' },
    ],
  });
  await menu('原生器件库…');
  const query = dialog.getByRole('searchbox');
  const names = dialog.locator('.parts-list strong');
  await query.fill('  电阻   0603　10K ');
  assert.deepEqual(await names.allTextContents(), ['Resistor']);
  await query.fill('rx1002 无源器件/电阻 ACME');
  assert.deepEqual(await names.allTextContents(), ['Resistor']);
  await query.fill('电阻 0402');
  await dialog.getByText('没有匹配的器件').waitFor();
  await query.fill('  ');
  assert.deepEqual(await names.allTextContents(), ['Resistor', 'Legacy']);
  await query.fill('R-0603 resistor 10k');
  assert.deepEqual(await names.allTextContents(), ['Resistor', 'Legacy']);
  assert.equal(calls.filter((c) => c.method === 'parts.list').length, 1);
  assert.deepEqual(errors, []);
});

test('未配置自有库时显示建库步骤且禁止放置', async (t) => {
  const { page, dialog, menu, button, calls, errors } = await workbench(t, {
    kind: 'sch',
    language: 'zh',
    theme: 'light',
    configured: false,
  });
  await menu('原生器件库…');
  await dialog.getByText('尚未配置自有库').waitFor();
  assert.equal(await button(dialog, '放置器件').count(), 0);
  assert.equal(await button(dialog, '同步器件库').count(), 0);
  assert.equal(calls.filter((c) => c.method === 'parts.inspect').length, 0);
  await dialog.getByText(/新建集成库工程/).click();
  await page.locator('.kind-list .chosen').filter({ hasText: '.LibPkg' }).waitFor();
  assert.deepEqual(errors, []);
});

test('版本变化时禁用单次和连续放置', async (t) => {
  const { dialog, menu, button, errors } = await workbench(t, {
    kind: 'sch',
    language: 'zh',
    theme: 'dark',
    stale: true,
  });
  await menu('原生器件库…');
  await dialog.getByRole('alert').filter({ hasText: '不匹配' }).waitFor();
  assert.ok(await button(dialog, '放置器件').isDisabled());
  assert.ok(await button(dialog, '连续放置').isDisabled());
  assert.deepEqual(errors, []);
});

test('IntLib activation checks both hashes, cancellation has no effect', async (t) => {
  const { dialog, page, button, calls, errors } = await workbench(t, {
    kind: 'intlib',
    language: 'en',
    theme: 'dark',
  });
  const install = button(page, 'Set as sole parts library');
  await install.click();
  await dialog.getByText(library.library_id).waitFor();
  await dialog.getByText(library.revision).waitFor();
  await dialog.getByText('8'.repeat(64)).waitFor();
  await button(dialog, 'Cancel').click();
  assert.ok(calls.filter((c) => c.method === 'parts.install').every((c) => c.params.preview));
  await install.click();
  await button(dialog, 'Confirm replacement').click();
  await dialog.waitFor({ state: 'hidden' });
  assert.deepEqual(calls.findLast((c) => c.method === 'parts.install').params, {
    path: '/demo/Library.IntLib',
    preview: false,
    expected_sha256: library.sha256,
    expected_current: '8'.repeat(64),
  });
  assert.deepEqual(errors, []);
});

test('首次启用前文件变化必须重新预览', async (t) => {
  const { dialog, page, button, errors } = await workbench(t, {
    kind: 'intlib',
    language: 'zh',
    theme: 'light',
    configured: false,
    stale: true,
  });
  await button(page, '设为唯一器件库').click();
  await button(dialog, '确认启用').click();
  await dialog.getByRole('alert').filter({ hasText: 'library changed' }).waitFor();
  assert.equal(await button(dialog, '确认启用').count(), 0);
  await button(dialog, '重新预览').click();
  await button(dialog, '确认启用').waitFor();
  assert.deepEqual(errors, []);
});

test('GitHub 首次同步从未发布状态进入自有库，来源可核对', async (t) => {
  const { dialog, menu, button, calls, errors } = await workbench(t, {
    kind: 'sch',
    language: 'zh',
    theme: 'light',
    configured: false,
    managed: 'github',
  });
  await menu('原生器件库…');
  await dialog.getByText('暂无可用的自有库').waitFor();
  await dialog.getByText(repository).waitFor();
  await dialog.getByText(commit).waitFor();
  assert.equal(await button(dialog, '放置器件').count(), 0);
  assert.equal(await dialog.getByText(/设为唯一器件库/).count(), 0);
  await button(dialog, '同步器件库').click();
  await dialog.getByText(nextCommit).waitFor();
  await dialog.getByText('Resistor', { exact: true }).first().waitFor();
  assert.deepEqual(calls.findLast((c) => c.method === 'parts.sync').params, {});
  assert.equal(calls.filter((c) => c.method === 'parts.list').length, 1);
  assert.ok(!calls.some((c) => c.method === 'parts.install'));
  assert.deepEqual(errors, []);
});

test('已发布库同步失败仍能核对原版本，保留正在编辑的器件值', async (t) => {
  const { dialog, menu, button, errors } = await workbench(t, {
    kind: 'sch',
    language: 'zh',
    theme: 'dark',
    managed: 'github',
    offline: true,
  });
  await menu('原生器件库…');
  await dialog.getByLabel('器件值').fill('2k2');
  await button(dialog, '同步器件库').click();
  await dialog.getByRole('alert').filter({ hasText: 'offline' }).waitFor();
  assert.equal(await dialog.getByLabel('器件值').inputValue(), '2k2');
  await dialog.getByText(commit).waitFor();
  assert.deepEqual(errors, []);
});

test('生产模式打开候选 IntLib 无本地启用入口', async (t) => {
  const { page, button, calls, errors } = await workbench(t, {
    kind: 'intlib',
    language: 'en',
    theme: 'light',
    managed: 'github',
  });
  await page.getByText(/candidate .IntLib/).waitFor();
  await page.getByText(repository).waitFor();
  assert.equal(await button(page, 'Set as sole parts library').count(), 0);
  assert.ok(!calls.some((c) => c.method === 'parts.install'));
  assert.deepEqual(errors, []);
});

for (const language of ['zh', 'en']) {
  test(`推荐尺寸差异仅在后端明确允许时可加入候选 · ${language}`, async (t) => {
    const zh = language === 'zh';
    const review = {
      status: 'review',
      checked_pads: 2,
      total_pads: 2,
      revision: 'C',
      reference_sha256: resourceHash,
      findings: ['1', '2'].map((pad_id) => ({
        pad_id,
        field: 'length',
        actual_nm: 499999,
        expected: '0.35–0.45 mm',
        message: 'Check recommended length',
      })),
    };
    const { page, dialog, button, calls, errors } = await workbench(t, {
      kind: 'sch',
      language,
      theme: zh ? 'light' : 'dark',
      managed: 'github',
      previewPart: (params) => ({ ...part, part_id: params.part_id, land_review: review }),
    });
    await button(page.locator('.menubar'), zh ? '工具' : 'Tools').click();
    await button(page.getByRole('menu'), zh ? '制作候选库…' : 'Build candidate library…').click();
    await button(dialog, zh ? '选择原生器件' : 'Choose native part').click();
    await dialog.getByLabel(zh ? '器件标识' : 'Part ID', { exact: true }).fill('R_0603');
    const preview = button(dialog, zh ? '预览映射' : 'Preview mapping');
    const add = button(dialog, zh ? '加入候选' : 'Add to candidates');
    const panel = dialog.locator('.land-review');
    for (const blocking of [undefined, true, false]) {
      if (blocking !== undefined) review.blocking = blocking;
      await preview.click();
      await dialog.locator('.part-builder[aria-busy=false]').waitFor();
      if (blocking !== false) {
        await panel.getByText(zh ? '2 项差异，待复核' : '2 differences to review').waitFor();
        assert(await add.isDisabled());
      }
    }
    await panel
      .getByText(zh ? '2 项推荐尺寸差异' : '2 dimensions differ from recommendations')
      .waitFor();
    await dialog.getByText(zh ? /正式发布仍需审核/ : /Publication still requires review/).waitFor();
    assert.equal(await panel.locator('tbody tr').count(), 2);
    assert.deepEqual(await panel.locator('tbody tr').first().locator('td').allTextContents(), [
      '1',
      zh ? '单盘长' : 'Pad length',
      '0.499999',
      '0.35–0.45 mm',
    ]);
    await add.click();
    await dialog.locator('.candidate-list strong').getByText('R_0603').waitFor();
    assert.equal(calls.filter((c) => c.method === 'parts.import').length, 3);
    assert(!calls.some((c) => ['parts.build', 'parts.install', 'parts.place'].includes(c.method)));
    assert.deepEqual(errors, []);
  });
}

test('EasyEDA Pro requires a matching symbol and footprint before preview', async (t) => {
  const { dialog, page, button, calls, errors } = await workbench(t, {
    kind: 'sch',
    language: 'en',
    theme: 'dark',
    managed: 'github',
    configured: false,
  });
  await page.evaluate(() => {
    const api = window.__TAURI_INTERNALS__;
    const original = api.invoke;
    const paths = ['/demo/Part.esym', '/demo/Part.json', '/demo/Part.efoo'];
    api.invoke = (cmd, args) =>
      cmd === 'file_dialog' ? Promise.resolve(paths.shift()) : original(cmd, args);
  });
  await button(page.locator('.menubar'), 'Tools').click();
  await button(page.getByRole('menu'), 'Build candidate library…').click();
  await button(dialog, 'EasyEDA').click();
  await dialog.getByLabel('Part ID', { exact: true }).fill('MyPart');
  await button(dialog, 'Choose symbol library').click();
  await dialog.getByText('Part.esym', { exact: true }).waitFor();
  const preview = button(dialog, 'Preview mapping');
  assert(await preview.isDisabled());
  await button(dialog, 'Choose footprint').click();
  await dialog.getByText('Part.json', { exact: true }).waitFor();
  assert(await preview.isDisabled());
  await button(dialog, 'Choose footprint').click();
  await dialog.getByText('Part.efoo', { exact: true }).waitFor();
  assert(await preview.isEnabled());
  await page.setViewportSize({ width: 510, height: 750 });
  assert.ok(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth + 1));
  assert(!calls.some((c) => c.method.startsWith('parts.')));
  assert.deepEqual(errors, []);
});

test('立创 EDA 专业版 .elibz 库归档选择符号，禁止混用外部封装', async (t) => {
  const { dialog, page, button, menu, calls, errors } = await workbench(t, {
    kind: 'sch',
    language: 'zh',
    theme: 'light',
    managed: 'github',
    configured: false,
  });
  await page.evaluate(() => {
    const api = window.__TAURI_INTERNALS__;
    const original = api.invoke;
    const paths = ['/demo/Part.efoo', '/demo/Sensors.elibz'];
    api.invoke = (cmd, args) =>
      cmd === 'file_dialog' ? Promise.resolve(paths.shift()) : original(cmd, args);
  });
  await menu('原生器件库…');
  await button(dialog, '制作候选库').click();
  await button(dialog, '立创 EDA').click();
  await dialog.getByLabel('器件标识', { exact: true }).fill('Probe');
  await button(dialog, '选择封装').click();
  await button(dialog, '选择符号库').click();
  await dialog.getByText('Sensors.elibz', { exact: true }).waitFor();
  const preview = button(dialog, '预览映射');
  assert(await preview.isDisabled());
  await button(dialog, '移除 · 选择封装').click();
  assert.equal(await button(dialog, '选择封装').count(), 0);
  await preview.click();
  await dialog.getByLabel('库内符号').selectOption('SENSOR_ALT');
  await preview.click();
  const add = button(dialog, '加入候选');
  assert(await add.isEnabled());
  await dialog.getByLabel('引脚 1 · 对应焊盘').fill(' 1 ');
  await dialog.locator('summary').filter({ hasText: '物料与贴装' }).click();
  await dialog.getByLabel('来源库标识').fill('Sensors');
  await dialog.getByLabel('来源版本').fill('r1');
  await dialog.getByLabel('立创料号').fill('C12345');
  await dialog.getByLabel('贴装方式').selectOption('smt');
  await dialog.getByLabel('极性焊盘 ID').fill('1');
  await dialog.getByLabel('顶视补偿角 °').fill('90');
  await dialog.getByText('映射已修改，请重新预览。').waitFor();
  assert(await add.isDisabled());
  await preview.click();
  await add.click();
  const output = button(dialog, '生成候选库 · .IntLib');
  assert(await output.isDisabled());
  await dialog.getByLabel('库标识', { exact: true }).fill('Candidates');
  assert(await output.isEnabled());
  await dialog.getByLabel('器件标识', { exact: true }).fill('Probe');
  await dialog.getByText('此标识已在候选列表中。').waitFor();
  assert(await output.isDisabled());
  assert(await preview.isDisabled());
  await button(dialog, '清空输入').click();
  assert(await output.isEnabled());
  const imports = calls.filter((c) => c.method === 'parts.import');
  assert.equal(imports.length, 3);
  assert.deepEqual(imports[2].params.origin, {
    library_id: 'Sensors',
    revision: 'r1',
    lcsc: 'C12345',
    assembly: { mount: 'smt', polarity_pad: '1', rotation_offset_deg: 90 },
  });
  assert.deepEqual(imports[2].params.mapping, { 1: ['1'] });
  assert.deepEqual(imports[1].params, {
    format: 'easyeda',
    preview: true,
    part_id: 'Probe',
    symbol_name: 'SENSOR_ALT',
    symbol_path: '/demo/Sensors.elibz',
  });
  assert(!calls.some((c) => ['parts.install', 'parts.place', 'parts.build'].includes(c.method)));
  assert.deepEqual(errors, []);
});

const archiveInput = (name, hash) => ({
  source_file: 'Production.elibz',
  source_sha256: sourceHash,
  member_path: name,
  member_sha256: hash.repeat(64),
  device_id: 'Device-J6',
});

test('归档的源文件、内部成员、模型摘要和器件 ID 分开查看及检索', async (t) => {
  const file = archiveInput('FOOTPRINT/J6.efoo', '7');
  const record = {
    ...origin,
    source_format: 'easyeda-pro',
    original_kind: 'imported',
    facets: { ...origin.facets, land: { ...origin.facets.land, ...file } },
  };
  const { dialog, menu, errors } = await workbench(t, {
    kind: 'sch',
    language: 'zh',
    theme: 'light',
    records: [{ ...items[0], origin: record }, ...items.slice(1)],
  });
  await menu('器件来源…');
  await dialog.getByRole('searchbox').fill('device-j6');
  const details = dialog.locator('.part-origin-item');
  await details.getByText('立创 EDA 专业版').waitFor();
  await details.locator('summary').filter({ hasText: '2D 封装' }).click();
  const land = details.locator('.part-origin-resource[open]');
  for (const value of [...Object.values(file), resourceHash])
    await land.getByText(value, { exact: true }).waitFor();
  for (const key of [
    '源文件 SHA-256',
    '归档内路径',
    '归档成员 SHA-256',
    '资源 SHA-256',
    '源器件 ID',
  ])
    await land.getByText(key, { exact: true }).waitFor();
  assert.equal(await dialog.locator('.part-origin-list button').count(), 1);
  assert.deepEqual(errors, []);
});

test('A repackaged component retains both original inputs without trusting earlier claims', async (t) => {
  const previous = {
    kind: 'imported',
    format: 'easyeda-pro',
    library_id: 'InputLib',
    revision: 'rev-14',
    inputs: {
      symbol: archiveInput('SYMBOL/J6.esym', '6'),
      land: archiveInput('FOOTPRINT/J6.efoo', '7'),
    },
  };
  const record = {
    ...origin,
    original_kind: 'native',
    source_format: 'pcbcraft',
    previous,
    facets: {
      ...origin.facets,
      land: { ...origin.facets.land, source_file: 'J6.PcbPart', source_sha256: '8'.repeat(64) },
    },
  };
  const { dialog, menu, errors } = await workbench(t, {
    kind: 'sch',
    language: 'en',
    theme: 'dark',
    records: [{ ...items[0], origin: record }, ...items.slice(1)],
  });
  await menu('Part sources…');
  await dialog.getByRole('searchbox').fill('J6.esym');
  const details = dialog.locator('.part-origin-item');
  await details.locator('summary').filter({ hasText: 'Source before repackaging' }).click();
  const prior = details.locator('.part-origin-key[open]');
  for (const value of [
    'Imported',
    'EasyEDA Pro',
    'InputLib',
    'rev-14',
    'SYMBOL/J6.esym',
    'FOOTPRINT/J6.efoo',
    '6'.repeat(64),
    '7'.repeat(64),
  ])
    await prior.getByText(value, { exact: true }).waitFor();
  for (const value of [
    'Production.elibz',
    sourceHash,
    'Device-J6',
    'Archive member path',
    'Archive member SHA-256',
    'Source device ID',
  ])
    assert.equal(await prior.getByText(value, { exact: true }).count(), 2);
  await details.locator('.part-origin-resource summary').filter({ hasText: '2D' }).click();
  await details.locator('.part-origin-resource[open]').getByText('J6.PcbPart').waitFor();
  await details.getByText('Needs review', { exact: true }).waitFor();
  assert.deepEqual(errors, []);
});

test('历史来源字段为异常类型、伪审核状态或无效摘要时保留诊断', async (t) => {
  const forged = {
    ...items[1].origin,
    kind: '__proto__',
    original_kind: 'constructor',
    source_format: { verified: true },
    previous: {
      kind: 'integrated',
      format: 'Approved',
      status: 'approved',
      baseline: true,
      library_id: { name: 'Approved' },
      revision: '\u202eApproved',
      inputs: {
        symbol: {
          source_file: ['Approved'],
          member_sha256: 'Approved',
          device_id: { verified: true },
          member_path: '<b>raw text</b>',
        },
        land: null,
      },
    },
    facets: {
      land: { status: 'constructor', source_file: { toString: null }, member_sha256: 'Approved' },
    },
  };
  const { dialog, menu, errors } = await workbench(t, {
    kind: 'sch',
    language: 'zh',
    theme: 'dark',
    records: [items[0], { ...items[1], origin: forged }, ...items.slice(2)],
  });
  await menu('器件来源…');
  await dialog.getByRole('searchbox').fill('U2');
  const details = dialog.locator('.part-origin-item');
  await details.locator('summary').filter({ hasText: '转封前的原始来源' }).click();
  await details.getByText('已变更', { exact: false }).first().waitFor();
  await details.getByText('摘要无效', { exact: true }).filter({ visible: true }).waitFor();
  await details.getByText('<b>raw text</b>', { exact: true }).waitFor();
  assert.equal(await details.locator('.part-origin-info').count(), 0);
  assert.doesNotMatch(await details.innerText(), /Approved|已审核|已批准/);
  assert.deepEqual(errors, []);
});

test('选件器按文件夹边界筛选，钢网开窗与焊盘共用坐标，空结果禁止沿用旧模型', async (t) => {
  const { page, dialog, menu, button, calls, errors } = await workbench(t, {
    kind: 'sch',
    language: 'zh',
    theme: 'dark',
    managed: 'github',
    catalogItems: [
      {
        ...part,
        category: '无源器件/贴片电阻/0603',
        land_review: {
          status: 'partial',
          checked_pads: 1,
          total_pads: 1,
          findings: [],
          revision: 'D',
          source: 'Test drawing',
          tolerance_nm: 50000,
          reference_sha256: resourceHash,
          incomplete_pads: ['1'],
        },
        pads: [{
          ...part.pads[0],
          shape: 'polygon',
          xy_mm: [0.2, 0.1],
          rotation: 90,
          polygon_nm: [
            [-200000, -150000], [200000, -150000], [200000, -50000],
            [50000, -50000], [50000, 150000], [-200000, 150000],
          ],
        }],
        paste_apertures: [
          {
            layer: 'F.Paste',
            points_nm: [
              [-200000, 900000],
              [900000, 0],
              [0, -200000],
            ],
          },
        ],
      },
      { ...part, part_id: 'R_B', name: 'Second', category: '无源器件/贴片电阻/0603-B' },
      { ...part, part_id: 'old', name: 'Legacy' },
      { ...part, part_id: 'unused', name: 'Hidden', category: '其他', builtin: true },
    ],
  });
  await page.setViewportSize({ width: 940, height: 630 });
  await menu('原生器件库…');
  const folders = dialog.getByRole('navigation', { name: '器件分类' });
  const rows = dialog.locator('.parts-list strong');
  await folders.getByRole('button', { name: /^无源器件\s*2$/ }).click();
  await folders.getByRole('button', { name: /^贴片电阻\s*2$/ }).click();
  await folders.getByRole('button', { name: /^0603\s*1$/ }).click();
  assert.deepEqual(await rows.allTextContents(), ['Resistor']);
  const review = dialog.locator('.land-review');
  await review.getByText('仅核对部分尺寸').waitFor();
  await review.locator('summary').click();
  await review.getByText('参考尺寸不全 · 1').waitFor();
  const preview = dialog.locator('.parts-land');
  await preview.locator('polygon[data-layer="F.Paste"]').waitFor({ state: 'attached' });
  assert.equal(await preview.locator('polygon[data-layer]').getAttribute('points'), '-0.2,-0.9 0.9,0 0,0.2');
  const pad = preview.locator('g polygon');
  assert.equal(await pad.getAttribute('points'), '-0.2,0.15 0.2,0.15 0.2,0.05 0.05,0.05 0.05,-0.15 -0.2,-0.15');
  assert.equal(await preview.locator('g').getAttribute('transform'), 'translate(0.2 -0.1) rotate(-90)');
  assert.equal(await preview.locator('g rect').count(), 0);
  assert.equal(await pad.evaluate((p) => getComputedStyle(p).fill), 'rgb(255, 155, 114)');
  const [, , width, height] = (await preview.getAttribute('viewBox')).split(' ').map(Number);
  assert(width > 1.8 && height > 1.8);
  assert(
    await dialog.evaluate(
      (el) => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight,
    ),
  );
  await dialog.getByRole('searchbox').fill('missing');
  await dialog.getByText('没有匹配的器件').waitFor();
  for (const name of ['连续放置', '放置器件', '导出单件 · .PcbPart']) {
    assert(await button(dialog, name).isDisabled());
  }
  await button(dialog, '清除搜索').click();
  assert.deepEqual(await rows.allTextContents(), ['Resistor']);
  await folders.getByRole('button', { name: /^未分类\s*1$/ }).click();
  await dialog.locator('.parts-facts strong').filter({ hasText: 'Legacy' }).waitFor();
  assert.equal(await review.count(), 0);
  assert.equal(await preview.locator('polygon').count(), 0);
  assert.equal(calls.filter((call) => call.method === 'parts.list').length, 1);
  assert.deepEqual(errors, []);
});

test('editor draws and picks the rotated bottom pad without filling its cutout', async (t) => {
  const { page, errors } = await workbench(t, {
    kind: 'pcb', language: 'zh', theme: 'dark',
    objects: [{
      id: 'pad', type: 'pad', shape: 'polygon', layer: 'B.Cu', net: 'P', rotation: 90,
      x: 0, y: 0, w: 2_000_000, h: 2_000_000,
      polygon_nm: [
        [-1000000, -1000000], [1000000, -1000000], [1000000, 200000],
        [200000, 200000], [200000, 1000000], [-1000000, 1000000],
      ],
    }],
  });
  const canvas = page.locator('.editor-canvas > canvas');
  await canvas.waitFor();
  const { wing, cutout, colors } = await canvas.evaluate((el) => {
    const v = JSON.parse(el.dataset.view);
    const position = (x, y) => ({
      x: el.width / 2 + x / v.nm_per_px,
      y: el.height / 2 - y / v.nm_per_px,
    });
    const body = position(600000, -600000);
    const wing = position(600000, 600000);
    const cutout = position(-600000, 600000);
    const colors = [body, wing, cutout].map(({ x, y }) =>
      [...el.getContext('2d').getImageData(x, y, 1, 1).data],
    );
    return { wing, cutout, colors };
  });
  assert.deepEqual(colors[0], colors[1]);
  assert.notDeepEqual(colors[0], colors[2]);
  const selected = () => canvas.evaluate((el) => JSON.parse(el.dataset.view).selection);
  await canvas.click({ position: wing });
  assert.deepEqual(await selected(), ['pad']);
  await canvas.click({ position: cutout });
  assert.deepEqual(await selected(), []);
  assert.deepEqual(errors, []);
});
