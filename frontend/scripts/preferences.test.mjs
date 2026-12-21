import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';

const root = fileURLToPath(new URL('../', import.meta.url));
const repo = path.resolve(root, '..');
const binary = process.env.PCBC_TEST_BINARY || path.resolve(
  repo,
  process.env.CARGO_TARGET_DIR || 'target',
  'debug',
  process.platform === 'win32' ? 'pcb.exe' : 'pcb',
);
if (process.env.PCBC_SKIP_BUILD !== '1')
  execFileSync('cargo', ['build', '-p', 'pcb-cli', '--bin', 'pcb'], {
    cwd: repo,
    env: { ...process.env, CARGO_INCREMENTAL: '0' },
    stdio: 'inherit',
  });

function profile(t) {
  const dir = mkdtempSync(path.join(tmpdir(), 'pcbcraft-preferences-'));
  t.after(() => rmSync(dir, { force: true, recursive: true }));
  const file = path.join(dir, 'settings.json');
  const run = (action, changes) => {
    const args = ['preferences', action, '--path', file];
    if (changes) args.push('--changes', JSON.stringify(changes));
    const response = spawnSync(binary, args, { encoding: 'utf8' });
    if (response.status !== 0) throw Error(response.stderr);
    return JSON.parse(response.stdout);
  };
  return { file, run };
}

test('CLI preference files are explicit, validated and independent of desktop attachment', (t) => {
  const { file, run } = profile(t);
  const commands = JSON.parse(execFileSync(binary, ['commands', 'preferences', '--json']));
  assert.equal(commands.length, 3);
  for (const cmd of commands) {
    assert.equal(cmd.attached, false);
    assert.ok(cmd.required.includes('path'));
  }
  const missing = spawnSync(binary, ['preferences', 'reset'], {
    env: { ...process.env, PCBCRAFT_PREFERENCES: file },
  });
  assert.notEqual(missing.status, 0);
  const original = run('get');
  assert.ok(!existsSync(file));
  run('set', { theme: 'dark', keys: { width: 'b' } });
  assert.equal(run('set', { unit: 'mil' }).keys.width, 'b');
  assert.throws(() => run('set', { theme: 'invalid' }));
  assert.equal(run('get').theme, 'dark');
  assert.deepEqual(run('reset'), original);
  writeFileSync(file, 'broken');
  assert.throws(() => run('reset'));
  assert.equal(readFileSync(file, 'utf8'), 'broken');
});

test('Settings switches between localStorage and file mode without leaking values', async (t) => {
  const { file, run } = profile(t);
  const server = await createServer({
    root,
    logLevel: 'error',
    optimizeDeps: { include: ['react', 'react-dom/client'] },
    plugins: [
      {
        name: 'preference-harness',
        resolveId(id) {
          if (id === '/preference-harness.js') return id;
        },
        load(id) {
          if (id === '/preference-harness.js')
            return [
              "import {createElement} from 'react';",
              "import {createRoot} from 'react-dom/client';",
              "import Settings from '/src/Settings.tsx';",
              "import {usePreferences,defaults,readPreferences} from '/src/preferences.ts';",
              'window.defaults=defaults; window.prefs=readPreferences;',
              "function Harness(){return createElement(Settings,{...usePreferences(), page:'appearance',view:{},close:()=>{},jump:()=>{}})}",
              "createRoot(document.getElementById('root')).render(createElement(Harness));",
            ].join('\n');
        },
      },
    ],
    server: { host: '127.0.0.1', port: 0, strictPort: false, hmr: false },
  });
  await server.listen();
  t.after(() => server.close());
  const browser = await chromium.launch({ executablePath: process.env.PCBC_CHROMIUM || undefined });
  t.after(() => browser.close());
  const page = await browser.newPage({ colorScheme: 'light' });
  const failures = [];
  page.on('pageerror', (err) => failures.push(err.message));
  page.setDefaultTimeout(7000);
  let enabled = false;
  const writes = [];
  await page.exposeFunction('desktopRequest', async ({ method, params }) => {
    if (method === 'system.info') return { file_preferences: enabled };
    assert.ok(enabled);
    assert.ok(!('path' in params));
    if (method === 'preferences.get') return run('get');
    assert.equal(method, 'preferences.set');
    writes.push(params.changes);
    return run('set', params.changes);
  });
  await page.addInitScript(() => {
    window.__TAURI_INTERNALS__ = {
      invoke: async (cmd, args) => {
        if (cmd === 'workbench_state') {
          window.pending = args.pending;
          window.appearance = [args.english, args.theme];
        }
        return cmd === 'design_request' ? window.desktopRequest(args) : 1;
      },
      transformCallback: () => 1,
      unregisterCallback() {},
    };
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  });
  await page.route('**/preferences.html', (route) =>
    route.fulfill({
      contentType: 'text/html',
      body: '<div id="root"></div><script type="module" src="/preference-harness.js"></script>',
    }),
  );
  const click = (name) => page.getByRole('button', { name, exact: true }).click();
  const loaded = () => page.getByRole('dialog').waitFor();
  const local = () =>
    page.evaluate(() => JSON.parse(localStorage.getItem('pcbcraft.workbench.v1')));
  await page.goto(server.resolvedUrls.local[0] + 'preferences.html');
  await loaded();
  assert.deepEqual(await page.evaluate(() => window.defaults), run('get'));
  await click('English');
  await click('Dark');
  const stored = await local();
  assert.equal(stored.language, 'en');
  assert.equal(stored.theme, 'dark');
  assert.deepEqual(await page.evaluate(() => window.appearance), [true, 'dark']);
  assert.ok(!existsSync(file));

  enabled = true;
  run('set', {
    theme: 'system',
    unit: 'mil',
    density: 'compact',
    snapshots: false,
    keys: { width: 'b' },
  });
  await page.reload();
  await loaded();
  assert.deepEqual(await page.evaluate(() => window.prefs()), run('get'));
  assert.equal(await page.locator('html').getAttribute('lang'), 'zh-CN');
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.locator('html[data-theme=dark][data-density=compact][data-unit=mil]').waitFor();
  assert.deepEqual(await page.evaluate(() => window.appearance), [false, 'system']);
  await click('浅色');
  await click('English');
  assert.deepEqual(await page.evaluate(() => window.appearance), [true, 'light']);
  await click('Units & saving');
  await click('mm');
  await page.waitForFunction(() => document.documentElement.dataset.unit === 'mm');
  await page.waitForFunction(() => window.prefs().unit === 'mm' && window.pending === false);
  await page.reload();
  await loaded();
  assert.equal(run('get').theme, 'light');
  assert.equal(run('get').language, 'en');
  assert.equal(run('get').unit, 'mm');
  assert.equal(run('get').keys.width, 'b');
  assert.deepEqual(writes, [{ theme: 'light' }, { language: 'en' }, { unit: 'mm' }]);
  assert.deepEqual(await local(), stored);
  assert.deepEqual(await page.evaluate(() => window.prefs()), run('get'));

  writeFileSync(file, 'bad');
  await page.reload();
  await loaded();
  await page.getByRole('alert').waitFor();
  await click('English');
  await page.getByText('Storage unavailable. These settings are temporary.').waitFor();
  await page.waitForFunction(() => window.pending === false);
  assert.equal(readFileSync(file, 'utf8'), 'bad');
  assert.deepEqual(await local(), stored);
  writeFileSync(file, '{}');
  await click('Dark');
  await page.waitForFunction(() => window.pending === false);
  await page.getByRole('alert').waitFor({ state: 'hidden' });
  assert.equal(run('get').language, 'en');
  assert.equal(run('get').theme, 'dark');
  enabled = false;
  await page.reload();
  await loaded();
  assert.deepEqual(await page.evaluate(() => window.prefs()), stored);
  assert.equal(await page.getByRole('alert').count(), 0);
  assert.deepEqual(failures, []);
});
