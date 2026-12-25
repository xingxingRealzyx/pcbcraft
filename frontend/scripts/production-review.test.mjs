import { engine, installTestParts, populateFixture } from './design-engine.mjs';
import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { mkdtempSync, mkdirSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';

const root = fileURLToPath(new URL('../', import.meta.url));
// Concurrent UI runs have different dependency lists. A shared Vite cache
// can invalidate the optimized modules underneath an active browser.
const cacheDir = mkdtempSync(path.join(tmpdir(), 'pcbcraft-production-vite-'));
after(() => rmSync(cacheDir, { recursive: true, force: true }));

// Manufacturing uses two real, library-backed devices from the schematic.
// Rotate both so pins 1 and 2 form parallel supply and signal connections.
async function productionBoard(request) {
  await installTestParts(request, ['R_0603', 'LED_0603']);
  await request('document.new', { kind: 'sch', name: 'Production' });
  await request('parts.place', { part_id: 'R_0603', reference: 'R1', value: '10k' });
  await request('parts.place', { part_id: 'LED_0603', reference: 'D1', value: 'LED' });
  const sheet = await request('document.get');
  await request('object.add_many', {
    objects: sheet.data.objects.flatMap((o) =>
      o.pins.map((pin) => ({
        type: 'net_label',
        name: pin.number === '1' ? '+3V3' : 'CLK',
        x: pin.x + o.x,
        y: pin.y + o.y,
      })),
    ),
  });
  await request('sheet.to_pcb');
  await request('board.outline', { w: 20000000, h: 12000000, board_thickness_nm: 1600000 });
  const board = await request('document.get');
  await request('object.update_many', {
    updates: board.data.objects
      .filter((o) => o.type === 'footprint')
      .map((o) => ({
        id: o.id,
        changes: { x: o.name === 'R1' ? -5000000 : 5000000, y: 0, rotation: 90 },
      })),
  });
  const placed = await request('document.get');
  const layer = 'Top Layer';
  const traces = ['+3V3', 'CLK'].map((net) => {
    const pads = placed.data.objects.filter((o) => o.type === 'pad' && o.net === net);
    assert.equal(pads.length, 2);
    const [from, to] = pads;
    return {
      type: 'track',
      net,
      layer,
      x: from.x,
      y: from.y,
      x2: to.x,
      y2: to.y,
      width: net === 'CLK' ? 200000 : 700000,
    };
  });
  await request('object.add_many', {
    objects: [
      ...traces,
      {
        id: 'v',
        type: 'via',
        x: 0,
        y: -3800000,
        diameter: 600000,
        drill: 300000,
        net: 'GND',
        layer,
      },
    ],
  });
  assert.equal((await request('parts.audit')).counts.baseline, 2);
}

async function engineeringBoard(request) {
  await request('document.new', { kind: 'pcb', name: 'Production' });
  await request('board.outline', { w: 20000000, h: 12000000, board_thickness_nm: 1600000 });
  const layer = 'Top Layer';
  const trace = (net, y, width) => [
    { id: net, type: 'track', net, x: -5000000, y, x2: 5000000, y2: y, width, layer },
    ...[-5000000, 5000000].map((x, i) => ({
      id: net + i,
      name: net + '-' + i,
      type: 'pad',
      shape: 'rect',
      w: 600000,
      h: 600000,
      net,
      x,
      y,
      layer,
    })),
  ];
  await populateFixture(request, {
    objects: [
      ...trace('+3V3', -2000000, 1000000),
      ...trace('CLK', 2000000, 200000),
      {
        id: 'chip',
        type: 'footprint',
        name: 'U1',
        x: -5000000,
        y: -2000000,
        w: 2000000,
        h: 3000000,
        value: 'CPU',
        library: 'QFN',
        layer,
      },
      {
        id: 'd1',
        type: 'footprint',
        name: 'D1',
        x: 5000000,
        y: 2000000,
        w: 1500000,
        h: 2000000,
        value: 'LED',
        library: '0603',
        layer,
      },
      { id: 'v', type: 'via', x: 0, y: 0, diameter: 600000, drill: 300000, net: 'GND', layer },
    ],
  });
}

async function harness(t, fixture) {
  const dir = mkdtempSync(path.join(tmpdir(), 'pcbcraft-production-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const request = engine(t);
  await fixture(request);
  const doc = await request('document.get');
  const server = await createServer({
    root,
    cacheDir,
    logLevel: 'error',
    optimizeDeps: { include: ['react', 'react-dom/client'] },
    plugins: [
      {
        name: 'test-production',
        resolveId(id) {
          if (id === '/production-react.js') return id;
        },
        load(id) {
          if (id === '/production-react.js')
            return "export {createElement} from 'react';export {createRoot} from 'react-dom/client'";
        },
      },
    ],
    server: { host: '127.0.0.1', port: 0, strictPort: false, hmr: false },
  });
  await server.listen();
  t.after(() => server.close());
  const browser = await chromium.launch({
    executablePath: process.env.PCBC_CHROMIUM || undefined,
    args: ['--enable-unsafe-swiftshader', '--enable-webgl'],
  });
  t.after(() => browser.close());
  const page = await browser.newPage({ viewport: { width: 1360, height: 820 } });
  page.setDefaultTimeout(12000);
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  await page.exposeFunction('native', request);
  await page.route('**/production.html', (route) =>
    route.fulfill({
      contentType: 'text/html',
      body: '<html lang="zh" data-theme="light"><body><div id="root"></div></body></html>',
    }),
  );
  await page.goto(server.resolvedUrls.local[0] + 'production.html');
  await page.evaluate(
    async ({ doc, dir }) => {
      window.__TAURI_INTERNALS__ = {
        invoke: async (cmd, args) =>
          cmd === 'design_request'
            ? window.native(args.method, args.params)
            : cmd === 'file_dialog'
              ? dir
              : 1,
        transformCallback: () => 1,
        unregisterCallback() {},
      };
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
      await import('/src/style.css');
      await import('/src/workbench.css');
      const { createElement, createRoot } = await import('/production-react.js');
      const { BoardOutputs } = await import('/src/BoardOutputs.tsx');
      const { default: Engineering } = await import('/src/Engineering.tsx');
      const { default: SimulationPanel } = await import('/src/SimulationPanel.tsx');
      const { default: BoardStudio } = await import('/src/BoardStudio.tsx');
      const root = createRoot(document.getElementById('root'));
      window.display = (screen, props = {}) => {
        const close = () => root.render(null);
        root.render(
          createElement(
            { fab: BoardOutputs, sim: SimulationPanel, studio: BoardStudio, eng: Engineering }[
              screen
            ],
            {
              key: screen,
              doc,
              close,
              onClose: close,
              locate() {},
              openClasses() {},
              selected: [],
              notify() {},
              refresh: async () => {},
              ...props,
            },
          ),
        );
      };
    },
    { doc, dir },
  );
  const click = (name) => page.getByRole('button', { name, exact: true }).click();
  const open = (screen, props) =>
    page.evaluate(([screen, props]) => window.display(screen, props), [screen, props]);
  const shot = async (name) => {
    if (!process.env.PCBC_UI_SCREENSHOTS) return;
    mkdirSync(process.env.PCBC_UI_SCREENSHOTS, { recursive: true });
    await page.screenshot({ path: path.join(process.env.PCBC_UI_SCREENSHOTS, name + '.png') });
  };

  return { page, open, click, dir, doc, request, errors, shot };
}

test(
  'native manufacturing preview, shared finish, atomic release, comparison and missing-model editing',
  { timeout: 100000 },
  async (t) => {
    const { page, open, click, dir, doc, request, errors, shot } = await harness(
      t,
      productionBoard,
    );
    await open('fab');
    await click('运行预检');
    await page.locator('.fab-pass').waitFor();
    assert.deepEqual(readdirSync(dir), []);
    await click('Gerber 图层');
    await click('F.Cu');
    await page.locator('.fab-legend').filter({ hasText: '闪绘' }).waitFor();
    assert.ok(
      await page
        .locator('.fab-preview canvas')
        .evaluate(
          (c) =>
            new Set(
              new Uint32Array(c.getContext('2d').getImageData(0, 0, c.width, c.height).data.buffer),
            ).size > 3,
        ),
    );
    await shot('fab-copper');
    await click('钻孔与槽孔');
    await page.locator('.fab-legend').filter({ hasText: '0.3 mm' }).waitFor();
    await click('钢网开口');
    await page.locator('.fab-legend').filter({ hasText: '闪绘 4' }).waitFor();
    await click('贴装坐标');
    await page.getByText('R_0603', { exact: true }).waitFor();
    await click('物料清单');
    await page.getByText('10k', { exact: true }).waitFor();
    await click('阻焊与丝印');
    await click('白色');
    await page.getByText(/白色 · 黑色丝印/).waitFor();
    await page.waitForFunction(() => {
      const c = document.querySelector('.fab-preview canvas');
      const pixel = c.getContext('2d').getImageData(c.width * 0.47, c.height * 0.47, 1, 1).data;
      return pixel[0] > 224 && pixel[1] > 224;
    });
    await shot('fab-finish');
    await open('studio');
    await page.getByText('白色 · 黑色丝印').waitFor();
    await click('红色');
    await open('fab', { initialPage: 'mask' });
    await page.getByText(/红色 · 白色丝印/).waitFor();
    await click('交付清单');
    await page.getByText('已生成 0', { exact: true }).waitFor();
    await click('Board-B_Cu.gbr');
    await page.getByRole('button', { name: 'B.Cu', exact: true, pressed: true }).waitFor();
    await click('交付清单');
    const release = page.getByRole('button', { name: '生成交付包' });
    await click('生成交付包');
    await page.getByText(/已生成交付包/).waitFor();
    const out = path.join(dir, readdirSync(dir)[0]);
    const manifest = JSON.parse(readFileSync(path.join(out, 'manifest.json'), 'utf8'));
    assert.equal(manifest.revision, doc.revision);
    assert.deepEqual([...new Set(manifest.items.map((item) => item.kind))].sort(), [
      'bom',
      'drill',
      'gerber',
      'position',
    ]);
    for (const item of manifest.items)
      assert.equal(
        createHash('sha256')
          .update(readFileSync(path.join(out, item.name)))
          .digest('hex'),
        item.sha256,
      );
    assert.equal(manifest.block_warnings, true);
    await page.getByText('错误和警告均阻止交付').waitFor();
    assert.equal(await page.getByLabel('警告阻止交付').count(), 0);
    await page.getByLabel('制造配置').selectOption('jlcpcb');
    assert(await release.isDisabled());
    await click('单项输出');
    for (const format of ['gerber', 'drill', 'position']) {
      await page.getByLabel('输出格式').selectOption(format);
      await page.getByText('错误和警告均阻止导出').waitFor();
      assert.equal(await page.getByLabel('DRC 存在错误时停止导出').count(), 0);
    }
    await shot('fab-strict-export');
    await page.getByLabel('输出格式').selectOption('step');
    await page.getByLabel('DRC 存在错误时停止导出').uncheck();
    const boardPath = path.join(dir, 'Production.PcbDoc');
    await request('document.save', { path: boardPath });
    const savedDoc = await request('document.get');
    assert.ok(savedDoc.path);
    await open('sim', { doc: savedDoc });
    await page.getByLabel('计算后端').selectOption('cpu');
    await page.getByLabel('仿真类型').selectOption('board');
    await click('运行仿真');
    await page.locator('.board-review').waitFor();
    await click('覆盖缺项');
    await click('＋ D1');
    assert(await page.getByRole('button', { name: '运行仿真' }).isDisabled());
    await page.getByLabel('功耗 W', { exact: true }).last().fill('0.50');
    await page.getByLabel('功耗来源').last().fill('datasheet');
    await click('运行仿真');
    await page.locator('.board-review').waitFor();
    await open('fab');
    await page.locator('.fab-workspace').waitFor();
    await open('sim', { doc: savedDoc, focus: 'compare' });
    const maps = page.locator('.sim-twins .sim-map canvas');
    await maps.nth(1).waitFor();
    await maps.first().hover();
    const range = await page.locator('.sim-compare .sim-scale').allTextContents();
    assert.equal(range[0], range[1]);
    assert.equal(await page.locator('.sim-map small').filter({ hasText: '取样' }).count(), 2);
    await shot('sim-compare');
    await click('仿真结果');
    await click('供电');
    await page.getByLabel('减少宽度变化并复算温升').check();
    await click('预览优化');
    await page.getByText('宽度变化', { exact: true }).waitFor();
    assert(await page.getByRole('button', { name: '应用并复算' }).isDisabled());
    await shot('sim-continuity');
    await page.evaluate(() => {
      document.documentElement.lang = 'en';
      document.documentElement.dataset.theme = 'dark';
    });
    await open('fab', { initialPage: 'mask' });
    await click('Matte green');
    await page.getByText(/Matte green · White ink/).waitFor();
    await page.waitForFunction(() => {
      const c = document.querySelector('.fab-preview canvas');
      const pixel = c.getContext('2d').getImageData(c.width * 0.47, c.height * 0.47, 1, 1).data;
      return pixel[0] === 39 && pixel[1] === 93;
    });
    await shot('fab-dark');
    await open('sim', { doc: savedDoc, focus: 'power', powerNet: '+3V3' });
    assert(await page.getByLabel('Reduce width changes and recompute temperature').isChecked());
    await page.getByLabel('Analysis', { exact: true }).waitFor();
    await page.getByRole('button', { name: 'Preview optimization' }).waitFor();
    await shot('sim-dark');
    assert.equal((await request('document.get')).revision, doc.revision);
    await open('fab');
    await request('document.close');
    await request('document.open', { path: boardPath });
    const reopened = await request('document.get');
    assert.notEqual(reopened.id, doc.id);
    await open('sim', { doc: reopened, focus: 'compare' });
    await maps.nth(1).waitFor();
    assert.equal(
      await page.locator('.sim-twins :checked').filter({ hasText: 'Historical' }).count(),
      2,
    );
    const fingerprints = await page
      .locator('.sim-twins small[title]')
      .evaluateAll((list) => list.map((el) => el.title));
    assert.equal(fingerprints.length, 2);
    assert.notEqual(fingerprints[0], fingerprints[1]);
    await click('Results');
    assert(await page.getByRole('button', { name: 'Export report' }).isDisabled());
    await click('Compare cases');
    const stats = await page.evaluate(async (path) => {
      const { readCases, saveCases } = await import('/src/simulationArchive.ts');
      const rows = await readCases(path);
      const status = await saveCases(path, [{ ...rows[0], name: '0'.repeat(25 * 1024 * 1024) }]);
      return {
        status,
        count: (await readCases(path)).length,
        other: (await readCases(path + '2')).length,
      };
    }, reopened.path);
    assert.deepEqual(stats, { status: 'oversize', count: 2, other: 0 });
    await click('Clear history');
    await click('Confirm deletion');
    await page.getByText(/At least two simulations/).waitFor();
    assert.equal(
      await page.evaluate(
        async (p) => (await (await import('/src/simulationArchive.ts')).readCases(p)).length,
        reopened.path,
      ),
      0,
    );

    assert.deepEqual(errors, []);
  },
);
async function checkPairColors(page) {
  await page.waitForFunction(() => {
    const c = document.querySelector('.eng-plot canvas');
    if (!c) return false;
    const pixels = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
    return [[255, 153, 131], [117, 216, 244]].every(([r, g, b]) =>
      pixels.some((v, i) => !(i % 4) && v === r && pixels[i + 1] === g && pixels[i + 2] === b),
    );
  });
}

test(
  'engineering preview uses the native tuned traces, differential geometry, copper fill, autoroute and stackup',
  { timeout: 90000 },
  async (t) => {
    const { page, open, click, doc, request, errors, shot } = await harness(t, engineeringBoard);
    const labelled = (name) => page.getByLabel(name, { exact: true });
    const preview = page.getByRole('button', { name: '试算', exact: true });
    const apply = page.getByRole('button', { name: '应用', exact: true });
    const checkPlot = async () => {
      await page.waitForFunction(() => {
        const c = document.querySelector('.eng-plot canvas');
        if (!c) return false;
        const pixels = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
        return pixels.some((value, i) => i % 4 === 0 && value >= 250 && pixels[i + 1] < 150);
      });
    };
    await open('eng', { initialMode: 'tune', selected: ['CLK'] });
    await labelled('目标总长').waitFor();
    assert(await preview.isDisabled());
    await labelled('目标总长').fill('12');
    await preview.click();
    await checkPlot();
    await page.getByText(/蛇形折返/).waitFor();
    await shot('engineering-tune');
    assert.equal((await request('document.get')).revision, doc.revision);
    await labelled('目标总长').fill('13');
    assert(await apply.isDisabled());
    assert.equal(await page.locator('.eng-plot canvas').count(), 0);
    await preview.click();
    await checkPlot();
    await apply.click();
    await page.locator('.eng-panel').waitFor({ state: 'hidden' });
    assert.equal((await request('document.get')).revision, doc.revision + 1);
    await request('document.undo');
    await request('object.remove_many', { ids: ['CLK', '+3V3'] });
    const base = await request('document.get');
    await open('eng', { doc: base, initialMode: 'route_pair' });
    await labelled('正端起点').waitFor();
    assert(await preview.isDisabled());
    for (const [key, value] of Object.entries({
      正端起点: 'CLK0',
      正端终点: 'CLK1',
      负端起点: '+3V30',
      负端终点: '+3V31',
    }))
      await labelled(key).selectOption(value);
    await preview.click();
    await page.getByText(/线长差/).waitFor();
    await checkPairColors(page);
    await click('整板');
    await shot('engineering-pair');
    await click('自动布线');
    await preview.click();
    await checkPlot();
    await page
      .getByRole('status')
      .filter({ hasText: /试布 2 条，完成 2 条/ })
      .waitFor();
    await click('覆铜');
    await labelled('网络').fill('CLK');
    await preview.click();
    await checkPlot();
    await page.getByText(/有效填充三角形/).waitFor();
    await shot('engineering-fill');
    await click('叠层与阻抗');
    await labelled('微带横截面').waitFor();
    await labelled('铜厚').fill('0.07');
    await click('计算');
    await page.getByText(/70 µm/).waitFor();
    await shot('engineering-stack');
    assert.equal((await request('document.get')).revision, base.revision);
    assert.deepEqual(errors, []);
  },
);

test(
  'JLCPCB archive, SMT review, stale settings and previous manifest',
  { timeout: 60000 },
  async (t) => {
    const { page, open, click, dir, errors, shot } = await harness(t, productionBoard);
    await open('fab');
    await page.getByLabel('制造配置').selectOption('jlcpcb');
    await page.getByLabel('交付范围').selectOption('smt');
    await click('运行预检');
    await page.getByText(/反解析一致/).waitFor();
    await page.getByText(/交付已阻止/).waitFor();
    await page.locator('summary').filter({ hasText: '贴装策略' }).click();
    await page.getByLabel('位号', { exact: true }).selectOption('D1');
    await page.getByLabel('顶视补偿角 °').fill('0');
    await page.getByLabel('极性焊盘 ID').fill('1');
    await click('运行预检');
    await page.locator('.fab-pass').waitFor();
    assert.deepEqual(readdirSync(dir), []);
    await shot('jlc-preflight');
    await page.getByLabel('交付范围').selectOption('pcb');
    await page.getByLabel('交付范围').selectOption('smt');
    await page.getByText(/1 修正/).waitFor();
    assert.equal(await page.locator('.fab-result').count(), 0);
    await click('贴装坐标');
    await page.getByText('Mid X / mm').waitFor();
    await page.getByText('2 个贴装 · 0 个已排除').waitFor();
    await click('交付清单');
    await click('TopCopper.gbr');
    await page.locator('.fab-legend').filter({ hasText: '闪绘' }).waitFor();
    await click('交付清单');
    await click('生成交付包');
    await page.getByText(/已生成交付包/).waitFor();
    const pathToManifest = path.join(dir, readdirSync(dir)[0], 'manifest.json');
    const m = JSON.parse(readFileSync(pathToManifest, 'utf8'));
    assert.equal(m.manufacturing.geometry.holes, 1);
    assert.equal(m.items.length, 9);
    assert(m.items.every((v) => /^(PCB|SMT|Assembly|Reports)\//.test(v.name)));
    await page.evaluate((path) => {
      const api = window.__TAURI_INTERNALS__;
      const invoke = api.invoke;
      api.invoke = (cmd, args) => (cmd === 'file_dialog' ? path : invoke(cmd, args));
    }, pathToManifest);
    await click('选择上版清单');
    assert(await page.getByRole('button', { name: '生成交付包' }).isDisabled());
    await click('运行预检');
    await page.getByText(/板图一致/).waitFor();
    await shot('jlc-compare');
    await click('查看工艺');
    await page.getByLabel('生产阻焊').selectOption('blue');
    await click('运行预检');
    await page.locator('.fab-pass').waitFor();
    await click('交付清单');
    await page.getByText(/工艺或贴装变更/).waitFor();
    await click('查看工艺');
    const settings = page.locator('details').filter({ hasText: '贴装策略' });
    if (!(await settings.evaluate((s) => s.open))) await settings.locator('summary').click();
    await page.getByLabel('位号', { exact: true }).selectOption('R1');
    await page.getByLabel('从两张表中排除').check();
    await click('运行预检');
    await page.locator('.fab-pass').waitFor();
    await click('物料清单');
    await page.getByText('1 个贴装 · 1 个已排除').waitFor();
    await page.getByText('手动排除', { exact: true }).waitFor();
    await page.setViewportSize({ width: 940, height: 630 });
    await page.evaluate(() => {
      document.documentElement.lang = 'en';
      document.documentElement.dataset.theme = 'dark';
    });
    await open('fab');
    await click('Review process');
    await page.getByText(/Geometry matched/).waitFor();
    await page.getByText(/Passed · 0 errors/).waitFor();
    await page.locator('.fab-content').evaluate((el) => {
      el.scrollTop = 0;
    });
    await shot('jlc-dark');
    assert(
      await page.locator('.fab-content').evaluate((el) => el.scrollWidth <= el.clientWidth + 1),
    );
    assert.deepEqual(errors, []);
  },
);

test('JLCPCB drill-to-mask review tracks exact limits, language and edits', { timeout: 60000 }, async (t) => {
  let padId;
  const { page, open, click, dir, errors, shot } = await harness(t, async (request) => {
    await productionBoard(request);
    const { data } = await request('document.get');
    const r = data.objects.find((o) => o.type === 'footprint' && o.name === 'R1');
    const pad = data.objects.find((o) => o.type === 'pad' && o.parent === r.id);
    padId = pad.id;
    const halfWidth = (pad.rotation % 180 ? pad.h : pad.w) / 2;
    const expansion = pad.solder_mask_margin ?? data.rules?.solder_mask_margin ?? 0;
    // Place on the trace, with exactly 75 µm from drill wall to mask edge.
    await request('object.update', {
      id: 'v',
      changes: { net: pad.net, x: pad.x + halfWidth + expansion + 225000, y: pad.y },
    });
  });
  await page.setViewportSize({ width: 1100, height: 720 });
  await page.evaluate(() =>
    window.display('fab', {
      locate(d) {
        window.maskTargets = d.object_ids;
      },
    }),
  );
  await page.getByLabel('制造配置').selectOption('jlcpcb');
  const gap = page.getByLabel('钻孔至贴片开窗 / µm');
  assert.equal(await gap.inputValue(), '');
  await page.getByLabel('表面处理').selectOption('osp');
  await shot('mask-off');
  await gap.selectOption('100000');
  await click('运行预检');
  const warning = page.locator('li.warn').filter({ hasText: 'VIA_MASK_CLEARANCE' });
  await warning.waitFor();
  assert.match(await warning.innerText(), /R1\.\d+ · F\.Mask · .*75 µm.*100 µm/);
  await warning.getByRole('button', { name: '定位' }).click();
  assert.deepEqual(await page.evaluate(() => window.maskTargets), ['v', padId]);
  await page.getByText(/100 µm · 1 处不足/).waitFor();
  await page.locator('.fab-warning').first().waitFor();
  await page.evaluate(() => { document.documentElement.dataset.theme = 'dark'; });
  await warning.scrollIntoViewIfNeeded();
  await shot('mask-warning');
  await page.setViewportSize({ width: 940, height: 630 });
  await page.evaluate(() => { document.documentElement.lang = 'en'; });
  await open('fab');
  await page.getByText(/Drill to SMD mask gap 75 µm .*100 µm/).waitFor();
  await click('Release package');
  await page.getByText('Errors and warnings block release').waitFor();
  assert(await page.getByRole('button', { name: 'Generate package' }).isDisabled());
  assert(await page.locator('.fab-content').evaluate((el) => el.scrollWidth <= el.clientWidth + 1));
  assert.deepEqual(readdirSync(dir), []);
  await page.getByText('On hold · 0 errors · 1 warning', { exact: true }).waitFor();
  await shot('fab-strict-release');
  await click('Review process');
  const limit = page.getByLabel('Drill to SMD mask / µm');
  await limit.selectOption('75000');
  assert.equal(await warning.count(), 0);
  assert.equal(await page.locator('.fab-result').count(), 0);
  await click('Run preflight');
  await page.getByText(/75 µm · 0 below limit/).waitFor();
  await page.getByText(/Surface vias 1 \/ Openings 4/).waitFor();
  await page.locator('.fab-pass').waitFor();
  await shot('mask-pass');
  assert(await page.locator('.fab-content').evaluate((el) => el.scrollWidth <= el.clientWidth + 1));
  await limit.selectOption('');
  await click('Run preflight');
  await page.locator('.fab-pass').waitFor();
  assert.equal(await page.getByText(/below limit/).count(), 0);
  assert.deepEqual(errors, []);
  assert.deepEqual(readdirSync(dir), []);
});

test('paired detour is a preview of both legal legs, or no edit at all', { timeout: 90000 }, async (t) => {
  const { page, open, click, doc, request, errors, shot } = await harness(t, async (send) => {
    await send('document.new', { kind: 'pcb' });
    await send('board.outline', { w: 32000000, h: 24000000 });
    const pad = (id, net, x, y, w = 250000, h = 240000) => ({
      type: 'pad', id, net, x, y, w, h, layer: 'Top Layer', shape: 'rect',
    });
    await send('object.add_many', {
      objects: [
        pad('p1', 'D+', -10000000, 200000),
        pad('p2', 'D+', 10000000, 200000),
        pad('n1', 'D-', -10000000, -200000),
        pad('n2', 'D-', 10000000, -200000),
        pad('obstacle', 'CLK', 0, 0, 4000000, 5000000),
      ],
    });
    await send('document.rules', {
      rules: { clearance: 120000, min_track_width: 150000, preferred_track_width: 200000 },
    });
  });
  const pair = { initialMode: 'route_pair', selected: ['p1', 'p2', 'n1', 'n2'] };
  await open('eng', pair);
  const apply = page.getByRole('button', { name: '应用', exact: true });
  assert(await apply.isDisabled());
  await click('试算');
  await page.getByRole('status').filter({ hasText: /成对绕障.*线长差 0 mm/ }).waitFor();
  await page.getByText(/目标间距 0.2 mm/).waitFor();
  await checkPairColors(page);
  assert.deepEqual(await request('document.get'), doc);
  await shot('paired-detour');
  await page.getByLabel('线边间距', { exact: true }).fill('0.25');
  assert(await apply.isDisabled());
  assert.equal(await page.locator('.eng-plot').count(), 0);
  await page.getByLabel('线边间距', { exact: true }).fill('0.2');
  await click('试算');
  await apply.click();
  await page.locator('.eng-panel').waitFor({ state: 'hidden' });
  assert.equal((await request('board.drc')).unconnected_count, 0);
  await request('document.undo');
  await page.evaluate(() => {
    document.documentElement.lang = 'en';
    document.documentElement.dataset.theme = 'dark';
  });
  await page.setViewportSize({ width: 850, height: 640 });
  await open('eng', { ...pair, doc: await request('document.get') });
  await click('Preview');
  await page.getByText(/Coupled detour.*skew 0 mm/).waitFor();
  await shot('paired-detour-compact');
  await page.getByText('Close', { exact: true }).click();
  await page.locator('.eng-panel').waitFor({ state: 'hidden' });
  await request('object.update', { id: 'obstacle', changes: { h: 23000000 } });
  const sealed = await request('document.get');
  await open('eng', { ...pair, doc: sealed });
  await click('Preview');
  await page.getByRole('alert').filter({ hasText: /No paired route found/ }).waitFor();
  assert(await page.getByRole('button', { name: 'Apply', exact: true }).isDisabled());
  await shot('paired-detour-blocked');
  assert.deepEqual(await request('document.get'), sealed);
  assert.deepEqual(errors, []);
});

test(
  'length tuning uses the current slider, direction and document, and discards invalid previews',
  { timeout: 60000 },
  async (t) => {
    const { page, open, click, doc, request, errors, shot } = await harness(t, engineeringBoard);
    await page.evaluate(() => {
      document.documentElement.dataset.theme = 'dark';
    });
    await open('eng', { initialMode: 'tune', selected: ['CLK'] });
    const apply = page.getByRole('button', { name: '应用', exact: true });
    const position = page.getByRole('slider', { name: '蛇形位置' });
    const target = page.getByLabel('目标总长', { exact: true });
    await page.getByLabel('实时试算').check();
    await target.fill('14.5');
    await page.getByText(/蛇形折返 2 次.*实际长度 14.5 mm/).waitFor();
    assert(await apply.isEnabled());
    // ResizeObserver paints after React inserts the canvas. Reject both the
    // browser's blank 300×150 default and any pixels from the previous trial.
    async function paintedPreview(previous = '') {
      const frame = await page.waitForFunction((last) => {
        const canvas = document.querySelector('.eng-plot canvas');
        if (!canvas || canvas.width !== 2 * canvas.clientWidth) return false;
        const { width, height } = canvas;
        const pixels = canvas.getContext('2d').getImageData(0, 0, width, height).data;
        if (!pixels.some((channel, i) => i % 4 === 3 && channel > 0)) return false;
        const next = canvas.toDataURL();
        return next !== last && next;
      }, previous);
      return frame.jsonValue();
    }
    const centered = await paintedPreview();
    await position.focus();
    await position.press('Home');
    assert(await apply.isDisabled());
    await page.getByText(/蛇形折返 2 次/).waitFor();
    const left = await paintedPreview(centered);
    await position.press('End');
    await target.fill('15');
    await target.fill('13');
    await page.getByText(/蛇形折返 1 次.*实际长度 13 mm/).waitFor();
    await paintedPreview(left);
    assert.equal(await position.inputValue(), '100');
    await shot('positioned-meander');
    await target.fill('5');
    assert(await apply.isDisabled());
    await page.getByText('目标长度必须大于原长。', { exact: true }).waitFor();
    assert.equal(await page.locator('.eng-plot canvas').count(), 0);
    assert.deepEqual(await request('document.get'), doc);
    await target.fill('14');
    await apply.click();
    await page.locator('.eng-panel').waitFor({ state: 'hidden' });
    const after = await request('document.get');
    assert.equal(after.revision, doc.revision + 1);
    const tuned = after.data.objects.filter((o) => o.tuned);
    assert(tuned.length >= 9);
    assert(
      Math.abs(tuned.reduce((len, o) => len + Math.hypot(o.x - o.x2, o.y - o.y2), 0) - 14000000) <=
        1,
    );
    await request('document.undo');
    assert.deepEqual((await request('document.get')).data, doc.data);
    assert.deepEqual(errors, []);
  },
);

test(
  'paired layer detour previews both transitions, invalidates dimensions, then commits exactly four vias',
  { timeout: 60000 },
  async (t) => {
    const { page, open, click, doc, request, errors, shot } = await harness(t, async (send) => {
      await send('document.new', { kind: 'pcb' });
      await send('board.outline', { w: 32000000, h: 20000000 });
      const pad = (id, net, x, y, w = 240000, h = 210000, layer = 'Top Layer') => ({
        id,
        type: 'pad',
        net,
        x,
        y,
        w,
        h,
        layer,
        shape: 'rect',
      });
      await send('object.add_many', {
        objects: [
          pad('p1', 'P', -12000000, 200000),
          pad('p2', 'P', 12000000, 200000),
          pad('n1', 'N', -12000000, -200000),
          pad('n2', 'N', 12000000, -200000),
          pad('wall', 'X', 0, 0, 3000000, 19800000),
        ],
      });
      await send('document.rules', { rules: { clearance: 120000, min_track_width: 150000 } });
    });
    const route = { initialMode: 'route_pair', selected: ['p1', 'p2', 'n1', 'n2'] };
    await open('eng', route);
    await page.getByLabel('换层绕障', { exact: true }).check();
    await click('试算');
    await page
      .getByRole('status')
      .filter({ hasText: /跨层绕障.*F.Cu → B.Cu → F.Cu.*4 过孔.*线长差 0 mm/ })
      .waitFor();
    await checkPairColors(page);
    await shot('paired-layer-detour');
    const drill = page.getByLabel('过孔孔径', { exact: true });
    await drill.fill('0.7');
    const apply = page.getByRole('button', { name: '应用', exact: true });
    assert(await apply.isDisabled());
    assert.equal(await page.locator('.eng-plot canvas').count(), 0);
    await drill.fill('0.3');
    await click('试算');
    assert.deepEqual(await request('document.get'), doc);
    await apply.click();
    await page.locator('.eng-panel').waitFor({ state: 'hidden' });
    const result = await request('document.get');
    assert.equal(result.data.objects.filter((o) => o.type === 'via').length, 4);
    assert.equal((await request('board.drc')).unconnected_count, 0);
    await request('document.undo');
    await request('object.add', {
      object: {
        type: 'pad',
        id: 'back',
        net: 'X2',
        layer: 'B.Cu',
        shape: 'rect',
        x: 0,
        y: 0,
        w: 2000000,
        h: 19800000,
      },
    });
    const blocked = await request('document.get');
    await page.evaluate(() => {
      document.documentElement.lang = 'en';
      document.documentElement.dataset.theme = 'dark';
    });
    await page.setViewportSize({ width: 750, height: 620 });
    await open('eng', { ...route, doc: blocked });
    await page.getByLabel('Layer detour', { exact: true }).check();
    await click('Preview');
    await page
      .getByRole('alert')
      .filter({ hasText: /No valid via pair/ })
      .waitFor();
    assert(await page.getByRole('button', { name: 'Apply', exact: true }).isDisabled());
    await shot('paired-layer-blocked');
    assert.deepEqual(await request('document.get'), blocked);
    assert.deepEqual(errors, []);
  },
);

test(
  'paired layer detour enforces a per-net budget across alternating obstacles',
  { timeout: 60000 },
  async (t) => {
    const { page, open, click, doc, request, errors, shot } = await harness(t, async (send) => {
      await send('document.new', { kind: 'pcb' });
      await send('board.outline', { w: 32_000_000, h: 32_000_000 });
      const pad = (id, net, x, y, w = 240_000, h = 210_000, layer = 'Top Layer') => ({
        type: 'pad',
        shape: 'rect',
        id,
        net,
        x,
        y,
        w,
        h,
        layer,
      });
      await send('object.add_many', {
        objects: [
          pad('p1', 'P', -13e6, 200_000),
          pad('p2', 'P', 13e6, 200_000),
          pad('n1', 'N', -13e6, -200_000),
          pad('n2', 'N', 13e6, -200_000),
          pad('left', 'L', -6e6, 0, 2e6, 31e6),
          pad('right', 'R', 6e6, 0, 2e6, 31e6),
          pad('back', 'X', 0, 0, 2e6, 31e6, 'B.Cu'),
        ],
      });
      await send('document.rules', { rules: { clearance: 120_000, min_track_width: 150_000 } });
    });
    await open('eng', { initialMode: 'route_pair', selected: ['p1', 'p2', 'n1', 'n2'] });
    await page.getByLabel('换层绕障', { exact: true }).check();
    const budget = page.getByLabel('每网最多换层', { exact: true });
    assert.equal(await budget.inputValue(), '2');
    await click('试算');
    await page
      .getByRole('alert')
      .filter({ hasText: /没有可用的成对换层路径/ })
      .waitFor();
    const apply = page.getByRole('button', { name: '应用', exact: true });
    assert(await apply.isDisabled());
    await budget.selectOption('4');
    await click('试算');
    const status = page
      .getByRole('status')
      .filter({ hasText: /F.Cu → B.Cu → F.Cu → B.Cu → F.Cu.*8 过孔/ });
    await status.waitFor();
    await checkPairColors(page);
    await page.setViewportSize({ width: 1430, height: 1020 });
    await shot('paired-four-transitions');
    await budget.selectOption('6');
    assert(await apply.isDisabled());
    assert.equal(await page.locator('.eng-plot canvas').count(), 0);
    await click('试算');
    await status.waitFor();
    assert.deepEqual(await request('document.get'), doc);
    await apply.click();
    await page.locator('.eng-panel').waitFor({ state: 'hidden' });
    const result = await request('document.get');
    for (const net of ['P', 'N']) {
      assert.equal(result.data.objects.filter((o) => o.type === 'via' && o.net === net).length, 4);
    }
    const drc = await request('board.drc');
    assert.equal(drc.unconnected_count, 0);
    assert.equal(drc.valid, true);
    await request('document.undo');
    assert.deepEqual((await request('document.get')).data, doc.data);
    assert.deepEqual(errors, []);
  },
);
