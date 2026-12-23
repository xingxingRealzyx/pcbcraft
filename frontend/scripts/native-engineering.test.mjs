import { engine, installTestParts, populateFixture } from './design-engine.mjs';
import { test } from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';

const frontend = fileURLToPath(new URL('../', import.meta.url));
const repo = path.resolve(frontend, '..');

// Keep App, its IPC bridge, and all board semantics real. The browser adapter
// only supplies the desktop transport and the two startup-only shell methods.
async function launch(t, prepare) {
  const request = engine(t, { PCBCRAFT_KICAD_CLI: path.join(repo, 'no-kicad-installed') });
  await prepare?.(request);
  const server = await createServer({
    root: frontend,
    logLevel: 'error',
    server: { host: '127.0.0.1', hmr: false, port: 0, strictPort: false },
  });
  await server.listen();
  let browser;
  t.after(async () => {
    try {
      await browser?.close();
    } finally {
      await server.close();
    }
  });
  browser = await chromium.launch({
    executablePath: process.env.PCBC_CHROMIUM || undefined,
    args: [
      '--enable-webgl',
      process.env.PCBC_TEST_METAL ? '--use-angle=metal' : '--enable-unsafe-swiftshader',
    ],
  });
  const page = await browser.newPage({ viewport: { width: 1360, height: 820 } });
  page.setDefaultTimeout(7500);
  const errors = [];
  const reports = new Map();
  page.on('pageerror', (e) => errors.push(String(e)));
  await page.exposeFunction('nativeRequest', async ({ method, params }) => {
    if (method === 'system.info') return { stickhub: false };
    if (method === 'agent.proposals') return { proposals: [] };
    const result = await request(method, params);
    if (
      [
        'sheet.erc',
        'board.drc',
        'board.analysis',
        'board.pour',
        'board.outline',
        'board.simulate',
        'board.optimize_power',
      ].includes(method)
    ) {
      reports.set(method, result);
    }
    return result;
  });
  await page.addInitScript(() => {
    let counter = 0;
    const callbacks = new Map();
    const listeners = new Map();
    window.testDesignTaskChanged = (documentId) =>
      callbacks.get(listeners.get('design-task-changed'))?.({ payload: documentId });
    window.__TAURI_INTERNALS__ = {
      invoke: async (cmd, args) => {
        if (cmd === 'plugin:event|listen') {
          listeners.set(args.event, args.handler);
          return args.handler;
        }
        if (cmd === 'plugin:event|unlisten') callbacks.delete(args.eventId);
        return cmd === 'design_request' ? window.nativeRequest(args) : 1;
      },
      transformCallback(fn) {
        callbacks.set(++counter, fn);
        return counter;
      },
      unregisterCallback(id) { callbacks.delete(id); },
      convertFileSrc: (p) => p,
    };
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  });
  await page.goto(server.resolvedUrls.local[0]);
  const dialog = page.getByRole('dialog');
  const button = (scope, name) => scope.getByRole('button', { name, exact: true });
  const click = (name) => button(dialog, name).click();
  const fill = (name, value) => dialog.getByLabel(name, { exact: true }).fill(value);
  const closed = () => dialog.waitFor({ state: 'hidden' });
  const current = async () => {
    const w = await request('workspace.get');
    return w.documents.find((d) => d.id === w.active);
  };
  const menu = async (name, category = '设计') => {
    await button(page.locator('.menubar'), category).click();
    await button(page.locator('.dropdown'), name + '…').click();
    await dialog.waitFor();
  };
  const tool = async (name) => {
    await menu('板框、覆铜与布线');
    await click(name);
  };
  const apply = async (name = '应用') => {
    await click(name);
    await closed();
    return current();
  };
  const shot = async (name) => {
    if (!process.env.PCBC_UI_SCREENSHOTS) return;
    mkdirSync(process.env.PCBC_UI_SCREENSHOTS, { recursive: true });
    await page.screenshot({ path: path.join(process.env.PCBC_UI_SCREENSHOTS, name + '.png') });
  };
  return {
    request,
    page,
    dialog,
    button,
    click,
    fill,
    closed,
    current,
    menu,
    tool,
    apply,
    shot,
    errors,
    reports,
  };
}

test(
  'App 原生器件、ERC、转 PCB、板框、机械孔槽、覆铜、叠层、DRC 和修订回放',
  { timeout: 90_000 },
  async (t) => {
    const {
      page,
      dialog,
      button,
      click,
      fill,
      closed,
      current,
      menu,
      tool,
      apply,
      shot,
      errors,
      reports,
    } = await launch(t, installTestParts);
    await button(page.locator('.toolbar'), '新建').click();
    await dialog
      .locator('.kind-list button')
      .filter({ hasText: /^原理图\./ })
      .click();
    await dialog.locator('input').fill('Native');
    await dialog.locator('footer .primary').click();
    await closed();

    await menu('原生器件库');
    await fill('搜索器件', 'STM32F405');
    await dialog.getByText(/64 引脚 · 64 个焊盘/).waitFor();
    assert.equal(await dialog.locator('.parts-land g').count(), 64);
    await shot('native-parts');
    await fill('搜索器件', 'R_0603');
    await dialog.getByText(/2 引脚 · 2 个焊盘/).waitFor();
    await fill('器件值', '4k7');
    const sheet = await apply('放置器件');
    assert.equal(sheet.kind, 'sch');
    assert.equal(sheet.data.objects.length, 1);
    const part = sheet.data.objects[0];
    assert.equal(part.component_id, 'R_0603');
    assert.equal(part.value, '4k7');
    assert.equal(part.symbol_kind, 'resistor');

    await menu('电气规则检查');
    await dialog.getByText(/已检查 2 个端点/).waitFor();
    assert.deepEqual(
      reports.get('sheet.erc').diagnostics.map((d) => d.code),
      ['FLOATING_PIN', 'FLOATING_PIN'],
    );
    await shot('native-erc');
    await dialog.getByText('关闭', { exact: true }).click();
    await closed();
    await menu('更新至 PCB');
    const pcb = await apply('生成 PCB');
    assert.equal(pcb.kind, 'pcb');
    assert.equal(pcb.data.objects.filter((o) => o.type === 'pad' && o.net).length, 2);
    const net = pcb.data.objects.find((o) => o.type === 'pad').net;

    await tool('板框');
    await fill('宽度', '44');
    await fill('高度', '32');
    await fill('圆角半径', '17');
    await click('试算');
    await dialog.getByRole('alert').filter({ hasText: '圆角半径' }).waitFor();
    assert.equal((await current()).revision, pcb.revision);
    await fill('圆角半径', '2');
    await click('试算');
    await dialog.getByText(/面积 .*mm²/).waitFor();
    assert.equal(reports.get('board.outline').committed, false);
    assert.equal((await current()).revision, pcb.revision);
    const outlined = await apply();
    const outline = outlined.data.objects.find((o) => o.type === 'outline');
    assert.equal(outlined.data.board_thickness_nm, 1_600_000);
    assert.equal(outline.w, 44_000_000);
    assert.equal(outline.h, 32_000_000);
    assert.ok(outline.points.length > 4);

    await tool('机械孔槽');
    await fill('中心 X', '-12');
    await fill('孔径 X', '1.2');
    await fill('孔径 Y', '2.6');
    await fill('旋转角度 (°)', '90');
    const drilled = await apply();
    const hole = drilled.data.objects.find((o) => o.mount === 'np_thru_hole');
    assert.deepEqual(
      [hole.x, hole.drill_x, hole.drill_y, hole.rotation, hole.plated],
      [-12_000_000, 1_200_000, 2_600_000, 90, false],
    );

    await tool('覆铜');
    await fill('网络', net);
    await dialog.getByLabel('铜层').selectOption('Top Layer');
    await dialog.getByLabel('移除未接入同网铜箔的孤岛').check();
    await click('试算');
    await dialog.getByText(/面积 .*mm²/).waitFor();
    assert.equal((await current()).revision, drilled.revision);
    assert.ok(reports.get('board.pour').area_mm2 > 1000);
    await shot('native-pour');
    const poured = await apply();
    const zone = poured.data.objects.find((o) => o.type === 'zone');
    assert.equal(zone.net, net);
    assert.equal(zone.remove_islands, true);
    assert.equal(zone.filled, true);
    assert.ok(zone.filled_polygons.length > 4);

    await tool('叠层与阻抗');
    await dialog.getByText(/单端 .*差分/).waitFor();
    await fill('介质厚度', '1.2');
    await fill('介电常数', '4.1');
    await click('计算');
    await dialog.getByText(/单端 .*差分/).waitFor();
    assert.equal(reports.get('board.analysis').height, 1_200_000);
    assert.ok(reports.get('board.analysis').single_ohm > 0);
    const stacked = await apply('保存叠层');
    assert.equal(stacked.data.rules.stackup.er, 4.1);
    assert.equal(stacked.data.rules.stackup.height, 1_200_000);

    await menu('制造输出与规则检查');
    await click('运行 DRC');
    await dialog.getByText('pcbcraft', { exact: true }).waitFor();
    const drc = reports.get('board.drc');
    assert.equal(drc.engine, 'pcbcraft');
    assert.equal(drc.valid, true, JSON.stringify(drc.diagnostics));
    assert.equal(drc.unconnected_count, 0);
    assert.ok(!drc.diagnostics.some((d) => d.code === 'CONNECTIVITY_LIMIT'));
    await shot('native-drc');
    await page.keyboard.press('Escape');
    await closed();
    await menu('设计过程与回放', '工具');
    await dialog.locator('.history-list button').nth(4).waitFor();
    assert.match(await dialog.locator('.history-meta').textContent(), /PCB 顶层/);
    await shot('native-history');
    assert.deepEqual(errors, []);
  },
);

test('原生规则管理、查询草稿、整板检查、定位和按网预览清理', { timeout: 90_000 }, async (t) => {
  const { page, dialog, button, click, fill, closed, current, menu, tool, apply, shot, errors } =
    await launch(t, async (request) => {
      await request('document.new', { kind: 'pcb', name: 'Constraints' });
      await request('board.outline', { w: 25_000_000, h: 18_000_000 });
      await request('document.rules', {
        rules: { clearance: 130_000, stackup: { height: 1_400_000, er: 4.2 } },
      });
      const track = (id, net, y, x = -2000000, x2 = 2000000) => ({
        id,
        type: 'track',
        net,
        x,
        y,
        x2,
        y2: y,
        layer: 'Top Layer',
        width: 200000,
      });
      await request('object.add_many', {
        objects: [
          track('p', 'D+', 1_000_000),
          track('n', 'D-', 500_000),
          track('main', 'VCC', -1_000_000),
          track('copy', 'VCC', -1_000_000, -1_000_000, 1_000_000),
        ],
      });
    });
  const initial = await current();
  await menu('设计规则');
  const file = dialog.getByLabel('规则 JSON 文件');
  const upload = (name, data) => file.setInputFiles({
    name, mimeType: 'application/json', buffer: Buffer.from(data),
  });
  await upload('invalid.json', '{');
  await dialog.getByRole('alert').getByText(/不是有效的 JSON/).waitFor();
  assert.equal((await current()).revision, initial.revision);
  await upload('wrong-version.json', JSON.stringify({format:'pcbcraft-rules',version:2,rules:{}}));
  await dialog.getByRole('alert').getByText(/格式或版本不受支持/).waitFor();
  await upload('invalid-rules.json', JSON.stringify({format:'pcbcraft-rules',version:1,
    rules:{min_track_width:400000,max_track_width:200000}}));
  await dialog.getByRole('alert').getByText(/导入规则失败/).waitFor();
  assert.equal(await dialog.getByLabel('最小铜间距 (mm)').inputValue(), '0.13');
  await upload('rules.json', JSON.stringify({format:'pcbcraft-rules',version:1,name:'测试规则包',
    description:'规则说明',sources:['规则来源'],
    rules:{clearance:130000,min_track_width:250000,stackup:{height:1400000,er:4.2},metadata:{source:'example'}}}));
  await dialog.getByRole('status').getByText('草稿未应用').waitFor();
  await dialog.getByRole('note').getByText('测试规则包').waitFor();
  await dialog.getByRole('note').getByText(/元数据保留在原文件/).waitFor();
  await dialog.getByRole('heading', {name:'导入规则预览'}).waitFor();
  await dialog.getByText('MIN_TRACK_WIDTH', {exact:true}).first().waitFor();
  assert.equal((await current()).revision, initial.revision);
  await click('全局规则');
  await click('补入双层示例');
  assert.equal(await dialog.getByLabel('最小铜间距 (mm)').inputValue(), '0.13');
  await shot('rules-global');
  await click('网络类');
  await click('添加网络类');
  await fill('名称', '电源');
  await fill('网络（逗号分隔）', 'VCC');
  await fill('推荐线宽 (mm)', '0.25');
  await fill('每网过孔上限', '0');
  await dialog.getByLabel('允许布线层').selectOption('F.Cu');
  await click('作用域与优先级');
  await click('添加作用域');
  await fill('规则名称', '电源主干');
  await fill('优先级', '60');
  await dialog.getByLabel('匹配网络类').selectOption('电源');
  await dialog.getByLabel('匹配铜层').selectOption('F.Cu');
  await fill('最小线宽 (mm)', '0.18');
  await fill('最大线宽 (mm)', '0.4');
  await shot('rules-scope');
  await click('间距矩阵');
  await fill('走线与过孔间距 (mm)', '0.200001');
  await shot('rules-matrix');
  await click('差分与回流');
  await click('添加差分对');
  await fill('差分对名称', 'USB');
  await fill('正端网络', 'D+');
  await fill('负端网络', 'D-');
  await fill('最大耦合间距 (mm)', '0.4');
  await fill('参考网络', 'GND');
  await click('布线质量');
  await fill('同网窄缝阈值 (mm)', '0.1');
  await dialog.getByLabel('检查走线锐角').check();
  assert.equal(await dialog.getByLabel('禁止走线直角（DRC 错误）').isChecked(), false);
  await dialog.getByLabel('禁止走线直角（DRC 错误）').check();
  await click('生效规则');
  await fill('查询网络', 'VCC');
  await click('查询生效规则');
  await dialog.getByText('0.25', { exact: true }).first().waitFor();
  assert.equal((await current()).revision, initial.revision);
  await shot('rules-resolved');
  assert.equal(await dialog.getByRole('button', {name:'应用', exact:true}).isDisabled(), true);
  await click('预览导入规则');
  await dialog.getByRole('heading', {name:'导入规则预览'}).waitFor();
  const changed = await apply();
  const rules = changed.data.rules;
  assert.equal(rules.net_classes[0].max_vias, 0);
  assert.equal(rules.clearance_matrix[0].clearance, 200001);
  assert.equal(rules.scopes[0].max_track_width, 400000);
  assert.equal(rules.differential_pairs[0].reference_net, 'GND');
  assert.equal(rules.stackup.er, 4.2);
  assert.equal(rules.metadata.source, 'example');
  assert.equal(rules.avoid_acute_angles, true);
  assert.equal(rules.avoid_right_angles, true);
  await tool('网络类');
  await fill('最小铜间距 (mm)', '0.15');
  const revised = await apply();
  assert.equal(revised.data.rules.avoid_right_angles, true);
  assert.equal(revised.data.rules.net_classes[0].preferred_track_width, 250000);
  assert.deepEqual(revised.data.rules.scopes, rules.scopes);
  assert.deepEqual(revised.data.rules.net_classes[0].allowed_layers, ['F.Cu']);
  await menu('设计规则');
  await click('整板检查');
  await click('运行 DRC');
  await dialog.getByText('RETURN_PATH', { exact: true }).first().waitFor();
  await shot('rules-diagnostics');
  await dialog.getByLabel('按检查项筛选').selectOption('TRACK_OVERLAP');
  await click('定位');
  await closed();
  await menu('布线清理');
  assert.equal(await dialog.getByLabel('清理网络，留空为全部').inputValue(), 'VCC');
  assert(await button(dialog, '应用清理').isDisabled());
  await click('预览清理');
  await dialog.getByText('预览 · 尚未修改板图').waitFor();
  await shot('rules-cleanup');
  assert.equal((await current()).revision, revised.revision);
  await fill('清理网络，留空为全部', 'D+');
  assert(await button(dialog, '应用清理').isDisabled());
  await fill('清理网络，留空为全部', 'VCC');
  await click('预览清理');
  const cleaned = await apply('应用清理');
  assert.equal(cleaned.data.objects.length, revised.data.objects.length - 1);
  assert.equal(cleaned.revision, revised.revision + 1);
  await tool('自动布线');
  const useRule = dialog.getByLabel('线宽跟随规则');
  assert(await useRule.isChecked());
  await useRule.uncheck();
  await fill('线宽', '0.3');
  assert.deepEqual(errors, []);
});

test('WebGL2 原生覆铜与走线、画布读回、隐藏图层和上下文回退', { timeout: 90_000 }, async (t) => {
  const { page, current, errors, shot, menu } = await launch(t, async (request) => {
    await request('document.new', { kind: 'pcb', name: 'Copper' });
    await request('board.outline', { w: 25_000_000, h: 18_000_000 });
    const track = (id, net, y, layer) => ({
      id,
      type: 'track',
      net,
      x: -6000000,
      y,
      x2: 6000000,
      y2: y,
      layer,
      width: 500000,
    });
    await request('object.add_many', {
      objects: [
        track('front', 'A', 2_000_000, 'Top Layer'),
        track('back', 'B', -2_000_000, 'Bottom Layer'),
        {
          id: 'via',
          type: 'via',
          x: 4_000_000,
          y: 4_000_000,
          layer: 'Top Layer',
          net: 'GND',
          diameter: 1_000_000,
          drill: 400_000,
        },
      ],
    });
    await request('board.pour', {
      layer: 'Top Layer',
      net: 'GND',
      clearance: 400000,
      min_thickness: 150000,
      remove_islands: false,
    });
  });
  const doc = await current();
  const canvas = page.locator('.editor-canvas canvas');
  const mode = page.getByLabel('PCB 渲染后端');
  const view = async () => JSON.parse(await canvas.getAttribute('data-view'));
  const samples = async () =>
    canvas.evaluate((el) => {
      const v = JSON.parse(el.dataset.view);
      const ctx = el.getContext('2d');
      const pixel = (x, y) =>
        Array.from(
          ctx.getImageData(
            ((v.size_px[0] / 2 + (x * 1e6 - v.center_nm[0]) / v.nm_per_px) * el.width) /
              v.size_px[0],
            ((v.size_px[1] / 2 - (y * 1e6 - v.center_nm[1]) / v.nm_per_px) * el.height) /
              v.size_px[1],
            1,
            1,
          ).data,
        );
      return [pixel(-2, 2), pixel(-2, -2), pixel(4, 4), pixel(2.5, 4), pixel(4.35, 4)];
    });
  await mode.selectOption('canvas2d');
  const ref = await samples();
  assert.notDeepEqual(ref[0], ref[1]);
  await page.evaluate(() => {
    const original = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (kind, ...args) {
      const ctx = original.call(this, kind, ...args);
      if (kind === 'webgl2') window.copper = ctx;
      return ctx;
    };
  });
  await mode.selectOption('webgl2');
  await page.waitForFunction(
    () =>
      JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).gpu_triangles > 0,
  );
  const start = await view();
  assert.match(start.render_backend, /^webgl2/);
  if (process.env.PCBC_TEST_METAL) assert.equal(start.render_backend, 'webgl2');
  t.diagnostic(
    await page.evaluate(() =>
      window.copper.getParameter(
        window.copper.getExtension('WEBGL_debug_renderer_info')?.UNMASKED_RENDERER_WEBGL ??
          window.copper.RENDERER,
      ),
    ),
  );
  t.diagnostic(
    start.render_backend +
      ' ' +
      start.gpu_triangles +
      ' triangles, ' +
      start.gpu_instances +
      ' instances',
  );
  assert.equal(start.gpu_instances, 4);
  const actual = await samples();
  assert.ok(
    ref.flat().every((val, i) => Math.abs(val - actual.flat()[i]) <= 3),
    JSON.stringify({ ref, actual }),
  );
  await shot('gpu-native');
  const topLayer = page.locator('.layer-row').filter({ hasText: 'Top Layer' });
  await topLayer.getByTitle('隐藏图层').click();
  assert.equal((await view()).gpu_triangles, 0);
  // The back trace and both rings of the through via remain visible.
  assert.equal((await view()).gpu_instances, 3);
  const bottomLayer = page.locator('.layer-row').filter({ hasText: 'Bottom Layer' });
  await bottomLayer.getByTitle('隐藏图层').click();
  assert.equal((await view()).gpu_instances, 0);
  await bottomLayer.getByTitle('显示图层').click();
  await topLayer.getByTitle('显示图层').click();
  const position = {
    x: start.size_px[0] / 2 - 2_000_000 / start.nm_per_px,
    y: start.size_px[1] / 2 - 2_000_000 / start.nm_per_px,
  };
  await canvas.hover({ position });
  await page.waitForFunction(
    () =>
      JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).hovered_net === 'A',
  );
  assert((await samples())[0][0] > actual[0][0]);
  await canvas.click({ position });
  assert.deepEqual((await view()).selection, ['front']);
  await page.evaluate(() => window.copper.getExtension('WEBGL_lose_context').loseContext());
  await page.waitForFunction(
    () =>
      JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).render_backend ===
      'canvas2d',
  );
  assert.deepEqual((await view()).selection, ['front']);
  await mode.selectOption('canvas2d');
  await mode.selectOption('webgl2');
  assert.match((await view()).render_backend, /^webgl2/);
  await mode.selectOption('canvas2d');
  await page.evaluate(() => {
    const original = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (kind, ...args) {
      return kind === 'webgl2' ? null : original.call(this, kind, ...args);
    };
  });
  await mode.selectOption('webgl2');
  assert.equal((await view()).render_backend, 'canvas2d');
  assert.equal((await current()).revision, doc.revision);
  await menu('信号、电源与热仿真');
  await page.getByLabel('仿真类型').waitFor();
  assert.deepEqual(errors, []);
});

test(
  '板级仿真通过真实会话校验参数、求解四种模型、导出工况、扫描整板并复算供电优化',
  { timeout: 90000 },
  async (t) => {
    const { page, dialog, current, errors, reports, click, fill, shot, menu, button } =
      await launch(t, async (request) => {
        await request('document.new', { kind: 'pcb', name: 'Bench' });
        await request('board.outline', {
          w: 20_000_000,
          h: 12_000_000,
          board_thickness_nm: 1_600_000,
        });
        const layer = 'Top Layer';
        const link = (net, y, width) => [
          {
            id: net + '-trace',
            type: 'track',
            net,
            x: -5_000_000,
            y,
            x2: 5_000_000,
            y2: y,
            width,
            layer,
          },
          ...[-5_000_000, 5_000_000].map((x, i) => ({
            id: net + '-' + i,
            type: 'pad',
            name: net + '-' + i,
            shape: 'rect',
            net,
            x,
            y,
            w: 600_000,
            h: 600_000,
            layer,
          })),
        ];
        await populateFixture(request, {
          objects: [
            ...link('+3V3', -2_000_000, 1_000_000),
            ...link('CLK', 2_000_000, 200_000),
            {
              id: 'ic',
              name: 'U1',
              type: 'footprint',
              x: -5_000_000,
              y: -2_000_000,
              w: 2_000_000,
              h: 3_000_000,
              layer,
            },
          ],
        });
      });
    const doc = await current();
    const backend = process.env.PCBC_TEST_METAL ? 'metal' : 'cpu';
    await menu('信号、电源与热仿真');
    await dialog.getByLabel('计算后端').selectOption(backend);
    await dialog.getByLabel('信号网络').selectOption('CLK');
    assert.equal(await dialog.getByLabel('电源网络').inputValue(), '+3V3');
    await fill('电流 A', '0.25');
    await fill('采样边长', '65');
    await fill('上升时间 ns', '-1');
    await click('运行仿真');
    const issue = dialog.locator('.sim-msg');
    await issue.waitFor();
    assert.match(await issue.innerText(), /rise_ns|上升时间/);
    const save = button(dialog, '导出报告');
    assert(await save.isDisabled());
    assert(!reports.has('board.simulate'));
    await fill('上升时间 ns', '0.6');
    await click('运行仿真');
    await dialog.locator('.sim-results, .sim-msg').first().waitFor();
    assert.equal(await issue.count(), 0, await dialog.innerText());
    await dialog.getByRole('img', { name: '接收端阶跃响应' }).waitFor();
    const report = reports.get('board.simulate');
    assert.equal(report.document_id, doc.id);
    assert.equal(report.revision, doc.revision);
    assert.equal(report.parameters.rise_ns, 0.6);
    assert.equal(report.si.backend, 'cpu');
    assert.equal(report.si.verdict.level, 'WARNING');
    assert.match(await dialog.locator('.sim-status [data-si="WARNING"]').innerText(), /SI 警告/);
    assert.match(await dialog.locator('.sim-results').innerText(), /驱动参数为估算/);
    assert(report.si.voltage_v.length > 8);
    assert.equal(report.si.voltage_v.length, report.si.time_ns.length);
    await shot('simulation-signal');
    const tab = (name) => dialog.locator('.sim-tabs button').filter({ hasText: name }).click();
    await tab('直流电源');
    // A 10 mm long, 1 mm wide, 35 µm thick copper trace carrying 250 mA.
    const drop = ((1.7241e-8 * 0.01) / (1e-3 * 35e-6)) * 1000 * 0.25;
    assert.equal(report.pi.backend, 'cpu');
    assert(Math.abs(report.pi.max_drop_mv - drop) < 1e-6);
    assert.match(await dialog.locator('.sim-results table').innerText(), /250/);
    assert.equal(report.emc.field_ut.length, 65 * 65);
    assert(report.emc.peak_ut > 0);
    assert(report.thermal.max_temp_c > 25);
    for (const [key, name] of [
      ['emc', '磁近场'],
      ['thermal', '稳态温度'],
    ]) {
      await tab(name);
      const data = report[key];
      assert.equal(data.backend, backend);
      const map = dialog.getByLabel(name + '分布图');
      await map.hover();
      await dialog.locator('.sim-map small').filter({ hasText: '取样' }).waitFor();
      const pixels = await map.evaluate(
        (c) =>
          new Set(
            new Uint32Array(c.getContext('2d').getImageData(0, 0, c.width, c.height).data.buffer),
          ).size,
      );
      assert(pixels > 2);
      await shot('simulation-' + key);
    }
    const [download] = await Promise.all([page.waitForEvent('download'), save.click()]);
    const exported = JSON.parse(readFileSync(await download.path(), 'utf8'));
    // JSON serialization normalizes negative zero in the coordinates.
    assert.deepEqual(exported, JSON.parse(JSON.stringify(report)));
    await fill('功耗 W', '0.1');
    assert(await save.isDisabled());
    assert.equal(await dialog.locator('.sim-results').count(), 0);
    assert.equal((await current()).revision, doc.revision);
    // The same fixture has a valid signal and supply but no GND pad.
    // Show partial results and the missing return rather than a green board.
    await dialog.getByLabel('仿真类型').selectOption('board');
    await fill('电源线宽下限 mm', '1.2');
    await click('＋ 附加负载');
    await dialog.getByLabel('附加负载焊盘').selectOption('+3V3-1');
    await click('移除附加负载 +3V3-1');
    await dialog.getByText('上电温升与电热反馈', { exact: true }).click();
    await fill('上电时长 s', '90');
    await fill('采样帧数', '6');
    await click('运行仿真');
    const board = dialog.locator('.board-review');
    await board.waitFor({ timeout: 25_000 });
    const review = reports.get('board.simulate');
    assert.equal(review.mode, 'board');
    assert.equal(review.parameters.rail_min_width_nm, 1_200_000);
    assert.deepEqual(review.parameters.rail_loads, []);
    assert.equal(review.coverage.total, 2);
    assert.equal(review.coverage.nets.find((row) => row.net === '+3V3')?.status, 'failed');
    assert.equal(review.complete, false);
    assert.equal(review.passed, false);
    assert.match(review.ground.message, /GND|回流/);
    assert.equal(review.thermal.transient.times_s.length, 6);
    assert.equal(review.thermal.transient.times_s.at(-1), 90);
    assert(review.thermal.transient.max_temp_c.at(-1) > 25);
    // Probe the actual top copper. The two traces are symmetric, one third
    // of a half-height below the board centre irrespective of DPR.
    const coverage = board.locator('.board-coverage');
    const canvas = coverage.locator('canvas');
    await canvas.waitFor();
    await button(coverage, '顶层').click();
    const size = await canvas.boundingBox();
    await canvas.click({ position: { x: size.width / 2, y: size.height * 0.66 } });
    await coverage.locator('.coverage-net').filter({ hasText: '+3V3' }).waitFor();
    await button(coverage, '清除选择').click();
    await button(coverage, '底层').click();
    if (await button(coverage, '分层').count()) await button(coverage, '分层').click();
    await shot('simulation-board-coverage');
    for (const title of ['信号', '回流', 'PDN', '磁场', '温升']) await tab(title);
    const slider = board.locator('input[type=range]');
    await slider.focus();
    await slider.press('Home');
    assert.equal(await slider.inputValue(), '0');
    await slider.press('End');
    assert.equal(await slider.inputValue(), '5');
    await shot('simulation-board-transient');
    await tab('供电');
    await click('预览优化');
    const commit = button(dialog, '应用并复算');
    await commit.waitFor({ timeout: 15_000 });
    const preview = reports.get('board.optimize_power');
    assert.equal(preview.committed, false);
    assert.equal(preview.changes[0].object_id, '+3V3-trace');
    assert.equal(preview.changes[0].new_nm, 1_200_000);
    assert(preview.after[0].max_drop_mv < preview.before[0].max_drop_mv);
    assert.equal((await current()).revision, doc.revision);
    await shot('simulation-board-widen');
    await commit.click();
    const deadline = Date.now() + 25_000;
    while (reports.get('board.simulate').revision === doc.revision && Date.now() < deadline) {
      await delay(40);
    }
    assert.equal(reports.get('board.simulate').revision, doc.revision + 1);
    await board.waitFor();
    const revised = await current();
    assert.equal(revised.revision, doc.revision + 1);
    assert.equal(revised.data.objects.find((o) => o.id === '+3V3-trace').width, 1_200_000);
    assert.equal(reports.get('board.optimize_power').committed, true);
    assert.equal(reports.get('board.simulate').revision, revised.revision);
    assert.deepEqual(errors, []);
  },
);

const testTrack = (id, x, x2, width = 200000) => ({
  id,
  type: 'track',
  net: 'IO',
  layer: 'Top Layer',
  width,
  x,
  x2,
  y: 0,
  y2: 0,
});
const testPad = (id, net, x, y) => ({
  id,
  name: id,
  type: 'pad',
  net,
  layer: 'Top Layer',
  shape: 'rect',
  x,
  y,
  w: 600000,
  h: 600000,
});
const widthFixture = (objects, name = 'Width') => async (request) => {
  await request('document.new', { kind: 'pcb', name });
  await request('board.outline', { w: 20000000, h: 14000000 });
  await request('document.rules', {
    rules: { min_track_width: 150000, clearance: 127000, preferred_track_width: 250000 },
  });
  await populateFixture(request, { objects });
};

const designTaskFixture = widthFixture([
  {
    id: 'tap',
    name: 'TP1',
    type: 'footprint',
    layer: 'Top Layer',
    x: 3_000_000,
    y: 0,
    w: 900_000,
    h: 900_000,
  },
  testPad('start', 'IO', -3_000_000, 0),
  { ...testPad('end', 'IO', 3_000_000, 0), parent: 'tap' },
  { ...testTrack('a', -3_000_000, -1_500_000), y2: 1_500_000 },
  { ...testTrack('b', -1_500_000, 1_500_000), y: 1_500_000, y2: 1_500_000 },
  { ...testTrack('c', 1_500_000, 3_000_000), y: 1_500_000 },
]);

test('AI 设计任务 · 展开布线组和去耦回路并切换中英文', async (t) => {
  const { dialog, menu, click, shot, errors, page } = await launch(t, async (request) => {
    await request('document.new', { kind: 'pcb', name: 'Bus', layer_count: 4 });
    await request('board.outline', { w: 20_000_000, h: 16_000_000 });
    await request('document.rules', {
      rules: {
        clearance: 125_000,
        min_track_width: 125_000,
        decoupling: [{ pad: 'U1.3', capacitor: 'C1', return_pad: 'U1.1', max_loop_nm: 5000000 }],
        routing_groups: [{ name: 'AB', nets: ['A', 'B'], max_skew_nm: 0, synchronized: true }],
      },
    });
    const pad = (...args) => ({ ...testPad(...args), w: 400000, h: 400000, mount: 'smd' });
    await request('object.add_many', {
      objects: [
        pad('a', 'A', -4000000, -1000000),
        pad('b', 'A', 4000000, 0),
        pad('c', 'B', -4000000, 1000000),
        pad('d', 'B', 4000000, 2000000),
      ],
    });
  });

  await menu('AI 设计任务');
  await click('创建设计任务');
  await dialog.getByText('布线组与去耦回路').click();
  assert.equal(await dialog.getByRole('table', { name: '布线组' }).locator('tbody tr').count(), 1);
  assert.equal(
    await dialog.getByRole('table', { name: '去耦回路' }).locator('tbody tr').count(),
    1,
  );
  await shot('groups-zh');
  await page.evaluate(() =>
    localStorage.setItem(
      'pcbcraft.workbench.v1',
      JSON.stringify({ language: 'en', theme: 'dark' }),
    ),
  );
  await page.reload();
  await page.locator('.toolbar').getByRole('button', { name: 'AI design task' }).click();
  await dialog.getByText('Routing groups and bypass loops').click();
  await dialog.getByRole('table', { name: 'Routing groups' }).waitFor();
  await dialog.getByRole('table', { name: 'Bypass loops' }).waitFor();
  await shot('groups-en');
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 菜单与 Agent 检查器打开同一任务且不修改板图', async (t) => {
  const { page, menu, dialog, button, closed, current, shot, errors } = await launch(
    t,
    designTaskFixture,
  );
  const initial = await current();
  await menu('AI 设计任务');
  await button(dialog, '覆铜约束').waitFor();
  await page.keyboard.press('Escape');
  await closed();
  const inspector = page.locator('.inspector');
  await button(inspector, 'Agent').click();
  await button(inspector, '查看编辑提案').waitFor();
  await shot('task-agent');
  await button(inspector, 'AI 设计任务').click();
  await button(dialog, '覆铜约束').waitFor();
  assert.deepEqual(await current(), initial);
  assert.deepEqual(errors, []);
});

async function taskView(dialog, name) {
  await dialog.getByRole('tab', { name, exact: true }).click();
  await dialog.getByRole('tabpanel', { name, exact: true }).waitFor();
}

test('AI 设计任务 · 电源规划按直流工况比较真实铜区，保留原板直到采纳', async (t) => {
  const net = 'rail_A';
  const { request, page, dialog, button, menu, click, fill, current, apply, shot, errors } =
    await launch(t, async (request) => {
      await request('document.new', { kind: 'pcb', name: 'Supply' });
      await request('board.outline', { w: 14_000_000, h: 6_000_000 });
      await request('object.add_many', {
        objects: [
          { ...testPad('s', net, -5_000_000, 0), w: 800_000, h: 800_000, layer: 'F.Cu' },
          { ...testPad('t', net, 5_000_000, 0), w: 800_000, h: 800_000, layer: 'F.Cu' },
          { ...testTrack('wire', -5_000_000, 5_000_000, 250_000), net, layer: 'F.Cu' },
          { ...testPad('g', 'GND', 0, 1_000_000), layer: 'B.Cu' },
        ],
      });
      await request('board.pour', { net: 'GND', layer: 'B.Cu', remove_islands: true });
    });
  await page.setViewportSize({ width: 1440, height: 900 });
  const original = await current();
  await menu('AI 设计任务');
  await fill('外观目标（0–100）', '0');
  await click('电源规划');
  const enabled = dialog.getByLabel('自动规划电源铜区');
  assert(!(await enabled.isChecked()));
  await enabled.check();
  assert(await button(dialog, '创建设计任务').isDisabled());
  await dialog.getByText('请先添加直流电源工况').waitFor();
  await click('设置仿真工况');
  await dialog.getByText('高级参数 · JSON').click();
  const load = {
    name: 'full',
    params: { mode: 'pi', net, source: 's', loads: [{ pad: 't', current_a: 1 }], max_drop_mv: 10 },
  };
  await fill('工况数组', JSON.stringify([load]));
  await click('电源规划');
  await dialog.getByLabel(net, { exact: true }).uncheck();
  assert(await button(dialog, '自主探索').isDisabled());
  await dialog.getByLabel(net, { exact: true }).check();
  await dialog.getByLabel('自动选择铜层').uncheck();
  await dialog.getByLabel('F.Cu', { exact: true }).check();
  assert(await dialog.getByLabel(/允许整层供电/).isDisabled());
  await fill('最小铜颈', '-0.1');
  assert(await button(dialog, '自主探索').isDisabled());
  await fill('最小铜颈', '0.15');
  await fill('最少过孔', '0.5');
  assert(await button(dialog, '自主探索').isDisabled());
  await fill('最少过孔', '0');
  await shot('pdn-setup');
  await click('自主探索');
  const review = dialog.getByRole('tabpanel', { name: '供电方案' });
  await review.waitFor({ timeout: 30000 });
  const task = await request('task.next');
  assert.equal(task.policy.power_distribution.mode, 'compare');
  assert.deepEqual(task.policy.power_distribution.layers, ['F.Cu']);
  assert.deepEqual(task.policy.power_distribution.nets, [net]);
  assert.equal(task.policy.power_distribution.min_neck_mm, 0.15);
  const candidate = task.candidates.find((c) => c.id === task.recommended_id);
  assert(candidate, JSON.stringify(task.search));
  const rail = candidate.evaluation.power_distribution.rails[0];
  assert(rail.area_mm2 > 0);
  assert(rail.drop_mv <= 10);
  await review.getByText(rail.area_mm2.toFixed(2) + ' mm²', { exact: true }).waitFor();
  await review.getByText('B.Cu · GND').waitFor();
  assert.deepEqual(await current(), original);
  await shot('pdn-review');
  await page.setViewportSize({ width: 940, height: 630 });
  await shot('pdn-compact');
  await taskView(dialog, '走线与布局');
  await dialog.getByRole('img', { name: '规划边界' }).waitFor();
  await shot('pdn-outline');
  await taskView(dialog, '供电方案');
  const result = await apply(/^采纳 · /);
  assert(result.data.objects.some((o) => o.type === 'zone' && o.net === net));
  await request('document.undo');
  assert.deepEqual((await current()).data, original.data);
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 综合探索保留专用地层，筛选直流工况并沿用达标即停', async (t) => {
  const rails = ['V_A', 'V_B'];
  const { request, page, dialog, menu, click, fill, current, shot, errors } = await launch(
    t,
    async (request) => {
      await request('document.new', { kind: 'pcb', name: 'Dual', layer_count: 4 });
      await request('board.outline', { w: 16_000_000, h: 10_000_000 });
      await request('board.set_stackup', {
        layers: [
          { name: 'F.Cu', role: 'signal' },
          { name: 'In1.Cu', role: 'ground' },
          { name: 'In2.Cu', role: 'power' },
          { name: 'B.Cu', role: 'signal' },
        ],
      });
      await request('object.add_many', {
        objects: rails.flatMap((net, i) => {
          const y = i * 2_000_000;
          return [
            testPad(net + '-s', net, -4_000_000, y),
            testPad(net + '-t', net, 4_000_000, y),
            { ...testTrack(net + '-wire', -4_000_000, 4_000_000), net, y, y2: y },
          ];
        }),
      });
    },
  );
  const original = await current();
  await menu('AI 设计任务');
  await fill('外观目标（0–100）', '0');
  await click('仿真工况');
  await dialog.getByText('高级参数 · JSON').click();
  const cases = rails.map((net) => ({
    name: net,
    params: {
      mode: 'pi',
      net,
      source: net + '-s',
      loads: [{ pad: net + '-t', current_a: 0.1 }],
      max_drop_mv: 60,
    },
  }));
  await fill('工况数组', JSON.stringify(cases));
  await click('电源规划');
  await dialog.getByLabel('自动规划电源铜区').check();
  await dialog.getByRole('radio', { name: '综合探索' }).check();
  await dialog.getByLabel('V_A', { exact: true }).uncheck();
  await dialog.getByLabel('自动选择铜层').uncheck();
  assert(await dialog.getByLabel('In1.Cu', { exact: true }).isDisabled());
  assert(await dialog.getByLabel('In2.Cu', { exact: true }).isChecked());
  await dialog.getByLabel(/允许整层供电/).check();
  await click('自主探索');
  await dialog.getByRole('tabpanel', { name: '供电方案' }).waitFor();
  const task = await request('task.next');
  assert.equal(task.stage, 'satisfied');
  assert.equal(task.candidates.length, 0);
  assert.equal(task.policy.simulations.length, 2);
  assert.deepEqual(task.policy.power_distribution, {
    mode: 'auto',
    nets: ['V_B'],
    layers: ['In2.Cu'],
    allow_plane: true,
  });
  await page.evaluate(() =>
    localStorage.setItem(
      'pcbcraft.workbench.v1',
      JSON.stringify({ language: 'en', theme: 'dark' }),
    ),
  );
  await page.reload();
  await page.locator('.toolbar').getByRole('button', { name: 'AI design task' }).click();
  await dialog.getByRole('heading', { name: 'Power delivery' }).waitFor();
  assert.equal(await dialog.getByLabel('Supply net').inputValue(), 'V_B');
  await shot('pdn-en-dark');
  assert.deepEqual(await current(), original);
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 四层覆铜策略校验，缺铜阻止验收并保留原板', async (t) => {
  const { request, dialog, page, button, menu, click, fill, current, apply, shot, errors } =
    await launch(t, async (request) => {
      await request('document.new', { kind: 'pcb', name: 'Pour', layer_count: 4 });
      await request('board.outline', { w: 20_000_000, h: 14_000_000 });
      await request('object.add_many', {
        objects: [testPad('ref', 'GND', -3_000_000, 0), testPad('supply', '+3V3', 3_000_000, 0)],
      });
      await request('board.pour', { net: 'GND', layer: 'F.Cu', remove_islands: true });
    });
  const original = await current();
  await menu('AI 设计任务');
  await click('覆铜约束');
  const enabled = dialog.getByLabel('强制覆铜验收');
  assert(!(await enabled.isChecked()));
  await enabled.check();
  const targets = dialog.getByRole('table', { name: '覆铜目标' });
  assert.equal(await targets.locator('tbody tr').count(), 4);
  assert.deepEqual(
    await targets.locator('input[type=number]').evaluateAll((fields) => fields.map((f) => f.value)),
    ['60', '85', '70', '60'],
  );
  await fill('In2.Cu 覆铜网络', 'unknown');
  assert(await button(dialog, '自主探索').isDisabled());
  await fill('In2.Cu 覆铜网络', '+3V3');
  await fill('In2.Cu 最低覆铜率', '0');
  assert(await button(dialog, '创建设计任务').isDisabled());
  await fill('In2.Cu 最低覆铜率', '67.5');
  await dialog.getByLabel('要求参考平面连续').check();
  await shot('task-pours-setup');
  await dialog.getByText('高级参数 · JSON').click();
  const json = await dialog.getByLabel('覆铜策略 JSON').inputValue();
  const policy = JSON.parse(json);
  assert.deepEqual(policy.layers['In2.Cu'], { net: '+3V3', min_coverage: 0.675 });
  assert.equal(policy.require_ground_stitching, true);
  assert.equal(policy.require_reference_continuity, true);
  for (const invalid of [
    '{',
    '{"layers":{}}',
    '{"layers":{"In4.Cu":{"net":"GND","min_coverage":0.5}}}',
    JSON.stringify({ ...policy, refill_after_routing: false }),
    JSON.stringify({ ...policy, max_floating_islands: 1.5 }),
  ]) {
    await fill('覆铜策略 JSON', invalid);
    assert(await button(dialog, '创建设计任务').isDisabled());
    assert(await button(dialog, '自主探索').isDisabled());
  }
  await enabled.uncheck();
  assert(await button(dialog, '创建设计任务').isEnabled());
  await enabled.check();
  await dialog.getByText('高级参数 · JSON').click();
  await fill('覆铜策略 JSON', JSON.stringify({ copper_pour: policy }));
  await click('目标与预算');
  await dialog.getByText('强制验收 · 4 / 4 铜层').waitFor();
  await click('自主探索');
  await dialog.getByText('请先修复覆铜').waitFor();
  const task = await request('task.next');
  assert.deepEqual(task.policy.copper_pour, policy);
  assert.equal(task.search.attempted, 0);
  assert.equal(task.search.stop_reason, 'repair_pours');
  const result = dialog.getByRole('table', { name: '逐层覆铜对比' });
  assert.equal(await result.locator('tbody tr').count(), 4);
  assert.match(await result.getByRole('row', { name: /In2.Cu/ }).innerText(), /67.5%.*缺失/);
  assert.match(await result.getByRole('row', { name: /F.Cu/ }).innerText(), /1 \/ 1/);
  await dialog.getByText('In1.Cu · GND 缺少覆铜区', { exact: true }).waitFor();
  assert.equal(await button(dialog, '继续探索').count(), 0);
  assert.equal(await dialog.getByRole('button', { name: /^采纳/ }).count(), 0);
  await shot('task-pours-blocked');
  await click('查看探索记录');
  await dialog.getByRole('tabpanel', { name: '探索记录' }).waitFor();
  await taskView(dialog, '覆铜验收');
  await page.evaluate(() =>
    localStorage.setItem(
      'pcbcraft.workbench.v1',
      JSON.stringify({ language: 'en', theme: 'dark' }),
    ),
  );
  await page.reload();
  await page.locator('.toolbar').getByRole('button', { name: 'AI design task' }).click();
  await dialog.getByText('Adoption blocked').waitFor();
  await dialog.getByText('In2.Cu · +3V3 · Missing pour zone', { exact: true }).waitFor();
  await shot('task-pours-dark');
  assert.deepEqual(await apply('End task and keep board'), original);
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 重布后逐层比较原板及候选实测覆铜率', async (t) => {
  const { request, page, dialog, menu, click, fill, current, apply, shot, errors } = await launch(
    t,
    async (request) => {
      await designTaskFixture(request);
      await request('object.add_many', {
        objects: [
          testPad('ref', 'GND', -5_000_000, 4_000_000),
          {
            id: 'stitch',
            type: 'via',
            x: 5_000_000,
            y: 4_000_000,
            diameter: 600_000,
            drill: 300_000,
            layer: 'F.Cu',
            end_layer: 'B.Cu',
            net: 'GND',
          },
        ],
      });
      for (const layer of ['F.Cu', 'B.Cu'])
        await request('board.pour', { net: 'GND', layer, remove_islands: true });
    },
  );
  const original = await current();
  await menu('AI 设计任务');
  await click('覆铜约束');
  await dialog.getByLabel('强制覆铜验收').check();
  await fill('F.Cu 最低覆铜率', '91.9');
  await click('创建设计任务');
  await dialog.getByRole('heading', { name: '覆铜验收' }).waitFor();
  const task = await request('task.next');
  assert.equal(task.baseline.copper_pour.passed, true, JSON.stringify(task.baseline.copper_pour));
  assert.equal(task.baseline.copper_pour.stitching_vias, 1);
  const result = await request('task.trial', {
    task_id: task.task_id,
    name: '直连',
    remove_ids: ['a', 'b', 'c'],
    add: [testTrack('short', -3_000_000, 3_000_000)],
  });
  const trial = result.candidates[0].evaluation.copper_pour;
  assert.equal(trial.passed, true);
  assert.notEqual(trial.layers[0].coverage, task.baseline.copper_pour.layers[0].coverage);
  await page.evaluate((id) => window.testDesignTaskChanged(id), original.id);
  const comparison = dialog.getByRole('table', { name: '逐层覆铜对比' });
  await comparison.getByRole('columnheader', { name: 'C1' }).waitFor();
  const row = comparison.getByRole('row', { name: /F.Cu/ });
  const coverage = (report) => Number((report.layers[0].coverage * 100).toFixed(2)) + '%';
  assert.deepEqual((await row.locator('td').allTextContents()).slice(0, 3), [
    '91.9%',
    coverage(task.baseline.copper_pour),
    coverage(trial),
  ]);
  await shot('task-pours-compare');
  await taskView(dialog, '验收结果');
  await dialog.getByRole('button', { name: /覆铜通过/ }).click();
  await comparison.waitFor();
  const detour = await request('task.trial', {
    task_id: task.task_id,
    name: '绕线',
    remove_ids: ['a', 'b', 'c'],
    add: [
      { ...testTrack('left', -3_000_000, -3_000_000), y2: -4_000_000 },
      { ...testTrack('bottom', -3_000_000, 3_000_000), y: -4_000_000, y2: -4_000_000 },
      { ...testTrack('right', 3_000_000, 3_000_000), y: -4_000_000 },
    ],
  });
  const rejected = detour.candidates[1];
  assert.equal(rejected.evaluation.copper_pour.passed, false);
  assert.equal(rejected.comparison.eligible, false);
  await page.evaluate((id) => window.testDesignTaskChanged(id), original.id);
  await comparison.getByRole('columnheader', { name: 'C2' }).waitFor();
  await dialog.getByText('F.Cu · GND 覆铜率低于目标', { exact: true }).waitFor();
  await dialog.getByText('阻止采纳').waitFor();
  assert.deepEqual((await row.locator('td').allTextContents()).slice(1, 3), [
    coverage(task.baseline.copper_pour),
    coverage(rejected.evaluation.copper_pour),
  ]);
  await shot('task-pours-rejected');
  await click('原板');
  assert.equal(await comparison.getByRole('columnheader', { name: 'C2' }).count(), 0);
  await taskView(dialog, '方案对比');
  await dialog.getByRole('columnheader', { name: '覆铜', exact: true }).waitFor();
  assert.deepEqual(await apply('结束任务，保留原板'), original);
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 64 层覆铜范围选择和关闭兼容', async (t) => {
  const { request, dialog, menu, click, fill, apply, current, errors } = await launch(
    t,
    async (request) => {
      await request('document.new', { kind: 'pcb', name: 'Stack', layer_count: 64 });
      await request('board.outline', { w: 20_000_000, h: 14_000_000 });
      await request('object.add_many', { objects: [testPad('ref', 'GND', 0, 0)] });
    },
  );
  const original = await current();
  await menu('AI 设计任务');
  await click('覆铜约束');
  const enabled = dialog.getByLabel('强制覆铜验收');
  await enabled.check();
  const table = dialog.getByRole('table', { name: '覆铜目标' });
  assert.equal(await table.locator('tbody tr').count(), 64);
  await table.getByRole('checkbox', { name: 'In62.Cu' }).check();
  await fill('In62.Cu 最低覆铜率', '88');
  await table.getByRole('checkbox', { name: 'F.Cu' }).uncheck();
  await dialog.getByText('高级参数 · JSON').click();
  const policy = JSON.parse(await dialog.getByLabel('覆铜策略 JSON').inputValue());
  assert.deepEqual(policy.layers, {
    'In62.Cu': { net: 'GND', min_coverage: 0.88 },
    'B.Cu': { net: 'GND', min_coverage: 0.6 },
  });
  await fill('覆铜策略 JSON', '{');
  await enabled.uncheck();
  await click('创建设计任务');
  await dialog.getByText('等待候选方案').waitFor();
  assert.equal((await request('task.next')).policy.copper_pour, undefined);
  assert.equal(await dialog.getByRole('heading', { name: '覆铜验收' }).count(), 0);
  assert.deepEqual(await apply('结束任务，保留原板'), original);
  assert.deepEqual(errors, []);
});

async function siTaskFixture(request) {
  await designTaskFixture(request);
  await request('object.add_many', {
    objects: [{ ...testPad('ground', 'GND', 0, -3_000_000), layer: 'B.Cu' }],
  });
  await request('board.pour', { net: 'GND', layer: 'B.Cu', remove_islands: true });
}

function withDriver({ rise_ns, source_ohm, step_v, ...params }) {
  return {
    ...params,
    driver_model: {
      kind: 'thevenin',
      device: 'Synthetic buffer',
      from_pad: params.from_pad,
      source_kind: 'measurement',
      source_ref: 'Synthetic UI test fixture',
      conditions: '3.3 V, 25 °C, push pull',
      rise_ns,
      points: [
        { current_ma: 0, voltage_v: step_v },
        { current_ma: 50, voltage_v: step_v - source_ohm * 0.05 },
      ],
    },
  };
}

test('AI 设计任务 · 四种工况与目标校验，原板达标时不试算', async (t) => {
  const { request, dialog, button, menu, click, fill, current, apply, shot, errors } = await launch(
    t,
    siTaskFixture,
  );
  const original = await current();
  await menu('AI 设计任务');
  assert(await dialog.getByRole('radio', { name: '达标即停' }).isChecked());
  await shot('design-task-setup');
  const score = '外观目标（0–100）';
  assert.equal(await dialog.getByLabel(score).inputValue(), '80');
  for (const n of ['-1', '50.5', '101', '']) {
    await fill(score, n);
    assert(await button(dialog, '自主探索').isDisabled());
  }
  await fill(score, '60');
  await click('仿真工况');
  await dialog.getByText('高级参数 · JSON').click();
  await fill('工况数组', '[');
  await dialog.getByText('工况 JSON 格式有误。').waitFor();
  assert(await button(dialog, '创建设计任务').isDisabled());
  const cases = Array.from({ length: 65 }, (_, i) => ({
    name: 'SI ' + (i + 1),
    params: { mode: 'si' },
  }));
  for (const count of [25, 64, 65]) {
    await fill('工况数组', JSON.stringify(cases.slice(0, count)));
    await dialog.getByText(count + ' / 64 工况', { exact: true }).waitFor();
    assert.equal(await button(dialog, '＋ 信号完整性').isDisabled(), count >= 64);
    assert.equal(await button(dialog, '创建设计任务').isDisabled(), count > 64);
  }
  await dialog.getByText('最多支持 64 个工况。').waitFor();
  for (const require_overshoot of [true, 'true']) {
    await fill(
      '工况数组',
      JSON.stringify([{ name: 'SI', params: { mode: 'si', require_overshoot } }]),
    );
    assert.match(
      await dialog.locator('.dt-criteria [role=alert]').innerText(),
      /require_overshoot/,
    );
    assert(await button(dialog, '创建设计任务').isDisabled());
  }
  await fill('工况数组', '[]');
  await click('＋ 信号完整性');
  await fill('过冲 % · 目标', '12');
  assert(await button(dialog, '自主探索').isDisabled());
  await fill('过冲 % · 目标', '5');
  await shot('task-criteria');
  const [si] = JSON.parse(await dialog.getByLabel('工况数组').inputValue());
  await fill('工况数组', JSON.stringify([{ ...si, params: withDriver(si.params) }]));
  for (const name of ['直流电源', '磁近场', '稳态温度']) await click('＋ ' + name);
  await fill('功耗 W', '0.01');
  await dialog.getByRole('tab', { name: /PI 1/ }).click();
  await fill('压降 mV · 目标', '10');
  await fill('压降 mV · 硬限值', '15');
  await click('自主探索');
  await dialog.getByText('原板已达标，无需修改').waitFor();
  const task = await request('task.next');
  assert.equal(task.stage, 'satisfied');
  assert.equal(task.search.attempted, 0);
  assert.equal(task.policy.auto_si, false);
  assert.equal(task.policy.copper_pour, undefined);
  assert.equal(task.baseline.copper_pour, undefined);
  assert.equal(task.policy.aesthetic_target, 60);
  assert.equal(task.policy.simulations[0].targets.overshoot_pct, 5);
  assert.equal(task.baseline.simulation.cases[0].verdict.level, 'PASS');
  assert.equal(task.policy.simulations[1].params.max_drop_mv, 15);
  const comparison = dialog.getByRole('table', { name: '仿真工况对比' });
  assert.equal(await comparison.locator('tbody tr').count(), 4);
  const row = comparison.getByRole('row', { name: /压降/ });
  assert.deepEqual((await row.locator('td').allTextContents()).slice(-3, -1), ['10', '15']);
  assert.equal(await button(dialog, '继续探索').count(), 0);
  assert.equal(await dialog.getByRole('button', { name: /^采纳/ }).count(), 0);
  await shot('task-satisfied');
  assert.deepEqual(await apply('结束任务，保留原板'), original);
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · SI 保留读数，区分提示、建议优化、硬约束和接收端违规', async (t) => {
  const { request, page, dialog, button, menu, click, fill, current, apply, shot, errors } =
    await launch(t, siTaskFixture);
  const original = await current();
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ colorScheme: 'dark' });
  const params = {
    mode: 'si',
    signal_net: 'IO',
    from_pad: 'start',
    to_pad: 'end',
    rise_ns: 0.1,
    source_ohm: 10,
    step_v: 3.3,
    load_ohm: 1000,
    load_pf: 3,
    max_overshoot_pct: 0,
  };
  const run = async (cases) => {
    await menu('AI 设计任务');
    await fill('外观目标（0–100）', '60');
    await click('仿真工况');
    await dialog.getByText('高级参数 · JSON').click();
    await fill('工况数组', JSON.stringify(cases));
    assert.match(await dialog.locator('.dt-si-help').innerText(), /receiver_model/);
    assert.match(await dialog.locator('.dt-si-help').innerText(), /require_overshoot/);
    await click('创建设计任务');
    await dialog.getByRole('table', { name: '仿真工况对比' }).waitFor();
    return request('task.next');
  };
  const task = await run([
    { name: 'Fast', params },
    { name: 'Slow', params: { ...params, rise_ns: 1, max_overshoot_pct: 100 } },
  ]);
  assert.equal(task.stage, 'warning');
  assert.equal(task.baseline.simulation.status, 'failed');
  assert.equal(task.baseline.simulation.decision, 'warning');
  assert.equal(task.baseline.acceptance.physical, true);
  assert.equal(await dialog.locator('.dt-status').innerText(), '保留原板，警告待复核');
  assert.equal(await dialog.locator('.dt-e-stats [data-result=warning]').innerText(), '0 / 2');
  assert.equal(task.baseline.simulation.cases[0].action, 'review');
  assert.match(await dialog.locator('.dt-readings').innerText(), /仅提示 · 超限/);
  assert.equal(await button(dialog, '继续探索').count(), 0);
  await shot('task-si-warning');
  await click('端点与模型参数');
  const evidence = dialog.locator('.dt-e-params details').first();
  await evidence.locator('summary').click();
  assert.match(await evidence.innerText(), /驱动参数为估算/);
  assert.match(await evidence.innerText(), /10 Ω/);
  assert.deepEqual(await apply('结束任务，保留原板'), original);
  const known = withDriver(params);
  const optimize = await run([{ name: 'Known', params: known }]);
  assert.equal(optimize.baseline.simulation.cases[0].verdict.level, 'WARNING');
  assert.equal(optimize.baseline.simulation.cases[0].action, 'optimize');
  assert.equal(optimize.baseline.simulation.status, 'failed');
  assert.equal(optimize.baseline.simulation.decision, 'warning');
  assert.equal(await dialog.locator('.dt-status').innerText(), '建议优化，复核信号');
  assert.match(await dialog.locator('.dt-readings').innerText(), /建议优化 · 超限/);
  await shot('task-si-optimize');
  assert.deepEqual(await apply('结束任务，保留原板'), original);
  const strict = await run([
    {
      name: 'Margin',
      params: { ...known, max_overshoot_pct: 100 },
      targets: { overshoot_pct: 50 },
    },
  ]);
  assert.equal(strict.baseline.simulation.cases[0].verdict.level, 'PASS');
  assert.equal(strict.baseline.simulation.cases[0].action, 'block');
  assert.match(
    await dialog.locator('.dt-decision').first().innerText(),
    /未达到目标 · 阻断验收.*> 50 %/,
  );
  assert.deepEqual(await apply('结束任务，保留原板'), original);
  const failed = await run([{ name: 'Hard', params: { ...known, require_overshoot: true } }]);
  assert.equal(failed.baseline.simulation.cases[0].verdict.level, 'ERROR');
  assert.equal(failed.baseline.acceptance.status, 'failed');
  assert.match(
    await dialog.locator('.dt-readings [data-result=failed]').last().innerText(),
    /阻断验收 · 超限/,
  );
  assert.deepEqual(await apply('结束任务，保留原板'), original);
  const incomplete = await run([
    { name: 'Missing', params: { ...params, require_overshoot: true } },
  ]);
  assert.equal(incomplete.baseline.simulation.cases[0].verdict.level, 'UNKNOWN');
  assert.match(await dialog.locator('.dt-decision').first().innerText(), /SI 无法判定 · 阻断验收/);
  assert.deepEqual(await apply('结束任务，保留原板'), original);
  const receiver = {
    to_pad: 'end',
    device: 'Synthetic receiver',
    source_ref: 'Synthetic UI test fixture',
    conditions: '3.3 V, 25 °C',
    vil_v: 0.8,
    vih_v: 2,
  };
  const checks = await run([
    { name: 'Estimate', params: { ...params, max_overshoot_pct: 10 } },
    {
      name: 'Edges',
      params: { ...known, max_overshoot_pct: 10, receiver_model: { ...receiver, role: 'clock' } },
    },
    {
      name: 'Early',
      params: {
        ...known,
        max_overshoot_pct: 100,
        receiver_model: { ...receiver, role: 'data', sample_ns: 0, setup_ns: 0, hold_ns: 0 },
      },
    },
  ]);
  const early = checks.baseline.simulation.cases[2];
  assert.equal(early.verdict.receiver.status, 'ERROR');
  assert.equal(early.verdict.nominal_passed, true);
  assert.equal(early.action, 'block');
  assert.match(
    await dialog.locator('.dt-decision').first().innerText(),
    /Early · SI 错误 · 阻断验收/,
  );
  assert.match(await dialog.locator('.dt-readings').innerText(), /接收上升沿/);
  assert.match(await dialog.locator('.dt-readings').innerText(), /窗口最低电压/);
  const earlyRows = dialog.locator('.dt-readings tbody[aria-label="Early"] tr');
  assert.match(await earlyRows.first().innerText(), /限值内/);
  assert.match(await earlyRows.last().innerText(), /未通过 · 阻断验收/);
  assert.match(await dialog.locator('.dt-si-evidence').innerText(), /Synthetic receiver/);
  await shot('task-si-receiver');
  await page.evaluate(() =>
    localStorage.setItem(
      'pcbcraft.workbench.v1',
      JSON.stringify({ language: 'en', theme: 'dark' }),
    ),
  );
  await page.reload();
  await page.locator('.toolbar').getByRole('button', { name: 'AI design task' }).click();
  await dialog.getByRole('table', { name: 'Simulation comparison' }).waitFor();
  assert.match(await dialog.locator('.dt-si-evidence').innerText(), /A definite low/);
  assert.match(await dialog.locator('.dt-readings').innerText(), /Review only.*Over limit/);
  assert.match(await dialog.locator('.dt-readings').innerText(), /Optimize.*Over limit/);
  assert.match(await dialog.locator('.dt-readings').innerText(), /Block/);
  await shot('task-si-receiver-en');
  assert.deepEqual(await apply('End task and keep board'), original);
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 替代参考面不覆盖标称读数', async (t) => {
  const { request, dialog, menu, click, fill, apply, errors } = await launch(t, async (request) => {
    await request('document.new', { kind: 'pcb', name: 'Reference', layer_count: 4 });
    await request('board.outline', { w: 20e6, h: 12e6 });
    await request('object.add_many', {
      objects: [
        testPad('s', 'IO', -6e6, 0),
        testPad('t', 'IO', 6e6, 0),
        testTrack('wire', -6e6, 6e6),
      ].map((o) => ({ ...o, layer: 'F.Cu' })),
    });
    await request('board.pour', { net: 'GND', layer: 'In2.Cu', remove_islands: false });
    await request('board.pour', { net: 'VCC', layer: 'In1.Cu', remove_islands: false });
  });
  const params = withDriver({
    mode: 'si',
    signal_net: 'IO',
    from_pad: 's',
    to_pad: 't',
    rise_ns: 0.1,
    source_ohm: 10,
    step_v: 3.3,
    load_ohm: 1000,
    load_pf: 3,
    max_overshoot_pct: 65,
  });
  await menu('AI 设计任务');
  await fill('外观目标（0–100）', '0');
  await click('仿真工况');
  await dialog.getByText('高级参数 · JSON').click();
  await fill('工况数组', JSON.stringify([{ name: 'Plane', params }]));
  await click('创建设计任务');
  await click('端点与模型参数');
  const row = (await request('task.next')).baseline.simulation.cases[0];
  assert.equal(row.driver.qualified, true);
  assert.equal(row.reference_analysis.status, 'sensitive');
  assert.equal(row.reference_analysis.alternative.passed, true);
  assert.equal(row.decision, 'warning');
  assert.match(await dialog.locator('.dt-readings').innerText(), /仅提示 · 超限/);
  const evidence = dialog.locator('.dt-e-params details').first();
  await evidence.locator('summary').click();
  assert.match(await evidence.innerText(), /参考面敏感/);
  assert.match(await evidence.innerText(), /另一参考面.*限值内/);
  assert.match(await evidence.innerText(), /VCC.*In1.Cu/);
  await apply('结束任务，保留原板');
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 候选达标仍需确认，余量不足与严格优化分开显示', async (t) => {
  const { request, dialog, button, menu, click, fill, current, apply, shot, errors } = await launch(
    t,
    designTaskFixture,
  );
  const original = await current();
  await menu('AI 设计任务');
  await click('仿真工况');
  await click('＋ 直流电源');
  await click('自主探索');
  await dialog.getByRole('button', { name: /^采纳 · / }).waitFor();
  const task = await request('task.next');
  assert.equal(task.search.stop_reason, 'satisfied');
  assert.equal(task.stage, 'ready');
  assert.equal(task.baseline.acceptance.status, 'improve');
  assert.equal(await button(dialog, '继续探索').count(), 0);
  const rec = task.candidates.find((c) => c.id === task.recommended_id);
  assert.equal(rec.evaluation.acceptance.satisfied, true);
  const evidence = dialog.locator('.dt-assessment');
  const values = evidence.getByRole('table', { name: '仿真工况对比' }).locator('tbody td span');
  assert.deepEqual(
    await values.evaluateAll((items) => items.map((s) => Number(s.title))),
    [task.baseline, rec.evaluation].map((e) => e.simulation.cases[0].metrics[0].value),
  );
  await taskView(dialog, '外观');
  const scores = evidence.getByRole('table', { name: '外观分项对比' });
  assert.match(await scores.getByRole('row', { name: /走线规整/ }).innerText(), /100.00/);
  assert.match(await dialog.locator('.dt-list').innerText(), /外观待优化/);
  await dialog.locator('.dt-list button').first().click();
  assert(await dialog.getByRole('button', { name: /^采纳 · / }).isDisabled());
  assert(await dialog.getByRole('tab', { name: '外观', selected: true }).isVisible());
  await dialog.locator('.dt-list button').nth(task.candidates.indexOf(rec) + 1).click();
  assert(await dialog.getByRole('button', { name: /^采纳 · / }).isEnabled());
  await taskView(dialog, '验收结果');
  await shot('task-candidate-screening');
  assert.deepEqual(await apply('结束任务，保留原板'), original);

  await menu('AI 设计任务');
  await dialog.getByRole('radio', { name: '继续优化' }).check();
  await click('仿真工况');
  await dialog.getByText('高级参数 · JSON').click();
  const pi = task.policy.simulations[0];
  await fill(
    '工况数组',
    JSON.stringify([
      { ...pi, targets: { drop_mv: 0 } },
      { name: '过载', params: { ...pi.params, max_drop_mv: 0 } },
      { name: '无效端点', params: { ...pi.params, source: 'missing-pin' } },
    ]),
  );
  await click('创建设计任务');
  const comparison = dialog.getByRole('table', { name: '仿真工况对比' });
  await comparison.waitFor();
  assert.equal((await request('task.next')).policy.goal, 'optimize');
  assert.match(await comparison.getByRole('row', { name: /PI 1/ }).innerText(), /余量不足/);
  assert.match(await comparison.getByRole('row', { name: /过载/ }).innerText(), /超限/);
  assert.match(await comparison.getByRole('row', { name: /无效端点/ }).innerText(), /无法判定/);
  await shot('task-simulation-errors');
  assert.deepEqual(await apply('结束任务，保留原板'), original);
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 紧凑审阅保留选择，收到过期通知后不可采纳旧结果', async (t) => {
  const { dialog, page, request, click, current, apply, shot, errors } = await launch(
    t,
    designTaskFixture,
  );
  const original = await current();
  const toolbar = page.locator('.toolbar');
  await toolbar.getByRole('button', { name: 'AI 设计任务' }).waitFor();
  for (const width of [940, 1440]) {
    await page.setViewportSize({ width, height: 900 });
    assert(await toolbar.evaluate((el) => el.scrollWidth === el.clientWidth));
    const drc = await toolbar.getByRole('button', { name: '规则检查' }).boundingBox();
    const inspector = await toolbar.locator('.toggle-inspector').boundingBox();
    assert(drc.x + drc.width <= inspector.x, 'The inspector must not cover the DRC button');
  }
  await toolbar.getByRole('button', { name: 'AI 设计任务' }).click();
  await click('仿真工况');
  await click('＋ 直流电源');
  await click('目标与预算');
  await click('仿真工况');
  assert(await dialog.getByRole('tab', { name: /PI 1/ }).isVisible());
  await click('自主探索');
  const adopt = dialog.getByRole('button', { name: /^采纳 · / });
  await adopt.waitFor();
  await click('紧凑视图');
  const rect = await dialog.boundingBox();
  assert.equal(rect.width, 908);
  assert.equal(rect.height, 598);
  const active = dialog.locator('.dt-list [aria-pressed=true]');
  const selected = await active.innerText();
  await taskView(dialog, '方案对比');
  const matrix = dialog.locator('.dt-matrix');
  assert(await matrix.evaluate((el) => el.scrollWidth === el.clientWidth));
  await dialog.getByLabel('对比指标').selectOption('full');
  assert.match(await matrix.innerText(), /绕行/);
  await taskView(dialog, '验收结果');
  await page.setViewportSize({ width: 940, height: 630 });
  assert.equal(await active.innerText(), selected);
  assert(await dialog.getByRole('tabpanel').evaluate((el) => el.scrollHeight === el.clientHeight));
  assert(await adopt.isEnabled());
  await shot('design-task-compact');
  // The CLI prevents concurrent edits. Exercise the desktop stale notification
  // separately, retaining even the old fingerprint to check the UI guard.
  await assert.rejects(request('document.rules', { rules: { clearance: 200_000 } }), /task\.trial/);
  await page.evaluate(() => {
    const ipc = window.__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    ipc.invoke = async (cmd, args) => {
      const result = await invoke(cmd, args);
      return cmd === 'design_request' && args.method === 'task.next'
        ? { ...result, stage: 'stale' }
        : result;
    };
  });
  await click('刷新');
  await dialog.getByText('板图已变动，原评审已失效').waitFor();
  await dialog.getByRole('alert').filter({ hasText: '当前结果仅供查看' }).waitFor();
  assert.equal(await adopt.count(), 0);
  assert.equal(await dialog.getByRole('button', { name: '继续探索' }).count(), 0);
  await taskView(dialog, '走线与布局');
  assert.equal(await dialog.getByRole('img', { name: '提案图元' }).count(), 0);
  assert.deepEqual(await apply('结束任务，保留当前板图'), original);
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 自动差分仿真不替代显式工况验收', async (t) => {
  const objects = ['DATA_P', 'DATA_N'].flatMap((net, i) => {
    const y = i * 400_000;
    return [
      { ...testPad(net + '1', net, -3_000_000, y), w: 200_000, h: 200_000 },
      { ...testPad(net + '2', net, 3_000_000, y), w: 200_000, h: 200_000 },
      { ...testTrack(net, -3_000_000, 3_000_000), net, y, y2: y },
    ];
  });
  const { request, dialog, menu, click, current, apply, shot, errors } = await launch(
    t,
    async (call) => {
      await widthFixture(objects)(call);
      await call('document.rules', {
        rules: {
          differential_pairs: [
            { name: 'Data', positive: 'DATA_P', negative: 'DATA_N', max_gap: 250_000 },
          ],
        },
      });
    },
  );
  const original = await current();
  await menu('AI 设计任务');
  await click('创建设计任务');
  await dialog
    .locator('.dt-assessment')
    .getByText(/自动差分预检 · 仅供参考/)
    .waitFor();
  const task = await request('task.next');
  assert.equal(task.policy.auto_si, true);
  assert.equal(task.baseline.simulation.inferred, true);
  assert.equal(task.baseline.simulation.status, 'satisfied');
  assert.equal(task.baseline.acceptance.status, 'unverified');
  assert.match(await dialog.locator('.dt-decision').innerText(), /未验证/);
  assert.match(await dialog.getByRole('table', { name: '仿真工况对比' }).innerText(), /偏斜 .ps./);
  await taskView(dialog, '差分与回流');
  const pairs = dialog.locator('.dt-pairs');
  await pairs.locator('summary').click();
  assert.match(await pairs.locator('summary').innerText(), /含未测项.*参考铜缺口/);
  assert.match(await pairs.locator('p').first().innerText(), /回流警告 —/);
  await shot('task-inferred');
  assert.deepEqual(await apply('结束任务，保留原板'), original);
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 自主探索、暂停、继续、自动评审与授权范围', async (t) => {
  const { request, page, dialog, button, menu, click, fill, current, apply, shot, errors } = await launch(
    t,
    designTaskFixture,
  );
  const original = await current();
  // Hold the first real answer long enough for the operator to pause. No
  // artificial plans, evaluation or review results enter the test session.
  await page.evaluate(() => {
    const ipc = window.__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    window.testAutoCalls = [];
    ipc.invoke = async (cmd, args) => {
      if (cmd !== 'design_request' || args.method !== 'task.auto') return invoke(cmd, args);
      window.testAutoCalls.push(args.params);
      const result = await invoke(cmd, args);
      if (window.testAutoCalls.length === 1)
        await new Promise((resolve) => {
          window.releaseTrial = resolve;
        });
      return result;
    };
  });
  await menu('AI 设计任务');
  await fill('本批试算上限', '13');
  assert(await button(dialog, '自主探索').isDisabled());
  await fill('本批试算上限', '4');
  await click('自主探索');
  await page.waitForFunction(() => typeof window.releaseTrial === 'function');
  await click('暂停探索');
  await page.evaluate(() => window.releaseTrial());
  await dialog.getByText(/已暂停探索/).waitFor();
  const paused = await request('task.next');
  assert.deepEqual(paused.policy.movable, ['TP1']);
  const calls = await page.evaluate(() => window.testAutoCalls);
  assert.equal(calls.length, 1);
  assert(!Object.hasOwn(calls[0].policy, 'movable'));
  assert.equal(calls[0].steps, 1);
  assert.equal(calls[0].expected_revision, original.revision);
  assert.deepEqual(await current(), original);
  await click('继续探索');
  await dialog.getByRole('button', { name: /^采纳 · / }).waitFor();
  const ready = await request('task.next');
  assert.equal(ready.task_id, paused.task_id);
  assert.equal(ready.stage, 'ready');
  assert(ready.candidates.some((c) => c.kind === 'layout'));
  assert(ready.candidates.some((c) => c.kind === 'routing'));
  assert.deepEqual(await current(), original);
  const later = await page.evaluate(() => window.testAutoCalls.slice(1));
  assert(later.length > 0 && later.length <= 4);
  assert(later.every((call) => call.task_id === paused.task_id && !call.policy && call.steps === 1));
  await shot('design-task-auto');
  await apply('结束任务，保留原板');
  await menu('AI 设计任务');
  await click('可编辑范围');
  await dialog.getByLabel('自主探索时自动识别可移动器件').uncheck();
  await fill('本批试算上限', '1');
  await click('自主探索');
  await button(dialog, '结束任务，保留原板').waitFor();
  const fixed = await request('task.next');
  assert.deepEqual(fixed.policy.movable, []);
  assert(fixed.candidates.every((c) => c.kind === 'routing'));
  assert.deepEqual(await apply('结束任务，保留原板'), original);
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 功能区、重排与器件朝向随所选方案更新', async (t) => {
  // Three vertical series parts between two fixed, horizontally separated terminals.
  const objects = [];
  for (const [i, name] of ['J1', 'R1', 'R2', 'R3', 'J2'].entries()) {
    const fixed = name.startsWith('J');
    const x = (i - 2) * 4_000_000;
    const y = fixed ? 0 : (i % 2 ? 2 : -2) * 1_000_000;
    objects.push({
      id: name,
      name,
      type: 'footprint',
      layer: 'Top Layer',
      x,
      y,
      locked: fixed,
      w: 1_600_000,
      h: 800_000,
      rotation: 90,
    });
    const pad = (n, dy) => ({
      ...testPad(name + '-' + n, 'DATA' + n, x, y + dy),
      parent: name,
      mount: 'smd',
    });
    if (i > 0) objects.push(pad(i, fixed ? 0 : -800_000));
    if (i < 4) objects.push(pad(i + 1, fixed ? 0 : 800_000));
  }
  const { request, dialog, menu, click, fill, current, apply, shot, errors } = await launch(
    t,
    widthFixture(objects, 'Series'),
  );
  const original = await current();
  await menu('AI 设计任务');
  await fill('本批试算上限', '4');
  await click('自主探索');
  await dialog.getByRole('button', { name: '结束任务，保留原板' }).waitFor({ timeout: 30_000 });
  const task = await request('task.next');
  const region = task.search.regions.find((r) => r.members.length === 3);
  assert(region?.alternatives);
  await taskView(dialog, '探索记录');
  const report = dialog.locator('.dt-regions');
  await report.locator('summary').click();
  await report.getByText(region.members.join(', '), { exact: true }).first().waitFor();
  await report.getByText(region.nets.join(', '), { exact: true }).waitFor();
  const buttons = dialog.locator('.dt-list button:not(:first-child)');
  const route = task.candidates.findIndex((c) => c.kind === 'routing');
  assert(route >= 0);
  await buttons.nth(route).click();
  assert.equal(await report.locator('.dt-moved').count(), 0);
  const layout = task.candidates.findIndex(
    (c) => c.moved.length === 3 && c.changes.placements.some((p) => p.to_deg !== p.from_deg),
  );
  assert(layout >= 0);
  await buttons.nth(layout).click();
  const placement = task.candidates[layout].changes.placements.find((p) => p.to_deg !== p.from_deg);
  await report.locator('.dt-moved').filter({ hasText: region.members.join(', ') }).waitFor();
  await shot('design-task-regions');
  await taskView(dialog, '走线与布局');
  await dialog.getByText('朝向 ' + placement.from_deg + '° → ' + placement.to_deg + '°').first().waitFor();
  const plot = dialog.getByRole('img', { name: '提案图元' });
  await plot.waitFor();
  assert(
    (await plot.locator('title').allTextContents()).includes(
      placement.reference + ' · ' + placement.to_deg + '°',
    ),
  );
  const scope = dialog.getByLabel('预览范围');
  await scope.selectOption('parts');
  assert.equal(await plot.locator('line').count(), 0);
  assert.deepEqual((await plot.locator('text').allTextContents()).sort(), ['R1', 'R2', 'R3']);
  assert((await plot.locator('text').first().boundingBox()).height > 5);
  await shot('design-task-placement');
  await scope.selectOption({ label: placement.reference });
  assert.deepEqual(await plot.locator('text').allTextContents(), [placement.reference]);
  const before = dialog.getByRole('img', { name: '原始图元' });
  assert.equal(await before.getAttribute('viewBox'), await plot.getAttribute('viewBox'));
  assert.notEqual(
    await before.locator('g').getAttribute('transform'),
    await plot.locator('g').getAttribute('transform'),
  );
  await scope.selectOption('all');
  assert((await plot.locator('line').count()) > 0);
  assert.deepEqual(await apply('结束任务，保留原板'), original);
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 隔离试算、布局授权、对比、采纳与取消', async (t) => {
  const { request, page, dialog, button, menu, click, fill, current, apply, shot, errors } = await launch(
    t,
    designTaskFixture,
  );
  const original = await current();
  await menu('AI 设计任务');
  await fill('优化目标', '缩短 IO 走线');
  await click('可编辑范围');
  await fill('可重布信号网络（用逗号分隔）', 'IO');
  await dialog.getByLabel('TP1').check();
  await shot('design-task-create');
  await click('创建设计任务');
  await dialog.getByText('等待候选方案').waitFor();
  const task = await request('task.next');
  assert.deepEqual(task.policy.movable, ['TP1']);
  assert.deepEqual(task.policy.nets, ['IO']);
  const trial = { task_id: task.task_id, remove_ids: ['a', 'b', 'c'] };
  await request('task.trial', {
    ...trial,
    name: '直连',
    add: [testTrack('short', -3_000_000, 3_000_000)],
  });
  await page.evaluate((id) => window.testDesignTaskChanged(id), original.id);
  await dialog.getByText('尝试移动器件并重布').waitFor();
  assert.equal(await button(dialog, '评审候选方案').count(), 0);
  const result = await request('task.trial', {
    ...trial,
    name: '移动测试点',
    updates: [{ id: 'tap', changes: { x: 2_000_000 } }],
    add: [testTrack('direct', -3_000_000, 2_000_000)],
  });
  assert.equal(result.stage, 'review', JSON.stringify(result.candidates));
  await page.evaluate((id) => window.testDesignTaskChanged(id), original.id);
  await click('评审候选方案');
  const adopt = button(dialog, '采纳 · 移动测试点');
  await adopt.waitFor();
  await click('直连');
  assert(await adopt.isDisabled());
  await click('移动测试点');
  await taskView(dialog, '走线与布局');
  await dialog.getByText(/TP1.*3\.000.*→.*2\.000/).waitFor();
  await dialog.getByRole('img', { name: '提案图元' }).waitFor();
  assert.equal(await dialog.getByRole('img', { name: '原始图元' }).locator('line').count(), 3);
  assert.equal(await dialog.getByRole('img', { name: '提案图元' }).locator('line').count(), 1);
  await shot('design-task-review');
  assert.deepEqual(await current(), original);
  const adopted = await apply('采纳 · 移动测试点');
  assert.equal(adopted.revision, original.revision + 1);
  assert.equal(adopted.data.objects.find((o) => o.id === 'end').x, 2_000_000);
  assert.deepEqual(
    adopted.data.objects.filter((o) => o.type === 'track').map((o) => o.id),
    ['direct'],
  );
  assert.equal((await request('task.next')).active, false);
  await menu('AI 设计任务');
  await click('创建设计任务');
  assert.deepEqual(await apply('结束任务，保留原板'), adopted);
  assert.equal((await request('task.next')).active, false);
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 差分检查、退化方案与保留原板', async (t) => {
  const { request, page, dialog, menu, click, current, apply, closed, errors } = await launch(
    t,
    async (request) => {
      await widthFixture([
        testPad('start', 'IO', -3_000_000, 0),
        testPad('end', 'IO', 3_000_000, 0),
        testTrack('direct', -3_000_000, 3_000_000),
        { ...testTrack('plus', -2_000_000, 2_000_000), net: 'USB_DP', y: 3_000_000, y2: 3_000_000 },
        {
          ...testTrack('minus', -2_000_000, 2_000_000),
          net: 'USB_DM',
          y: 3_400_000,
          y2: 3_400_000,
        },
      ])(request);
      await request('document.rules', {
        rules: {
          differential_pairs: [
            {
              name: 'USB',
              positive: 'USB_DP',
              negative: 'USB_DM',
              min_gap: 150_000,
              max_gap: 250_000,
              reference_net: 'GND',
            },
          ],
        },
      });
    },
  );
  const original = await current();
  await menu('AI 设计任务');
  await click('创建设计任务');
  await taskView(dialog, '差分与回流');
  await dialog.getByText('差分对明细').click();
  await taskView(dialog, '差分与回流');
  const pairs = dialog.locator('.dt-pairs');
  await pairs.getByText('板上规则').waitFor();
  const returns = dialog.locator('.pair-details[data-view="returns"]');
  await returns.locator('summary').click();
  await returns.getByText('含未判定项', { exact: false }).first().waitFor();
  assert.equal(
    await returns
      .getByRole('row', { name: /USB_DP/ })
      .locator('td')
      .nth(3)
      .innerText(),
    '4.000',
  );
  const plus = pairs.getByRole('row', { name: /USB_DP/ });
  assert.deepEqual(await plus.locator('td').allTextContents(), [
    '4.000',
    '0.000',
    '4.000',
    '0.000',
    '2',
  ]);
  assert.match(await pairs.locator('summary').innerText(), /差分与回流警告 2.*DRC 错误 0/);
  const task = await request('task.next');
  for (const y of [1_000_000, 1_500_000]) {
    await request('task.trial', {
      task_id: task.task_id,
      name: '绕行 ' + y,
      remove_ids: ['direct'],
      add: [
        { ...testTrack('a', -3_000_000, -3_000_000 + y), y2: y },
        { ...testTrack('b', -3_000_000 + y, 3_000_000 - y), y, y2: y },
        { ...testTrack('c', 3_000_000 - y, 3_000_000), y },
      ],
    });
  }
  await click('刷新');
  await click('评审候选方案');
  await dialog.getByText('未找到更优方案').waitFor();
  assert.equal(await dialog.getByRole('button', { name: /^采纳/ }).count(), 0);
  assert.deepEqual(await current(), original);
  await page.keyboard.press('Escape');
  await closed();
  await assert.rejects(request('document.rules', { rules: { clearance: 135_000 } }), /task\.trial/);
  await menu('AI 设计任务');
  await dialog.getByText('未找到更优方案').waitFor();
  assert.deepEqual(await apply('结束任务，保留原板'), original);
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 逐网对比差分与回流警告，区分 DRC 错误', async (t) => {
  const { request, dialog, menu, apply, shot, errors } = await launch(t, async (request) => {
    await widthFixture([
      { ...testTrack('hi', -2_000_000, 2_000_000), net: 'DATA_P' },
      { ...testTrack('lo', -2_000_000, 2_000_000), net: 'DATA_N', y: 2_000_000, y2: 2_000_000 },
      { ...testTrack('branch', 0, 0), net: 'DATA_P', y2: -1_000_000 },
    ])(request);
    await request('board.pour', {
      net: 'GND',
      layer: 'B.Cu',
      points: [
        [-4_000_000, -3_000_000],
        [4_000_000, -3_000_000],
        [4_000_000, 1_000_000],
        [-4_000_000, 1_000_000],
      ],
    });
  });
  const original = await request('document.get');
  const task = await request('task.create', {
    expected_revision: original.revision,
    objective: '检查回流',
    policy: {
      differential_pairs: [
        {
          name: 'Data',
          positive: 'DATA_P',
          negative: 'DATA_N',
          max_gap: 250_000,
          reference_net: 'GND',
        },
      ],
    },
  });
  for (const [name, y] of [
    ['平行', 400_000],
    ['短路', 0],
  ]) {
    await request('task.trial', {
      task_id: task.task_id,
      name,
      updates: [{ id: 'lo', changes: { y, y2: y } }],
    });
  }
  await request('task.trial', { task_id: task.task_id, name: '缺少负线', remove_ids: ['lo'] });
  await menu('AI 设计任务');
  await taskView(dialog, '方案对比');
  const counts = dialog.locator('.dt-matrix tbody tr td:nth-child(3)');
  assert.deepEqual(await counts.allTextContents(), ['3', '1', '1', '1']);
  await taskView(dialog, '差分与回流');
  const pairs = dialog.locator('.dt-pairs');
  const summary = pairs.locator('summary');
  await summary.click();
  assert.match(await summary.innerText(), /原板 → C3.*检查不完整/);
  assert.equal(await pairs.locator('.dt-down').count(), 0);
  assert.match(await pairs.getByRole('row', { name: /DATA_N/ }).innerText(), /4.000 → —/);
  await dialog.locator('.dt-list button').nth(2).click();
  assert.match(await summary.innerText(), /原板 → C2.*DRC 错误 0 → [1-9]/);
  await dialog.locator('.dt-list button').nth(1).click();
  assert.match(await summary.innerText(), /原板 → C1.*差分与回流警告 3 → 1.*DRC 错误 0 → 0/);
  await pairs.getByText(/任务附加.*复杂拓扑/).waitFor();
  await pairs.getByText(/需按端点复核时延/).waitFor();
  await pairs.getByText(/未耦合警告 2 → 1.*回流警告 1 → 0/).waitFor();
  assert.deepEqual(
    await pairs
      .getByRole('row', { name: /DATA_N/ })
      .locator('td')
      .allTextContents(),
    ['4.000 → 4.000', '4.000 → 0.000', '4.000 → 0.000'],
  );
  const plus = pairs.getByRole('row', { name: /DATA_P/ });
  assert.deepEqual(await plus.locator('td').allTextContents(), [
    '5.000 → 5.000',
    '5.000 → 1.000',
    '0.000 → 0.000',
    '1.000 → 1.000',
    '3 → 1',
  ]);
  await pairs.scrollIntoViewIfNeeded();
  await shot('design-task-pairs');
  await taskView(dialog, '走线与布局');
  const scope = dialog.getByLabel('预览范围');
  await scope.selectOption('pair:Data');
  await dialog.getByRole('combobox', { name: '高亮' }).selectOption('all');
  const left = dialog.getByRole('img', { name: '原板差分对' });
  const right = dialog.getByRole('img', { name: '候选差分对' });
  await left.waitFor();
  // Only DATA_N moved. Both sides still include DATA_P and its branch.
  assert.equal(await left.locator('g line').count(), 3);
  assert.equal(await right.locator('g line').count(), 3);
  assert.equal(await left.locator('line.dt-uncoupled').count(), 3);
  assert.equal(await right.locator('line.dt-uncoupled').count(), 1);
  assert.equal(await left.locator('line.dt-gap').count(), 1);
  assert.equal(await right.locator('line.dt-gap').count(), 0);
  assert.equal(await left.locator('line.dt-gap').getAttribute('y1'), '-2000000');
  assert.match(
    await left.locator('line.dt-gap title').textContent(),
    /DATA_N · F.Cu → B.Cu · 4 mm/,
  );
  const fullPair = await left.getAttribute('viewBox');
  assert.equal(fullPair, await right.getAttribute('viewBox'));
  await shot('design-task-pair-plot');
  await dialog.getByRole('button', { name: '放大参考缺口' }).click();
  await dialog.getByRole('button', { name: '完整差分对' }).waitFor();
  assert.notEqual(fullPair, await left.getAttribute('viewBox'));
  assert.equal(await right.getAttribute('viewBox'), await left.getAttribute('viewBox'));
  await shot('design-task-gap');
  await scope.selectOption('all');
  await left.waitFor({ state: 'detached' });
  await apply('结束任务，保留原板');
  assert.deepEqual(await request('document.get'), original);
  assert.deepEqual(errors, []);
});

const branchedPair = async (request, bridge = true) => {
  await request('document.new', { kind: 'pcb', name: 'Twin', layer_count: 4 });
  await request('board.outline', { w: 20_000_000, h: 14_000_000 });
  await request('document.rules', {
    rules: {
      clearance: 127_000,
      differential_pairs: [
        {
          name: 'Data',
          positive: 'LINK_P',
          negative: 'LINK_N',
          max_gap: 250_000,
          reference_net: 'GND',
        },
      ],
    },
  });
  const via = {
    type: 'via',
    diameter: 600_000,
    drill: 300_000,
    x: 0,
    layer: 'F.Cu',
    end_layer: 'B.Cu',
  };
  await populateFixture(request, {
    objects: [
      {
        id: 'conn',
        name: 'J1',
        type: 'footprint',
        layer: 'Top Layer',
        x: -3_000_000,
        y: 1_500_000,
        w: 800_000,
        h: 4_000_000,
      },
      { ...testPad('pin1', 'LINK_P', -3_000_000, 0), parent: 'conn' },
      { ...testPad('pin2', 'LINK_N', -3_000_000, 1_500_000), parent: 'conn' },
      { ...testPad('pin3', 'LINK_P', -3_000_000, 3_000_000), parent: 'conn' },
      { ...testPad('end', 'LINK_P', 3_000_000, 0), layer: 'Bottom Layer' },
      { ...testTrack('top', -3_000_000, 0), net: 'LINK_P' },
      { ...testTrack('back', 0, 3_000_000), net: 'LINK_P', layer: 'Bottom Layer' },
      { ...testTrack('a', -3_000_000, -4_000_000), net: 'LINK_P', y2: 1_000_000 },
      { ...testTrack('b', -4_000_000, -4_000_000), net: 'LINK_P', y: 1_000_000, y2: 2_000_000 },
      { ...testTrack('c', -4_000_000, -3_000_000), net: 'LINK_P', y: 2_000_000, y2: 3_000_000 },
      {
        ...testTrack('negative', -3_000_000, 3_000_000),
        net: 'LINK_N',
        y: 1_500_000,
        y2: 1_500_000,
      },
      { ...via, id: 'signal', net: 'LINK_P', y: 0 },
      ...(bridge ? [{ ...via, id: 'bridge', net: 'GND', y: -1_500_000 }] : []),
    ],
  });
  for (const layer of ['In1.Cu', 'In2.Cu'])
    await request('board.pour', { layer, net: 'GND', remove_islands: false });
};

test('AI 设计任务 · 多端未耦合分区与换层参考孔的前后对比', async (t) => {
  const { request, page, dialog, menu, apply, click, closed, shot, errors } = await launch(
    t,
    branchedPair,
  );
  const original = await request('document.get');
  await page.setViewportSize({ width: 1360, height: 1040 });
  await menu('设计规则');
  await click('差分与回流');
  await click('测量明细');
  await dialog.getByRole('table', { name: '换层点与参考孔' }).waitFor();
  await click('整板检查');
  await click('运行 DRC');
  const regions = dialog.locator('.pair-details[data-view="regions"]');
  const returns = dialog.locator('.pair-details[data-view="returns"]');
  await regions.locator('summary').click();
  await returns.locator('summary').click();
  await returns.getByRole('cell', { name: '已跨接', exact: true }).waitFor();
  await shot('rules-multi-pair');
  await page.keyboard.press('Escape');
  await closed();

  const task = await request('task.create', {
    expected_revision: original.revision,
    objective: '多端差分',
  });
  await request('task.trial', {
    task_id: task.task_id,
    name: '缩短主干',
    updates: [{ id: 'negative', changes: { x2: 2_500_000 } }],
  });
  await menu('AI 设计任务');
  await taskView(dialog, '方案对比');
  const metric = dialog.getByLabel('对比指标');
  const rows = dialog.locator('.dt-matrix tbody tr');
  await metric.selectOption('regions');
  assert.deepEqual((await rows.nth(0).locator('td').allTextContents()).slice(-5), [
    '14.080',
    '9.300',
    '1.800',
    '1.749',
    '2.980',
  ]);
  assert.deepEqual((await rows.nth(1).locator('td').allTextContents()).slice(-5), [
    '13.580',
    '8.800',
    '1.800',
    '1.749',
    '2.980',
  ]);
  await taskView(dialog, '差分与回流');
  await regions.locator('summary').click();
  const negative = regions.getByRole('row', { name: /LINK_N/ });
  assert.deepEqual((await negative.locator('td').allTextContents()).slice(-5), [
    '5.700 → 5.200',
    '5.100 → 4.600',
    '0.600 → 0.600',
    '0.300 → 0.300',
    '0.000 → 0.000',
  ]);
  await taskView(dialog, '方案对比');
  await metric.selectOption('returns');
  assert.deepEqual((await rows.nth(0).locator('td').allTextContents()).slice(-6), [
    '0.000',
    '0.000',
    '1.500',
    '1',
    '0',
    '0',
  ]);
  await taskView(dialog, '差分与回流');
  await returns.locator('summary').click();
  const connections = returns.getByRole('table', { name: '换层点与参考孔' });
  assert.equal(await connections.getByRole('cell', { name: '已跨接' }).count(), 2);
  assert.equal(await connections.getByRole('cell', { name: 'In1.Cu → In2.Cu' }).count(), 2);
  assert.equal(await connections.getByRole('cell', { name: '1.500', exact: true }).count(), 2);
  assert.equal(
    await connections.locator('.pair-bridge-name').filter({ hasText: 'bridge' }).count(),
    2,
  );
  await returns.scrollIntoViewIfNeeded();
  await shot('design-task-return-topology');

  await taskView(dialog, '走线与布局');
  await dialog.getByLabel('预览范围').selectOption('pair:Data');
  const overlay = dialog.getByRole('combobox', { name: '高亮' });
  const left = dialog.getByRole('img', { name: '原板差分对' });
  await overlay.selectOption('branch');
  assert.equal(await left.locator('line[data-region="branch"]').count(), 3);
  assert.equal(await left.locator('line.dt-uncoupled').count(), 3);
  assert.equal(await left.locator('line.dt-gap').count(), 0);
  await shot('design-task-branch');
  await overlay.selectOption('via_clearance');
  assert.equal(await left.locator('line[data-gap="via_clearance"]').count(), 2);
  assert.equal(await left.locator('line.dt-uncoupled').count(), 0);
  await overlay.selectOption('bridges');
  const bridge = left.locator('g[data-bridge="bridged"] line');
  assert.equal(await bridge.getAttribute('y2'), '1500000');
  await click('放大高亮区域');
  assert.equal(
    await left.getAttribute('viewBox'),
    await dialog.getByRole('img', { name: '候选差分对' }).getAttribute('viewBox'),
  );
  await shot('design-task-reference-hole');
  await apply('结束任务，保留原板');
  assert.deepEqual(await request('document.get'), original);
  assert.deepEqual(errors, []);
});

test('AI 设计任务 · 未跨接的换层点没有虚构的参考孔或距离', async (t) => {
  const { dialog, menu, click, apply, errors } = await launch(t, (request) =>
    branchedPair(request, false),
  );
  await menu('AI 设计任务');
  await click('创建设计任务');
  await taskView(dialog, '方案对比');
  await dialog.getByLabel('对比指标').selectOption('returns');
  assert.deepEqual((await dialog.locator('.dt-matrix tbody tr td').allTextContents()).slice(-4), [
    '—',
    '1',
    '1',
    '0',
  ]);
  const returns = dialog.locator('.pair-details[data-view="returns"]');
  await taskView(dialog, '差分与回流');
  await returns.locator('summary').click();
  const transition = returns.getByRole('table', { name: '换层点与参考孔' }).locator('tbody tr td');
  assert.deepEqual((await transition.allTextContents()).slice(-3), ['未跨接', '—', '—']);
  await apply('结束任务，保留原板');
  assert.deepEqual(errors, []);
});

test('线宽交互 · 保留草稿、区域约束、线宽来源、锁定、物理缩颈与筛选', async (t) => {
  const { page, dialog, button, click, fill, closed, current, menu, apply, shot, errors } =
    await launch(
      t,
      widthFixture([
        testPad('p3', 'A', 0, -525000),
        testPad('p4', 'B', 0, 525000),
        testPad('p1', 'IO', -2000000, 0),
        testPad('p2', 'IO', 2000000, 0),
        testTrack('lead', -4000000, -2000000, 550000),
      ]),
    );
  const before = await current();
  await menu('设计规则');
  await fill('最小铜间距 (mm)', '0.176');
  await page.keyboard.press('Escape');
  await click('保留草稿');
  await closed();
  assert.deepEqual(await current(), before);
  await menu('设计规则');
  assert.equal(await dialog.getByLabel('最小铜间距 (mm)').inputValue(), '0.176');
  await fill('最小铜间距 (mm)', '0.127');
  await click('标准线宽系列');
  await fill('标准线宽列表 (mm)', '0.15, 0.2, 0.25');
  await click('约束区域');
  await click('添加区域');
  await fill('区域名称', 'breakout');
  await fill('限定网络', 'IO');
  for (const axis of ['X', 'Y']) {
    await fill(axis + '1 (mm)', '-1.1');
    await fill(axis + '2 (mm)', '1.1');
  }
  await dialog.getByLabel('启用区域').check();
  const lastValid = await dialog.locator('.neck-figure polygon').getAttribute('points');
  await fill('缩颈下限 (mm)', '0.1');
  await dialog.getByText(/缩颈下限超出全局范围/).waitFor();
  assert.equal(await dialog.locator('.neck-figure polygon').getAttribute('points'), lastValid);
  await fill('缩颈下限 (mm)', '0.15');
  await fill('最大连续长度 (mm)', '1.5');
  await fill('每端渐变长度 (mm)', '0.1');
  await shot('width-policy');
  const after = await apply();
  assert.deepEqual(after.data.rules.width_policy.presets_nm, [150000, 200000, 250000]);
  assert.equal(after.data.rules.width_policy.regions[0].name, 'breakout');
  const canvas = page.locator('.editor-canvas canvas');
  const view = () => canvas.evaluate((el) => JSON.parse(el.dataset.view));
  async function move(x, y, click = false) {
    const r = await canvas.boundingBox();
    const v = await view();
    const sx = r.x + v.size_px[0] / 2 + (x - v.center_nm[0]) / v.nm_per_px;
    const sy = r.y + v.size_px[1] / 2 - (y - v.center_nm[1]) / v.nm_per_px;
    await page.mouse.move(sx, sy);
    if (click) await page.mouse.click(sx, sy);
  }
  await canvas.press('w');
  await page.locator('.route-inspector .ri-sources').waitFor();
  await canvas.press('2');
  const initial = await view();
  await move(-2000000, 0, true);
  await page.waitForFunction(
    () =>
      JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).inherit_id ===
      'lead',
  );
  const inherited = await view();
  assert.equal(inherited.width_source, 'inherit');
  assert.deepEqual(inherited.size_px, initial.size_px);
  assert.deepEqual(inherited.center_nm, initial.center_nm);
  assert.equal(inherited.nm_per_px, initial.nm_per_px);
  const manual = page.locator('#ri-width');
  assert.equal(await manual.inputValue(), '0.550');
  await canvas.press('3');
  await manual.fill('0.14');
  assert.equal(await manual.getAttribute('aria-invalid'), 'true');
  assert.equal(await page.locator('.ri-lock').isDisabled(), true);
  await manual.fill('0.25');
  await canvas.press('l');
  assert.equal((await view()).width_locked, true);
  await move(2000000, 0);
  await page.waitForFunction(
    () =>
      JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).route_preview
        ?.routed === false,
  );
  await canvas.press('l');
  await canvas.press('4');
  await page.locator('.ri-neck').waitFor();
  const smart = await view();
  assert.equal(smart.necks[0].width_nm, 150000);
  await canvas.press('l');
  await page.locator('.route-error').filter({ hasText: '0.027 mm' }).waitFor();
  assert.equal((await view()).width_source, 'smart');
  assert.equal((await view()).width_locked, true);
  await canvas.press('l');
  await page.locator('.ri-neck').waitFor();
  assert.equal((await view()).width_source, 'smart');
  assert.equal(smart.route_preview.segments[0].width, 250000);
  assert.equal(smart.route_preview.segments.at(-1).width, 250000);
  assert.deepEqual(smart.size_px, initial.size_px);
  assert.deepEqual(await current(), after);
  await shot('width-source');
  await move(2000000, 0, true);
  await page.waitForFunction(
    (r) => JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).revision > r,
    after.revision,
  );
  assert.equal(
    (await current()).data.objects.length,
    after.data.objects.length + smart.route_preview.segments.length,
  );
  await canvas.press('q');
  const panel = page.locator('.pick-popover');
  await button(panel, '走线').click();
  await panel.locator('.primary').click();
  assert.equal((await view()).selection.length, 1 + smart.route_preview.segments.length);
  assert.deepEqual(errors, []);
});

test('线宽试算 · 路径复核、草稿与改线独立预检、两折点补偿、整组撤销', async (t) => {
  const { page, dialog, button, click, fill, current, menu, apply, shot, errors } = await launch(
    t,
    widthFixture([
      testTrack('start', -2000000, -1000000),
      testTrack('middle', -1000000, 1000000),
      testTrack('end', 1000000, 2000000),
      testPad('pin', 'X', 0, 600000),
    ]),
  );
  const before = await current();
  await menu('线宽复核');
  await dialog.locator('.width-bins').waitFor();
  await click('连续路径');
  assert.match(await dialog.locator('.width-readout').innerText(), /4\.000 mm/);
  await click('批量试算');
  await dialog.getByLabel('目标铜层').selectOption('F.Cu');
  await fill('目标线宽 (mm)', '0.4');
  await click('将下限和首选值加入作用域草稿');
  await click('仅试算规则');
  await dialog
    .getByText(/NET_CLASS_WIDTH/)
    .first()
    .waitFor();
  assert.deepEqual(await current(), before);
  await click('预检改线');
  await dialog
    .getByText(/COPPER_CLEARANCE/)
    .first()
    .waitFor();
  assert.equal(await button(dialog, '应用几何修改').isDisabled(), true);
  await click('返回调整');
  for (let i = 0; i < 2; i++) {
    await click('添加折点');
    await dialog.getByLabel('ΔY (mm)').nth(i).fill('-0.05');
  }
  await click('预检改线');
  await dialog.getByText(/几何预检通过/).waitFor();
  await shot('width-review');
  assert.deepEqual(await current(), before);
  await click('应用几何修改');
  const after = await apply('确认提交几何修改');
  assert.equal(after.revision, before.revision + 1);
  const middle = after.data.objects.find((o) => o.id === 'middle');
  assert.deepEqual([middle.y, middle.y2, middle.width], [-50000, -50000, 400000]);
  assert.equal(after.data.rules.scopes.at(-1).min_track_width, 400000);
  await button(page.locator('.toolbar'), '撤销').click();
  await page.waitForFunction(
    (r) => JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).revision !== r,
    after.revision,
  );
  assert.deepEqual((await current()).data, before.data);
  assert.deepEqual(errors, []);
});

test('编辑器视口 · 多尺寸换层与退回、候选框选、测量、暗色英文及英制线宽', async (t) => {
  const { page, dialog, button, current, shot, errors } = await launch(
    t,
    widthFixture([
      testPad('P1', 'IO', -2000000, 0),
      testPad('P2', 'IO', 2000000, 0),
      testTrack('lead', -4000000, -2000000),
    ]),
  );
  const before = await current();
  const canvas = page.locator('.editor-canvas canvas');
  const view = () => canvas.evaluate((el) => JSON.parse(el.dataset.view));
  const point = async (x, y) => {
    const r = await canvas.boundingBox(),
      v = await view();
    return [
      r.x + v.size_px[0] / 2 + (x - v.center_nm[0]) / v.nm_per_px,
      r.y + v.size_px[1] / 2 - (y - v.center_nm[1]) / v.nm_per_px,
    ];
  };
  for (const [width, height] of [
    [1440, 900],
    [940, 630],
  ]) {
    await page.setViewportSize({ width, height });
    await canvas.press('x');
    await page.locator('#pcb-width-inspector .route-settings').waitFor();
    await canvas.press('f');
    await page.evaluate(
      () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
    );
    const initial = await point(-2000000, 0);
    const checkAnchor = async () => {
      const current = await point(-2000000, 0);
      assert.ok(Math.hypot(current[0] - initial[0], current[1] - initial[1]) <= 1);
    };
    await page.mouse.click(...initial);
    await page.locator('.draft-actions').waitFor();
    await checkAnchor();
    await page.mouse.move(...(await point(0, 1000000)));
    await canvas.press('v');
    assert.equal((await view()).route_draft.current_layer, 'Bottom Layer');
    await checkAnchor();
    await shot('width-viewport-' + width);
    await canvas.press('Backspace');
    assert.equal((await view()).route_draft.current_layer, 'Top Layer');
    await checkAnchor();
    await canvas.press('Escape');
    assert.equal((await view()).route_draft, null);
    await checkAnchor();
    assert.deepEqual(await current(), before);
  }
  await canvas.press('m');
  await page.mouse.click(...(await point(-2000000, 0)));
  await page.mouse.click(...(await point(2000000, 0)));
  assert.match(await page.locator('.precision-readout').innerText(), /4\.000 mm/);
  await canvas.press('Escape');
  await page.keyboard.down('Control');
  await page.mouse.click(...(await point(-2000000, 0)));
  await page.keyboard.up('Control');
  const choices = page.locator('.overlap-list');
  await choices.getByRole('button').filter({ hasText: 'lead' }).click();
  assert.deepEqual((await view()).selection, ['lead']);
  await page.mouse.move(...(await point(-5000000, 1000000)));
  await page.mouse.down();
  await page.mouse.move(...(await point(-1000000, -1000000)), { steps: 3 });
  await page.mouse.up();
  assert.deepEqual((await view()).selection.sort(), ['P1', 'lead']);
  await canvas.press('Shift+h');
  assert.equal((await view()).high_contrast, true);
  await page.evaluate(() =>
    localStorage.setItem(
      'pcbcraft.workbench.v1',
      JSON.stringify({
        language: 'en',
        theme: 'dark',
        unit: 'mil',
      }),
    ),
  );
  await page.reload();
  await canvas.press('w');
  await page.locator('.ri-sources').waitFor();
  await canvas.press('3');
  const entry = page.getByLabel('Width (mil)', { exact: true });
  await entry.fill('10');
  await canvas.press('l');
  assert.equal((await view()).width_locked, true);
  assert.equal(await entry.inputValue(), '10');
  await shot('width-dark-en');
  await button(page.locator('.route-inspector'), 'Width rules ↗').click();
  await dialog.getByRole('heading', { name: 'Width continuity' }).waitFor();
  assert.equal(await dialog.getByLabel('Minimum width (mm)').inputValue(), '0.15');
  await shot('width-rules-dark-en');
  assert.deepEqual(await current(), before);
  assert.deepEqual(errors, []);
});
test(
  '工作台设置、主题跟随、快捷键冲突、工程模板、连续放置、ECO、联动与副本恢复',
  { timeout: 90000 },
  async (t) => {
    const { page, request, current, button, click, closed, dialog, fill, errors, shot } =
      await launch(t, installTestParts);
    const toolbar = page.locator('.toolbar');
    const nav = page.locator('.menubar');
    const tools = page.locator('.task-tabs');
    const inspect = page.locator('.inspector');
    const settings = page.locator('.wb-settings');
    const theme = (mode) =>
      page.waitForFunction((m) => document.documentElement.dataset.theme === m, mode);
    const ready = async (name) => {
      await closed();
      await page.locator('.canvas-header strong').filter({ hasText: name }).waitFor();
    };
    const search = async (query) => {
      await page.keyboard.press('Control+Shift+p');
      await dialog.getByRole('combobox').fill(query);
      await page.keyboard.press('Enter');
    };

    await page.setViewportSize({ width: 1440, height: 900 });
    await page.locator('.wb-hero').waitFor();
    await shot('workspace-home');
    await button(page.locator('.home-page'), '工作台指南').click();
    await click('设置导航');
    await click('设计系统');
    assert.equal(await dialog.locator('.wb-palette i').count(), 6);
    await dialog.locator('.dialog-head button').click();
    await closed();
    await nav.getByTitle('设置中心').click();
    await click('深色');
    await theme('dark');
    await click('English');
    await settings.getByRole('heading', { name: 'Appearance', exact: true }).waitFor();
    await shot('workspace-en');
    await click('System');
    await page.emulateMedia({ colorScheme: 'light' });
    await theme('light');
    await page.emulateMedia({ colorScheme: 'dark' });
    await theme('dark');
    await click('Shortcuts');
    await fill('Measure', 'X');
    assert.match(await settings.getByRole('alert').innerText(), /conflict/);
    assert.ok(await button(dialog, 'Apply').isDisabled());
    await button(settings, 'Workspace').click();
    await page.getByRole('button', { name: 'Discard', exact: true }).click();
    await button(settings, 'Shortcuts').click();
    assert.equal(await dialog.getByLabel('Measure', { exact: true }).inputValue(), 'M');
    await fill('Measure', 'J');
    await click('Apply');
    await click('Units & saving');
    await click('mil');
    await dialog.locator('footer').getByText('Close').click();
    await closed();
    await page.reload();
    await page.locator('.wb-hero').waitFor();
    await theme('dark');
    assert.equal(await page.locator('html').getAttribute('lang'), 'en');
    assert.equal(await page.locator('html').getAttribute('data-unit'), 'mil');
    assert.doesNotMatch(await page.locator('.home-page').innerText(), /[\u4e00-\u9fff]/);
    await page.setViewportSize({ width: 940, height: 630 });
    await shot('workspace-home-dark');
    await nav.getByTitle('Settings', { exact: true }).click();
    await click('简体中文');
    await click('浅色');
    await dialog.locator('footer').getByText('关闭').click();
    await button(page.locator('.home-page'), '新建工程').click();
    await fill('工程名称', 'Signal');
    await click('创建工程');
    await ready('Signal.SchDoc');
    const sheet = await current();
    assert.equal(sheet.kind, 'sch');
    const board = (await request('workspace.get')).documents.find((d) => d.kind === 'pcb');
    assert.equal(board.data.source_sheet, sheet.data.design_id);
    await page.keyboard.press('j');
    assert.equal(await button(toolbar, '测量').getAttribute('aria-pressed'), 'true');
    await page.keyboard.press('Escape');
    await button(toolbar, '选件器').click();
    await fill('搜索器件', 'C_0603');
    await dialog.getByText(/2 引脚 · 2 个焊盘/).waitFor();
    await fill('位号', 'C19');
    await click('连续放置');
    await closed();
    const canvas = page.locator('.editor-canvas canvas');
    for (const [x, next] of [
      [172, 'C20'],
      [377, 'C21'],
    ]) {
      await canvas.click({ position: { x, y: 170 } });
      await page.locator('.status strong').filter({ hasText: next }).waitFor();
    }
    await page.keyboard.press('Escape');
    assert.deepEqual(
      (await current()).data.objects.map((o) => o.name),
      ['C19', 'C20'],
    );
    await button(toolbar, '更新至 PCB').click();
    await dialog.locator('[data-action=add]').filter({ hasText: 'C19' }).waitFor();
    await shot('workspace-eco');
    await click('应用变更');
    await ready('Signal.PcbDoc');
    const synced = await current();
    assert.equal(synced.id, board.id);
    assert.equal(synced.data.objects.filter((o) => o.type === 'pad').length, 4);
    await inspect.getByText(/选中 2/).waitFor();
    await page.setViewportSize({ width: 1440, height: 900 });
    await nav.getByTitle('图纸与模块').click();
    await dialog.locator('.wb-project input').fill('C19-1');
    await dialog.locator('.wb-pair svg').waitFor();
    await shot('workspace-probe');
    await dialog.getByRole('button', { name: /定位焊盘/ }).click();
    await closed();
    await inspect.getByText('pad', { exact: true }).waitFor();
    await nav.getByTitle('图纸与模块').click();
    await click('定位原理图');
    await ready('Signal.SchDoc');
    await inspect.getByText(/C19/).first().waitFor();
    await button(toolbar, '更新至 PCB').click();
    await dialog.getByText('图纸与板图已同步。').waitFor();
    assert.ok(await button(dialog, '应用变更').isDisabled());
    await dialog.locator('.dialog-head button').click();
    await button(tools, 'PCB').click();
    await ready('Signal.PcbDoc');
    await search('恢复中心');
    await click('立即建立快照');
    await dialog.getByText('规则相同').waitFor();
    await shot('workspace-recovery');
    await click('恢复为新副本');
    await ready('recovered');
    const recovered = await current();
    assert.notEqual(recovered.id, synced.id);
    assert.equal(recovered.path, null);
    assert.equal(recovered.dirty, true);
    assert.deepEqual(recovered.data.objects, synced.data.objects);
    assert.equal(recovered.data.source_sheet, undefined);
    assert.equal(recovered.data.detached, true);
    await button(tools, '原理图').click();
    await ready('Signal.SchDoc');
    await button(toolbar, '更新至 PCB').click();
    assert.deepEqual(await dialog.locator('select option').allTextContents(), [
      'Signal.PcbDoc',
      '新建 PCB 文档',
    ]);
    await dialog.locator('.dialog-head button').click();
    await nav.getByTitle('图纸与模块').click();
    await dialog.locator('header select').last().selectOption(recovered.id);
    await click('核对关联');
    await dialog.getByText(/已核对封装 2/).waitFor();
    await click('确认关联');
    await dialog.getByText('已关联', { exact: true }).waitFor();
    const relinked = (await request('workspace.get')).documents.find((d) => d.id === recovered.id);
    assert.equal(relinked.data.source_sheet, sheet.data.design_id);
    assert.ok(!relinked.data.detached);
    assert.equal(
      (await request('workspace.get')).documents.find((d) => d.id === synced.id).revision,
      synced.revision,
    );
    assert.deepEqual(errors, []);
  },
);

test('局部重布 · 受阻后固定两端、偏移使预检失效、确认替换与撤销', async (t) => {
  const { page, dialog, button, click, fill, current, apply, shot, errors } = await launch(
    t,
    widthFixture([testTrack('line', -4000000, 4000000), testPad('block', 'X', -3800000, 1500000)]),
  );
  const original = await current();
  const canvas = page.locator('.editor-canvas canvas');
  const v = await canvas.evaluate((el) => JSON.parse(el.dataset.view));
  const r = await canvas.boundingBox();
  const x = r.x + v.size_px[0] / 2 - v.center_nm[0] / v.nm_per_px;
  const y = r.y + v.size_px[1] / 2 + v.center_nm[1] / v.nm_per_px;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x, y - 1500000 / v.nm_per_px);
  await page.mouse.up();
  await button(page.locator('.blocked-drag'), '局部重布预检').click();
  assert.deepEqual(await current(), original);
  assert.equal(await dialog.getByLabel('ΔY (mm)').inputValue(), '1.5');
  await click('预检路径');
  await dialog.getByText(/新线段/).waitFor();
  assert.equal(await button(dialog, '替换原线').isEnabled(), true);
  await fill('ΔY (mm)', '0');
  assert.equal(await button(dialog, '替换原线').isDisabled(), true);
  assert.equal(await button(dialog, '预检路径').isDisabled(), true);
  await fill('ΔY (mm)', '1.5');
  await click('预检路径');
  await click('替换原线');
  await shot('width-reroute');
  assert.deepEqual(await current(), original);
  const after = await apply('确认替换');
  const traces = after.data.objects.filter((o) => o.type === 'track');
  assert.equal(traces.length, 4);
  assert.equal(after.revision, original.revision + 1);
  for (const [x, y] of [
    [-4000000, 0],
    [0, 1500000],
    [4000000, 0],
  ]) {
    assert.ok(traces.some((o) => (o.x === x && o.y === y) || (o.x2 === x && o.y2 === y)));
  }
  await button(page.locator('.toolbar'), '撤销').click();
  await page.waitForFunction(
    (r) => JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).revision !== r,
    after.revision,
  );
  assert.deepEqual((await current()).data, original.data);
  assert.deepEqual(errors, []);
});
// Optional reference design lives outside the repository. Copy it before opening in the test session.
if (process.env.PCBC_A3_DIR)
  test(
    'SwiftF405 A3 · 实板引脚映射、诊断队列、回到原视图与复核记录',
    { timeout: 120000 },
    async (t) => {
      const fs = await import('node:fs/promises');
      const { tmpdir } = await import('node:os');
      const root = await fs.mkdtemp(path.join(tmpdir(), 'pcbcraft-a3-ui-'));
      t.after(() => fs.rm(root, { recursive: true, force: true }));
      const { page, dialog, click, button, current, shot, errors, closed } = await launch(
        t,
        async (request) => {
          for (const name of ['SwiftF405.SchDoc', 'SwiftF405.PcbDoc']) {
            const file = path.join(root, name);
            await fs.copyFile(path.join(process.env.PCBC_A3_DIR, name), file);
            await request('document.open', { path: file });
          }
        },
      );
      page.setDefaultTimeout(20000);
      const canvas = page.locator('.editor-canvas canvas');
      const view = async () => JSON.parse(await canvas.getAttribute('data-view'));
      const nav = page.locator('.menubar');
      const board = await current();
      assert.equal(board.revision, 51);
      await page.setViewportSize({ width: 1440, height: 900 });
      await canvas.waitFor();
      await page.keyboard.press('f');
      await page.mouse.move(15, 15);
      await shot('desktop-a3');
      for (const name of ['U3-5', 'U1-1']) {
        const target = board.data.objects.find((o) => o.type === 'pad' && o.name === name);
        assert.equal(target.net, '+3V3');
        await nav.getByTitle('图纸与模块').click();
        await dialog.locator('.wb-project input').fill(name);
        await dialog.getByRole('button', { name: '定位焊盘 ' + name, exact: true }).waitFor();
        await shot('desktop-a3-' + name);
        await click('定位焊盘 ' + name);
        await closed();
        assert.deepEqual((await view()).selection, [target.id]);
      }
      await page.keyboard.press('f');
      await page.waitForFunction(() => document.activeElement?.nodeName !== 'INPUT');
      const start = await view();
      await button(page.locator('.toolbar'), '规则检查').click();
      await click('对比与复核');
      const items = dialog.locator('.wb-columns nav button');
      assert.equal(await items.count(), 2);
      assert.match(await dialog.innerText(), /PAIR_TOPOLOGY/);
      assert.match(await dialog.innerText(), /RETURN_PATH/);
      await dialog.getByLabel('复核理由').fill('核对回流与支路端点');
      await click('记录复核');
      await dialog.getByText('已记录').waitFor();
      await shot('desktop-a3-queue');
      await click('定位到画布');
      await closed();
      const queue = page.locator('.queue-button');
      await page.keyboard.press(']');
      await queue.filter({ hasText: '2/2' }).waitFor();
      await shot('desktop-a3-focus');
      await page.keyboard.press('[');
      await queue.filter({ hasText: '1/2' }).waitFor();
      await button(page.locator('.status'), '返回原视图').click();
      assert.deepEqual((await view()).center_nm, start.center_nm);
      assert.equal((await view()).nm_per_px, start.nm_per_px);
      await queue.click();
      await dialog.getByText('已记录').waitFor();
      assert.equal(await dialog.getByLabel('复核理由').inputValue(), '核对回流与支路端点');
      await click('重新检查');
      await click('对比与复核');
      await dialog.getByText(/对照上次检查/).waitFor();
      assert.equal(await items.count(), 2);
      assert.equal((await current()).revision, 51);
      assert.deepEqual(errors, []);
    },
  );

test('补绑定与替代料校验、关闭文档前找回规则草稿', async (t) => {
  const { page, dialog, button, click, fill, closed, current, menu, errors } = await launch(
    t,
    async (request) => {
      await request('document.new', { kind: 'sch', name: 'Parts' });
      await installTestParts(request);
      await populateFixture(request, {
        objects: [{ type: 'component', id: 'C', name: 'C19', x: 10, y: 20, w: 120, h: 120 }],
      });
    },
  );
  const before = await current();
  const inspect = page.locator('.inspector');
  await page.locator('.canvas-header strong').filter({ hasText: 'Parts' }).waitFor();
  await page.keyboard.press('Control+Shift+p');
  await dialog.getByRole('combobox').fill('C19');
  await page.keyboard.press('Enter');
  await button(inspect, '补绑定模型').click();
  await fill('搜索器件', 'C_0603');
  await dialog.getByText(/2 引脚 · 2 个焊盘/).waitFor();
  await fill('器件值', '2uF');
  await click('预览绑定');
  await button(dialog, '确认绑定').waitFor();
  assert.deepEqual(await current(), before);
  await click('确认绑定');
  await closed();
  const after = await current();
  const part = after.data.objects[0];
  assert.deepEqual([part.id, part.name, part.value, part.x, part.y], ['C', 'C19', '2uF', 10, 20]);
  await button(inspect, '替代料复核').click();
  await fill('搜索器件', 'STM32F405');
  await dialog.getByText(/64 引脚 · 64 个焊盘/).waitFor();
  await click('预览绑定');
  await dialog.getByRole('alert').filter({ hasText: '引脚' }).waitFor();
  assert.deepEqual(await current(), after);
  await dialog.locator('.dialog-head button').click();
  await button(page.locator('.toolbar'), '更新至 PCB').click();
  await click('生成 PCB');
  await closed();
  const board = await current();
  assert.equal(board.kind, 'pcb');
  await menu('设计规则');
  await fill('最小铜间距 (mm)', '0.176');
  await page.keyboard.press('Escape');
  await click('保留草稿');
  await closed();
  const tmp = mkdtempSync(path.join(tmpdir(), 'pcbcraft-draft-'));
  t.after(() => rmSync(tmp, { recursive: true, force: true }));
  await page.evaluate(
    (dest) => {
      const transport = window.__TAURI_INTERNALS__;
      const original = transport.invoke;
      transport.invoke = (cmd, args) =>
        cmd === 'file_dialog' && args.kind === 'save' ? Promise.resolve(dest) : original(cmd, args);
    },
    path.join(tmp, 'Renamed.PcbDoc'),
  );
  await button(page.locator('.toolbar'), '保存').click();
  await page.locator('.doc-tab.current').filter({ hasText: 'Renamed.PcbDoc' }).waitFor();
  const saved = await current();
  assert.equal(saved.revision, board.revision + 1);
  assert.deepEqual(saved.data, board.data);
  await page.locator('.doc-tab.current .tab-close').click();
  await click('查看规则草稿');
  assert.equal(await dialog.getByLabel('最小铜间距 (mm)').inputValue(), '0.176');
  assert.ok(await dialog.getByLabel('最小铜间距 (mm)').isEditable());
  await page.keyboard.press('Escape');
  await click('放弃草稿');
  await closed();
  assert.deepEqual(await current(), saved);
  assert.deepEqual(errors, []);
});

test('App 新建 64 层板、逐层配置、预检、保护在用层和恢复', { timeout: 60_000 }, async (t) => {
  const { page, request, dialog, button, click, closed, current, shot, errors } = await launch(t);
  await button(page.locator('.toolbar'), '新建').click();
  await dialog.locator('.kind-list button').filter({hasText:/^PCB\.PcbDoc/}).click();
  assert.deepEqual(await dialog.getByLabel('铜层数').locator('option').allTextContents(), Array.from({length:32},(_,i)=>String(2*i+2)));
  await dialog.getByLabel('铜层数').selectOption('64');
  await dialog.locator('footer .primary').click();
  await closed();
  assert.equal((await current()).data.layers.length,64);
  const inner = page.locator('.layer-row').filter({hasText:'In62.Cu'});
  await inner.getByText('In62.Cu').click();
  assert.match(await inner.getAttribute('class'),/chosen/);
  await inner.locator('button').first().click();
  assert.equal(await inner.locator('button').first().getAttribute('title'), '显示图层');
  await inner.locator('button').first().click();
  await button(page,'仅当前铜层').click();
  const copperHidden = async () => page.locator('.editor-canvas canvas').evaluate(c =>
    JSON.parse(c.dataset.view).hidden_layers.filter(l => l.endsWith('.Cu')));
  assert.equal((await copperHidden()).length,63);
  assert(!(await copperHidden()).includes('In62.Cu'));
  await button(page,'全部铜层').click();
  assert.equal((await copperHidden()).length,0);
  const open = async () => {
    await page.getByRole('button',{name:/叠层管理 · 64L/}).click();
    await dialog.waitFor();
  };
  await open();
  assert.equal(await dialog.locator('tbody tr').count(),64);
  await dialog.getByLabel('In62.Cu 用途').selectOption('ground');
  await dialog.getByLabel('In62.Cu 铜厚').fill('18');
  await dialog.getByLabel('In62.Cu εr').fill('3.9');
  await click('校验叠层');
  await dialog.getByRole('status').waitFor();
  assert.equal((await current()).data.layers[62].role,'signal');
  await shot('stackup-64');
  await click('应用叠层');
  await closed();
  const last = (await current()).data.layers[62];
  assert.deepEqual([last.name,last.role,last.copper_nm,last.er],['In62.Cu','ground',18000,3.9]);
  await request('object.add',{object:{id:'protected',type:'track',layer:'In62.Cu',x:0,y:0,x2:1000000,y2:0,width:100000,net:'A'}});
  await page.reload();
  await open();
  await dialog.getByLabel('铜层数').selectOption('4');
  await click('应用叠层');
  await dialog.getByRole('alert').filter({hasText:'In62.Cu'}).waitFor();
  assert.equal((await current()).data.layers.length,64);
  await dialog.locator('footer').getByText('关闭').click();
  await closed();
  assert.deepEqual(errors,[]);
});

test('64 层整板扫描可切换实际回流内层和查看各层铜面积', { timeout: 60_000 }, async (t) => {
  const { dialog, click, reports, shot, menu, button, errors } = await launch(t, async (request) => {
    await request('document.new', { kind: 'pcb', name: 'Return', layer_count: 64 });
    await request('board.outline', { w: 16_000_000, h: 16_000_000 });
    const pad = (name, net, layer, x, y) => ({
      type: 'pad', name, id: name, net, layer, x, y, w: 250_000, h: 250_000, shape: 'rect',
    });
    const wire = (id, net, layer, x, x2, y) => ({
      type: 'track', id, net, layer, x, x2, y, y2: y, width: 250_000,
    });
    const x0 = -4_125_000, x1 = 3_875_000, mid = -125_000, y = 125_000;
    await request('object.add_many', {
      objects: [
        pad('P0', '+3V3', 'F.Cu', x0, y * 9),
        pad('P1', '+3V3', 'F.Cu', x1, y * 9),
        wire('rail', '+3V3', 'F.Cu', x0, x1, y * 9),
        pad('G0', 'GND', 'In61.Cu', x0, y),
        pad('G1', 'GND', 'In62.Cu', x1, y),
        wire('left', 'GND', 'In61.Cu', x0, mid, y),
        wire('right', 'GND', 'In62.Cu', mid, x1, y),
        {
          type: 'via', id: 'stitch', net: 'GND', x: mid, y, layer: 'In61.Cu',
          end_layer: 'In62.Cu', diameter: 500_000, drill: 200_000,
        },
      ],
    });
  });
  await menu('信号、电源与热仿真');
  await dialog.getByLabel('计算后端').selectOption('cpu');
  await dialog.getByLabel('仿真类型').selectOption('board');
  await dialog.getByText('地回路', { exact: true }).click();
  await dialog.getByLabel('回流参考焊盘').selectOption('G0');
  await click('＋ 回流端');
  await dialog.getByLabel('回流端焊盘').selectOption('G1');
  await dialog.locator('[data-sim-focus=ground_loads-0]').fill('0.2');
  await click('运行仿真');
  const board = dialog.locator('.board-review');
  await button(board, '回流').click({ timeout: 25_000 });
  const report = reports.get('board.simulate');
  assert.equal(report.layer_count, 64);
  assert.equal(report.ground.unreached_layers.length, 62);
  const layers = board.getByLabel('回流铜层');
  assert.deepEqual(await layers.locator('option').evaluateAll((opts) => opts.map((v) => v.value)),
    ['In61.Cu', 'In62.Cu']);
  const map = board.locator('canvas[aria-label="地压降分布图"]');
  const read = () => map.evaluate((canvas) => canvas.toDataURL());
  const first = await read();
  await layers.selectOption('In62.Cu');
  assert.equal(await layers.inputValue(), 'In62.Cu');
  await map.evaluate((canvas, previous) => new Promise((resolve) => {
    let attempts = 0;
    const check = () => {
      if (++attempts > 30 || canvas.toDataURL() !== previous) resolve();
      else requestAnimationFrame(check);
    };
    check();
  }), first);
  assert.notEqual(await read(), first);
  await shot('simulation-inner-ground');
  await button(board, '温升').click();
  const area = board.locator('details').filter({ hasText: '按层统计覆铜面积' });
  await area.locator('summary').click();
  assert.equal(await area.locator('tbody tr').count(), 64);
  assert.deepEqual(errors, []);
});

test('布线工序、整组事务、逐网报告与阻抗草稿共用原生规则', { timeout: 90000 }, async (t) => {
  const { dialog, menu, click, closed, current, request, shot, errors, page } = await launch(
    t,
    async (request) => {
      await request('document.new', { kind: 'pcb', name: 'Bus', layer_count: 4 });
      await request('board.outline', { w: 20_000_000, h: 16_000_000 });
      await request('document.rules', {
        rules: {
          clearance: 125_000,
          min_track_width: 125_000,
          routing_groups: [{ name: 'AB', nets: ['A', 'B'], max_skew_nm: 0, synchronized: true }],
        },
      });
      const pad = (id, net, x, y) => ({
        type: 'pad',
        id,
        name: id,
        net,
        x,
        y,
        w: 400000,
        h: 400000,
        mount: 'smd',
        layer: 'Top Layer',
      });
      await request('object.add_many', {
        objects: [
          pad('a', 'A', -4000000, -1000000),
          pad('b', 'A', 4000000, 0),
          pad('c', 'B', -4000000, 1000000),
          pad('d', 'B', 4000000, 2000000),
        ],
      });
    },
  );
  const initial = await current();
  await menu('设计规则');
  await click('总线与匹配');
  await click('检查工序');
  await dialog.getByText(/下一步 · 总线/).waitFor();
  await click('整组试布');
  await dialog.getByText(/ΔL 0.000 mm/).waitFor();
  assert.equal((await current()).revision, initial.revision);
  await shot('rules-bus');
  await click('应用预览');
  await closed();
  assert.equal((await request('board.drc')).valid, true);
  await menu('设计规则');
  await click('逐网复核');
  await click('逐网检查');
  await dialog.getByText(/线段与换层位置/).waitFor();
  await click('整理预览');
  await dialog.getByText(/应用后需重新运行/).waitFor();
  assert.equal(await dialog.getByRole('button', { name: '应用预览' }).isDisabled(), true);
  await click('目标阻抗');
  await click('反算线宽');
  await dialog.getByRole('img', { name: '微带横截面' }).waitFor();
  await dialog.getByRole('button', { name: '写入作用域草稿' }).waitFor();
  await dialog.getByLabel('目标 (Ω)').fill('75');
  assert.equal(await dialog.getByRole('img', { name: '微带横截面' }).count(), 0);
  await click('去耦回路');
  await click('检查工序');
  await dialog.getByText(/下一步 · 覆铜/).waitFor();
  await click('走线风格');
  await dialog.getByLabel('规则模板').selectOption('mcu');
  await click('试算规则草稿');
  await dialog.getByText(/下一步 · 覆铜/).waitFor();
  await page.setViewportSize({ width: 1100, height: 700 });
  await shot('rules-style');
  assert.ok(await dialog.locator('.rr').evaluate((el) => el.scrollWidth <= el.clientWidth + 1));
  assert.deepEqual(errors, []);
});

test('原生铜工艺预览、回读已有铜区与热连接复核', { timeout: 60000 }, async (t) => {
  const { tool, dialog, click, fill, current, apply, request, errors } = await launch(
    t,
    async (request) => {
      await request('document.new', { kind: 'pcb', name: 'Copper' });
      await request('board.outline', { w: 20_000_000, h: 12_000_000 });
      const pad = (id, x) => ({
        type: 'pad',
        id,
        name: id,
        x,
        y: 0,
        layer: 'F.Cu',
        w: 1000000,
        h: 1000000,
        shape: 'circle',
        net: 'S',
      });
      await request('object.add_many', {
        objects: [
          pad('a', -4000000),
          pad('b', 4000000),
          {
            type: 'track',
            id: 'track',
            layer: 'F.Cu',
            net: 'S',
            x: -4000000,
            y: 0,
            x2: 4000000,
            y2: 0,
            width: 200000,
          },
          { ...pad('p', 0), net: 'GND', y: 2500000, drill: 400000 },
        ],
      });
    },
  );
  const initial = await current();
  await tool('泪滴补强');
  await click('焊盘');
  await click('试算');
  await dialog.getByText(/生成泪滴 2/).waitFor();
  assert.equal((await current()).revision, initial.revision);
  const withDrops = await apply();
  assert.equal(withDrops.data.objects.filter((o) => o.generated === 'teardrop').length, 2);
  await tool('覆铜');
  await fill('网络', 'GND');
  await fill('优先级，数值大者优先', '3');
  await fill('铜间距', '0.21');
  await dialog.getByLabel('焊盘连接').selectOption('through');
  await click('试算');
  await dialog.getByText(/有效辐条 4 · 连接不足 0/).waitFor();
  const poured = await apply();
  const zone = poured.data.objects.find((o) => o.type === 'zone' && o.net === 'GND');
  assert.equal(zone.priority, 3);
  await tool('覆铜');
  await dialog.getByLabel('覆铜区域').selectOption(zone.id);
  assert.equal(await dialog.getByLabel('铜间距', { exact: true }).inputValue(), '0.21');
  assert.equal(await dialog.getByLabel('焊盘连接').inputValue(), 'through');
  await fill('优先级，数值大者优先', '4');
  await click('试算');
  await dialog.getByText(/有效辐条 4 · 连接不足 0/).waitFor();
  const revised = await apply();
  assert.equal(revised.data.objects.find((o) => o.id === zone.id).priority, 4);
  assert.equal((await request('board.drc')).valid, true);
  assert.deepEqual(errors, []);
});

test('三种来源制作候选库、导出单件、指纹复核与自有库隔离', { timeout: 60000 }, async (t) => {
  const { page, request, menu, click, fill, dialog, current, button, errors, shot } = await launch(
    t,
    async (call) => {
      await installTestParts(call, ['R_0603']);
      await call('document.new', { kind: 'sch', name: 'Candidate' });
    },
  );
  const original = await current();
  const own = await request('parts.list');
  const file = (name) => path.join(request.dir, name);
  const native = file('Native.PcbPart');
  const easySymbol = file('symbol.json');
  const easyLand = file('land.json');
  const drawing = file('header.land.json');
  const symbol = file('button.kicad_sym');
  const land = file('button.kicad_mod');
  const single = file('Switch.PcbPart');
  const candidate = file('Mixed.IntLib');
  writeFileSync(
    easySymbol,
    JSON.stringify({
      head: { docType: 2, x: 50, y: 60, c_para: { pre: 'J?', name: 'HEADER' } },
      shape: [
        'P~show~1~9~30~55~180~p1^^30~55^^M30,55h10~#000^^1~43~55~0~DATA^^1~35~55~0~1^^1^^0',
        'P~show~4~2~70~65~0~p2^^70~65^^M 60 65 h 10~#000^^1~56~65~0~VCC^^1~65~65~0~2^^0^^0',
      ],
    }),
  );
  writeFileSync(
    easyLand,
    JSON.stringify({
      head: { docType: '4', x: 4000, y: 3000, c_para: { package: 'HDR' } },
      shape: [
        'PAD~RECT~4005~3002~4~2~2~~2~0~4004 3000 4006 3000 4006 3004 4004 3004~90~p2~0~~Y~0~~~4005,3002',
        'PAD~ELLIPSE~3995~2998~7~7~11~~1~1.5~~0~p1~0~~Y~0~~~3995,2998',
      ],
    }),
  );
  writeFileSync(
    symbol,
    `(kicad_symbol_lib (version 20231120)
    (symbol "Push" (property "Reference" "SW") (symbol "Push_1_1"
      (pin passive line (name "A") (number "1"))
      (pin passive line (name "B") (number "2"))))
    (symbol "PushAlt" (extends "Push") (property "Reference" "SW")))`,
  );
  writeFileSync(
    land,
    `(footprint "Button"
    (pad "A" smd rect (at -1 0) (size 1.2 1.4) (layers "F.Cu" "F.Mask"))
    (pad "B" smd rect (at 1 0) (size 1.2 1.4) (layers "F.Cu" "F.Mask")))`,
  );
  await page.evaluate(
    ({ open, save }) => {
      const shell = window.__TAURI_INTERNALS__;
      const invoke = shell.invoke;
      shell.invoke = (cmd, args) =>
        cmd === 'file_dialog'
          ? Promise.resolve((args.kind === 'save' ? save : open).shift())
          : invoke(cmd, args);
    },
    {
      open: [symbol, land, easySymbol, easyLand, drawing, native],
      save: [native, single, candidate, candidate],
    },
  );
  await menu('原生器件库');
  await click('导出单件 · .PcbPart');
  await dialog.getByText(/已导出原生器件/).waitFor();
  assert.equal(JSON.parse(readFileSync(native, 'utf8')).format, 'pcbcraft.part/1');
  await click('制作候选库');
  await fill('库标识', 'Mixed');
  await click('KiCad');
  await click('选择符号库');
  await click('选择封装');
  await fill('器件标识', 'Switch');
  await click('预览映射');
  await dialog.getByLabel('库内符号').selectOption('PushAlt');
  await click('预览映射');
  await dialog.getByRole('alert').filter({ hasText: /焊盘/ }).waitFor();
  assert(await button(dialog, '加入候选').isDisabled());
  await fill('引脚 1 · 对应焊盘', 'A');
  await fill('引脚 2 · 对应焊盘', 'B');
  await click('预览映射');
  await click('加入候选');
  await click('另存单件 · .PcbPart');
  await dialog.getByText(single, { exact: true }).waitFor();
  assert.equal(JSON.parse(readFileSync(single, 'utf8')).bundle.manifest.id, 'Switch');
  await click('立创 EDA');
  await click('选择符号库');
  await click('选择封装');
  await fill('器件标识', 'Header');
  await click('预览映射');
  await dialog.locator('.parts-error, .parts-facts').first().waitFor();
  assert.equal(await dialog.locator('.parts-error').count(), 0, await dialog.innerText());
  await dialog.getByText(/2 引脚 · 2 个焊盘/).waitFor();
  const review = dialog.locator('.land-review');
  await review.getByText('缺少参考，未核对').waitFor();
  await click('原厂尺寸（可选）');
  await dialog.locator('.candidate-smt summary').click();
  await fill('来源库标识', 'TestHeader');
  await fill('来源版本', 'r1');
  await fill('制造商', 'Fixture');
  await fill('制造商料号', 'HDR-2');
  const specification = {
    format: 'pcbcraft.land-reference/1',
    part_id: 'Header',
    manufacturer: 'Fixture',
    mpn: 'HDR-2',
    source: 'Fixture drawing, sheet 1',
    revision: 'A',
    tolerance_mm: 0.01,
    pads: [{ id: '1', size_mm: [1.778, 1.778], drill_mm: [0.8, 0.8] }],
  };
  writeFileSync(drawing, JSON.stringify(specification));
  await click('预览映射');
  await review.getByText('2 项差异，待复核').waitFor();
  assert(await button(dialog, '加入候选').isDisabled());
  assert.deepEqual(
    await review.locator('tbody tr').first().locator('td').allTextContents(),
    ['1', '孔宽', '0.762', '0.8'],
  );
  await review.locator('summary').click();
  await review.getByText('Fixture drawing, sheet 1').waitFor();
  assert.match(await review.locator('code').innerText(), /SHA-256 · [a-f0-9]{64}/);
  await shot('parts-land-review');
  specification.pads[0].drill_mm = [0.762, 0.762];
  writeFileSync(drawing, JSON.stringify(specification));
  await click('预览映射');
  await review.getByText('仅核对部分尺寸').waitFor();
  assert.equal(await review.locator('table').count(), 0);
  specification.pads.push({ id: '2', size_mm: [1.016, 0.508] });
  writeFileSync(drawing, JSON.stringify(specification));
  await click('预览映射');
  await review.getByText('参考项一致').waitFor();
  await shot('parts-candidate');
  // A nominal SMD size difference remains visible and travels with the candidate.
  specification.tolerance_mm = 0;
  specification.pads[1].size_mm[0] = 1.02;
  writeFileSync(drawing, JSON.stringify(specification));
  await click('预览映射');
  await review.getByText('1 项推荐尺寸差异').waitFor();
  assert.doesNotMatch(await review.innerText(), /公差 ±0 mm/);
  await dialog.getByText(/正式发布仍需审核/).waitFor();
  assert.deepEqual(
    await review.locator('tbody tr').locator('td').allTextContents(),
    ['2', '焊盘宽', '1.016', '1.02'],
  );
  await shot('parts-land-advisory');
  await click('加入候选');
  assert(await button(dialog, '另存单件 · .PcbPart').isDisabled());
  await click('原生器件');
  await click('选择原生器件');
  await fill('器件标识', 'R_0603');
  await click('预览映射');
  await click('加入候选');
  const before = readFileSync(symbol, 'utf8');
  writeFileSync(symbol, before + '\n');
  await click('生成候选库 · .IntLib');
  await dialog
    .getByRole('alert')
    .filter({ hasText: /与预览不一致/ })
    .waitFor();
  assert(!existsSync(candidate));
  writeFileSync(symbol, before);
  await click('生成候选库 · .IntLib');
  await dialog.getByText(candidate, { exact: true }).waitFor();
  const bundles = JSON.parse(readFileSync(candidate, 'utf8')).data.bundles;
  assert.deepEqual(bundles[1].manifest.part.land_reference, specification);
  const saved = await request('parts.import', {
    format: 'pcbcraft',
    part_id: 'Header',
    path: candidate,
    preview: true,
  });
  assert.equal(saved.land_review.status, 'review');
  assert.equal(saved.land_review.blocking, false);
  assert.equal(saved.land_review.findings.length, 1);
  assert.deepEqual(
    bundles.map((b) => b.manifest.id),
    ['Switch', 'Header', 'R_0603'],
  );
  assert.deepEqual(await current(), original);
  assert.deepEqual(await request('parts.list'), own);
  await click('查看候选库');
  await page.locator('.pane-sheet h1').filter({ hasText: 'Mixed.IntLib' }).waitFor();
  assert.deepEqual(await request('parts.list'), own);
  assert.deepEqual(errors, []);
});

test('AI 设计需求 · 草稿、确认、导入导出和逐项验收', async (t) => {
  const { request, page, menu, dialog, button, click, fill, closed, shot, errors } = await launch(
    t,
    designTaskFixture,
  );
  await page.setViewportSize({ width: 1440, height: 900 });
  await menu('AI 设计任务');
  await click('设计需求 · 8 项未提供');
  const state = (name, value) =>
    dialog.getByLabel(name + '约束级别', { exact: true }).selectOption(value);
  const info = dialog.locator('.brief-status');
  const choice = dialog.getByLabel('随任务提交');
  assert(!(await choice.isChecked()));
  assert.equal(await dialog.locator('.brief-row select').count(), 8);
  await state('功能', 'required');
  assert(await choice.isChecked());
  await fill('多个名称用逗号分隔', 'IO');
  await state('制造', 'required');
  await fill('层数', '2');
  await fill('最小过孔钻孔直径 (mm)', '0.30');
  await state('机械', 'required');
  await fill('板宽 (mm)', '20');
  await fill('板高 (mm)', '14');
  await state('电气', 'preference');
  await fill('电气说明', '5 V');
  await state('环境', 'unrestricted');
  await state('外观', 'preference');
  await fill('外观说明', '绿色阻焊');
  await state('验收', 'required');
  await fill('过孔上限', '40');
  await click('检查需求');
  await info.getByText(/1 项未提供/).waitFor();
  assert(await button(dialog, '确认需求').isDisabled());
  await shot('requirements-missing');
  await state('成本', 'preference');
  await fill('裸板数量', '5');
  await fill('整批裸板总预算', '60');
  await click('检查需求');
  await info.getByRole('alert').waitFor();
  assert(await button(dialog, '创建设计任务').isDisabled());
  await fill('三位币种代码', 'cny');
  await click('检查需求');
  await info.getByText(/待确认/).waitFor();
  await click('确认需求');
  await info.getByText(/已确认/).waitFor();
  await shot('requirements-confirmed');
  const download = page.waitForEvent('download');
  await click('导出');
  const file = await (await download).path();
  const brief = JSON.parse(readFileSync(file, 'utf8'));
  assert.equal(brief.items.cost.currency, 'CNY');
  assert.equal(brief.items.cost.total, 60);
  assert.equal(brief.items.manufacturing.min_via_mm, 0.3);
  assert.match(brief.confirmed_sha256, /^[a-f0-9]{64}$/);
  await fill('整批裸板总预算', '55');
  await info.getByText(/重新确认/).first().waitFor();
  assert(await button(dialog, '自主探索').isDisabled());
  await dialog.locator('input[type=file]').setInputFiles({
    name: 'design-requirements.json', mimeType: 'application/json', buffer: readFileSync(file),
  });
  await info.getByText(/已导入草稿/).waitFor();
  assert.equal(await dialog.getByLabel('整批裸板总预算').inputValue(), '60');
  assert.equal(await info.getByText(/已确认/).count(), 0);
  await click('确认需求');
  await info.getByText(/已确认/).waitFor();
  await page.keyboard.press('Escape');
  await closed();
  await menu('AI 设计任务');
  await info.getByText(/已确认/).waitFor();
  await click('创建设计任务');
  const checks = dialog.getByRole('table', { name: '需求核对' });
  await checks.waitFor();
  assert.match(await checks.innerText(), /CNY 60/);
  const task = await request('task.next');
  assert.deepEqual(task.policy.brief, brief);
  assert.equal(task.baseline.requirements.confirmed, true);
  assert.equal(task.baseline.requirements.checks.find((c) => c.key === 'total').status, 'PENDING');
  assert.equal(task.baseline.requirements.checks.find((c) => c.key === 'layer_count').status, 'PASS');
  await shot('requirements-review');
  assert.deepEqual(errors, []);
});

test('AI 设计需求 · 未确认只试算，紧凑英文恢复草稿', async (t) => {
  const { request, page, menu, dialog, button, click, fill, shot, errors } = await launch(
    t,
    designTaskFixture,
  );
  await menu('AI 设计任务');
  await click('设计需求');
  await dialog.getByLabel('制造约束级别').selectOption('required');
  await fill('层数', '4');
  await dialog.getByLabel('功能约束级别').selectOption('required');
  await fill('多个名称用逗号分隔', 'IO, IO_B, IO_C, IO_D, IO_E');
  await click('检查需求');
  await dialog.locator('.brief-status').getByText(/6 项未提供/).waitFor();
  await page.evaluate(() =>
    localStorage.setItem(
      'pcbcraft.workbench.v1',
      JSON.stringify({ language: 'en', theme: 'dark' }),
    ),
  );
  await page.setViewportSize({ width: 940, height: 630 });
  await page.reload();
  await page.locator('.toolbar').getByRole('button', { name: 'AI design task' }).click();
  await dialog.locator('.brief-status').getByText(/6 unanswered/).waitFor();
  assert.equal(await dialog.getByLabel('Layers', { exact: true }).inputValue(), '4');
  assert(await button(dialog, 'Confirm brief').isDisabled());
  assert(await dialog.locator('.dt-setup').evaluate((e) => e.scrollWidth <= e.clientWidth));
  await shot('requirements-en-compact');
  await click('Explore automatically');
  await dialog.getByText('Draft brief · Trial only').waitFor();
  const task = await request('task.next');
  assert(task.next_actions.includes('confirm_requirements'));
  assert.equal(task.baseline.requirements.confirmed, false);
  assert.equal(task.baseline.requirements.checks.find((c) => c.key === 'layer_count').status, 'HOLD');
  assert.equal(await dialog.getByRole('button', { name: /^Adopt/ }).count(), 0);
  const summary = dialog.locator('.brief-evidence summary').filter({ hasText: 'Missing 4' });
  await summary.click();
  assert.match(await summary.locator('..').innerText(), /IO_B, IO_C, IO_D, IO_E/);
  assert.deepEqual(errors, []);
});

test('AI 设计需求 · 模板设置板框和叠层，板图任务继承工程需求', async (t) => {
  const { page, dialog, button, click, fill, menu, closed, request, shot, errors } = await launch(t);
  await page.setViewportSize({ width: 1440, height: 900 });
  await button(page.locator('.home-page'), '新建工程').click();
  await fill('工程名称', 'Starter');
  await click('设计需求 · 8 项未提供');
  await dialog.getByLabel('制造约束级别').selectOption('required');
  await fill('层数', '4');
  await dialog.getByLabel('机械约束级别').selectOption('required');
  await fill('板宽 (mm)', '36.2');
  await fill('板高 (mm)', '25.4');
  await fill('板厚 (mm)', '1.2');
  await click('检查需求');
  await dialog.locator('.brief-status').getByText(/6 项未提供/).waitFor();
  await shot('requirements-project');
  await click('返回工程模板');
  await dialog.getByText(/36.2 × 25.4 × 1.2 mm/).waitFor();
  assert(await dialog.getByLabel('铜层数').isDisabled());
  assert.equal(await dialog.getByLabel('铜层数').inputValue(), '4');
  await click('创建工程');
  await closed();
  await page.locator('.doc-tab').filter({ hasText: 'Starter.PcbDoc' }).click();
  const { documents } = await request('workspace.get');
  const board = documents.find((d) => d.kind === 'pcb');
  const sheet = documents.find((d) => d.kind === 'sch');
  assert.deepEqual(board.data.design_brief, sheet.data.design_brief);
  assert.equal(board.data.layers.length, 4);
  assert.equal(board.data.board_thickness_nm, 1_200_000);
  assert.equal(board.data.objects.find((o) => o.type === 'outline').w, 36_200_000);
  await menu('AI 设计任务');
  await dialog.locator('.brief-status').getByText(/6 项未提供/).waitFor();
  assert(await dialog.getByLabel('来自工程').isDisabled());
  assert.equal(await dialog.getByLabel('层数', { exact: true }).inputValue(), '4');
  assert.equal(await dialog.getByLabel('板厚 (mm)').inputValue(), '1.2');
  assert.deepEqual(errors, []);
});

for (const [state, expected] of [['required', 4], ['preference', 2]]) {
  test('AI 设计需求 · 原理图转板时继承并执行铜层设置 · ' + state, async (t) => {
    const { menu, dialog, apply, errors } = await launch(t, async (request) => {
      await installTestParts(request, ['R_0603']);
      await request('project.create', {
        template: 'sheet',
        name: 'Transfer',
        brief: {
          format: 'pcbcraft.requirements/1',
          items: { manufacturing: { state, layer_count: 4 } },
        },
      });
      await request('parts.place', { part_id: 'R_0603', reference: 'R1', value: '10k' });
    });
    await menu('更新至 PCB');
    const layers = dialog.getByLabel('铜层数');
    assert.equal(await layers.inputValue(), '4');
    assert.equal(await layers.isDisabled(), state === 'required');
    if (state === 'preference') await layers.selectOption('2');
    const board = await apply('生成 PCB');
    assert.equal(board.kind, 'pcb');
    assert.equal(board.data.layers.length, expected);
    assert.deepEqual(board.data.design_brief.items.manufacturing, { state, layer_count: 4 });
    assert.deepEqual(errors, []);
  });
}

test('版本对比按对象 ID 核对备注、摘要和修订', async (t) => {
  const { request, page, menu, dialog, click, shot, errors } = await launch(t, async (r) => {
    await r('document.new', { kind: 'pcb', name: 'Revision' });
    await r('board.outline', { w: 25_000_000, h: 18_000_000 });
    await r('document.save_as', { path: path.join(r.dir, 'Revision.PcbDoc') });
    await r('object.add_many', {
      objects: [
        {
          id: 'trace-power',
          type: 'track',
          net: 'VDD',
          x: 1e6,
          y: 2e6,
          x2: 8e6,
          y2: 2e6,
          layer: 'Top Layer',
          width: 400000,
        },
      ],
    });
  });
  await menu('版本对比');
  const report = await request('document.compare');
  const row = report.changes.find((c) => c.id === 'trace-power');
  assert.equal(row.kind, 'added');
  report.notes[row.key] = '检查载流量与过孔';
  report.changes = [];
  const upload = () =>
    dialog.locator('input[type=file]').setInputFiles({
      name: 'review.json',
      mimeType: 'application/json',
      buffer: Buffer.from(JSON.stringify(report)),
    });
  await dialog.locator('.rr-list button').first().waitFor();
  await upload();
  await dialog.getByText('已核对评审文件').waitFor();
  await dialog.getByLabel('筛选变更').fill('VDD');
  await dialog.getByText('0.4 mm', { exact: true }).waitFor();
  const note = dialog.getByLabel('评审备注');
  assert.equal(await note.inputValue(), report.notes[row.key]);
  await shot('revision-review');
  report.base_sha256 = report.current_sha256;
  await upload();
  await dialog.getByText(/两个版本不符/).waitFor();
  assert.equal(await note.inputValue(), report.notes[row.key]);
  await page.setViewportSize({ width: 940, height: 630 });
  await note.fill('补充复核');
  await shot('revision-hold');
  page.once('dialog', (d) => d.dismiss());
  await dialog.locator('footer').getByText('关闭', { exact: true }).click();
  assert.equal(await note.inputValue(), '补充复核');
  await click('导出报告');
  await dialog.locator('.revision-review [role=status]').filter({ hasText: /导出|保存到/ }).waitFor();
  assert.deepEqual(errors, []);
});

test('模型覆盖区分标称和缺少模型的器件并可定位', async (t) => {
  const { menu, dialog, click, shot, errors, closed } = await launch(t, async (r) => {
    await installTestParts(r, ['R_0603', 'STM32F405RGT6']);
    await r('document.new', { kind: 'sch', name: 'Reset' });
    await r('parts.place', { part_id: 'R_0603', reference: 'R1', value: '10k' });
    await r('parts.place', { part_id: 'STM32F405RGT6', reference: 'U1', x: 40e6 });
  });
  await menu('原理图电路仿真');
  await click('检查器件模型');
  await dialog.locator('.cs-coverage .cs-binding.nominal', { hasText: 'R1' }).waitFor();
  const component = dialog.locator('.cs-coverage .cs-binding', { hasText: 'U1' });
  await component.waitFor();
  assert.match(await component.textContent(), /需复核/);
  await component.scrollIntoViewIfNeeded();
  await shot('model-review');
  await component.click();
  await closed();
  assert.deepEqual(errors, []);
});

test('工程对比合并同一工程内已打开的图纸，拒绝过期评审', async (t) => {
  let source;
  const { dialog, menu, request, errors, shot } = await launch(t, async (r) => {
    const w = await r('project.create', { name: 'Array', template: 'multi_sheet' });
    const sheets = w.documents.filter((d) => d.kind === 'sch');
    source = sheets[0].id;
    await assert.rejects(r('document.compare', { scope: 'project' }), /保存/);
    for (const d of w.documents)
      await r('document.save_as', { document_id: d.id, path: path.join(r.dir, d.name) });
    for (const d of sheets)
      await r('object.add', {
        document_id: d.id,
        object: { id: 'flag1', type: 'text', x: 1e6, y: 1e6, text: 'Analog input' },
      });
  });
  await menu('版本对比');
  await dialog.locator('.rr-base select').selectOption('@project');
  await dialog.locator('.rr-list button').nth(2).waitFor();
  const report = await request('document.compare', { scope: 'project' });
  assert.equal(report.members.length, 4);
  assert.equal(report.changes.length, 3);
  assert.equal(new Set(report.changes.map((c) => c.key)).size, 3);
  await shot('revision-project');
  await request('document.save', { document_id: source });
  await assert.rejects(request('document.compare', { scope: 'project', review: report }), /两个版本/);
  assert.deepEqual(errors, []);
});

test('端点路径复核保留分支和孔深，更改端点后清空测量', async (t) => {
  const { menu, dialog, click, request, shot, errors } = await launch(t, async (r) => {
    await branchedPair(r);
    await r('object.add', { object: testPad('nEnd', 'LINK_N', 3_000_000, 1_500_000) });
  });
  const before = await request('document.get');
  await menu('设计规则');
  await click('差分与回流');
  await click('测量明细');
  const card = dialog.locator('.endpoint-paths').first();
  await card.locator('summary').click();
  const selects = card.locator('select');
  const check = card.getByRole('button', { name: '复核路径' });
  assert(await check.isDisabled());
  await selects.nth(0).selectOption('pin1');
  await selects.nth(1).selectOption('end');
  await selects.nth(2).selectOption('pin2');
  await selects.nth(3).selectOption('pin2');
  assert(await check.isDisabled());
  await selects.nth(3).selectOption('nEnd');
  await check.click();
  await card.locator('[aria-live], [role=alert]').waitFor();
  assert.match(await card.innerText(), /端点线长差/);
  assert.match(await card.innerText(), /分支 1/);
  assert.equal(await card.locator('tbody tr').first().locator('td').nth(4).textContent(), '1');
  await card.evaluate((el) => el.scrollIntoView({ block: 'center' }));
  await shot('endpoint-branches');
  await selects.nth(0).selectOption('pin3');
  assert.equal(await card.locator('[aria-live]').count(), 0);
  assert.deepEqual(await request('document.get'), before);
  assert.deepEqual(errors, []);
});

test('外部模型预检仅作静态核对，保留物理行号并拒绝参数调用', async (t) => {
  const { menu, dialog, request, shot, errors } = await launch(t, async (r) => {
    await installTestParts(r, ['R_0603']);
    await r('document.new', { kind: 'sch', name: 'Bias' });
    await r('parts.place', { part_id: 'R_0603', reference: 'R1', value: '10k' });
  });
  const before = await request('document.get');
  await menu('原理图电路仿真');
  const card = dialog.locator('.cs-external');
  await card.locator('summary').click();
  const source =
    '* Resistor\n.subckt Bias 1\n+ 2\nXpart 1 2 Inner\n.ends\n.subckt Inner A B\nR1 A B 10k\n.ends\n';
  const load = (body) =>
    card.locator('input[type=file]').setInputFiles({
      name: 'Bias.lib',
      mimeType: 'text/plain',
      buffer: Buffer.from(body),
    });
  await load(source);
  await card.getByText('结构支持').waitFor();
  assert.match(await card.innerText(), /引脚匹配 2 \/ 2/);
  await card.getByLabel('入口名称').fill('Bias');
  assert.equal(await card.locator('.cs-model-check').count(), 0);
  await load(source.replace('Inner\n', 'Inner PARAMS: R=10k\n'));
  await card.getByText(/第 4 行.*带参数的子电路调用/).waitFor();
  await card.evaluate((el) => el.scrollIntoView({ block: 'center' }));
  await shot('model-preflight');
  const check = await request('sheet.model_preflight', { reference: 'R1', source });
  assert.equal(check.structural_support, true);
  assert.equal(check.simulated, false);
  assert.equal(check.reviewed, false);
  assert.equal(JSON.stringify(check).includes('Xpart'), false);
  assert.deepEqual(await request('document.get'), before);
  assert.deepEqual(errors, []);
});
