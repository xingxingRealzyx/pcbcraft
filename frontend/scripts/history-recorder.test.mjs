import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';

const root = fileURLToPath(new URL('../', import.meta.url));
const repo = path.resolve(root, '..');
const cli = process.env.PCBC_TEST_BINARY || path.resolve(
  repo,
  process.env.CARGO_TARGET_DIR || 'target',
  'debug',
  process.platform === 'win32' ? 'pcb.exe' : 'pcb',
);
const ffmpeg = spawnSync('ffmpeg', ['-version']).status === 0;

// Both directions consume the original archive bytes, without translating the schema.
async function exportCliHistory(dir) {
  if (!existsSync(cli) && process.env.PCBC_SKIP_BUILD !== '1')
    execFileSync('cargo', ['build', '-p', 'pcb-cli', '--bin', 'pcb'], {
      cwd: repo,
      env: { ...process.env, CARGO_INCREMENTAL: '0' },
      stdio: 'inherit',
    });
  const output = path.join(dir, 'cli.json');
  const board = { type: 'outline', id: 'outline', x: 0, y: 0, w: 24_000_000, h: 14_000_000 };
  const trace = {
    type: 'track',
    id: 'track',
    x: -6_000_000,
    y: 0,
    x2: 6_000_000,
    y2: 0,
    width: 500_000,
    layer: 'B.Cu',
    net: 'VCC',
  };
  const commands = [
    { method: 'document.new', params: { kind: 'pcb', name: 'Recorded.PcbDoc' } },
    { method: 'object.add', params: { object: board } },
    { method: 'history.start', params: { mirrored: true, width: 640, height: 360 } },
    { method: 'object.add', params: { object: trace } },
    { method: 'document.undo' },
    { method: 'history.export', params: { path: output } },
  ];
  const results = execFileSync(cli, ['design', '--batch', '--fail-fast'], {
    input: commands.map((command) => JSON.stringify(command)).join('\n') + '\n',
    encoding: 'utf8',
  })
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line));
  assert.equal(results.length, commands.length);
  assert.equal(results.at(-1).result.frames, 3);
  return readFile(output);
}

async function encodeDesktopHistory(dir, bytes) {
  const archive = path.join(dir, 'desktop.json');
  const movie = path.join(dir, 'desktop.webm');
  await writeFile(archive, bytes);
  const summary = JSON.parse(
    execFileSync(
      cli,
      [
        'history',
        'video',
        '--archive',
        archive,
        '--path',
        movie,
        '--fps',
        '8',
        '--seconds',
        '0.25',
      ],
      { encoding: 'utf8' },
    ),
  );
  assert.equal(summary.frames, 5);
  assert.equal(summary.seconds_per_frame, 0.25);
  // Decode all ten output frames. Downsampling by ten keeps the raw buffer
  // small. The first point follows the short white trace through undo/redo,
  // and the second point is reached only on the final, longer revision.
  const raw = execFileSync('ffmpeg', [
    '-v',
    'error',
    '-i',
    movie,
    '-vf',
    'scale=128:72',
    '-f',
    'rawvideo',
    '-pix_fmt',
    'gray',
    '-',
  ]);
  assert.equal(raw.length, 128 * 72 * 10);
  const activeFrames = (x) =>
    Array.from({ length: 10 }, (_, frame) => frame).filter(
      (frame) => raw[frame * 128 * 72 + 15 * 128 + x] > 180,
    );
  assert.deepEqual(activeFrames(8), [2, 3, 6, 7, 8, 9]);
  assert.deepEqual(activeFrames(18), [8, 9]);
  return readFile(movie);
}

test(
  'revision history isolates tabs, labels undo, pauses, plays and exports offline',
  { timeout: 60_000 },
  async (t) => {
    const server = await createServer({
      root,
      logLevel: 'error',
      server: { hmr: false, port: 0, host: '127.0.0.1', strictPort: false },
    });
    t.after(() => server.close());
    await server.listen();
    const browser = await chromium.launch({
      executablePath: process.env.PCBC_CHROMIUM || undefined,
    });
    t.after(() => browser.close());
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    page.setDefaultTimeout(8000);
    const errors = [];
    page.on('pageerror', (e) => errors.push(String(e)));
    await page.route('**/history.html', (route) =>
      route.fulfill({
        contentType: 'text/html',
        body: '<div class="editor-canvas"><canvas width="640" height="320"></canvas></div><div id="root"></div>',
      }),
    );
    await page.goto(server.resolvedUrls.local[0] + 'history.html');
    await page.evaluate(async () => {
      const [
        {
          default: { createElement },
        },
        {
          default: { createRoot },
        },
        { default: HistoryRecorder, markHistoryEdit },
      ] = await Promise.all([
        import('/node_modules/.vite/deps/react.js'),
        import('/node_modules/.vite/deps/react-dom_client.js'),
        import('/src/HistoryRecorder.tsx'),
        import('/src/style.css'),
      ]);
      const root = createRoot(document.getElementById('root'));
      const canvas = document.querySelector('canvas');
      const ctx = canvas.getContext('2d');
      window.render = ({
        id = 'board',
        revision = 0,
        open = true,
        method,
        count = revision,
        kind = 'pcb',
        face = 'front',
        stale = false,
      }) => {
        const doc = {
          id,
          name: '/private/' + id + '.PcbDoc',
          kind,
          revision,
          data: {
            objects: Array.from({ length: count }, () => ({ type: 'track' })),
            models: { privateResource: 'asset-bytes' },
          },
        };
        ctx.fillStyle = id === 'board' ? '#193745' : '#c7c7c7';
        ctx.fillRect(0, 0, 640, 320);
        ctx.fillStyle = 'white';
        ctx.fillRect(20, 50, Math.min(590, 40 * count), 10);
        canvas.dataset.view = JSON.stringify({
          document_id: stale ? 'other' : id,
          revision,
          board_face: face,
        });
        if (method) markHistoryEdit(id, revision, method);
        root.render(
          createElement(HistoryRecorder, {
            doc,
            open,
            onClose: () => window.render({ id, revision, open: false }),
          }),
        );
      };
      window.render({ open: false });
    });
    const update = (params) => page.evaluate((p) => window.render(p), params);
    const button = (name) => page.getByRole('button', { name, exact: true });
    const until = (n) =>
      page.waitForFunction(
        (n) => document.querySelectorAll('.history-list button').length === n,
        n,
      );
    const actions = () => page.locator('.history-list strong').allTextContents();
    await page.waitForFunction(() => document.querySelector('canvas').dataset.view);
    await update({});
    await until(1);
    await update({ revision: 1 });
    await until(2);
    await update({ revision: 2, count: 0, method: 'document.undo' });
    await until(3);
    await update({ revision: 3, count: 1, method: 'document.redo', face: 'back' });
    await until(4);
    assert.deepEqual(await actions(), ['新建文档', '布线', '撤销', '重做']);
    await update({ id: 'other', kind: 'sch' });
    await until(1);
    assert.match(await page.locator('.history-meta').textContent(), /原理图/);
    await update({ revision: 3 });
    await until(4);
    await button('暂停记录').click();
    await update({ revision: 4 });
    await button('继续记录').click();
    await update({ revision: 5, stale: true });
    await page.evaluate(
      () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))),
    );
    await update({ revision: 6 });
    await until(5);
    assert.deepEqual(await actions(), ['新建文档', '布线', '撤销', '重做', '修订快照']);
    await page.getByLabel('每帧时长').selectOption('0.25');
    await button('播放').click();
    await button('暂停回放').waitFor();
    await button('播放').waitFor();
    assert.match(await page.locator('.history-meta').textContent(), /R6/);
    if (process.env.PCBC_UI_SCREENSHOTS)
      await page.screenshot({ path: process.env.PCBC_UI_SCREENSHOTS + '/history.png' });
    async function download(name) {
      const [dl] = await Promise.all([
        page.waitForEvent('download', { timeout: 15000 }),
        button(name).click(),
      ]);
      return { name: dl.suggestedFilename(), bytes: await readFile(await dl.path()) };
    }
    const json = await download('导出记录');
    assert.equal(json.name, 'board-history.json');
    const raw = json.bytes.toString();
    assert.equal(raw[0], '{');
    assert.doesNotMatch(raw, /private|asset-bytes/);
    const data = JSON.parse(raw);
    assert.deepEqual(
      data.frames.map((f) => f.revision),
      [0, 1, 2, 3, 6],
    );
    assert.equal(data.frames[3].face, 'PCB 底层');
    assert.ok(data.frames.every((f) => f.image.startsWith('data:image/jpeg;base64,/9j/')));
    await button('清空').click();
    await button('确认清空当前记录').click();
    await until(0);
    const read = (buffer) =>
      page
        .locator('input[type="file"]')
        .setInputFiles({ name: 'history.json', mimeType: 'application/json', buffer });
    await read(Buffer.from('{}'));
    await page.getByText(/无效的设计记录/).waitFor();
    await read(json.bytes);
    await until(5);
    await button('导出视频').click();
    await button('取消导出').click();
    await page.getByText('已取消导出').waitFor();
    const movie = await download('导出视频');
    assert.match(movie.name, /^board-history\.(mp4|webm)$/);
    assert.ok(movie.bytes.length > 1000);
    const videoSize = (bytes, ext) =>
      page.evaluate(
        async ({ bytes, ext }) => {
          const player = document.createElement('video');
          player.muted = true;
          player.src = URL.createObjectURL(
            new Blob([new Uint8Array(bytes)], { type: 'video/' + ext }),
          );
          try {
            await player.play();
            player.pause();
            return [player.videoWidth, player.videoHeight];
          } finally {
            URL.revokeObjectURL(player.src);
          }
        },
        { bytes: [...bytes], ext },
      );
    assert.deepEqual(await videoSize(movie.bytes, movie.name.split('.').pop()), [1920, 1080]);
    await button('返回当前文档').click();
    await until(0);

    await t.test(
      'CLI and desktop read each other’s exported histories',
      {
        skip: !ffmpeg && 'FFmpeg is needed to encode history frames',
      },
      async (sub) => {
        const dir = await mkdtemp(path.join(tmpdir(), 'pcb-history-'));
        sub.after(() => rm(dir, { recursive: true, force: true }));
        const cliBytes = await exportCliHistory(dir);
        await read(cliBytes);
        await until(3);
        assert.equal(
          await page.locator('.history-dialog header span').textContent(),
          'Recorded.PcbDoc',
        );
        assert.deepEqual(await actions(), ['history.start', 'object.add', 'document.undo']);
        const pixels = [];
        let previous = '';
        for (const revision of [1, 2, 3]) {
          await page
            .locator('.history-list button')
            .nth(revision - 1)
            .click();
          assert.match(await page.locator('.history-meta').textContent(), /PCB 底层/);
          await page.waitForFunction(
            ({ revision, previous }) => {
              const image = document.querySelector('.history-stage img');
              return (
                image?.alt === '设计画面 · 修订 ' + revision &&
                image.src !== previous &&
                image.complete
              );
            },
            { revision, previous },
          );
          const frame = await page.locator('.history-stage img').evaluate(async (image) => {
            await image.decode();
            const canvas = document.createElement('canvas');
            canvas.width = image.naturalWidth;
            canvas.height = image.naturalHeight;
            const ctx = canvas.getContext('2d');
            ctx.drawImage(image, 0, 0);
            return {
              src: image.src,
              width: canvas.width,
              height: canvas.height,
              center: [...ctx.getImageData(320, 180, 1, 1).data],
            };
          });
          assert.deepEqual([frame.width, frame.height], [640, 360]);
          previous = frame.src;
          pixels.push(frame.center);
        }
        assert.notDeepEqual(pixels[1], pixels[0]);
        assert.deepEqual(pixels[2], pixels[0]);
        await button('返回当前文档').click();
        await until(0);
        const cliMovie = await encodeDesktopHistory(dir, json.bytes);
        assert.deepEqual(await videoSize(cliMovie, 'webm'), [1280, 720]);
      },
    );
    assert.deepEqual(errors, []);
  },
);
