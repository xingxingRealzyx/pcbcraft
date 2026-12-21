// Share the real batch transport across workbench tests. Each session gets a
// private, empty catalog and temporary files, independent of desktop settings.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';

const repo = fileURLToPath(new URL('../../', import.meta.url));

export function engine(t, env = {}) {
  if (process.env.PCBC_SKIP_BUILD !== '1')
    execFileSync(
      'cargo',
      ['build', '-p', 'pcb-cli', '--bin', 'pcb', '--features', 'library-sandbox'],
      {
        cwd: repo,
        stdio: 'inherit',
      },
    );
  const binary =
    process.env.PCBC_TEST_BINARY ||
    path.resolve(
      repo,
      process.env.CARGO_TARGET_DIR || 'target',
      'debug',
      process.platform === 'win32' ? 'pcb.exe' : 'pcb',
    );
  const dir = mkdtempSync(path.join(tmpdir(), 'pcbcraft-ui-'));
  const child = spawn(binary, ['design', '--batch'], {
    cwd: repo,
    env: { ...process.env, ...env, PCBCRAFT_LIBRARY_HOME: path.join(dir, 'catalog') },
  });
  t.after(() => {
    child.stdin.end();
    rmSync(dir, { recursive: true, force: true });
  });
  const pending = [];
  createInterface({ input: child.stdout }).on('line', (line) => {
    const { result, error } = JSON.parse(line);
    const job = pending.shift();
    if (error) job.reject(Error(error));
    else job.resolve(result);
  });
  child.on('exit', (code) => {
    while (pending.length) pending.shift().reject(Error('Rust session exited (' + code + ')'));
  });
  function request(method, params = {}) {
    return new Promise((resolve, reject) => {
      pending.push({ resolve, reject });
      child.stdin.write(JSON.stringify({ method, params }) + '\n');
    });
  }
  request.dir = dir;
  return request;
}

// Exercise the same build, preview and activation as an isolated library
// maintainer. No template is ever placed directly into an engineering document.
export async function installTestParts(request, ids = ['R_0603', 'C_0603', 'STM32F405RGT6']) {
  const file = path.join(request.dir, 'Fixtures.IntLib');
  await request('parts.build', {
    library_id: 'Fixtures',
    path: file,
    items: ids.map((part_id) => ({ part_id, template_id: part_id })),
  });
  const preview = await request('parts.install', { path: file, preview: true });
  assert.equal(preview.current_sha256, 'none');
  assert.equal(preview.total, ids.length);
  const result = await request('parts.install', {
    path: file,
    preview: false,
    expected_sha256: preview.sha256,
    expected_current: preview.current_sha256,
  });
  assert.equal(result.installed, true);
}

// Load pre-library instances through file open only. Continue exercising
// add_many for ordinary traces, copper and pads in the other fixtures.
export async function populateFixture(request, { objects }) {
  if (!objects.some((o) => o.type === 'component' || o.type === 'footprint')) {
    return request('object.add_many', { objects });
  }
  const { name, kind, revision, data } = await request('document.get');
  assert.match(name, /\.(SchDoc|PcbDoc)$/i);
  const file = path.join(request.dir, name);
  data.objects.push(...objects);
  writeFileSync(
    file,
    JSON.stringify({
      format: 'pcbcraft.design',
      version: 1,
      kind,
      name,
      revision: revision + 1,
      data,
    }),
    { flag: 'wx' },
  );
  await request('document.close', { discard: true });
  await request('document.open', { path: file });
}
