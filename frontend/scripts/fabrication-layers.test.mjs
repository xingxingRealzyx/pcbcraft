import assert from 'node:assert/strict';
import { test } from 'node:test';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';

const root = fileURLToPath(new URL('../', import.meta.url));
const mm = 1_000_000;

function fixture() {
  const repo = path.resolve(root, '..');
  if (process.env.PCBC_SKIP_BUILD !== '1')
    execFileSync('cargo', ['build', '-p', 'pcb-cli', '--bin', 'pcb'], {
      cwd: repo,
      stdio: 'inherit',
    });
  const program = process.env.PCBC_TEST_BINARY || path.join(
    process.env.CARGO_TARGET_DIR || path.join(repo, 'target'),
    'debug',
    process.platform === 'win32' ? 'pcb.exe' : 'pcb',
  );
  const via = (id, from, to, x) => ({
    type: 'via',
    id,
    net: id,
    x: x * mm,
    y: -2 * mm,
    layer: from,
    end_layer: to,
    drill: 300_000,
    diameter: 700_000,
    tented: false,
  });
  const objects = [
    {
      type: 'track',
      id: 'trace',
      layer: 'In62.Cu',
      net: 'INNER',
      x: -2 * mm,
      x2: 2 * mm,
      y: 0,
      y2: 0,
      width: 400_000,
    },
    via('TOP', 'F.Cu', 'In1.Cu', -2),
    via('BURIED', 'In1.Cu', 'In62.Cu', 0),
    via('BACK', 'B.Cu', 'In62.Cu', 2),
  ];
  const input =
    [
      ['document.new', { kind: 'pcb', layer_count: 64 }],
      ['board.outline', { w: 12 * mm, h: 8 * mm }],
      ['object.add_many', { objects }],
      ['document.get', {}],
      ['board.export', { format: 'release', preview: true, block_warnings: true }],
    ]
      .map(([method, params]) => JSON.stringify({ method, params }))
      .join('\n') + '\n';
  const rows = execFileSync(program, ['design', '--batch'], { input, encoding: 'utf8' })
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line));
  for (const r of rows) assert(!r.error, r.error);
  return { doc: rows[3].result, bundle: rows[4].result };
}

test(
  '64-layer fabrication preview, isolated copper and blind drill depth',
  { timeout: 90000 },
  async (t) => {
    const { doc, bundle } = fixture();
    assert.equal(bundle.manifest.stackup.layer_count, 64);
    const cacheDir = mkdtempSync(path.join(tmpdir(), 'pcbcraft-fab-cache-'));
    const server = await createServer({
      root,
      cacheDir,
      logLevel: 'error',
      optimizeDeps: { include: ['react', 'react-dom/client', 'three', 'polygon-clipping'] },
      plugins: [
        {
          name: 'fabrication-react',
          resolveId(id) {
            if (id === '/fab-react.js') return id;
          },
          load(id) {
            if (id === '/fab-react.js')
              return "export {createElement} from 'react'; export {createRoot} from 'react-dom/client'";
          },
        },
      ],
      server: { host: '127.0.0.1', port: 0, strictPort: false, hmr: false },
    });
    await server.listen();
    t.after(async () => {
      await server.close();
      rmSync(cacheDir, { force: true, recursive: true });
    });
    const browser = await chromium.launch({
      executablePath: process.env.PCBC_CHROMIUM || undefined,
      args: ['--enable-unsafe-swiftshader', '--enable-webgl'],
    });
    t.after(() => browser.close());
    const page = await browser.newPage({ viewport: { width: 1350, height: 850 } });
    const errors = [];
    page.on('pageerror', (err) => errors.push(String(err)));
    page.setDefaultTimeout(12000);
    await page.route('**/fab.html', (r) =>
      r.fulfill({
        contentType: 'text/html',
        body: '<html lang="zh"><body><div id="root"></div></body></html>',
      }),
    );
    await page.goto(server.resolvedUrls.local[0] + 'fab.html');
    const result = await page.evaluate(
      async ({ doc, bundle }) => {
        window.__TAURI_INTERNALS__ = {
          invoke: async () => bundle,
          transformCallback: () => 1,
          unregisterCallback() {},
        };
        window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
        await import('/src/style.css');
        await import('/src/workbench.css');
        const { boardProfile } = await import('/src/studio/profile.ts');
        const { substrate } = await import('/src/studio/substrate.ts');
        const { BoardOutputs } = await import('/src/BoardOutputs.tsx');
        const { default: Coverage } = await import('/src/BoardCoverage.tsx');
        const { createElement, createRoot } = await import('/fab-react.js');
        const root = createRoot(document.getElementById('root'));
        window.coverage = () =>
          root.render(
            createElement(Coverage, {
              doc,
              nets: [{ net: 'INNER', status: 'passed' }],
              selected: '',
              onSelect: (net) => (window.picked = net),
            }),
          );
        root.render(createElement(BoardOutputs, { doc, close() {}, locate() {} }));
        const profile = boardProfile(doc);
        const { group } = substrate(doc, profile, { finish: 0, mask: true, silk: true });
        const signal = (name) => {
          const el = group.getObjectByName(name).material.map.image;
          const pixel = (x, y) =>
            Array.from(
              el
                .getContext('2d')
                .getImageData(el.width * (0.5 + x / 12), el.height * (0.5 - y / 8), 1, 1).data,
            ).join(',');
          const background = pixel(0, 2);
          return [
            [0, 0],
            [-2, -2],
            [0, -2],
            [2, -2],
          ].map(([x, y]) => pixel(x, y) !== background);
        };
        const walls = group.getObjectByName('Blind and buried drill walls').geometry.attributes
          .position;
        const z = new Set();
        for (let i = 0; i < walls.count; i++)
          if (walls.getX(i) < -1) z.add(walls.getZ(i).toFixed(5));
        return {
          top: signal('F.Cu'),
          back: signal('B.Cu'),
          z: [...z].sort(),
          expected: [profile.thickness / 2, profile.thickness / 2 - profile.depths[1]]
            .map((v) => v.toFixed(5))
            .sort(),
          apertures: [0, 1, 30, 62, 63].map((i) => profile.plane(i)[0].length - 1),
        };
      },
      { doc, bundle },
    );
    assert.deepEqual(result.top, [false, true, false, false]);
    assert.deepEqual(result.back, [false, false, false, true]);
    assert.deepEqual(result.z, result.expected);
    assert.deepEqual(result.apertures, [1, 2, 1, 2, 1]);
    const click = (name) => page.getByRole('button', { name, exact: true }).click();
    await click('运行预检');
    await click('Gerber 图层');
    const select = page.getByRole('combobox', { name: '制造图层' });
    await select.waitFor();
    const values = await select.locator('option').allTextContents();
    assert.equal(values[62], 'L63 · In62.Cu');
    assert.equal(values[63], 'L64 · B.Cu');
    await select.selectOption('Board-In62_Cu.gbr');
    await page.getByText(/Copper,L63,Inr/).waitFor();
    await click('下一层');
    await page.getByText(/Copper,L64,Bot/).waitFor();
    await page.evaluate(() => window.coverage());
    await page.getByRole('combobox', { name: '仿真覆盖铜层' }).selectOption('In62.Cu');
    const canvas = page.locator('.coverage-mount.flat canvas');
    await canvas.click();
    assert.equal(await page.evaluate(() => window.picked), 'INNER');
    assert.deepEqual(errors, []);
  },
);
