import assert from 'node:assert/strict';
import { test } from 'node:test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { createHash } from 'node:crypto';
import { engine } from './design-engine.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const button = (host, name) => host.getByRole('button', { name, exact: true });

test('Application templates are reviewed before schematic or PCB edits', async (t) => {
  const request = engine(t);
  const { template, installCatalog } = await dividerFixture(request);
  const server = await createServer({
    root,
    logLevel: 'error',
    server: { host: '127.0.0.1', hmr: false, port: 0, strictPort: false },
  });
  await server.listen();
  t.after(() => server.close());
  const browser = await chromium.launch({ executablePath: process.env.PCBC_CHROMIUM || undefined });
  t.after(() => browser.close());
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  page.setDefaultTimeout(8000);
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  await page.exposeFunction('nativeCall', ({ method, params }) => {
    if (method === 'system.info') return {};
    if (method === 'agent.proposals') return { proposals: [] };
    return request(method, params);
  });
  await page.addInitScript(() => {
    localStorage.setItem(
      'pcbcraft.workbench.v1',
      JSON.stringify({
        snapshots: false,
        language: innerWidth < 1000 ? 'en' : 'zh',
        theme: innerWidth < 1000 ? 'dark' : 'light',
      }),
    );
    window.isTauri = true;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    let cursor = 0;
    window.__TAURI_INTERNALS__ = {
      invoke: async (cmd, args) => {
        if (cmd === 'plugin:event|listen') return args.handler;
        if (cmd === 'design_request') return window.nativeCall(args);
        return 1;
      },
      transformCallback() {
        return ++cursor;
      },
      unregisterCallback() {},
      convertFileSrc: (p) => p,
    };
  });
  const dialog = page.getByRole('dialog');
  const click = (name) => button(dialog, name).click();
  const shot = async (name) => {
    if (!process.env.PCBC_UI_SCREENSHOTS) return;
    mkdirSync(process.env.PCBC_UI_SCREENSHOTS, { recursive: true });
    await page.screenshot({
      path: path.join(process.env.PCBC_UI_SCREENSHOTS, 'application-' + name + '.png'),
    });
  };
  const open = async (en = false) => {
    await button(page.locator('.menu-wrap'), en ? 'Design' : '设计').click();
    await button(page.locator('.menu-wrap'), en ? 'Application design…' : '应用设计…').click();
    await dialog.waitFor();
  };

  const fits = async () => {
    assert(
      await dialog.evaluate(
        (d) => d.scrollWidth <= d.clientWidth + 1 && d.scrollHeight <= d.clientHeight + 1,
      ),
    );
    assert(await dialog.locator('.app-scroll').evaluate((d) => d.scrollWidth <= d.clientWidth + 1));
  };
  const fill = (label, v) => dialog.getByLabel(label, { exact: true }).fill(v);
  const load = async (obj) =>
    dialog.locator('input[type=file]').setInputFiles({
      name: 'example.json',
      mimeType: 'application/json',
      buffer: Buffer.from(JSON.stringify(obj)),
    });
  await request('document.new', { kind: 'sch', name: 'Main' });
  await page.goto(server.resolvedUrls.local[0]);
  await open();
  await dialog.getByText(/未载入工程实例/).waitFor();
  await shot('empty');
  await click('粘贴 JSON');
  await fill('应用方案 JSON', '{');
  await click('载入方案');
  await dialog.getByRole('alert').waitFor();
  await fill('应用方案 JSON', JSON.stringify({ ...template, state: 'candidate' }));
  await click('载入方案');
  await click('预览');
  await dialog
    .getByText(/待处理/)
    .first()
    .waitFor();
  assert(await button(dialog, '加入原理图').isDisabled());
  await shot('candidate');
  // A local state field cannot grant library approval.
  await load(template);
  await dialog.getByText('待核对').last().waitFor();
  await click('预览');
  await dialog.getByText('未签核').last().waitFor();
  await dialog.getByText(/器件库维护者/).waitFor();
  assert(await button(dialog, '加入原理图').isDisabled());
  await shot('unapproved');
  await click('关闭');
  await dialog.waitFor({ state: 'hidden' });
  installCatalog();
  await open();
  const catalog = dialog.getByLabel('选择应用方案', { exact: true });
  await catalog
    .getByRole('option', { name: /器件库.*Divider.*TEST-R/ })
    .waitFor({ state: 'attached' });
  await catalog.selectOption({ index: 1 });
  await dialog.getByText('待核对').last().waitFor();
  await shot('catalog');
  // Matching the published ID and revision alone must not approve an edited file.
  await load({ ...template, rules: [] });
  await catalog
    .locator('option:checked')
    .filter({ hasText: /本地文件/ })
    .waitFor({ state: 'attached' });
  await click('预览');
  await dialog.getByText('未签核').last().waitFor();
  assert(await button(dialog, '加入原理图').isDisabled());
  await catalog.selectOption({ index: 1 });
  await fill('前缀', 'A_');
  await fill('原点 X (mm)', '30');
  await fill('原点 Y (mm)', '24');
  await fill('IN', 'VIN');
  await fill('OUT', 'SENSE');
  await click('预览');
  await dialog.getByText('10000 Ω').waitFor();
  await dialog.getByText('已签核').last().waitFor();
  await shot('bom');
  await fits();
  await click('网络');
  await dialog.getByText('SENSE', { exact: true }).waitFor();
  await click('依据');
  await dialog.getByText('urn:example:divider').waitFor();
  await dialog.getByLabel(/^vout/).fill('2');
  assert(await button(dialog, '加入原理图').isDisabled());
  await click('预览');
  await dialog
    .getByText(/待处理/)
    .first()
    .waitFor();
  await click('物料');
  await dialog.getByText('缺件', { exact: true }).waitFor();
  assert.equal((await request('document.get')).data.objects.length, 0);
  await dialog.getByLabel(/^vout/).fill('2.5');
  await click('预览');
  await click('加入原理图');
  await dialog.waitFor({ state: 'hidden' });
  assert.equal((await request('application.instances')).items.length, 1);
  await request('sheet.to_pcb');
  await page.setViewportSize({ width: 700, height: 600 });
  await page.reload();
  await open(true);
  // The reference tracks may only be used at the actual reference placement.
  await click('Reference route');
  await dialog.getByText('Route · HOLD').waitFor();
  assert(await button(dialog, 'Apply routing').isDisabled());
  await dialog.locator('.app-disclose').click();
  await dialog.getByLabel('Rotation').selectOption('90');
  await shot('inputs');
  assert(await button(dialog, 'Auto route').isDisabled());
  await click('Preview layout');
  await dialog.getByText(/Reference placement/).waitFor();
  await shot('layout');
  await fits();
  // Simulate a second client changing the document while confirmation is open.
  await request('board.outline', { x: 30000000, y: 24000000, w: 74000000, h: 60000000 });
  await click('Apply layout');
  await dialog.getByRole('alert').waitFor();
  assert(await button(dialog, 'Apply layout').isDisabled());
  await page.reload();
  await open(true);
  await dialog.getByLabel('Rotation').selectOption('90');
  await click('Preview layout');
  await click('Apply layout');
  await dialog.waitFor({ state: 'hidden' });
  const placed = (await request('document.get')).data.objects.filter((o) => o.type === 'footprint');
  assert.equal(placed.length, 2);
  assert(placed.every((p) => p.rotation === 90));
  await open(true);
  await dialog.getByLabel('Rotation').waitFor();
  assert.equal(await dialog.getByLabel('Rotation').inputValue(), '90');
  await click('Audit');
  await dialog.getByText(/Document audit/).waitFor();
  await dialog
    .getByText(/Compare pad spacing/)
    .last()
    .waitFor();
  assert(await button(dialog, 'Apply layout').isDisabled());
  await page.setViewportSize({ width: 640, height: 560 });
  await fits();
  await shot('audit');
  await dialog.getByText('Audit · HOLD').waitFor();
  await dialog.locator('.app-check').filter({ hasText: 'open' }).first().waitFor();
  await dialog
    .locator('.app-check')
    .filter({ hasText: /Actual 3\.46 mm/ })
    .first()
    .waitFor();
  await click('Layout');
  await dialog.getByText(/Board placement/).waitFor();
  assert.equal(await dialog.getByRole('cell', { name: '90°' }).count(), 2);
  await click('Capture…');
  const captured = JSON.parse(await dialog.getByLabel('Candidate JSON').inputValue());
  assert.equal(captured.state, 'candidate');
  assert.equal(captured.revision, 2);
  assert.deepEqual(captured.parts[1].pcb_mm, [0, 6, 90]);
  await fits();
  await shot('capture');
  await click('Back');
  await page.setViewportSize({ width: 1280, height: 840 });
  await click('Reference route');
  await dialog.getByText('Route · Ready').waitFor();
  assert(await button(dialog, 'Apply routing').isEnabled());
  await shot('reference');
  await click('Auto route');
  await dialog.locator('.app-route').filter({ hasText: 'Auto route' }).waitFor();
  await dialog.getByText(/tracks?, .* vias? to add/).waitFor();
  await shot('route');
  await fits();
  assert((await request('board.connectivity')).unconnected_count > 0);
  await click('Apply routing');
  await dialog.waitFor({ state: 'hidden' });
  assert.equal((await request('board.connectivity')).unconnected_count, 0);
  await open(true);
  await click('Audit');
  await dialog.getByText('Audit · Ready').waitFor();
  await click('Capture…');
  const routed = JSON.parse(await dialog.getByLabel('Candidate JSON').inputValue());
  assert(routed.metadata.capture.routes.length > 0);
  assert.equal((await request('application.instances')).items[0].template.revision, 1);
  assert.deepEqual(errors, []);
});

async function dividerFixture(request) {
  const pathLib = path.join(request.dir, 'Fixtures.IntLib');
  const symbol = path.join(request.dir, 'resistor.json');
  const fixture = {
    tags: ['Chip Resistor - Surface Mount'],
    dataStr: {
      head: { docType: 2, x: 50, y: 60, c_para: { pre: 'R?', Value: '10k', name: 'TEST-10K' } },
      shape: [
        'P~show~1~2~30~55~180~p2^^30~55^^M30,55h10~#000^^1~43~55~0~2^^1~35~55~0~2^^0^^0',
        'P~show~1~1~70~65~0~p1^^70~65^^M 60 65 h 10~#000^^1~56~65~0~1^^1~65~65~0~1^^0^^0',
      ],
    },
    packageDetail: {
      dataStr: {
        head: { docType: 4, x: 4000, y: 3000, c_para: { package: 'TEST-0603' } },
        shape: [
          'PAD~RECT~3995~3000~4~2~1~~1~0~~0~p1~0~~Y',
          'PAD~RECT~4005~3000~4~2~1~~2~0~~0~p2~0~~Y',
        ],
      },
    },
  };
  writeFileSync(symbol, JSON.stringify(fixture));
  const lib = await request('parts.build', {
    library_id: 'Fixtures',
    path: pathLib,
    items: [
      {
        part_id: 'TEST-R',
        format: 'easyeda',
        value: '10k',
        symbol_path: symbol,
        origin: { library_id: 'Fixtures', revision: '1', mpn: 'TEST-10K' },
      },
    ],
  });
  await request('parts.install', {
    path: pathLib,
    expected_current: 'none',
    expected_sha256: lib.sha256,
    preview: false,
  });
  const source = {
    url: 'urn:example:divider',
    label: 'Example divider',
    page: 1,
    sha256: createHash('sha256').update('Example divider').digest('hex'),
  };
  const fixed = { part_id: 'TEST-R', mpn: 'TEST-10K' };
  const template = {
    format: 'pcbcraft.application/1',
    id: 'divider',
    title: 'Divider',
    revision: 1,
    state: 'reviewed',
    inputs: {
      vin: { min: 3, max: 6, default: 5, unit: 'V' },
      vout: { min: 1, max: 4, default: 2.5, unit: 'V' },
    },
    equations: [{ key: 'rtop', expr: '10000*(vin/vout-1)', unit: 'ohm', source: 0 }],
    ports: ['IN', 'OUT', 'GND'],
    evidence: [source],
    metadata: {
      import: {
        routes: [
          {
            net: 'OUT',
            layer: 1,
            width_mm: 0.25,
            points_mm: [
              [1.27, 0],
              [4.73, 0],
            ],
            curve_deg: 0,
          },
        ],
      },
    },
    parts: [
      {
        ref: 'R1',
        role: 'Upper',
        select: { target: 'rtop', tolerance: 0.01, choices: [{ ...fixed, nominal: 10000 }] },
        pins: { 1: 'IN', 2: 'OUT' },
        sch_mm: [0, 0],
        pcb_mm: [0, 0, 0],
      },
      {
        ref: 'R2',
        role: 'Lower',
        ...fixed,
        pins: { 1: 'OUT', 2: 'GND' },
        sch_mm: [40, 0],
        pcb_mm: [6, 0, 0],
      },
    ],
    rules: [
      {
        kind: 'proximity',
        level: 'advisory',
        pins: ['R1.2', 'R2.1'],
        max_mm: 10,
        message: 'Compare pad spacing',
        source: 0,
      },
    ],
  };
  return {
    template,
    installCatalog() {
      const folder = path.join(request.dir, 'catalog', 'applications');
      mkdirSync(folder, { mode: 0o700, recursive: true });
      const { id, title, revision } = template;
      writeFileSync(
        path.join(folder, lib.sha256 + '.json'),
        // A JSON 5.0 from a library arrives back as 5 after the browser round trip.
        JSON.stringify({
          format: 'pcbcraft.applications/1',
          library_sha256: lib.sha256,
          items: [{ id, title, revision, part_id: fixed.part_id, template }],
        }).replace('"default":5,', '"default":5.0,'),
        { mode: 0o600 },
      );
    },
  };
}
