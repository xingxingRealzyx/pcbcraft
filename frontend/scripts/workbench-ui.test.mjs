import { engine } from './design-engine.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  copyFileSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  mkdirSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { preview } from 'vite';

const frontend = fileURLToPath(new URL('../', import.meta.url));
const root = path.resolve(frontend, '..');
test('桌面工作台与 Rust 设计会话', { timeout: 180000 }, async (t) => {
  let request = engine(t);
  const dir = mkdtempSync(path.join(tmpdir(), 'pcbcraft-ui-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const fixture = await request('library.example', { path: path.join(dir, 'sources') });
  const boardFixture = path.join(root, 'corpus', 'boards', 'StickHub.kicad_pcb');
  const board = path.join(dir, 'StickHub.kicad_pcb');
  if (existsSync(boardFixture)) copyFileSync(boardFixture, board);
  const boardCopy = path.join(dir, 'Roundtrip.kicad_pcb');
  const server = await preview({
    root: frontend,
    logLevel: 'error',
    preview: { host: '127.0.0.1', port: 0 },
  });
  t.after(() => new Promise((resolve) => server.httpServer.close(resolve)));
  const browser = await chromium.launch({ executablePath: process.env.PCBC_CHROMIUM || undefined });
  t.after(() => browser.close());
  const page = await browser.newPage({ viewport: { width: 1360, height: 820 } });
  const errors = [],
    opens = [],
    saves = [];
  page.on('pageerror', (error) => errors.push(String(error)));
  page.setDefaultTimeout(12000);

  // Holding an IPC reply after Rust has produced it keeps the real snapshot and
  // lets the navigation test deliver it after a newer click or response.
  const held = new Map();
  let nextHeldReply = 0;
  function holdReply(method) {
    const id = ++nextHeldReply;
    let acknowledge, release;
    const ready = new Promise((resolve) => {
      acknowledge = resolve;
    });
    const released = new Promise((resolve) => {
      release = resolve;
    });
    held.set(method, async () => {
      acknowledge();
      await released;
      return id;
    });
    return {
      ready,
      async release() {
        release();
        await page.waitForFunction((id) => window.testDelivered.has(id), id);
      },
    };
  }

  // Replace only desktop IPC and OS file pickers. Editing, serialization, STEP input,
  // mapping, compilation and validation run against the real persistent Rust process.
  await page.exposeFunction('nativeInvoke', async (cmd, args) => {
    if (cmd === 'file_dialog') {
      if (args.kind === 'save') {
        if (saves.length) return saves.shift();
        if (args.suggested.endsWith('.kicad_pcb')) return boardCopy;
        return path.join(dir, path.basename(args.suggested));
      }
      if (args.kind === 'directory') return dir;
      return opens.shift() || null;
    }
    if (cmd !== 'design_request') return 1;
    const { method, params } = args;
    if (method === 'system.info') return { stickhub: existsSync(board) };
    if (method === 'agent.proposals') return { proposals: [] };
    if (method === 'example.open')
      return request('document.open', {
        path: params.example === 'stickhub' ? board : fixture.project_path,
      });
    const gate = held.get(method);
    if (gate) held.delete(method);
    const result = await request(method, params);
    return gate ? { testReply: await gate(), value: result } : result;
  });
  await page.addInitScript(() => {
    let nextCallback = 0;
    const callbacks = new Map();
    const listeners = new Map();
    window.testDelivered = new Set();
    window.testWorkspaceChanged = (opened) =>
      callbacks.get(listeners.get('workspace-changed'))?.({ payload: opened ? { opened } : null });
    window.__TAURI_INTERNALS__ = {
      invoke: async (cmd, args) => {
        if (cmd === 'plugin:event|listen') {
          listeners.set(args.event, args.handler);
          return args.handler;
        }
        const result = await window.nativeInvoke(cmd, args);
        if (result?.testReply) {
          window.testDelivered.add(result.testReply);
          return result.value;
        }
        return result;
      },
      transformCallback(fn) {
        callbacks.set(++nextCallback, fn);
        return nextCallback;
      },
      unregisterCallback(id) {
        callbacks.delete(id);
      },
      convertFileSrc: (p) => p,
    };
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  });
  await page.goto('http://127.0.0.1:' + server.httpServer.address().port);
  const button = (scope, name) => scope.getByRole('button', { name, exact: true });
  const toolbar = page.locator('.toolbar');
  const dlg = () => page.getByRole('dialog');
  const active = async () => {
    const w = await request('workspace.get');
    return w.documents.find((d) => d.id === w.active);
  };
  const nextState = async (predicate) => {
    for (let i = 0; i < 100; i++) {
      const d = await active();
      if (d && predicate(d)) return d;
      await new Promise((r) => setTimeout(r, 40));
    }
    assert.fail('Rust document did not reach expected state');
  };
  const menu = async (category, item) => {
    await button(page.locator('.menubar'), category).click();
    await button(page.locator('.dropdown'), item).click();
  };
  const create = async (kind, title, name) => {
    await button(toolbar, '新建').click();
    if (kind === 'dblib') await dlg().locator('.other-kind button').click();
    else
      await dlg()
        .locator('.kind-list button')
        .filter({ hasText: new RegExp('^' + title + '\\.') })
        .click();
    await dlg().locator('input').fill(name);
    await dlg().locator('footer .primary').click();
    await nextState((d) => d.kind === kind && d.name.startsWith(name));
    await dlg().waitFor({ state: 'hidden' });
  };
  const place = async (name, points) => {
    await button(toolbar, name).click();
    for (const [x, y] of points)
      await page.locator('.editor-canvas canvas').click({ position: { x, y } });
    if (name === '交互布线') await page.locator('.editor-canvas canvas').press('Enter');
  };
  const screenshot = async (name) => {
    if (!process.env.PCBC_UI_SCREENSHOTS) return;
    mkdirSync(process.env.PCBC_UI_SCREENSHOTS, { recursive: true });
    await page.screenshot({ path: path.join(process.env.PCBC_UI_SCREENSHOTS, name + '.png') });
  };

  await t.test('五类新建入口、画布编辑、锁定、撤销与落盘', async () => {
    await page.locator('.doc-types').waitFor();
    assert.equal(await page.locator('.doc-types > button').count(), 5);
    await screenshot('home');
    await create('sch', '原理图', 'Main');
    await place('导线', [
      [200, 200],
      [320, 200],
    ]);
    await nextState((d) => d.data.objects.length === 1);
    await button(toolbar, '撤销').click();
    await nextState((d) => !d.data.objects.length);
    await button(toolbar, '重做').click();
    await nextState((d) => d.data.objects.length === 1);
    await menu('编辑', '全选');
    await menu('编辑', '锁定选中对象');
    await nextState((d) => d.data.objects[0].locked);
    await menu('编辑', '解锁选中对象');
    await nextState((d) => !d.data.objects[0].locked);
    await button(toolbar, '保存').click();
    await nextState((d) => !d.dirty);
    assert(existsSync(path.join(dir, 'Main.SchDoc')));
    await create('schlib', '原理图库', 'Symbols');
    await place('符号本体', [
      [175, 190],
      [370, 330],
    ]);
    await nextState((d) => d.data.objects.length === 1);
    await place('引脚', [
      [110, 230],
      [175, 230],
    ]);
    await nextState((d) => d.data.objects.length === 2);
    await button(toolbar, '引脚管理器').click();
    await dlg().getByLabel('1 名称').fill('TRIG');
    await button(dlg(), '应用更改').click();
    await nextState((d) => d.data.objects.some((o) => o.name === 'TRIG'));
    await create('pcblib', 'PCB 库', 'Packages');
    await button(toolbar, '焊盘阵列').click();
    await button(dlg(), '放置焊盘阵列').click();
    await nextState((d) => d.data.objects.filter((o) => o.type === 'pad').length === 8);
    await menu('编辑', '全选');
    await menu('编辑', '批量设置网络…');
    await dlg().getByLabel('网络名称').fill('VCC');
    await button(dlg(), '应用').click();
    await nextState((d) => d.data.objects.every((o) => o.net === 'VCC'));
    await menu('编辑', '水平对齐');
    await nextState((d) => d.data.objects.every((o) => o.y === d.data.objects[0].y));
    await button(toolbar, '撤销').click();
    await nextState((d) => new Set(d.data.objects.map((o) => o.y)).size === 4);
    await menu('编辑', '垂直等距分布');
    await nextState((d) => new Set(d.data.objects.map((o) => o.y)).size === 8);
    await menu('编辑', '批量更改图层…');
    await dlg().getByLabel('目标图层').fill('Bottom Layer');
    await button(dlg(), '应用').click();
    await nextState((d) => d.data.objects.every((o) => o.layer === 'Bottom Layer'));
    await create('pcb', 'PCB', 'Board');
    await place('定义板框', [
      [140, 130],
      [480, 440],
    ]);
    await nextState((d) => d.data.objects.length === 1);
    await place('交互布线', [
      [205, 210],
      [315, 210],
    ]);
    await nextState((d) => d.data.objects.some((o) => o.type === 'track'));
  });

  await t.test('源库、映射、编译、五项模型、采样和提取', async () => {
    await create('libpkg', '集成库工程', 'Timing');
    await button(toolbar, '保存').click();
    await nextState((d) => !d.dirty);
    opens.push(fixture.symbol_path);
    await button(toolbar, '添加符号库').click();
    await page.locator('.pane-sheet tbody tr').first().waitFor();
    opens.push(fixture.footprint_path);
    await button(toolbar, '添加封装库').click();
    await nextState((d) => d.data.sources.length === 2);
    await button(toolbar, '引脚映射').click();
    await button(page, '应用映射').click();
    await nextState((d) => !!d.data.mappings?.length);
    await button(toolbar, '编译集成库').click();
    await button(page, '打开集成库').click();
    await nextState((d) => d.kind === 'intlib' && d.read_only);
    await button(page, '设为唯一器件库').click();
    await dlg().locator('.part-library-confirm').getByText('新库 SHA-256').waitFor();
    await button(dlg(), '确认启用').click();
    await dlg().waitFor({ state: 'hidden' });
    await button(page, '查看五项属性').click();
    const tabs = page.locator('.facet-tabs');
    await page.locator('.geo-preview svg').waitFor();
    await button(tabs, '2D 封装').click();
    await page.locator('.geo-preview.dark').waitFor();
    await button(tabs, '3D 封装').click();
    await page.waitForFunction(
      () => Number(document.querySelector('canvas[data-triangles]')?.dataset.triangles) > 100,
    );
    await screenshot('step');
    await button(page, '边线视图').click();
    assert((await page.locator('.body-view svg line').count()) > 50);
    for (const [facet, at, field] of [
      ['时域特性', '0.2', 'out_v'],
      ['频域特性', '1000000', 'magnitude_ohm'],
    ]) {
      await button(tabs, facet).click();
      await page.locator('.sample-bar input').fill(at);
      await button(page, '查询采样').click();
      await page.locator('.sample-result').getByText(field, { exact: false }).waitFor();
    }
    await screenshot('frequency');
    await button(toolbar, '提取源文件').click();
    await nextState((d) => d.kind === 'libpkg' && d.path.includes('-sources'));
  });

  await t.test('跨文档剪贴板保留五项模型与从属焊盘', async () => {
    await create('sch', '原理图', 'CopySource');
    await menu('设计', '从集成库放置器件…');
    await button(dlg(), '放置器件').click();
    const source = await nextState((d) => d.data.objects.some((o) => o.type === 'component'));
    const original = source.data.objects.find((o) => o.type === 'component');
    const before = await request('component.get', {
      document_id: source.id,
      instance_id: original.id,
    });
    assert.equal(before.ready_count, 5);
    await menu('编辑', '全选');
    await menu('编辑', '复制');
    await page.locator('.notice').filter({ hasText: '已复制 1 个对象' }).waitFor();
    await create('sch', '原理图', 'CopyTarget');
    await menu('编辑', '粘贴');
    const target = await nextState((d) => d.data.objects.some((o) => o.type === 'component'));
    const duplicate = target.data.objects.find((o) => o.type === 'component');
    assert.notEqual(duplicate.id, original.id);
    const model = await request('component.get', {
      document_id: target.id,
      instance_id: duplicate.id,
    });
    for (const facet of ['symbol', 'land', 'body', 'time', 'freq'])
      assert.equal(model.facets[facet].source.sha256, before.facets[facet].source.sha256);
    await menu('设计', '更新至 PCB…');
    await button(dlg(), '生成 PCB').click();
    const board = await nextState(
      (d) => d.kind === 'pcb' && d.data.objects.some((o) => o.type === 'footprint'),
    );
    const parent = board.data.objects.find((o) => o.type === 'footprint');
    await menu('设计', '对象表格');
    await dlg()
      .locator('tr')
      .filter({ has: page.getByRole('cell', { name: '封装', exact: true }) })
      .click();
    await menu('编辑', '复制');
    await page.locator('.notice').filter({ hasText: '已复制 9 个对象' }).waitFor();
    await create('pcb', 'PCB', 'CopyBoard');
    await menu('编辑', '粘贴');
    const clone = await nextState((d) => d.data.objects.length === 9);
    const footprint = clone.data.objects.find((o) => o.type === 'footprint');
    assert.notEqual(footprint.id, parent.id);
    assert.equal(
      clone.data.objects.filter((o) => o.type === 'pad' && o.parent === footprint.id).length,
      8,
    );
    assert.equal(
      (await request('component.get', { document_id: clone.id, instance_id: footprint.id }))
        .ready_count,
      5,
    );
    await button(toolbar, '撤销').click();
    await nextState((d) => !d.data.objects.length);
  });

  await t.test('独立数据库库与 KiCad 编辑、另存和重开', async () => {
    await create('dblib', '数据库库', 'Parts');
    await button(page.locator('.menubar'), '数据库').click();
    await button(page.locator('.dropdown'), '字段映射').click();
    assert.equal(await page.locator('.editor-canvas').count(), 0);
    // SQLite is available in Node.js 22.5 and newer.
    const sqlite = await import('node:sqlite').catch(() => null);
    if (sqlite) {
      const dbPath = path.join(dir, 'parts.sqlite'),
        db = new sqlite.DatabaseSync(dbPath);
      db.exec('CREATE TABLE parts(mpn TEXT PRIMARY KEY, symbol TEXT, footprint TEXT)');
      const insert = db.prepare('INSERT INTO parts VALUES (?,?,?)');
      for (let i = 0; i < 34; i++) insert.run('MPN-' + i, 'SYMBOL-' + i, 'SOIC');
      insert.run('NE555', 'TIMER', 'SOIC-8');
      db.close();
      opens.push(dbPath);
      await button(toolbar, '连接 SQLite').click();
      const sheet = page.locator('.pane-sheet');
      await sheet.getByLabel('制造商料号').selectOption('mpn');
      await sheet.getByLabel('原理图符号').selectOption('symbol');
      await sheet.getByLabel('PCB 封装').selectOption('footprint');
      await button(sheet, '应用映射').click();
      await button(sheet, '器件预览').click();
      await sheet.getByLabel('包含').fill('NE555');
      await button(sheet, '查找').click();
      await sheet.getByText('1–1 / 1', { exact: true }).waitFor();
      await sheet.getByRole('cell', { name: 'TIMER', exact: true }).waitFor();
    }
    if (existsSync(board)) {
      await button(page.locator('.document-tabs'), '文档工作台').click();
      await page.locator('.examples button').filter({ hasText: 'StickHub' }).click();
      const imported = await nextState((d) => !d.read_only && d.data.imported_kicad);
      await page.waitForFunction(() => {
        const view = document.querySelector('.editor-canvas canvas')?.dataset.view;
        return view && JSON.parse(view).hidden_layers.length > 0;
      });
      const canvas = page.locator('.editor-canvas canvas');
      const view = async () => JSON.parse(await canvas.getAttribute('data-view'));
      const top = await view();
      assert(top.hidden_layers.includes('B.SilkS') && top.hidden_layers.includes('B.Cu'));
      assert(!top.hidden_layers.includes('F.SilkS') && !top.mirrored_x);
      assert.deepEqual(
        imported.data.board_bounds_nm,
        [141750000, -120000000, 158250000, -80000000],
      );
      assert.deepEqual(top.center_nm, [150000000, -100000000]);
      await page.getByText('16.5 × 40 mm', { exact: true }).waitFor();
      await screenshot('stickhub');
      const frontPosition = (o) => ({
        x: top.size_px[0] / 2 + (o.x - top.center_nm[0]) / top.nm_per_px,
        y: top.size_px[1] / 2 - (o.y - top.center_nm[1]) / top.nm_per_px,
      });
      const padByName = (name) => imported.data.objects.find((o) => o.name === name);
      const startPad = padByName('J7-1'),
        farPad = padByName('J8-1'),
        different = padByName('J7-4');
      assert.equal(startPad.net, '+5V');
      assert.equal(farPad.net, startPad.net);
      assert.notEqual(different.net, startPad.net);
      const pixel = (position) =>
        canvas.evaluate((el, p) => {
          const r = el.getBoundingClientRect();
          return Array.from(
            el
              .getContext('2d')
              .getImageData((p.x * el.width) / r.width, (p.y * el.height) / r.height, 1, 1).data,
          );
        }, position);
      // D25's back-side land lies inside a front-side copper clearance. With
      // both layers visible its center is pure blue, even in the front view.
      const backPower = padByName('D25-2');
      assert.equal(backPower.net, startPad.net);
      await page.locator('.layer-row').filter({ hasText: 'B.Cu' }).getByTitle('显示图层').click();
      const farCenter = frontPosition(farPad),
        otherCenter = frontPosition(different),
        backCenter = frontPosition(backPower);
      const redBefore = await pixel(farCenter),
        blueBefore = await pixel(backCenter),
        otherBefore = await pixel(otherCenter);
      assert(
        redBefore[0] > redBefore[2] && blueBefore[2] > blueBefore[0],
        'Samples must lie on separate unobscured copper faces',
      );

      // In HSV, varying only V scales all three RGB components equally.
      // Derive the expected result from the actual framebuffer, independent of
      // the renderer's hover-color implementation and chosen layer palette.
      function lifted(rgb) {
        const v = Math.max(...rgb.slice(0, 3));
        return rgb.slice(0, 3).map((channel) => Math.round((channel * (v + (255 - v) * 0.78)) / v));
      }
      function checkColor(actual, expected, tolerance = 1) {
        assert(
          actual.slice(0, 3).every((c, i) => Math.abs(c - expected[i]) <= tolerance),
          'Expected RGB ' + expected + ', saw ' + actual,
        );
      }
      await canvas.hover({ position: frontPosition(startPad) });
      await page.getByText('网络 +5V', { exact: true }).waitFor();
      assert.deepEqual((await view()).selection, []);
      checkColor(await pixel(farCenter), lifted(redBefore));
      checkColor(await pixel(backCenter), lifted(blueBefore));
      assert.deepEqual(await pixel(otherCenter), otherBefore);
      await screenshot('stickhub-hover');
      await button(toolbar, '保存').hover();
      await page.locator('.net-readout').waitFor({ state: 'hidden' });
      assert.equal((await view()).hovered_net, null);
      assert.deepEqual(await pixel(farCenter), redBefore);
      assert.deepEqual(await pixel(backCenter), blueBefore);
      assert.deepEqual(await pixel(otherCenter), otherBefore);

      await button(page.getByRole('group', { name: '观察板面' }), '底面').click();
      const bottom = await view();
      assert(bottom.mirrored_x && bottom.hidden_layers.includes('F.SilkS'));
      assert(!bottom.hidden_layers.includes('B.Cu') && !bottom.hidden_layers.includes('B.SilkS'));
      assert.deepEqual(bottom.center_nm, top.center_nm);
      assert.equal(bottom.nm_per_px, top.nm_per_px);
      await screenshot('stickhub-back');
      // The USB tongue contains a broad rear GND pour, far from the pad edges,
      // silk and tracks. It should keep its transparency while its blue lifts.
      const backPosition = (x, y) => ({
        x: bottom.size_px[0] / 2 - (x - bottom.center_nm[0]) / bottom.nm_per_px,
        y: bottom.size_px[1] / 2 - (y - bottom.center_nm[1]) / bottom.nm_per_px,
      });
      const tongue = backPosition(145500000, -116000000);
      const farTongue = backPosition(150500000, -115000000);
      const rearPowerPad = padByName('C38-1');
      const rearPower = backPosition(rearPowerPad.x, rearPowerPad.y);
      const tongueBefore = await pixel(farTongue),
        rearPowerBefore = await pixel(rearPower);
      const rearGnd = imported.data.drawing.find(
        (p) => p.layer === 'B.Cu' && p.role === 'zone' && p.net === 'GND',
      );
      assert.equal(rearPowerPad.net, '+5V');
      assert.deepEqual(rearPowerBefore, blueBefore);
      assert(rearGnd?.opacity > 0 && rearGnd.opacity < 1);
      const zoneColor = [1, 3, 5].map((start) =>
        parseInt(rearGnd.color.slice(start, start + 2), 16),
      );
      const zoneLit = lifted(zoneColor);
      await canvas.hover({ position: tongue });
      await page.getByText('网络 GND', { exact: true }).waitFor();
      const expected = tongueBefore
        .slice(0, 3)
        .map((channel, i) => channel + (zoneLit[i] - zoneColor[i]) * rearGnd.opacity);
      checkColor(await pixel(farTongue), expected, 2);
      assert.deepEqual(await pixel(rearPower), rearPowerBefore);
      await screenshot('stickhub-hover-pour');
      await button(toolbar, '保存').hover();
      await page.locator('.net-readout').waitFor({ state: 'hidden' });
      assert.deepEqual(await pixel(farTongue), tongueBefore);

      // Pick the interior of a back-side land at its mirrored screen position.
      const land = imported.data.objects.find(
        (o) =>
          o.type === 'pad' &&
          o.layer === 'B.Cu' &&
          o.layers.length === 1 &&
          o.contours?.[0]?.length &&
          o.x !== bottom.center_nm[0],
      );
      assert(land);
      const ring = land.contours[0];
      const center = ring.reduce(
        ([x, y], q) => [x + q[0] / ring.length, y + q[1] / ring.length],
        [0, 0],
      );
      await canvas.click({
        position: {
          x: bottom.size_px[0] / 2 - (center[0] - bottom.center_nm[0]) / bottom.nm_per_px,
          y: bottom.size_px[1] / 2 - (center[1] - bottom.center_nm[1]) / bottom.nm_per_px,
        },
      });
      assert.deepEqual((await view()).selection, [land.id]);
      const screen = backPosition;
      const start = screen(...center);
      const rect = await canvas.boundingBox();
      await button(toolbar, '移动封装').click();
      await page.mouse.move(rect.x + start.x, rect.y + start.y);
      await page.mouse.down();
      await page.mouse.move(rect.x + start.x + 18, rect.y + start.y + 8, { steps: 4 });
      await page.mouse.up();
      const originalParent = imported.data.objects.find((o) => o.id === land.parent);
      const moved = await nextState(
        (d) =>
          d.dirty && d.data.objects.some((o) => o.id === land.parent && o.x !== originalParent.x),
      );
      const parent = moved.data.objects.find((o) => o.id === land.parent);
      const dx = parent.x - originalParent.x,
        dy = parent.y - originalParent.y;
      assert(dx < 0 && dy < 0);
      for (const old of imported.data.objects.filter((o) => o.parent === parent.id)) {
        const pad = moved.data.objects.find((o) => o.id === old.id);
        assert.deepEqual([pad.x - old.x, pad.y - old.y], [dx, dy]);
        assert.deepEqual(pad.contours[0][0], [
          old.contours[0][0][0] + dx,
          old.contours[0][0][1] + dy,
        ]);
      }
      await button(toolbar, '编辑走线').click();
      const target = moved.data.objects
        .filter((o) => o.type === 'track' && o.layer === 'B.Cu' && !o.locked && o.pts.length === 2)
        .sort((a, b) => Math.hypot(b.x2 - b.x, b.y2 - b.y) - Math.hypot(a.x2 - a.x, a.y2 - a.y))[0];
      await canvas.click({
        position: screen((target.x + target.x2) / 2, (target.y + target.y2) / 2),
      });
      assert.deepEqual((await view()).selection, [target.id]);
      const width = page.getByLabel('线宽', { exact: true });
      const newWidth = target.width + 50000;
      await width.fill(String(newWidth / 1000000));
      await width.press('Enter');
      const edited = await nextState((d) =>
        d.data.objects.some((o) => o.id === target.id && o.width === newWidth),
      );
      const geometry = (d) =>
        JSON.stringify([d.data.objects, d.data.drawing, d.data.board_bounds_nm]);
      await menu('文件', '另存为…');
      await nextState((d) => d.path?.endsWith('/Roundtrip.kicad_pcb') && !d.dirty);
      assert.deepEqual(readFileSync(board), readFileSync(boardFixture));
      assert.match(readFileSync(boardCopy, 'utf8'), /^\(kicad_pcb/);
      await page.getByRole('button', { name: '关闭 Roundtrip.kicad_pcb', exact: true }).click();
      await page
        .getByRole('button', { name: '关闭 Roundtrip.kicad_pcb', exact: true })
        .waitFor({ state: 'detached' });
      opens.push(boardCopy);
      await button(toolbar, '打开').click();
      const reopened = await nextState(
        (d) => d.id !== edited.id && d.path?.endsWith('/Roundtrip.kicad_pcb'),
      );
      assert.equal(
        geometry(reopened) === geometry(edited),
        true,
        'Reopening must reproduce all objects and drawing primitives',
      );
    }
  });
  await t.test('连续换层布线、网络导航和草稿事务', async () => {
    await create('pcb', 'PCB', 'RouteDraft');
    let doc = await active();
    await request('object.add_many', {
      document_id: doc.id, expected_revision: doc.revision,
      objects: [
        { id: 'route-outline', type: 'outline', x: 0, y: 0, w: 24000000, h: 16000000 },
        { id: 'route-a', type: 'pad', x: -3000000, y: 0, w: 800000, h: 800000, layer: 'Top Layer', net: 'SIGNAL' },
        { id: 'route-b', type: 'pad', x: 3000000, y: 0, w: 800000, h: 800000, layer: 'Bottom Layer', net: 'SIGNAL' },
      ],
    });
    doc = await active();
    const canvas = page.locator('.editor-canvas canvas');
    const view = async () => JSON.parse(await canvas.getAttribute('data-view'));
    await page.evaluate(() => window.testWorkspaceChanged());
    await page.waitForFunction(({ id, revision }) => {
      const raw = document.querySelector('.editor-canvas canvas')?.dataset.view;
      const v = raw && JSON.parse(raw);
      return v?.document_id === id && v.revision === revision && v.airwire_count === 1;
    }, doc);
    const before = await active();
    async function moveTo(x, y, click = false) {
      const v = await view(), r = await canvas.boundingBox();
      const sx = r.x + v.size_px[0] / 2 + (v.mirrored_x ? -1 : 1) * (x - v.center_nm[0]) / v.nm_per_px;
      const sy = r.y + v.size_px[1] / 2 - (y - v.center_nm[1]) / v.nm_per_px;
      await page.mouse.move(sx, sy);
      if (click) await page.mouse.click(sx, sy);
    }
    async function launch() {
      await menu('设计', '未连接网络…');
      await dlg().getByLabel('筛选网络').fill('SIGNAL');
      await button(dlg(), '开始布线').click();
      await page.waitForFunction(() => JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).route_draft);
    }
    await menu('设计', '未连接网络…');
    await dlg().getByLabel('筛选网络').fill('missing');
    assert.equal(await button(dlg(), '定位').count(), 0);
    await dlg().getByLabel('筛选网络').fill('signal');
    await button(dlg(), '定位').click();
    assert.deepEqual((await view()).selection.sort(), ['route-a', 'route-b']);
    assert.equal((await active()).revision, before.revision);
    await launch();
    await moveTo(0, 1000000);
    await canvas.press('v');
    await moveTo(3000000, 0);
    await page.waitForFunction(() => {
      const v = JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view);
      return v.route_draft?.current_layer === 'Bottom Layer' && v.route_preview?.routed && v.route_preview.segments.some((o) => o.type === 'via');
    });
    assert.equal((await active()).revision, before.revision, 'A multi-layer preview must remain an uncommitted draft');
    await screenshot('multilayer-route-preview');
    await moveTo(3000000, 0, true);
    const committed = await nextState((d) => d.revision === before.revision + 1);
    const added = committed.data.objects.filter((o) => !before.data.objects.some((p) => p.id === o.id));
    assert.equal(added.filter((o) => o.type === 'via').length, 1);
    assert(added.every((o) => o.net === 'SIGNAL'));
    assert.deepEqual([...new Set(added.filter((o) => o.type === 'track').map((o) => o.layer))].sort(), ['Bottom Layer', 'Top Layer']);
    await page.waitForFunction(() => JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).airwire_count === 0);
    await button(toolbar, '撤销').click();
    await nextState((d) => d.data.objects.length === before.data.objects.length);
    assert.deepEqual((await active()).data.objects, before.data.objects, 'One undo removes the complete multi-layer route');
    await page.waitForFunction(() => JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).airwire_count === 1);
    await button(toolbar, '重做').click();
    await nextState((d) => d.data.objects.length === committed.data.objects.length);
    assert.deepEqual((await active()).data.objects, committed.data.objects);
    await button(toolbar, '撤销').click();
    await nextState((d) => d.data.objects.length === before.data.objects.length);
    await page.waitForFunction(() => JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).airwire_count === 1);
    const unconnected = await active();
    await launch();
    await moveTo(0, 1000000);
    await canvas.press('v');
    await moveTo(3000000, 0);
    await canvas.press('Escape');
    assert.deepEqual(await active(), unconnected, 'Cancel leaves no tracks, vias, history or revision changes');
    await launch();
    await page.getByLabel('孔径 (mm)', { exact: true }).fill('0.8');
    await moveTo(0, 1000000);
    await canvas.press('v');
    await moveTo(3000000, 0);
    await page.waitForFunction(() => {
      const p = JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).route_preview;
      return p && !p.routed;
    });
    await canvas.press('Enter');
    assert.deepEqual(await active(), unconnected, 'Rejected via dimensions must not leave a partial route');
    await canvas.press('Escape');
    await page.getByLabel('孔径 (mm)', { exact: true }).fill('0.3');
    await button(toolbar, '选择').click();
  });
  await t.test('走线中途吸附、继承网络和连接完成', async () => {
    await create('pcb', 'PCB', 'TrackBranch');
    let doc = await active();
    await request('object.add_many', { document_id: doc.id, expected_revision: doc.revision, objects: [
      { id: 'branch-outline', type: 'outline', x: 0, y: 0, w: 20000000, h: 14000000 },
      { id: 'branch-main', type: 'track', x: -4000000, y: 0, x2: 4000000, y2: 0, width: 200000, layer: 'Top Layer', net: 'CLK' },
      { id: 'branch-pad', type: 'pad', x: 0, y: 3000000, w: 700000, h: 700000, layer: 'Top Layer', net: 'CLK' },
    ] });
    doc = await active();
    const canvas = page.locator('.editor-canvas canvas');
    await page.evaluate(() => window.testWorkspaceChanged());
    await page.waitForFunction(({ id, revision }) => {
      const v = JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view);
      return v.document_id === id && v.revision === revision;
    }, doc);
    async function moveAt(x, y, click = false) {
      const v = JSON.parse(await canvas.getAttribute('data-view'));
      const r = await canvas.boundingBox();
      const sx = r.x + v.size_px[0] / 2 + (v.mirrored_x ? -1 : 1) * (x - v.center_nm[0]) / v.nm_per_px;
      const sy = r.y + v.size_px[1] / 2 - (y - v.center_nm[1]) / v.nm_per_px;
      await page.mouse.move(sx, sy);
      if (click) await page.mouse.click(sx, sy);
    }
    await button(toolbar, '交互布线').click();
    await moveAt(0, 50000, true);
    await page.waitForFunction(() => JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).route_draft);
    await moveAt(0, 3000000);
    await page.waitForFunction(() => JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).route_preview?.routed);
    await moveAt(0, 3000000, true);
    let connected = await nextState((d) => d.data.objects.some((o) => o.id !== 'branch-main' && o.type === 'track'));
    assert(connected.data.objects.filter((o) => o.id !== 'branch-main' && o.type === 'track').every((o) => o.net === 'CLK'));
    await page.waitForFunction(({revision}) => {
      const v = JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view);
      return v.revision === revision && !v.route_draft;
    }, connected);
    await button(toolbar, '撤销').click();
    await nextState((d) => d.data.objects.length === doc.data.objects.length);
    doc = await active();
    await page.waitForFunction(({revision}) => {
      const v = JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view);
      return v.revision === revision && !v.route_draft;
    }, doc);
    await moveAt(0, 3000000, true);
    await page.waitForFunction(() => JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).route_draft);
    await moveAt(0, 50000);
    await page.waitForFunction(() => JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).route_preview?.routed);
    await moveAt(0, 50000, true);
    connected = await nextState((d) => d.data.objects.some((o) => o.id !== 'branch-main' && o.type === 'track'));
    assert(connected.data.objects.some((o) => o.id !== 'branch-main' && o.type === 'track' && o.net === 'CLK'));
    await button(toolbar, '选择').click();
  });
  await t.test('绕障和推挤预览通过真实铜规则并保持原有网络连接', async () => {
    const canvas = page.locator('.editor-canvas canvas');
    const view = async () => JSON.parse(await canvas.getAttribute('data-view'));
    for (const mode of ['walkaround', 'shove']) {
      await create('pcb', 'PCB', mode === 'walkaround' ? 'WalkaroundRoute' : 'ShoveRoute');
      let doc = await active();
      const obstacle = mode === 'walkaround'
        ? [{ id: 'obstacle', type: 'pad', x: 5000000, y: 0, w: 2000000, h: 4000000, net: 'OTHER', layer: 'Top Layer' }]
        : [
          { id: 'obstacle', type: 'track', x: 5000000, y: -3000000, x2: 5000000, y2: 3000000, width: 200000, net: 'OTHER', layer: 'Top Layer' },
          { id: 'other-a', type: 'pad', x: 5000000, y: -3000000, w: 600000, h: 600000, net: 'OTHER', layer: 'Top Layer' },
          { id: 'other-b', type: 'pad', x: 5000000, y: 3000000, w: 600000, h: 600000, net: 'OTHER', layer: 'Top Layer' },
        ];
      await request('object.add_many', { document_id: doc.id, expected_revision: doc.revision, objects: [
        { id: 'boundary', type: 'outline', x: 5000000, y: 0, w: 28000000, h: 18000000 },
        { id: 'a', type: 'pad', x: 0, y: 0, w: 600000, h: 600000, net: 'SIGNAL', layer: 'Top Layer' },
        { id: 'b', type: 'pad', x: 10000000, y: 0, w: 600000, h: 600000, net: 'SIGNAL', layer: 'Top Layer' },
        ...obstacle,
      ] });
      doc = await active();
      await page.evaluate(() => window.testWorkspaceChanged());
      await page.waitForFunction(({ id, revision }) => {
        const raw = document.querySelector('.editor-canvas canvas')?.dataset.view;
        const v = raw && JSON.parse(raw);
        return v?.document_id === id && v.revision === revision && v.airwire_count === 1;
      }, doc);
      await menu('设计', '未连接网络…');
      await dlg().getByLabel('筛选网络').fill('SIGNAL');
      await button(dlg(), '开始布线').click();
      await page.getByLabel('布线模式').selectOption('direct');
      const v = await view(), r = await canvas.boundingBox();
      const target = { x: r.x + v.size_px[0] / 2 + (10000000 - v.center_nm[0]) / v.nm_per_px,
        y: r.y + v.size_px[1] / 2 + v.center_nm[1] / v.nm_per_px };
      await page.mouse.move(target.x, target.y);
      await page.waitForFunction(() => {
        const v = JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view);
        return v.route_preview && !v.route_preview.routed;
      });
      assert.equal((await active()).revision, doc.revision);
      await page.getByLabel('布线模式').selectOption(mode);
      await page.mouse.move(target.x, target.y);
      await page.waitForFunction((mode) => {
        const v = JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view);
        return v.route_mode === mode && v.route_preview?.routed;
      }, mode);
      const preview = (await view()).route_preview;
      if (mode === 'shove') {
        assert(preview.moved_objects.length >= 3, 'A shove must display a connected detour of the existing route');
      } else {
        assert(preview.segments.length >= 3, 'Walkaround must create a route with multiple bends around the pad');
        assert.equal(preview.moved_objects.length, 0);
      }
      assert.deepEqual(await active(), doc, 'Preview must not mutate the original obstacle or route');
      await screenshot(mode + '-route-preview');
      await canvas.press('Enter');
      const routed = await nextState((d) => d.revision === doc.revision + 1);
      assert.equal((await request('document.validate', { document_id: doc.id })).valid, true);
      assert.equal((await request('board.connectivity', { document_id: doc.id })).unconnected_count, 0);
      if (mode === 'shove') {
        assert.notDeepEqual(routed.data.objects.find((o) => o.id === 'obstacle'), obstacle[0]);
        for (const id of ['other-a', 'other-b'])
          assert.deepEqual(routed.data.objects.find((o) => o.id === id), obstacle.find((o) => o.id === id));
      } else assert.deepEqual(routed.data.objects.find((o) => o.id === 'obstacle'), obstacle[0]);
      await button(toolbar, '撤销').click();
      await nextState((d) => d.revision === routed.revision + 1);
      assert.deepEqual((await active()).data, doc.data, 'A single undo restores the obstacle and removes the new route');
      await button(toolbar, '重做').click();
      await nextState((d) => d.revision === routed.revision + 2);
      assert.deepEqual((await active()).data, routed.data);
      await button(toolbar, '选择').click();
    }
  });
  await t.test('拖动已有平行线会推挤邻线并保留两个网络的连接', async () => {
    await create('pcb', 'PCB', 'DragExisting');
    const canvas = page.locator('.editor-canvas canvas');
    const id = (await active()).id;
    function parallel(net, halfLength, y) {
      return [
        { id: net, type: 'track', net, x: -halfLength, y, x2: halfLength, y2: y, width: 200000, layer: 'Top Layer' },
        ...[-halfLength, halfLength].map((x) => ({ id: net + x, type: 'pad', net, x, y, w: 400000, h: 400000, layer: 'Top Layer' })),
      ];
    }
    await request('object.add_many', { document_id: id, objects: [
      { id: 'boundary', type: 'outline', x: 0, y: 0, w: 16000000, h: 10000000 },
      ...parallel('A', 3000000, 0), ...parallel('B', 5000000, 1000000),
    ] });
    async function waitForRevision(revision) {
      await page.waitForFunction(({ id, revision }) => {
        const v = JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view);
        return v.document_id === id && v.revision === revision;
      }, { id, revision });
    }
    async function startDrag(y) {
      const v = JSON.parse(await canvas.getAttribute('data-view'));
      const r = await canvas.boundingBox();
      const x = r.x + (v.size_px[0] / 2) - v.center_nm[0] / v.nm_per_px;
      const yOrigin = r.y + (v.size_px[1] / 2) + v.center_nm[1] / v.nm_per_px;
      await page.mouse.move(x, yOrigin);
      await page.mouse.down();
      await page.mouse.move(x, yOrigin - y / v.nm_per_px, { steps: 5 });
      return (nextY) => page.mouse.move(x, yOrigin - nextY / v.nm_per_px);
    }
    async function waitForPreview(routed) {
      await page.waitForFunction((ok) => {
        const p = JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).drag_preview;
        return p?.routed === ok && (!ok || (p.segments.some((o) => o.id === 'A' && o.y === 1000000)
          && p.moved_objects.some((o) => o.id === 'B')));
      }, routed);
    }
    const original = await active();
    await page.evaluate(() => window.testWorkspaceChanged());
    await waitForRevision(original.revision);
    await menu('视图', '适合窗口');
    assert.equal(await page.getByLabel('拖动模式', { exact: true }).inputValue(), 'shove');

    const currentRequest = request;
    try {
      request = (method, params) => method === 'board.drag_tracks'
        ? Promise.reject(Error('未知方法：board.drag_tracks'))
        : currentRequest(method, params);
      await startDrag(1000000);
      await page.locator('.route-error').filter({ hasText: '保存工作并重新启动 PCBCraft' }).waitFor();
      await page.mouse.up();
      await page.locator('.notice').filter({ hasText: '保存工作并重新启动 PCBCraft' }).waitFor();
      assert.deepEqual(await active(), original, 'An older backend must leave the board and edit history intact');
    } finally {
      request = currentRequest;
    }

    // The user's normal path: drag the existing segment body with the selection tool.
    const moveAgain = await startDrag(1000000);
    await waitForPreview(true);
    assert.deepEqual(await active(), original, 'Moving the pointer may not edit the Rust document');
    await screenshot('drag-shove-preview');
    const delayed = holdReply('board.drag_tracks');
    try {
      await moveAgain(1500000);
      await delayed.ready;
      const pending = JSON.parse(await canvas.getAttribute('data-view')).drag_preview;
      assert.ok(pending?.segments.some((o) => o.id === 'A' && o.y === 1000000),
        'The last solved geometry stays visible while Rust calculates the next position');
      await canvas.press('Escape');
      await page.mouse.up();
    } finally {
      await delayed.release();
    }
    await page.waitForFunction(() => !JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).drag_preview);
    assert.deepEqual(await active(), original, 'Cancelling the drag must suppress the pending release');

    // A slow final preview is still cancellable after the mouse is released.
    const moveBeforeRelease = await startDrag(1000000);
    await waitForPreview(true);
    const heldPreview = holdReply('board.drag_tracks');
    const computing = page.getByText('正在计算推挤… · Esc 取消', { exact: true });
    try {
      await moveBeforeRelease(1500000);
      await heldPreview.ready;
      await page.mouse.up();
      await computing.waitFor();
      await canvas.press('Escape');
      await computing.waitFor({ state: 'hidden' });
    } finally {
      await heldPreview.release();
    }
    await page.waitForFunction(() => !JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).drag_preview);
    assert.deepEqual(await active(), original, 'A cancelled drop must not apply a late preview');

    await startDrag(1000000);
    await waitForPreview(true);
    await page.mouse.up();
    const moved = await nextState((d) => d.revision === original.revision + 1);
    const track = (doc, net) => doc.data.objects.find((o) => o.id === net);
    assert.equal(track(moved, 'A').y, 1000000);
    assert.equal(track(moved, 'A').y2, 1000000);
    assert.notDeepEqual(track(moved, 'B'), track(original, 'B'));
    assert.equal((await request('board.connectivity', { document_id: id })).unconnected_count, 0);
    assert.equal((await request('document.validate', { document_id: id })).valid, true);
    await button(toolbar, '撤销').click();
    const restored = await nextState((d) => d.revision === moved.revision + 1);
    assert.deepEqual(restored.data, original.data);

    await request('object.update_many', { document_id: id, updates: [{ id: 'B', changes: { locked: true } }] });
    const locked = await active();
    await page.evaluate(() => window.testWorkspaceChanged());
    await waitForRevision(locked.revision);
    await startDrag(1000000);
    await waitForPreview(false);
    await page.mouse.up();
    await page.waitForFunction(() => !JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).drag_preview);
    assert.deepEqual(await active(), locked, 'A rejected drop must leave both tracks and the history intact');

    await page.getByLabel('拖动模式', { exact: true }).selectOption('direct');
    await startDrag(-1000000);
    await page.mouse.up();
    const direct = await nextState((d) => d.revision === locked.revision + 1);
    assert.equal(track(direct, 'A').y, -1000000);
    assert.deepEqual(track(direct, 'B'), track(locked, 'B'));
  });
  await t.test('文档检查和制造 DRC 定位关联图元并拒绝过期结果', async () => {
    await create('pcb', 'PCB', 'DiagnosticFocus');
    let doc = await active();
    await request('object.add_many', {
      document_id: doc.id,
      expected_revision: doc.revision,
      objects: [
        { id: 'focus-outline', type: 'outline', x: 0, y: 0, w: 40000000, h: 30000000 },
        {
          id: 'focus-track', type: 'track', net: 'VDD', layer: 'Bottom Layer',
          x: 120000000, y: 40000000, x2: 124000000, y2: 40000000, width: 200000,
        },
        {
          id: 'focus-via', type: 'via', net: 'GND', layer: 'Top Layer',
          layers: ['Top Layer', 'Bottom Layer'],
          x: 123000000, y: 40000000, diameter: 600000, drill: 300000,
        },
      ],
    });
    doc = await active();
    const canvas = page.locator('.editor-canvas canvas');
    const view = async () => JSON.parse(await canvas.getAttribute('data-view'));
    const row = (name) => page.locator('.layer-row').filter({ has: button(page, name) });
    const issue = () => dlg().locator('.diagnostics li').filter({ hasText: 'COPPER_SHORT' });
    async function refresh() {
      await page.evaluate(() => window.testWorkspaceChanged());
      await page.waitForFunction(({ id, revision }) => {
        const raw = document.querySelector('.editor-canvas canvas')?.dataset.view;
        const v = raw && JSON.parse(raw);
        return v && v.document_id === id && v.revision === revision;
      }, doc);
    }
    async function hideCopperAndLeaveTarget() {
      for (const name of ['Top Layer', 'Bottom Layer']) {
        const hide = row(name).getByTitle('隐藏图层');
        if (await hide.count()) await hide.click();
      }
      await menu('视图', '适合窗口');
      await menu('视图', '放大');
      const r = await canvas.boundingBox();
      await page.mouse.move(r.x + r.width / 2, r.y + r.height / 2);
      await page.mouse.down({ button: 'middle' });
      await page.mouse.move(r.x + r.width / 2 + 75, r.y + r.height / 2 - 40, { steps: 4 });
      await page.mouse.up({ button: 'middle' });
      const v = await view();
      assert(v.hidden_layers.includes('Top Layer') && v.hidden_layers.includes('Bottom Layer'));
      assert(Math.abs(v.center_nm[0] - 122000000) > v.size_px[0] * v.nm_per_px / 2);
    }
    async function expectFocused() {
      await dlg().waitFor({ state: 'hidden' });
      await page.waitForFunction(() => {
        const raw = document.querySelector('.editor-canvas canvas')?.dataset.view;
        const v = raw && JSON.parse(raw);
        return v && v.selection.length === 2 && v.center_nm.join(',') === '122000000,40000000';
      });
      const v = await view();
      assert.deepEqual([...v.selection].sort(), ['focus-track', 'focus-via']);
      assert(!v.hidden_layers.includes('Top Layer') && !v.hidden_layers.includes('Bottom Layer'));
      assert(4000000 / v.nm_per_px < v.size_px[0] - 40, 'Both objects fit inside the viewport');
      assert.equal((await active()).revision, doc.revision, 'Locating must not edit the document');
    }
    await refresh();
    const report = await request('document.validate', { document_id: doc.id });
    const short = report.diagnostics.find((d) => d.code === 'COPPER_SHORT');
    assert(short, 'The real geometry engine must report the overlapping nets');
    assert.deepEqual([short.object_id, short.related_id].sort(), ['focus-track', 'focus-via']);

    await hideCopperAndLeaveTarget();
    await menu('设计', '检查文档');
    await button(issue(), '定位').click();
    await expectFocused();

    await hideCopperAndLeaveTarget();
    await menu('设计', '制造输出与规则检查…');
    await button(dlg(), '运行 DRC').click();
    await button(issue(), '定位').click();
    await expectFocused();
    await screenshot('diagnostic-focus');

    // An external edit updates the document while the report stays open. A
    // diagnostic from the previous revision must not select or move its canvas.
    for (const manufacturing of [false, true]) {
      await hideCopperAndLeaveTarget();
      await menu('设计', manufacturing ? '制造输出与规则检查…' : '检查文档');
      if (manufacturing) await button(dlg(), '运行 DRC').click();
      await button(issue(), '定位').waitFor();
      await request('object.update_many', {
        document_id: doc.id,
        expected_revision: doc.revision,
        updates: [{ id: 'focus-track', changes: { width: 250000 + (manufacturing ? 50000 : 0) } }],
      });
      doc = await active();
      await refresh();
      await dlg().getByText('文档已修改或切换，请重新检查。', { exact: true }).waitFor();
      assert(await button(issue(), '定位').isDisabled());
      const before = await view();
      await button(issue(), '定位').evaluate((b) => b.click());
      assert.deepEqual(await view(), before, 'A stale diagnostic cannot alter the view');
      await button(dlg(), manufacturing ? '运行 DRC' : '重新检查').click();
      await dlg().getByText('文档已修改或切换，请重新检查。', { exact: true }).waitFor({ state: 'hidden' });
      await button(issue(), '定位').click();
      await expectFocused();
    }

    // Deliver a real validation response after switching to a different board.
    const pending = holdReply('document.validate');
    await menu('设计', '检查文档');
    await pending.ready;
    await create('pcb', 'PCB', 'OtherDiagnosticBoard');
    const other = await active();
    await page.waitForFunction((id) => {
      const raw = document.querySelector('.editor-canvas canvas')?.dataset.view;
      return raw && JSON.parse(raw).document_id === id;
    }, other.id);
    const before = await view();
    await pending.release();
    await page.evaluate(async () => {
      for (let i = 0; i < 3; i++) await new Promise(requestAnimationFrame);
    });
    assert.equal(await dlg().count(), 0, 'Old validation must not open over another document');
    assert.deepEqual(await view(), before);
  });
  await t.test('KiCad 坐标诊断在底面定位且延迟 DRC 不影响其他文档', async () => {
    // Only the external KiCad executable is a fixture. Rust still reads the
    // report, converts millimetres/Y direction, and sends diagnostics via IPC.
    const report = {
      coordinate_units: 'mm',
      violations: [{
        type: 'clearance', severity: 'error', description: 'Coordinate-only clearance',
        items: [
          { description: 'Copper item without UUID', pos: { x: 120.25, y: 45.5 } },
          { description: 'Related item without UUID', pos: { x: 124.25, y: 46.5 } },
        ],
      }],
      unconnected_items: [],
      schematic_parity: [],
    };
    const cli = path.join(dir, 'fixture-kicad-cli');
    const log = path.join(dir, 'fixture-kicad-cli-args.json');
    writeFileSync(cli, `#!/usr/bin/env node
const fs = require('node:fs');
const args = process.argv.slice(2);
if (args.slice(0, 4).join(' ') !== 'pcb drc --format json') process.exit(2);
fs.writeFileSync(${JSON.stringify(log)}, JSON.stringify(args));
fs.writeFileSync(args[args.indexOf('--output') + 1], ${JSON.stringify(JSON.stringify(report))});
`, { mode: 0o755 });
    request = engine(t, { PCBCRAFT_KICAD_CLI: cli });
    const source = path.join(dir, 'CoordinateFocus.kicad_pcb');
    const sourceText = `(kicad_pcb (version 20240108) (generator pcbnew)
      (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
      (gr_rect (start 10 20) (end 30 32) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts"))
      (segment (start 120.25 45.5) (end 124.25 46.5) (width 0.2) (layer "B.Cu")
        (net 0) (uuid "00000000-0000-4000-8000-000000000001")))`;
    writeFileSync(source, sourceText);
    const opened = await request('document.open', { path: source });
    const doc = opened.documents.find((d) => d.id === opened.active);
    await page.reload();
    const canvas = page.locator('.editor-canvas canvas');
    const view = async () => JSON.parse(await canvas.getAttribute('data-view'));
    const waitForDoc = (id) => page.waitForFunction((expected) => {
      const raw = document.querySelector('.editor-canvas canvas')?.dataset.view;
      return raw && JSON.parse(raw).document_id === expected;
    }, id);
    await waitForDoc(doc.id);
    await button(page.getByRole('group', { name: '观察板面' }), '底面').click();
    const before = await view();
    assert(before.mirrored_x);
    assert.notDeepEqual(before.center_nm, [122250000, -46000000]);
    await menu('设计', '制造输出与规则检查…');
    await button(dlg(), '运行 DRC').click();
    const coordinateIssue = dlg().locator('.diagnostics li').filter({ hasText: 'Coordinate-only clearance' });
    await button(coordinateIssue, '定位').click();
    await dlg().waitFor({ state: 'hidden' });
    await page.waitForFunction(() => {
      const raw = document.querySelector('.editor-canvas canvas')?.dataset.view;
      return raw && JSON.parse(raw).center_nm.join(',') === '122250000,-46000000';
    });
    const focused = await view();
    assert(focused.mirrored_x, 'Locating must preserve the selected board face');
    assert.deepEqual(focused.selection, [], 'Coordinate-only reports must not invent object IDs');
    assert.equal((await active()).revision, doc.revision);
    await screenshot('diagnostic-coordinate-focus');
    const args = JSON.parse(readFileSync(log, 'utf8'));
    assert.notEqual(args.at(-1), source, 'KiCad must receive a disposable copy for zone refill');
    assert(args.includes('--refill-zones') && args.includes('--all-track-errors'));
    assert.equal(args[args.indexOf('--units') + 1], 'mm');
    assert.equal(readFileSync(source, 'utf8'), sourceText);

    const pending = holdReply('board.drc');
    await menu('设计', '制造输出与规则检查…');
    await button(dlg(), '运行 DRC').click();
    await pending.ready;
    // Keep the modal mounted while a native open event activates another
    // document. Plain workspace refreshes intentionally preserve the user's tab.
    await request('document.new', { kind: 'pcb', name: 'AfterCoordinateFocus' });
    const other = await active();
    await page.evaluate((id) => window.testWorkspaceChanged(id), other.id);
    await waitForDoc(other.id);
    const otherView = await view();
    await pending.release();
    await page.evaluate(async () => {
      for (let i = 0; i < 3; i++) await new Promise(requestAnimationFrame);
    });
    assert.deepEqual(await view(), otherView, 'Late DRC must not focus the newly active board');
    assert.equal(await dlg().locator('.diagnostics li').count(), 0);
    await button(dlg(), '关闭').click();
  });
  await t.test('PCB 文档独立恢复视图、图层和布线模式', async (t) => {
    // Same basename and artwork in two directories. Only the full file path distinguishes them.
    const boardText = `(kicad_pcb (version 20240108) (generator pcbnew)
      (layers (0 "F.Cu" signal) (1 "In1.Cu" signal) (2 "In2.Cu" signal) (31 "B.Cu" signal)
              (36 "B.SilkS" user) (37 "F.SilkS" user) (44 "Edge.Cuts" user))
      (net 1 "SIG")
      (net 2 "PWR")
      (segment (start 20 25.5) (end 20 26.55) (width 0.15) (layer "F.Cu") (net 1)
               (uuid "40000000-0000-4000-8000-000000000001"))
      (via (at 20.75 26) (size 0.60) (drill 0.30) (layers "F.Cu" "B.Cu") (net 2)
           (uuid "40000000-0000-4000-8000-000000000002"))
      (gr_rect (start 10 20) (end 30 32) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts"))
      (gr_line (start 12 22) (end 14 22) (stroke (width 0.2) (type solid)) (layer "F.SilkS"))
      (gr_line (start 12 23) (end 14 23) (stroke (width 0.2) (type solid)) (layer "B.SilkS")))`;
    const [a, b] = ['left', 'right'].map((parent) => {
      const folder = path.join(dir, parent);
      mkdirSync(folder);
      const file = path.join(folder, 'View.kicad_pcb');
      writeFileSync(file, boardText);
      return file;
    });
    const variant = path.join(dir, 'Variant.kicad_pcb');
    const canvas = page.locator('.editor-canvas canvas');
    const tabs = page.locator('.document-tabs');
    const face = page.getByRole('group', { name: '观察板面' });
    const row = (name) => page.locator('.layer-row').filter({ has: button(page, name) });
    const activate = (doc) =>
      page.locator('.sidebar').getByTitle(doc.path, { exact: true }).click();
    async function pickFile(file) {
      opens.push(file);
      await button(toolbar, '打开').click();
      return nextState(
        (d) =>
          d.path &&
          path.basename(d.path) === path.basename(file) &&
          path.basename(path.dirname(d.path)) === path.basename(path.dirname(file)),
      );
    }
    async function readView(doc) {
      await page.waitForFunction((id) => {
        const v = document.querySelector('.editor-canvas canvas')?.dataset.view;
        return v && JSON.parse(v).document_id === id;
      }, doc.id);
      await button(page.locator('.menubar'), '设计').click();
      const label = await page
        .locator('.dropdown')
        .getByRole('button', { name: /^布线角度/ })
        .getAttribute('aria-label');
      await page.keyboard.press('Escape');
      const v = JSON.parse(await canvas.getAttribute('data-view'));
      return {
        side: v.mirrored_x ? 'back' : 'front',
        active: (await page.locator('.layer-row.chosen button').last().innerText()).trim(),
        hidden: [...v.hidden_layers].sort(),
        grid: v.grid_nm,
        center: v.center_nm.map(Math.round),
        scale: Number(v.nm_per_px.toFixed(6)),
        route: label.endsWith('45°') ? '45' : 'orthogonal',
      };
    }
    async function pan(dx, dy) {
      const r = await canvas.boundingBox();
      const x = r.x + r.width / 2,
        y = r.y + r.height / 2;
      await page.mouse.move(x, y);
      await page.mouse.down({ button: 'middle' });
      await page.mouse.move(x + dx, y + dy, { steps: 4 });
      await page.mouse.up({ button: 'middle' });
    }
    const docA = await pickFile(a);
    await page.waitForFunction(() => {
      const raw = document.querySelector('.editor-canvas canvas')?.dataset.view;
      return raw && JSON.parse(raw).center_nm.join(',') === '20000000,-26000000';
    });
    const defaults = await readView(docA);
    assert.equal(defaults.grid, 50000);
    await menu('设计', '栅格设置…');
    await dlg().getByLabel('栅格间距 (mm)').fill('0.025');
    await button(dlg(), '应用').click();
    await button(page, '栅格 0.025 mm').waitFor();
    assert.equal((await active()).revision, docA.revision);

    // At this zoom the former six-pixel end handles covered the entire selected track.
    const wire = docA.data.objects.find((o) => o.type === 'track');
    let transform = JSON.parse(await canvas.getAttribute('data-view'));
    while (Math.abs(wire.y - wire.y2) / transform.nm_per_px > 11) {
      const before = transform.nm_per_px;
      await menu('视图', '缩小');
      await page.waitForFunction((before) => JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).nm_per_px > before, before);
      transform = JSON.parse(await canvas.getAttribute('data-view'));
    }
    const rect = await canvas.boundingBox();
    const px = Math.round(rect.x + transform.size_px[0] / 2 + (wire.x - transform.center_nm[0]) / transform.nm_per_px);
    const screenY = (y) => Math.round(rect.y + transform.size_px[1] / 2 - (y - transform.center_nm[1]) / transform.nm_per_px);
    const middleY = screenY((wire.y + wire.y2) / 2);
    await page.mouse.click(px, middleY);
    await page.waitForFunction((id) => JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).selection.includes(id), wire.id);
    const dx = Math.round(transform.nm_per_px / 25_000) * 25_000;
    for (const [y, onlyStart] of [[middleY, false], [screenY(wire.y), true]]) {
      await page.mouse.move(px, y);
      await page.mouse.down();
      await page.mouse.move(px + 1, y);
      await page.waitForFunction(({ wire, dx, onlyStart }) => {
        const preview = JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).drag_preview;
        const segment = preview?.segments.find((s) => s.id === wire.id);
        return segment?.x === wire.x + dx && segment.x2 === wire.x2 + (onlyStart ? 0 : dx);
      }, { wire, dx, onlyStart });
      await canvas.press('Escape');
      await page.mouse.up();
    }
    assert.equal((await active()).dirty, false);
    await page.mouse.move(px, middleY);
    await page.mouse.down();
    await page.mouse.move(px + 2, middleY);
    await page.waitForFunction(() => JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).drag_preview?.routed);
    const delayedDrop = holdReply('board.drag_tracks');
    try {
      await page.mouse.move(px + 10, middleY);
      await delayedDrop.ready;
      await page.mouse.up();
      // A second click cannot replace the pending release with a zero delta.
      await page.mouse.click(px, middleY);
      assert.equal((await active()).revision, docA.revision, 'Release waits for its own constrained preview');
    } finally {
      await delayedDrop.release();
    }
    const limited = await nextState((d) => d.revision > docA.revision);
    const stopped = limited.data.objects.find((o) => o.id === wire.id);
    assert.ok(stopped.x > wire.x + 300_000 && stopped.x < wire.x + 375_000, 'The via limits the requested move');
    assert.equal(stopped.x, stopped.x2);
    await page.locator('.notice').filter({ hasText: 'PWR 过孔' }).waitFor();
    await button(toolbar, '撤销').click();
    await nextState((d) => d.revision > limited.revision && !d.dirty);
    await menu('视图', '适合窗口');
    await button(face, '底面').click();
    await row('In1.Cu').getByTitle('显示图层').click();
    await button(row('In1.Cu'), 'In1.Cu').click();
    await menu('设计', '布线角度 · 45°');
    await menu('视图', '放大');
    await page.waitForFunction((initial) => {
      const raw = document.querySelector('.editor-canvas canvas')?.dataset.view;
      return raw && JSON.parse(raw).nm_per_px < initial;
    }, defaults.scale);
    await pan(71, -39);
    const viewA = await readView(docA);
    assert.equal(viewA.side, 'back');
    assert.equal(viewA.active, 'In1.Cu');
    assert.equal(viewA.route, 'orthogonal');
    assert(!viewA.hidden.includes('In1.Cu'));
    assert.notDeepEqual(viewA.center, defaults.center);
    assert(viewA.scale < defaults.scale);

    await button(tabs, '文档工作台').click();
    await page.getByRole('main').locator('.doc-types:not(.recent)').waitFor();
    await activate(docA);
    assert.deepEqual(await readView(docA), viewA, 'Workbench round-trip restores the board');

    await button(face, '底面').click();
    assert.deepEqual(await readView(docA), viewA, 'Clicking the current face keeps its setup');
    await button(face, '顶面').click();
    const front = await readView(docA);
    assert.equal(front.active, defaults.active);
    assert.deepEqual(front.hidden, defaults.hidden);
    await button(face, '底面').click();
    assert.deepEqual(await readView(docA), viewA, 'Returning to a face restores its layer choices');

    const docB = await pickFile(b);
    assert.deepEqual(
      await readView(docB),
      defaults,
      'An unrelated board starts with its own defaults',
    );
    await row('F.SilkS').getByTitle('隐藏图层').click();
    await menu('视图', '缩小');
    await page.waitForFunction((initial) => {
      const raw = document.querySelector('.editor-canvas canvas')?.dataset.view;
      return raw && JSON.parse(raw).nm_per_px > initial;
    }, defaults.scale);
    await pan(-24, 48);
    const viewB = await readView(docB);
    assert(viewB.hidden.includes('F.SilkS'));
    assert(viewB.scale > defaults.scale);

    await button(tabs, '文档工作台').click();
    await page.getByRole('main').locator('.doc-types:not(.recent)').waitFor();
    await create('sch', '原理图', 'ViewSheet');
    await activate(docA);
    assert.deepEqual(await readView(docA), viewA);
    await activate(docB);
    assert.deepEqual(await readView(docB), viewB);
    await page.reload();
    assert.deepEqual(await readView(docB), viewB);
    await activate(docA);
    assert.deepEqual(await readView(docA), viewA);
    const observed = JSON.parse(await canvas.getAttribute('data-view'));
    assert.deepEqual(
      [observed.active_layer, observed.board_face, observed.route_style],
      [viewA.active, viewA.side, viewA.route],
      'Agent and editor report the same view',
    );

    saves.push(variant);
    await menu('文件', '另存为…');
    const copy = await nextState((d) => d.path?.endsWith('Variant.kicad_pcb'));
    assert.equal(copy.id, docA.id);
    assert.deepEqual(await readView(copy), viewA);
    await button(face, '顶面').click();
    await pan(35, 15);
    const viewCopy = await readView(copy);
    assert.notDeepEqual(viewCopy, viewA);
    await button(tabs, '关闭 Variant.kicad_pcb').click();
    await button(tabs, '关闭 Variant.kicad_pcb').waitFor({ state: 'detached' });
    const reopened = await pickFile(variant);
    assert.notEqual(reopened.id, copy.id);
    assert.deepEqual(await readView(reopened), viewCopy);
    const original = await pickFile(a);
    assert.deepEqual(
      await readView(original),
      viewA,
      'Save As keeps the original path independent',
    );

    // Replace the native process and reload the webview at the same origin. No
    // React refs, in-memory cache, or document IDs survive this restart.
    request = engine(t);
    const opened = await request('document.open', { path: original.path });
    const freshA = opened.documents.find((d) => d.id === opened.active);
    assert.notEqual(freshA.id, original.id);
    await page.reload();
    assert.deepEqual(await readView(freshA), viewA);
    assert.deepEqual(await readView(await pickFile(b)), viewB);
    assert.deepEqual(await readView(await pickFile(variant)), viewCopy);
    await create('pcb', 'PCB', 'UntitledView');
    const unsaved = await active();
    assert.equal(unsaved.path ?? null, null);
    await button(row('Bottom Layer'), 'Bottom Layer').click();
    await menu('设计', '布线角度 · 45°');
    const nativeView = await readView(unsaved);
    assert.equal(nativeView.active, 'Bottom Layer');
    await button(toolbar, '保存').click();
    const saved = await nextState((d) => d.path?.endsWith('/UntitledView.PcbDoc'));
    assert.deepEqual(await readView(saved), nativeView);
    await button(tabs, '关闭 UntitledView.PcbDoc').click();
    await button(tabs, '关闭 UntitledView.PcbDoc').waitFor({ state: 'detached' });
    assert.deepEqual(await readView(await pickFile(saved.path)), nativeView);
    assert.equal(readFileSync(a, 'utf8'), boardText);
    assert.equal(readFileSync(b, 'utf8'), boardText);
  });
  await t.test('切换标签时逐帧保持页面、标签与画布一致', { timeout: 45000 }, async (t) => {
    request = engine(t);
    const newDoc = async (kind, name) => {
      const ws = await request('document.new', { kind, name });
      return ws.documents.find((doc) => doc.id === ws.active);
    };
    const sheet = await newDoc('sch', 'SwitchSheet');
    const board = await newDoc('pcb', 'SwitchBoard');
    const home = { id: '', name: '文档工作台' };

    await page.addInitScript(() => {
      window.tabFrames = [];
      const visible = (selector) =>
        [...document.querySelectorAll(selector)].find((el) =>
          el.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true }),
        );
      function capture() {
        const current = visible('.document-tabs button.current, .doc-tab.current > button');
        const canvas = visible('.center .editor-canvas canvas');
        const view = canvas?.dataset.view;
        window.tabFrames.push({
          tab: current?.textContent.trim() || '',
          pane: visible('.center .home-page')
            ? '文档工作台'
            : visible('.canvas-header strong')?.textContent.trim() || '',
          canvas: view ? JSON.parse(view).document_id : '',
        });
        requestAnimationFrame(capture);
      }
      requestAnimationFrame(capture);
    });
    const frames = () =>
      page.evaluate(async () => {
        for (let n = 0; n < 5; n++) await new Promise(requestAnimationFrame);
        return window.tabFrames.splice(0);
      });
    const clickTab = (doc) =>
      button(page.locator('.document-tabs'), doc.name).evaluate((tab) => {
        window.tabFrames.length = 0;
        tab.click();
      });
    const failures = [];
    async function expectPage(doc, action) {
      const observed = await frames();
      const wrong = observed.find(
        (f) => f.tab !== doc.name || f.pane !== doc.name || f.canvas !== doc.id,
      );
      if (wrong) failures.push({ action, expected: doc.name, observed: wrong });
    }

    const cold = holdReply('workspace.get');
    await page.reload();
    await cold.ready;
    const loading = await frames();
    await cold.release();
    const waitForCanvas = (doc) =>
      page.waitForFunction((id) => {
        const view = document.querySelector('.editor-canvas canvas')?.dataset.view;
        return view && JSON.parse(view).document_id === id;
      }, doc.id);
    await waitForCanvas(board);
    if (loading.concat(await frames()).some((f) => f.pane === home.name)) {
      failures.push('Restoring an open board displayed Home');
    }

    // The stale refresh contains board as active. Finish it after opening the sheet.
    const stale = holdReply('workspace.get');
    await page.evaluate(() => window.testWorkspaceChanged());
    await stale.ready;
    await clickTab(sheet);
    await waitForCanvas(sheet);
    await frames();
    await stale.release();
    await expectPage(sheet, 'older workspace.get after opening a sheet');

    // A delayed save must neither reopen this document over Home nor undo a later tab click.
    await clickTab(board);
    await waitForCanvas(board);
    const save = holdReply('document.save');
    await button(toolbar, '保存').click();
    await save.ready;
    await clickTab(home);
    await expectPage(home, 'Home while a document save is pending');
    await save.release();
    await expectPage(home, 'delayed save after selecting Home');

    await clickTab(home);
    await frames();
    const slow = holdReply('document.activate');
    await clickTab(sheet);
    await slow.ready;
    await expectPage(sheet, 'Home to sheet before its activation reply');
    await clickTab(board);
    await expectPage(board, 'second click while first activation is pending');
    await slow.release();
    await expectPage(board, 'older activation after selecting board');

    await clickTab(sheet);
    await waitForCanvas(sheet);
    await clickTab(home);
    await expectPage(home, 'sheet to Home');
    await clickTab(board);
    await expectPage(board, 'Home to board');
    await nextState((d) => d.id === board.id);
    assert.deepEqual(failures, []);
  });
  assert.deepEqual(errors, []);
});
