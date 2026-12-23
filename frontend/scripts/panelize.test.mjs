// Open the real workbench menu. Only desktop IPC and the folder picker are
// bridged, so both preflight and publication exercise the Rust command.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { engine } from './design-engine.mjs';

test(
  'Panel editor, process settings, stale review and CAM export',
  { timeout: 90000 },
  async (t) => {
    const request = engine(t);
    await request('document.new', { kind: 'pcb', name: 'Main' });
    await request('board.outline', { w: 40000000, h: 28000000, radius: 1000000 });
    await request('object.add', {
      object: {
        type: 'pad',
        id: 'pad',
        layer: 'F.Cu',
        w: 1000000,
        h: 1000000,
        x: 0,
        y: 0,
        net: 'VCC',
      },
    });
    const before = await request('document.get');
    const server = await createServer({
      root: fileURLToPath(new URL('../', import.meta.url)),
      logLevel: 'error',
      server: { host: '127.0.0.1', hmr: false, port: 0, strictPort: false },
    });
    await server.listen();
    t.after(() => server.close());
    const browser = await chromium.launch({
      executablePath: process.env.PCBC_CHROMIUM || undefined,
      args: ['--enable-webgl', '--enable-unsafe-swiftshader'],
    });
    t.after(() => browser.close());
    const page = await browser.newPage({ viewport: { width: 1360, height: 820 } });
    page.setDefaultTimeout(10000);
    const errors = [];
    page.on('pageerror', (e) => errors.push(String(e)));
    await page.exposeFunction('nativeRequest', ({ method, params }) => {
      if (method === 'system.info') return { stickhub: false };
      if (method === 'agent.proposals') return { proposals: [] };
      return request(method, params);
    });
    await page.addInitScript((dir) => {
      let n = 0;
      window.__TAURI_INTERNALS__ = {
        invoke: async (cmd, args) =>
          cmd === 'design_request' ? window.nativeRequest(args) : cmd === 'file_dialog' ? dir : 1,
        transformCallback: () => ++n,
        unregisterCallback() {},
        convertFileSrc: (p) => p,
      };
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    }, request.dir);
    const dialog = page.getByRole('dialog');
    const button = (scope, name) => scope.getByRole('button', { name, exact: true });
    const open = async (lang) => {
      const en = lang === 'en';
      await button(page.locator('.menubar'), en ? 'Design' : '设计').click();
      await button(page.locator('.dropdown'), en ? 'Panel and drawing…' : '拼板与制造图…').click();
      await dialog.locator('svg').waitFor();
      assert.equal(await dialog.locator('svg polygon').count(), 6);
      assert.equal(await dialog.locator('svg circle').count(), 4);
      assert.equal(await dialog.evaluate((d) => d.scrollWidth <= d.clientWidth), true);
      assert.equal(
        await dialog.locator('.panelize').evaluate((d) => d.scrollWidth <= d.clientWidth),
        true,
      );
    };
    const shots = process.env.PCBC_UI_SCREENSHOTS;
    const shot = async (name) => {
      if (!shots) return;
      mkdirSync(shots, { recursive: true });
      await dialog.screenshot({ path: path.join(shots, name + '.png') });
    };
    await page.goto(server.resolvedUrls.local[0]);
    await open('zh');
    await shot('panelize-ready');
    const publish = button(dialog, '导出拼板包');
    assert.ok(await publish.isEnabled());
    await dialog.getByLabel('四周工艺边 (mm)').fill('1');
    assert.ok(await publish.isDisabled());
    assert.equal(await dialog.locator('svg polygon').count(), 0);
    await button(dialog, '预检拼板').click();
    await dialog
      .getByText(/定位孔直径应为/)
      .first()
      .waitFor();
    assert.ok(await publish.isDisabled());
    await dialog.getByLabel('四周工艺边 (mm)').fill('6');
    await dialog.locator('summary').first().click();
    await dialog.getByLabel('表面处理').selectOption('osp');
    await dialog.locator('summary').first().click();
    await button(dialog, '预检拼板').click();
    await publish.click();
    await dialog
      .getByRole('status')
      .filter({ hasText: /拼板包已导出/ })
      .waitFor();
    const dir = path.join(
      request.dir,
      readdirSync(request.dir).find((f) => f.startsWith('Main-Panel-R')),
    );
    const read = (file) => readFileSync(path.join(dir, file));
    const manifest = JSON.parse(read('Panel.json'));
    assert.equal(manifest.process.finish, 'osp');
    assert.equal(manifest.geometry.holes, 4);
    assert.ok(read('Panel-Gerber.zip').length > 1000);
    assert.match(read('Panel.svg').toString(), /Panel fabrication drawing/);
    if (shots) writeFileSync(path.join(shots, 'panel-proof.svg'), read('Panel.svg'));
    await page.evaluate(() =>
      localStorage.setItem(
        'pcbcraft.workbench.v1',
        JSON.stringify({ theme: 'dark', language: 'en' }),
      ),
    );
    await page.setViewportSize({ width: 500, height: 710 });
    await page.reload();
    await open('en');
    await dialog.getByLabel('Edge rails (mm)').fill('1');
    await button(dialog, 'Preflight').click();
    await dialog
      .getByText(/Widen the rail/)
      .first()
      .waitFor();
    await shot('panelize-hold');
    assert.ok(await button(dialog, 'Export panel').isDisabled());
    assert.equal(
      await dialog.locator('.panelize').evaluate((d) => d.scrollWidth <= d.clientWidth),
      true,
    );
    assert.deepEqual(await request('document.get'), before);
    assert.deepEqual(errors, []);
  },
);
