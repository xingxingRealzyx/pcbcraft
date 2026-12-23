import assert from 'node:assert/strict';
import { test } from 'node:test';
import { mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { engine, installTestParts } from './design-engine.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const button = (host, name) => host.getByRole('button', { name, exact: true });

test('Sheet channels and assembly variants use the real engine in both locales', async (t) => {
  const request = engine(t);
  await installTestParts(request, ['R_0603']);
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
      path: path.join(process.env.PCBC_UI_SCREENSHOTS, 'sheet-' + name + '.png'),
    });
  };
  const open = async (en = false) => {
    await button(page.locator('.menu-wrap'), en ? 'Design' : '设计').click();
    await button(page.locator('.menu-wrap'), en ? 'Channels and variants…' : '层次与变体…').click();
    await dialog.waitFor();
  };
  await request('document.new', { kind: 'sch', name: 'Preamp' });
  await request('parts.place', { part_id: 'R_0603', reference: 'R1', x: 0, y: 0 });
  const [signal, ground] = (await request('document.get')).data.objects[0].pins;
  await request('object.add_many', {
    objects: [
      { type: 'port', name: 'OUT', x: signal.x, y: signal.y },
      { type: 'power', name: 'GND', x: ground.x, y: ground.y },
    ],
  });
  await page.goto(server.resolvedUrls.local[0]);
  await open();
  await dialog.getByText(/请打开另一张原理图/).waitFor();
  await request('document.new', { kind: 'sch', name: 'Main' });
  await page.reload();
  await open();
  await dialog.getByLabel('OUT', { exact: true }).fill('ADC_{n}');
  await dialog.getByLabel('X 步距 (mm)').fill('0');
  await click('预览');
  await dialog
    .getByRole('alert')
    .getByText(/重叠/)
    .or(dialog.getByRole('alert').filter({ hasText: /重叠/ }))
    .first()
    .waitFor();
  await dialog.getByLabel('X 步距 (mm)').fill('32');
  await click('预览');
  await dialog.getByText('ADC_4').waitFor();
  await shot('channels');
  assert.deepEqual((await request('document.get')).data.objects, []);
  await click('应用到父图');
  await dialog.waitFor({ state: 'hidden' });
  assert.equal((await request('sheet.bom')).items[0].quantity, 4);
  await page.setViewportSize({ width: 690, height: 680 });
  await page.reload();
  await open(true);
  await click('Assembly variants');
  await dialog.getByLabel('Variant name').fill('Lite');
  await dialog.getByRole('checkbox', { name: 'R2' }).check();
  await click('Save variant');
  await click('Save');
  await dialog.getByText('Variant saved').waitFor();
  assert.equal((await request('sheet.bom')).items[0].quantity, 4);
  await click('Preview');
  await dialog.getByText(/BOM.*-1/).waitFor();
  assert.equal(
    await dialog.evaluate(
      (d) => d.scrollWidth <= d.clientWidth + 1 && d.scrollHeight <= d.clientHeight + 1,
    ),
    true,
  );
  await shot('variants');
  await click('Apply variant');
  await dialog.waitFor({ state: 'hidden' });
  const result = await request('sheet.bom');
  assert.equal(result.items[0].quantity, 3);
  assert.deepEqual(result.dnp, ['R2']);
  await open(true);
  await click('Assembly variants');
  await click('Delete variant');
  await click('Cancel');
  assert.equal((await request('sheet.variants')).active, 'Lite');
  await click('Delete variant');
  await click('Delete');
  await dialog.getByText('Variant deleted').waitFor();
  assert.deepEqual((await request('sheet.bom')).dnp, []);
  assert.deepEqual(errors, []);
});
