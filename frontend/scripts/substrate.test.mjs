import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';

test('the copper pour has no internal seams in its colour or packed material', async (t) => {
  const cacheDir = mkdtempSync(path.join(tmpdir(), 'pcbcraft-surface-'));
  const server = await createServer({
    root: fileURLToPath(new URL('../', import.meta.url)),
    cacheDir,
    logLevel: 'error',
    optimizeDeps: { include: ['three', 'polygon-clipping'] },
    server: { host: '127.0.0.1', port: 0, strictPort: false, hmr: false },
  });
  t.after(async () => {
    await server.close();
    rmSync(cacheDir, { recursive: true, force: true });
  });
  await server.listen();
  const browser = await chromium.launch({ executablePath: process.env.PCBC_CHROMIUM || undefined });
  t.after(() => browser.close());
  const page = await browser.newPage();
  await page.route('**/surface.html', (r) =>
    r.fulfill({ contentType: 'text/html', body: '<!doctype html>' }),
  );
  await page.goto(server.resolvedUrls.local[0] + 'surface.html');
  const result = await page.evaluate(async () => {
    const { substrate } = await import('/src/studio/substrate.ts');
    const { boardProfile } = await import('/src/studio/profile.ts');
    const mm = 1_000_000;
    // An off-grid fan with alternating face orientation and a 0.5 mm clearance.
    const corners = [
      [-mm, -mm],
      [mm, -mm],
      [mm, mm],
      [-mm, mm],
    ];
    const fan = corners.map((a, i) => {
      const triangle = [a, corners[(i + 1) % 4], [198721, 86137]];
      return i % 2 ? triangle.reverse() : triangle;
    });
    const doc = {
      data: {
        objects: [
          { type: 'outline', x: 0, y: 0, w: 3 * mm, h: 3 * mm },
          { type: 'zone', layer: 'B.Cu', filled_polygons: [...fan, fan[0]] },
          { type: 'silk', layer: 'B.SilkS', x: -mm, y: 0, x2: mm, y2: 0, width: mm / 4 },
        ],
      },
    };
    const opts = { finish: 0, mask: true, silk: false };
    const { group, update } = substrate(doc, boardProfile(doc), opts);
    const mat = group.getObjectByName('B.Cu').material;
    const texels = (tex, x, y, n = 1) => tex.image.getContext('2d').getImageData(x, y, n, n).data;
    const sample = (x = 96) => [...texels(mat.bumpMap, x, 96)];
    const counts = [mat.map, mat.bumpMap].map((tex) => {
      const pixels = texels(tex, 33, 33, 126);
      return new Set(new Uint32Array(pixels.buffer)).size;
    });
    const packed = mat.bumpMap === mat.roughnessMap && mat.bumpMap === mat.metalnessMap;
    const mask = sample(31);
    const clear = sample(0);
    const covered = sample();
    update({ ...opts, silk: true });
    const silk = sample();
    update({ ...opts, mask: false });
    return { counts, packed, mask, clear, covered, silk, bare: sample() };
  });
  assert.deepEqual(result.counts, [1, 1]);
  assert.deepEqual(result.mask, result.clear);
  assert.ok(result.packed);
  assert.ok(result.mask[0] < result.covered[0] && result.covered[0] < result.silk[0]);
  assert.equal(result.covered[2], 0);
  assert.ok(result.bare[2] > 200);
});
