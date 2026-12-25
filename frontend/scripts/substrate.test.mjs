import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';

async function surface(t) {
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
  return page;
}

test('the copper pour has no internal seams in its colour or packed material', async (t) => {
  const page = await surface(t);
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

test('concave bottom pad, mask margins and hover all use the rotated copper contour', async (t) => {
  const page = await surface(t);
  const result = await page.evaluate(async () => {
    const { artwork } = await import('/src/studio/substrate.ts');
    const { boardProfile } = await import('/src/studio/profile.ts');
    const { boardNetPicker } = await import('/src/boardHover.ts');
    const mm = 1_000_000;
    // Off-centre C with a notch on +X. Rotation turns the notch towards +Y.
    const pad = {
      type: 'pad', shape: 'polygon', layer: 'B.Cu', net: 'P', rotation: 90,
      x: mm / 4, y: -mm / 4, w: 2 * mm, h: 2 * mm,
      polygon_nm: [
        [-750000, -1000000], [1000000, -1000000], [1000000, -500000],
        [250000, -500000], [250000, 500000], [1000000, 500000],
        [1000000, 750000], [-750000, 750000],
      ],
    };
    const doc = { kind: 'pcb', data: { objects: [
      { type: 'outline', x: 0, y: 0, w: 4 * mm, h: 4 * mm }, pad,
    ] } };
    const profile = boardProfile(doc);
    const opts = { finish: 0, mask: true, silk: false };
    const pick = boardNetPicker(doc);
    const points = [
      [0, 0], [0, 0.75], [0.75, 0.75], [0, -0.875], [-0.875, 0.75],
    ].map(([x, y]) => ({ x: pad.x + x * mm, y: pad.y + y * mm }));
    function sample(channel, margin = 0, mask = true) {
      pad.mask = mask;
      pad.solder_mask_margin = margin;
      const canvas = artwork(doc, profile, true, opts, channel).image;
      const ctx = canvas.getContext('2d');
      const color = ({ x, y }) => [...ctx.getImageData(
        (x - profile.left) * canvas.width / (profile.width * mm),
        (profile.top - y) * canvas.height / (profile.height * mm),
        1, 1,
      ).data];
      return {
        points: points.map(color),
        inside: color({ x: pad.x, y: pad.y + 187500 }),
        outside: color({ x: pad.x, y: pad.y + 312500 }),
      };
    }
    return {
      picks: points.map((p) => pick(p, new Set(), 'B.Cu')),
      channels: [0, 1].map((channel) => ({
        original: sample(channel),
        copper: sample(channel, 0, false),
        expanded: sample(channel, 125000),
        inset: sample(channel, -125000),
      })),
    };
  });
  assert.deepEqual(result.picks, ['P', '', 'P', '', '']);
  for (const { original, copper, expanded, inset } of result.channels) {
    const [gold, mask] = original.points;
    const covered = copper.points[0];
    assert.notDeepEqual(gold, mask);
    assert.notDeepEqual(covered, mask);
    assert.notDeepEqual(covered, gold);
    assert.deepEqual(original.points, [gold, mask, gold, mask, mask]);
    assert.deepEqual(copper.points, [covered, mask, covered, mask, mask]);
    assert.deepEqual(original.inside, gold);
    assert.deepEqual(original.outside, mask);
    assert.deepEqual(expanded.outside, gold);
    assert.deepEqual(inset.inside, covered);
    assert.deepEqual(inset.outside, mask);
  }
});
