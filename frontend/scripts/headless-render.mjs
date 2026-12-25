// One isolated export per request. Stdout is reserved for the Rust caller.
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createReadStream } from 'node:fs';
import { link, lstat, mkdtemp, rm, stat, writeFile } from 'node:fs/promises';
import { dirname, extname, isAbsolute, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { json } from 'node:stream/consumers';

const root = fileURLToPath(new URL('../', import.meta.url));
const extensions = {
  'render.3d': ['.png'],
  'render.field': ['.png'],
  'render.glb': ['.glb'],
  'render.video': ['.mp4', '.webm'],
  'render.assembly': ['.json'],
};
const mime = {
  '.png': 'image/png',
  '.json': 'application/json',
  '.glb': 'model/gltf-binary',
  '.mp4': 'video/mp4',
  '.webm': 'video/webm',
  '.js': 'text/javascript',
  '.wasm': 'application/wasm',
};

function check(request) {
  const { method, document: doc, params: p, board_data_sha256: hash } = request;
  if (!Object.hasOwn(extensions, method)) throw Error('未知离屏渲染方法');
  if (doc?.kind !== 'pcb' || !Array.isArray(doc.data?.objects)) throw Error('需要 PCB 文档快照');
  if (typeof p?.path !== 'string' || !isAbsolute(p.path)) throw Error('path 需要绝对路径');
  const ext = extname(p.path).toLowerCase();
  if (!extensions[method].includes(ext))
    throw Error('输出文件需使用 ' + extensions[method].join(' 或 '));
  const video = method === 'render.video';
  const raster = video || ext === '.png';
  const flags = ['components', 'estimates', 'mask', 'silk'];
  const allowed = new Set([
    'path',
    'document_id',
    'expected_revision',
    ...(method === 'render.assembly' ? [] : ['finish', ...flags]),
    ...(raster ? ['field', 'layer', 'opacity', 'view', 'width', 'height', 'report'] : []),
    ...(video ? ['fps', 'seconds', 'transient'] : []),
  ]);
  for (const key of Object.keys(p))
    if (!allowed.has(key)) throw Error(method + ' 不支持参数 ' + key);
  const number = (key, min, max, fallback, integer = true) => {
    const x = p[key] === undefined ? fallback : p[key];
    if (!Number.isFinite(x) || (integer && !Number.isInteger(x)) || x < min || x > max)
      throw Error(key + ' 需要 ' + min + ' 到 ' + max + (integer ? ' 的整数' : ' 的数值'));
    return x;
  };
  const overlay = method === 'render.field' || p.report !== undefined || p.field !== undefined;
  if (p.layer !== undefined && (p.field !== 'ground' || typeof p.layer !== 'string' || !p.layer))
    throw Error('layer 需要指定 field=ground 和有效的回流铜层名');
  if (overlay) {
    const r = p.report;
    if (r?.format !== 'pcbcraft.simulation/1')
      throw Error('report 需要 board.simulate 返回的仿真报告');
    if (r.board_data_sha256 !== undefined) {
      if (typeof hash !== 'string' || !/^[0-9a-f]{64}$/.test(hash) || hash !== r.board_data_sha256)
        throw Error('仿真报告与 PCB 数据指纹不匹配');
    } else if (
      !doc.id ||
      r.document_id !== doc.id ||
      !Number.isSafeInteger(doc.revision) ||
      r.revision !== doc.revision
    ) {
      throw Error('仿真报告与文档或修订号不匹配');
    }
    if (p.field === undefined) p.field = 'thermal';
    if (!['thermal', 'ground', 'emc'].includes(p.field))
      throw Error('field 需为 thermal、ground 或 emc');
    p.opacity = number('opacity', 0, 1, 0.8, false);
    if (method === 'render.field' && p.components === undefined) p.components = false;
  } else if (p.opacity !== undefined) throw Error('opacity 仅用于仿真场叠加');
  for (const key of [...flags, 'transient'])
    if (p[key] !== undefined && typeof p[key] !== 'boolean') throw Error(key + ' 必须是布尔值');
  number('finish', 0, 9, 0);
  if (raster) {
    if (p.view === undefined) p.view = method === 'render.field' ? 'top' : 'iso';
    if (!['iso', 'top', 'reverse', 'side', 'bottom'].includes(p.view)) throw Error('无效 view');
    p.width = number('width', 128, 4096, video ? 1280 : 1920);
    p.height = number('height', 128, 4096, video ? 720 : 1080);
  }
  if (video) {
    if (p.transient && p.field !== 'thermal') throw Error('transient 需要 thermal 网格及 report');
    if (p.width % 2 || p.height % 2) throw Error('视频宽高必须为偶数');
    p.fps = number('fps', 1, 60, 24);
    p.seconds = number('seconds', 0.1, 60, 6, false);
    if (Math.round(p.seconds * p.fps) < 2) throw Error('旋转视频至少需要两帧');
  }
  return ext;
}

// Build only the studio entry and its local assets. Playwright fulfills requests
// in memory, including the STEP worker and OCCT WASM. No listening socket.
async function bundle() {
  const { build } = await import('vite');
  const built = await build({
    root,
    configFile: false,
    publicDir: false,
    logLevel: 'silent',
    envFile: false,
    build: {
      target: 'es2022',
      write: false,
      minify: false,
      assetsInlineLimit: 0,
      rollupOptions: {
        input: join(root, 'src/studio/headless.ts'),
        preserveEntrySignatures: 'strict',
        output: { entryFileNames: 'entry.js', inlineDynamicImports: true },
      },
    },
  });
  const files = new Map();
  for (const asset of built.output) {
    const data = asset.type === 'asset' ? asset.source : asset.code;
    files.set('/' + asset.fileName, {
      body: Buffer.from(data),
      contentType: mime[extname(asset.fileName)],
    });
  }
  return files;
}

async function render(request, target, ext) {
  const { chromium } = await import('playwright');
  const files = await bundle();
  const browser = await chromium.launch({
    headless: true,
    executablePath: process.env.PCBC_CHROMIUM || undefined,
    args: ['--enable-unsafe-swiftshader', '--enable-webgl', '--disable-background-networking'],
  });
  try {
    const origin = 'https://pcbcraft.invalid';
    files.set('/', { body: '<!doctype html><body></body>', contentType: 'text/html' });
    // A single intercepted response travels base64-encoded through Chromium's
    // 100 MiB DevTools pipe. Keep STEP-heavy snapshots below that per-message
    // limit and decode UTF-8 only after reassembling the original bytes.
    const input = Buffer.from(JSON.stringify(request));
    const chunkSize = 8 * 1024 * 1024;
    const chunks = Math.ceil(input.length / chunkSize);
    for (let i = 0; i < chunks; i++) {
      files.set('/input/' + i, {
        body: input.subarray(i * chunkSize, (i + 1) * chunkSize),
        contentType: 'application/octet-stream',
      });
    }
    const context = await browser.newContext({ deviceScaleFactor: 1, serviceWorkers: 'block' });
    await context.route('**/*', (route) => {
      const url = new URL(route.request().url());
      const file = url.origin === origin && files.get(url.pathname);
      return file ? route.fulfill(file) : route.abort();
    });
    const page = await context.newPage();
    await page.goto(origin);
    const summary = await page.evaluate(async (count) => {
      const { prepare } = await import('/entry.js');
      const parts = [];
      for (let i = 0; i < count; i++) {
        const response = await fetch('/input/' + i);
        parts.push(await response.blob());
      }
      const { method, document: doc, params } = await new Response(new Blob(parts)).json();
      const job = await prepare(method, doc, params);
      window.readExport = job.read;
      return job.summary;
    }, chunks);
    files.clear();
    const read = async (frame) => {
      const bytes = await page.evaluate((sample) => window.readExport(sample), frame);
      if (!bytes) throw Error('离屏渲染未产生数据');
      return Buffer.from(bytes, 'base64');
    };
    if (request.method === 'render.video') {
      const { fps, seconds } = request.params;
      const frames = Math.round(fps * seconds);
      await encode(target, ext, fps, frames, read);
      Object.assign(summary, { fps, frames, seconds: frames / fps });
    } else {
      await writeFile(target, await read(), { flag: 'wx' });
    }
    return summary;
  } finally {
    await browser.close();
  }
}

// Generate one frame at a time. The encoder controls backpressure. A slow GPU
// changes render time but never changes the orbit, frame count or duration.
async function encode(target, ext, fps, frames, read) {
  const codec =
    ext === '.mp4'
      ? ['-c:v', 'libx264', '-crf', '17', '-movflags', '+faststart']
      : ['-c:v', 'libvpx-vp9', '-b:v', '0', '-crf', '23', '-row-mt', '1'];
  const proc = spawn(
    process.env.PCBC_FFMPEG || 'ffmpeg',
    [
      '-nostdin',
      '-n',
      '-v',
      'error',
      '-f',
      'image2pipe',
      '-framerate',
      String(fps),
      '-vcodec',
      'png',
      '-i',
      'pipe:0',
      '-an',
      ...codec,
      '-pix_fmt',
      'yuv420p',
      target,
    ],
    { stdio: ['pipe', 'ignore', 'pipe'] },
  );
  let problem = '';
  proc.stderr.on('data', (chunk) => {
    problem = (problem + chunk.toString()).slice(-4000);
  });
  proc.stdin.on('error', (error) => {
    problem ||= error.message;
  });
  proc.on('error', (error) => {
    problem ||= error.message;
  });
  const closed = new Promise((resolve) => proc.once('close', resolve));
  try {
    for (let i = 0; i < frames; i++) {
      const frame = await read({ turn: i / frames, time: i / (frames - 1) });
      if (proc.stdin.destroyed) throw Error('视频编码器已退出');
      await new Promise((resolve, reject) =>
        proc.stdin.write(frame, (err) => (err ? reject(err) : resolve())),
      );
    }
    proc.stdin.end();
    if ((await closed) !== 0) throw Error('视频编码失败');
  } catch (error) {
    proc.kill();
    await closed;
    throw Error('ffmpeg · ' + (problem.trim() || error.message));
  }
}

async function main() {
  const request = await json(process.stdin);
  const ext = check(request);
  const {
    method,
    document: doc,
    params: { path },
  } = request;
  const current = await lstat(path).catch((error) => {
    if (error.code !== 'ENOENT') throw error;
  });
  if (current) throw Error('输出文件已存在，拒绝覆盖 ' + path);
  const dir = await mkdtemp(join(dirname(path), '.pcbcraft-'));
  const target = join(dir, 'export' + ext);
  try {
    const summary = await render(request, target, ext);
    const { size: bytes } = await stat(target);
    if (!bytes) throw Error('渲染结果为空');
    const hash = createHash('sha256');
    for await (const chunk of createReadStream(target)) hash.update(chunk);
    // link fails atomically if another exporter won the race for this path.
    await link(target, path);
    return {
      method,
      path,
      document_id: doc.id,
      revision: doc.revision,
      mime_type: mime[ext],
      bytes,
      sha256: hash.digest('hex'),
      ...summary,
    };
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

main().then(
  (result) => process.stdout.write(JSON.stringify(result) + '\n'),
  (error) => {
    process.stderr.write(error.message + '\n');
    process.exitCode = 1;
  },
);
