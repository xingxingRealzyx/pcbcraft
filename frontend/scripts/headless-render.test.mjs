import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync, execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('./headless-render.mjs', import.meta.url));
const sha = (data) => createHash('sha256').update(data).digest('hex');
const board = {
  id: 'sample',
  kind: 'pcb',
  name: 'Step.PcbDoc',
  revision: 7,
  data: {
    board_thickness_nm: 1_600_000,
    objects: [
      { type: 'outline', id: 'board', x: 0, y: 0, w: 30_000_000, h: 20_000_000 },
      { type: 'pad', id: 'hole', x: 10_000_000, y: 0, drill: 1_000_000, mount: 'np_thru_hole' },
      ...['U1', 'U2'].map((name) => ({
        type: 'footprint',
        id: name,
        name,
        x: 0,
        y: 0,
        rotation: 30,
        library: 'SOIC-8',
        model_key: 'SO8',
      })),
    ],
  },
};
const field = {
  format: 'pcbcraft.simulation/1',
  document_id: board.id,
  revision: board.revision,
  thermal: {
    bounds_mm: [-15, -10, 15, 10],
    rows: 2,
    cols: 2,
    active_mask: [false, true, true, true],
    temperatures_c: [999, 26, 27, 29],
  },
};
function tempDir(t) {
  const dir = mkdtempSync(join(tmpdir(), 'pcbcraft-render-'));
  t.after(() => rmSync(dir, { force: true, recursive: true }));
  return dir;
}
function run(method, document, params, error, board_data_sha256, env = {}) {
  const result = spawnSync(process.execPath, [script], {
    input: JSON.stringify({ method, document, params, board_data_sha256 }),
    encoding: 'utf8',
    timeout: 90_000,
    env: { ...process.env, ...env },
  });
  assert.ifError(result.error);
  if (error) {
    assert.equal(result.status, 1);
    assert.equal(result.stdout, '');
    assert.match(result.stderr, error);
    return;
  }
  assert.equal(result.status, 0, result.stderr);
  const r = JSON.parse(result.stdout);
  const bytes = readFileSync(params.path);
  assert.equal(r.path, params.path);
  assert.equal(r.method, method);
  assert.equal(r.document_id, document.id);
  assert.equal(r.revision, document.revision);
  assert.equal(r.bytes, bytes.length);
  assert.equal(r.sha256, sha(bytes));
  return { r, bytes };
}
test('refuse clobber, invalid dimensions and stale or malformed fields', (t) => {
  const dir = tempDir(t);
  const path = join(dir, 'field.png');
  run('render.field', board, { path }, /board.simulate/);
  run('render.field', board, { path, report: { ...field, revision: 0 } }, /修订号/);
  run(
    'render.field',
    board,
    { path, report: { ...field, board_data_sha256: 'a'.repeat(64) } },
    /指纹/,
    'b'.repeat(64),
  );
  run(
    'render.field',
    board,
    { path, report: { ...field, thermal: { ...field.thermal, active_mask: [true] } } },
    /掩码/,
  );
  run('render.video', board, { path: join(dir, 'bad.mp4'), height: 401 }, /偶数/);
  run('render.glb', board, { path }, /glb/);
  assert.deepEqual(readdirSync(dir), []);
  writeFileSync(path, 'existing');
  run('render.3d', board, { path }, /拒绝覆盖/);
  assert.equal(readFileSync(path, 'utf8'), 'existing');
});

function stepBoard(translation_xyz = [0, 0, 0]) {
  const body = readFileSync(
    new URL('../../docs/ui-ux/NE555-器件模型/resources/SOIC-8.step', import.meta.url),
    'utf8',
  );
  const doc = structuredClone(board);
  doc.data.models = {
    SO8: {
      manifest: {
        facets: {
          body: {
            status: 'ready',
            source: { path: 'body', sha256: sha(body) },
            translation_xyz,
            rotation_xyz: [0, 0, 0],
          },
        },
      },
      resources: { body },
    },
  };
  return doc;
}

test('a split UTF-8 character and subsequent STEP data survive chunked export', (t) => {
  const dir = tempDir(t);
  const method = 'render.assembly';
  const doc = { padding: '', ...stepBoard(), name: '电源板.PcbDoc' };
  const params = { path: join(dir, 'split.json') };
  const input = JSON.stringify({ method, document: doc, params });
  const start = Buffer.byteLength(input.slice(0, input.indexOf(doc.name)));
  // The first byte of 电 should be the final byte of the first 8 MiB part.
  doc.padding = 'x'.repeat(8 * 1024 * 1024 - start - 1);
  const { r } = run(method, doc, params);
  assert.equal(r.name, doc.name);
  assert.equal(r.step_count, 2);
});

test('direct headless assembly uses the STEP worker, checks rotated contacts and serializes GLB', (t) => {
  const dir = tempDir(t);
  const doc = stepBoard();
  const inspection = run('render.assembly', doc, { path: join(dir, 'report.json') });
  const data = JSON.parse(inspection.bytes);
  assert.equal(data.format, 'pcbcraft.assembly/1');
  assert.equal(data.parts[0].kind, 'step', data.parts[0].problem);
  assert.deepEqual(data.contacts, [['U1', 'U2']]);
  assert.equal(inspection.r.step_count, 2);
  assert.equal(inspection.r.contact_count, 1);
  assert.equal(inspection.r.mesh_contact_count, 1);
  assert.equal(inspection.r.unchecked_pairs, 0);
  assert.equal(data.mesh_checks[0].finding, 'surface_contact');
  assert.deepEqual(data.mesh_checks[0].refs, ['U1', 'U2']);
  assert.equal(inspection.r.drills, 1);
  const { bytes } = run('render.glb', doc, { path: join(dir, 'assembly.glb'), estimates: false });
  assert.equal(bytes.subarray(0, 4).toString(), 'glTF');
  assert.equal(bytes.readUInt32LE(8), bytes.length);
  const glb = JSON.parse(bytes.subarray(20, 20 + bytes.readUInt32LE(12)));
  for (const name of ['U1', 'U2', 'F.Cu', 'B.Cu', 'FR4'])
    assert.ok(
      glb.nodes.some((n) => n.name === name),
      name,
    );
});
test('bottom mounting reflects local X before rotation for STEP, explicit and inferred bodies', (t) => {
  const dir = tempDir(t);
  const doc = stepBoard([0.8, 0.3, 0.1]);
  const [, , top, back] = doc.data.objects;
  top.rotation = 90;
  Object.assign(back, { rotation: 90, layer: 'B.Cu' });
  doc.data.objects.push(
    { ...back, id: 'spare', name: 'spare', dnp: true },
    {
      ...back, id: 'declared', name: 'declared', model_key: undefined,
      w: 1_000_000, h: 1_000_000, body_size_nm: [3_000_000, 2_000_000],
      body_offset_nm: [800_000, 300_000], height_nm: 1_200_000,
    },
    { ...back, id: 'inferred', name: 'inferred', model_key: undefined, layer: 'Bottom Layer' },
    {
      type: 'pad', id: 'p', parent: 'inferred', layer: 'B.Cu',
      x: -300_000, y: -800_000, w: 500_000, h: 900_000,
    },
  );
  const { r, bytes } = run('render.glb', doc, { path: join(dir, 'faces.glb'), estimates: true });
  assert.equal(r.step_count, 2);
  const { nodes } = JSON.parse(bytes.subarray(20, 20 + bytes.readUInt32LE(12)));
  assert.ok(!nodes.some((n) => n.name === 'spare'));
  // Matrices in the board frame are column-major, in mm. The root node
  // converts the whole assembly to metres. Check the actual serialized poses.
  for (const name of ['U1', 'U2', 'declared', 'inferred']) {
    const part = nodes.find((n) => n.name === name);
    const m = part.matrix;
    const offset = nodes[part.children[0]].matrix.slice(12, 15);
    const point = [0, 1, 2].map((i) =>
      m[12 + i] + m[i] * offset[0] + m[i + 4] * offset[1] + m[i + 8] * offset[2],
    );
    const sign = name === 'U1' ? 1 : -1;
    assert.ok(Math.abs(point[0] + 0.3) < 1e-6, name);
    assert.ok(Math.abs(point[1] - sign * 0.8) < 1e-6, name);
    assert.ok(sign * point[2] > 0.8, name);
    assert.ok(Math.abs(m[10] - sign) < 1e-6, name);
  }
});

test('ground overlay selects a reached inner plane and records its depth', (t) => {
  const dir = tempDir(t);
  const layers = Array.from({ length: 64 }, (_, i) =>
    i === 0 ? 'F.Cu' : i === 63 ? 'B.Cu' : 'In' + i + '.Cu',
  );
  const doc = { ...board, data: { ...board.data, layers, board_thickness_nm: 4_800_000 } };
  const ground = {
    rows: 2,
    cols: 2,
    pitch_mm: [15, 10],
    copper_layers: layers,
    layer_grids: [
      { layer: 'F.Cu', z_nm: 0, mv: [2, 0, 0, 0], mask: [true, false, false, false] },
      {
        layer: 'In62.Cu', z_nm: 4_723_810,
        mv: [999, 4, 9, 7], mask: [false, true, true, true],
      },
    ],
  };
  const params = {
    path: join(dir, 'inner.png'), report: { ...field, ground },
    field: 'ground', layer: 'In62.Cu', width: 300, height: 200,
  };
  run('render.field', doc, { ...params, layer: 'In61.Cu' }, /回流源/);
  run('render.field', doc, { ...params, field: 'thermal' }, /field=ground/);
  const { r } = run('render.field', doc, params);
  assert.equal(r.projection.layer, 'In62.Cu');
  assert.equal(r.projection.z_nm, 4_723_810);
  assert.equal(r.projection.max, 9);
  assert.equal(r.projection.min, 4);
  assert.deepEqual(r.projection.active_samples, [3]);
});

test('masked thermal field uses active samples and exact PNG dimensions', (t) => {
  const dir = tempDir(t);
  const params = { width: 480, height: 320, view: 'bottom', components: false };
  const image = run('render.3d', board, { ...params, path: join(dir, 'bottom.png'), finish: 8 });
  const { r, bytes } = run('render.field', board, {
    ...params,
    path: join(dir, 'overlay.png'),
    report: field,
  });
  assert.equal(bytes.subarray(1, 4).toString(), 'PNG');
  assert.equal(bytes.readUInt32BE(16), 480);
  assert.equal(bytes.readUInt32BE(20), 320);
  assert.notEqual(image.r.sha256, r.sha256);
  assert.equal(r.projection.unit, '°C');
  assert.equal(r.projection.max, 29);
  assert.equal(r.projection.min, 26);
  assert.deepEqual(r.projection.active_samples, [3]);
});

const ffmpeg = process.env.PCBC_FFMPEG || 'ffmpeg';
const hasEncoder = spawnSync(ffmpeg, ['-version']).status === 0;
if (hasEncoder)
  test('frame-indexed movie renders distinct frames and cleans up when encoding fails', (t) => {
    const dir = tempDir(t);
    const params = { path: join(dir, 'orbit.mp4'), width: 320, height: 240, fps: 6, seconds: 1 };
    run('render.video', board, params, /ffmpeg/, undefined, { PCBC_FFMPEG: join(dir, 'missing') });
    assert.deepEqual(readdirSync(dir), []);
    const { r, bytes } = run('render.video', board, params);
    assert.equal(r.frames, 6);
    assert.equal(bytes.subarray(4, 8).toString(), 'ftyp');
    const frames = execFileSync(ffmpeg, ['-v', 'error', '-i', params.path, '-f', 'framemd5', '-'], {
      encoding: 'utf8',
    })
      .split('\n')
      .filter((s) => s.startsWith('0,'))
      .map((s) => s.split(',').at(-1));
    assert.equal(frames.length, 6);
    assert.ok(new Set(frames).size >= 5);
    const dynamic = {
      ...params,
      path: join(dir, 'thermal.mp4'),
      transient: true,
      field: 'thermal',
      report: field,
    };
    run('render.video', board, dynamic, /瞬态/);
    const report = structuredClone(field);
    report.thermal.transient = {
      times_s: [0, 1, 10],
      temperatures_c: [
        [999, 20, 20, 20],
        [999, 23, 26, 24],
        [999, 32, 41, 38],
      ],
    };
    const transient = run('render.video', board, { ...dynamic, report });
    assert.deepEqual(transient.r.projection.transient.times_s, [0, 1, 10]);
    assert.equal(transient.r.projection.min, 20);
    assert.equal(transient.r.projection.max, 41);
  });

if (process.env.PCBC_A3_DIR)
  test('SwiftF405 A3 R51 · real board, 3D field overlays and board report', (t) => {
    const dir = tempDir(t);
    const root = process.env.PCBC_A3_DIR;
    const doc = JSON.parse(readFileSync(join(root, 'SwiftF405.PcbDoc'), 'utf8'));
    doc.id = 'a3-test';
    const report = JSON.parse(readFileSync(join(root, 'checks/A3-board.json'), 'utf8'));
    assert.equal(doc.revision, 51);
    for (const [field, max] of [
      ['thermal', report.thermal.max_temp_c],
      ['emc', report.sweep.combined.peak_ut],
      ['ground', Math.max(...report.ground.top_mv, ...report.ground.bottom_mv)],
    ]) {
      const { r } = run(
        'render.field',
        doc,
        {
          field,
          report,
          width: 640,
          height: 480,
          components: true,
          view: field === 'ground' ? 'reverse' : 'iso',
          path: join(dir, field + '.png'),
        },
        undefined,
        report.board_data_sha256,
      );
      assert.equal(r.projection.max, max);
      assert.equal(r.part_count, 47);
      assert.equal(r.drills, 94);
      assert.equal(r.contact_count, 0);
      assert.ok(existsSync(r.path));
    }
  });
