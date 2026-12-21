import assert from 'node:assert/strict';
import { test } from 'node:test';
import { mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { engine } from './design-engine.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const button = (host, name) => host.getByRole('button', { name, exact: true });

// Exercise the full workbench with deterministic IPC responses even when no
// sibling simulator binary is installed. Optional live run below uses a real sheet.
async function setup(t, { english = false, live, spice = false, diagnostics = [], noise } = {}) {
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
  page.setDefaultTimeout(live ? 90000 : 6000);
  const errors = [],
    calls = [],
    csv = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  const doc = {
    id: 'circuit',
    kind: 'sch',
    name: 'AIR 31.SchDoc',
    revision: 5,
    can_undo: false,
    can_redo: false,
    read_only: false,
    dirty: false,
    path: null,
    data: {
      grid_nm: 1270000,
      objects: ['R7', 'C25', 'U1', 'R8'].map((name, i) => ({
        type: 'component',
        id: 'c' + i,
        name,
        value: ['10k', '1uF', 'MCU', '0Ω'][i],
        x: i * 10000000,
        y: 0,
        w: 4000000,
        h: 4000000,
        pins: [],
      })),
    },
  };
  const nets = [
    ['3V3', [0, 2]],
    ['RESET', [0, 1, 2]],
    ['GND', [1, 2, 3]],
    ['OTHER', [2, 3]],
  ].map(([name, ids]) => ({
    name,
    pins: ids.map((i) => ({
      reference: doc.data.objects[i].name,
      object_id: 'c' + i,
      xy_nm: [i * 10000000, 0],
    })),
  }));
  await page.exposeFunction('nativeCall', async ({ method, params }) => {
    if (method === 'system.info') return {};
    if (method === 'agent.proposals') return { proposals: [] };
    if (live) {
      try {
        return await live(method, params);
      } catch (e) {
        if (method.startsWith('sheet.')) t.diagnostic(String(e));
        throw e;
      }
    }
    if (method === 'workspace.get') return { active: doc.id, documents: [doc] };
    if (method === 'sheet.netlist') return { valid: !diagnostics.length, nets, diagnostics };
    if (method === 'sheet.simulate') {
      calls.push(params);
      if (!spice && params.references.includes('U1')) throw Error('器件未建模 · U1');
      const { kind } = params.analysis;
      if (kind === 'noise' && noise instanceof Error) throw noise;
      const data = {
        document_id: 'circuit',
        revision: doc.revision,
        basis: spice ? 'spice' : 'nominal',
        partial: !!params.references.length,
        total: 4,
        preview: params.preview,
        fingerprint: 'ee123',
        components: [
          { reference: 'R7', value: '10k', part_id: 'C25744', element: 'R' },
          { reference: 'C25', value: '1uF', part_id: 'C52923', element: 'C' },
        ],
        boundary: [{ reference: 'U1', pin: '4', name: 'CHIP_PU', net: 'RESET' }],
        deck: '* RC\nR7 RESET 3V3 10k\nC25 RESET 0 1u',
      };
      if (spice) {
        data.components.push({
          reference: 'U1',
          value: 'TEST',
          part_id: 'TEST-ONLY',
          element: 'X',
          pins: ['RESET', '3V3', 'OTHER', 'GND'],
          spice: {
            source: 'Synthetic fixture',
            basis: 'estimated',
            entry_point: 'TEST_BUFFER',
            sha256: 'ab'.repeat(32),
            file_sha256: 'cd'.repeat(32),
            reviewer: 'TEST-ONLY',
            evidence: 'Synthetic regression only',
            license: 'TEST-ONLY',
            ports: ['IN', 'OUT', 'V+', 'V-'].map((name, i) => ({
              name,
              symbol_pin: String(i + 2),
            })),
          },
        });
        data.boundary = [];
        data.components.push({ reference: 'R8', value: '0Ω', part_id: 'TEST', element: 'jumper' });
      }
      if (params.study) {
        const s = params.study;
        data.study = s;
        data.study_runs = s.points ?? s.samples ?? 2 ** s.parts.length;
        data.study_samples = kind === 'tran' ? 5001 : kind === 'op' ? 1 : 4;
        data.fingerprint = JSON.stringify(s);
        if (!params.preview) {
          const limited = s.lower != null || s.upper != null;
          const rows = Array.from({ length: data.study_runs }, (_, i) => {
            const value = [3.29, 3.28, 3.26, 3.25][i % 4];
            return {
              values_si: s.parts.map(({ reference }, j) =>
                reference === 'R7' ? (i % 2 ? 10500 : 9500) : i & 2 ? 1.1e-6 : 9e-7,
              ),
              value,
              pass: limited
                ? value >= (s.lower ?? -Infinity) && value <= (s.upper ?? Infinity)
                : null,
            };
          });
          data.study_result = {
            unit: s.probe === 'voltage' ? 'V' : 'A',
            nominal: 3.27765,
            summary: {
              min: 3.25,
              max: 3.29,
              mean: 3.27,
              stddev: 0.01581,
              p05: 3.2515,
              p50: 3.27,
              p95: 3.2885,
              passed: limited ? rows.filter((r) => r.pass).length : null,
            },
            rows,
          };
        }
      }
      if (params.preview) return data;
      if (kind === 'noise') return { ...data, result: { kind, version: '0.6.0', ...noise } };
      const axis = {
        op: [0],
        tran: Array.from({ length: 5001 }, (_, i) => i / 100000),
        dc: [0, 1, 2, 3],
        ac: [1, 10, 100, 1000],
      }[kind];
      const value = (x) =>
        kind === 'ac'
          ? [1 / x, -1]
          : kind === 'tran'
            ? 3.3 * (1 - Math.exp(-x / 0.01))
            : kind === 'dc'
              ? x
              : 3.3;
      return {
        ...data,
        result: {
          kind,
          version: '0.1.0',
          axis,
          ...(params.probes.voltage ? { voltage: axis.map(value) } : {}),
          ...(params.probes.current
            ? {
                current: axis.map((x) =>
                  kind === 'ac' ? [-x, 1] : kind === 'tran' ? -0.00033 * Math.exp(-x / 0.01) : 0,
                ),
              }
            : {}),
        },
      };
    }
    return {};
  });
  await page.exposeFunction('captureCSV', (data) => csv.push(data));
  await page.addInitScript((en) => {
    localStorage.setItem(
      'pcbcraft.workbench.v1',
      JSON.stringify({
        snapshots: false,
        language: en ? 'en' : 'zh',
        theme: en ? 'dark' : 'light',
      }),
    );
    window.isTauri = true;
    const callbacks = new Map(),
      events = new Map();
    let cursor = 0;
    window.refreshSheet = () => callbacks.get(events.get('workspace-changed'))?.({ payload: null });
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      invoke: async (cmd, args) => {
        if (cmd === 'plugin:event|listen') {
          events.set(args.event, args.handler);
          return args.handler;
        }
        if (cmd === 'studio_save') {
          await window.captureCSV(new TextDecoder().decode(args));
          if (window.holdSave) await new Promise((resolve) => (window.finishSave = resolve));
          return '/tmp/probes.csv';
        }
        if (cmd === 'design_request') return window.nativeCall(args);
        return 1;
      },
      transformCallback(fn) {
        callbacks.set(++cursor, fn);
        return cursor;
      },
      unregisterCallback(id) {
        callbacks.delete(id);
      },
      convertFileSrc: (p) => p,
    };
  }, english);
  await page.goto(server.resolvedUrls.local[0]);
  const dialog = page.getByRole('dialog');
  const shot = async (name) => {
    if (!process.env.PCBC_UI_SCREENSHOTS) return;
    mkdirSync(process.env.PCBC_UI_SCREENSHOTS, { recursive: true });
    await page.screenshot({ path: path.join(process.env.PCBC_UI_SCREENSHOTS, name + '.png') });
  };
  const open = async () => {
    await button(page.locator('.task-tabs'), english ? 'Simulation' : '仿真').click();
    await dialog.getByText(english ? 'Waveform probes' : '波形探针').waitFor();
  };
  const click = (name) => button(dialog, name).click();
  const scope = dialog.locator('.cs-config > label input');
  return { page, dialog, shot, open, click, scope, calls, errors, csv, doc };
}

test('Noise spectrum · frequency cursor, source fractions, CSV and probe scope', async (t) => {
  const noise = {
    axis: [1, 10, 100, 1000],
    gain: [10, 10, 5, 1],
    output_v_per_sqrt_hz: [1e-8, 1e-8, 5e-9, 1e-9],
    input_per_sqrt_hz: [1e-9, 1e-9, 1e-9, 1e-9],
    output_rms_v: 2e-7,
    input_rms: 3.16e-8,
    contributions: [
      { reference: 'R7', element: 'R1', mechanism: 'thermal', output_rms_v: 1.6e-7 },
      { reference: 'U1', element: 'M:X1:M1', mechanism: 'channel_thermal', output_rms_v: 1.2e-7 },
    ],
    warnings: [],
  };
  const { page, dialog, open, click, calls, errors, scope, csv, shot } = await setup(t, { noise });
  await open();
  await scope.fill('R7, C25');
  await dialog.getByLabel('节点电压').selectOption('');
  await click('噪声');
  assert.equal(await button(dialog, '参数研究').count(), 0);
  assert.equal(await dialog.getByLabel('支路电流').count(), 0);
  assert.equal(await dialog.getByLabel('节点电压').inputValue(), 'RESET');
  const points = dialog.getByLabel('点数 / 十倍频程');
  await points.fill('1.5');
  assert.ok(await button(dialog, '运行仿真').isDisabled());
  await points.fill('10');
  await dialog.getByLabel('起始 (Hz)').fill('1001');
  assert.ok(await button(dialog, '检查电路').isDisabled());
  await dialog.getByLabel('起始 (Hz)').fill('1');
  await click('检查电路');
  await dialog.getByRole('checkbox').waitFor();
  assert.ok(await button(dialog, '运行仿真').isDisabled());
  await shot('noise-boundary-zh');
  await dialog.getByRole('checkbox').check();
  await click('运行仿真');
  const cursor = dialog.getByRole('slider', { name: '频率游标' });
  await cursor.waitFor();
  assert.deepEqual(calls.at(-1).analysis, {
    kind: 'noise',
    start_hz: 1,
    stop_hz: 1000,
    points_per_decade: 10,
  });
  assert.deepEqual(calls.at(-1).probes, { voltage: 'RESET' });
  assert.equal(calls.at(-1).expected_fingerprint, 'ee123');
  assert.ok(!calls.at(-1).study);
  const reading = dialog.locator('.cs-trace output');
  await dialog.getByText('64%', { exact: true }).waitFor();
  await dialog.getByText('36%', { exact: true }).waitFor();
  await dialog.getByText('200 nV', { exact: true }).waitFor();
  assert.equal(await reading.innerText(), '10 nV/√Hz');
  await cursor.press('ArrowRight');
  await cursor.press('ArrowRight');
  assert.equal(await reading.innerText(), '5 nV/√Hz');
  await dialog.getByRole('button', { name: /输入等效/ }).click();
  assert.equal(await reading.innerText(), '1 nV/√Hz');
  assert.equal(await cursor.inputValue(), '2');
  await click('导出 CSV');
  await dialog.getByText(/probes\.csv/).waitFor();
  assert.match(
    csv.at(-1),
    /^sample_index,frequency_Hz,gain_V_per_V,"V\(RESET\)_output_V_per_sqrt_Hz","V\(3V3\)_input_referred_V_per_sqrt_Hz"/,
  );
  assert.equal(csv.at(-1).trim().split('\r\n').length, 5);
  await dialog.getByLabel('直流偏置 (V)').fill('0.1');
  assert.ok(await button(dialog, '导出 CSV').isDisabled());
  assert.equal(await cursor.count(), 0);
  assert.equal(await dialog.getByRole('checkbox').count(), 0);
  await scope.fill('');
  await click('运行仿真');
  await click('R7');
  await dialog.waitFor({ state: 'hidden' });
  await page.waitForFunction(() =>
    JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).selection.includes(
      'c0',
    ),
  );
  assert.deepEqual(errors, []);
});

test('Noise spectrum · null input-referred bins stay disconnected and export blank', async (t) => {
  const noise = {
    axis: [1, 10, 100, 1000],
    gain: [1, 0, 2, 2],
    output_v_per_sqrt_hz: [1e-9, 2e-9, 2e-9, 2e-9],
    input_per_sqrt_hz: [1e-9, null, 1e-9, 1e-9],
    output_rms_v: 6e-8,
    input_rms: null,
    contributions: [{ reference: 'R7', element: 'R1', mechanism: 'thermal', output_rms_v: 6e-8 }],
    warnings: ['zero_gain', 'opamp_noise_unspecified'],
  };
  const { page, dialog, open, click, errors, csv, shot } = await setup(t, { noise, english: true });
  await open();
  await click('Noise');
  await click('Simulate');
  await dialog.getByText(/Gain is near zero/).waitFor();
  await dialog.getByText(/Missing op-amp/).waitFor();
  await dialog.getByRole('button', { name: /Input-referred/ }).click();
  const cursor = dialog.getByRole('slider');
  await cursor.press('ArrowRight');
  assert.equal(await dialog.locator('.cs-trace output').innerText(), '— nV/√Hz');
  assert.equal(await dialog.locator('.cs-trace circle').count(), 0);
  const path = await dialog.locator('.cs-trace path').getAttribute('d');
  assert.equal(path.match(/M/g)?.length, 2);
  assert.doesNotMatch(path, /NaN/);
  for (const width of [840, 650, 390]) {
    await page.setViewportSize({ width, height: 710 });
    await dialog.locator('.cs-trace').scrollIntoViewIfNeeded();
    await shot('noise-compact-' + width);
    assert.ok(
      await dialog.evaluate((d) =>
        [d, ...d.querySelectorAll('.cs-config,.cs-body,.cs-review,.cs-modes,footer')].every(
          (e) => e.scrollWidth <= e.clientWidth + 1,
        ),
      ),
      String(width),
    );
  }
  await click('Save CSV');
  await dialog.getByText(/probes\.csv/).waitFor();
  assert.match(csv.at(-1), /1,10,0,2e-9,,,,\r\n/);
  assert.doesNotMatch(csv.at(-1), /NaN|null|undefined/);
  noise.gain.pop();
  await click('Simulate');
  await dialog
    .getByRole('alert')
    .getByText(/Probe samples/)
    .waitFor();
  assert.equal(await cursor.count(), 0);
  assert.deepEqual(errors, []);
});

test('Noise spectrum · single frequency, noiseless output and engine upgrade', async (t) => {
  const noise = {
    axis: [1],
    gain: [1],
    output_v_per_sqrt_hz: [0],
    input_per_sqrt_hz: [0],
    output_rms_v: 0,
    input_rms: 0,
    contributions: [],
    warnings: ['single_point'],
  };
  const { dialog, open, click, errors } = await setup(t, { noise, english: true });
  await open();
  await click('Noise');
  const stop = dialog.getByLabel('Stop (Hz)');
  await stop.fill('1');
  await click('Simulate');
  await dialog.getByText(/no integration bandwidth/).waitFor();
  assert.ok(await dialog.getByRole('slider').isDisabled());
  assert.equal(
    await dialog
      .locator('.cs-noise-rms b')
      .allTextContents()
      .then((a) => a.join('')),
    '——',
  );
  assert.equal(await button(dialog, 'Sources CSV').count(), 0);
  noise.axis.push(10);
  noise.gain.push(1);
  noise.output_v_per_sqrt_hz.push(0);
  noise.input_per_sqrt_hz.push(0);
  noise.warnings.pop();
  await stop.fill('10');
  await click('Simulate');
  await dialog.getByText('No modeled output noise.').waitFor();
  assert.ok(await button(dialog, 'Sources CSV').isDisabled());
  assert.deepEqual(errors, []);
});

test('Noise spectrum · localized engine upgrade guidance retains original message', async (t) => {
  const { dialog, open, click, errors, shot } = await setup(t, {
    noise: Error('噪声分析需要 CircuitCraft 0.6.0 或更高版本'),
    english: true,
  });
  await open();
  await click('Noise');
  await click('Check circuit');
  await dialog
    .getByRole('alert')
    .getByText('Noise analysis requires CircuitCraft 0.6.0 or later.')
    .waitFor();
  assert.doesNotMatch(await dialog.getByRole('alert').innerText(), /schematic or setup/);
  await shot('noise-upgrade');
  await dialog.getByText('Original diagnostic').click();
  await dialog.getByText(/噪声分析需要/).waitFor();
  assert.deepEqual(errors, []);
});

test('CircuitCraft follows PCBCraft appearance without invalidating probes', async (t) => {
  const { page, dialog, open, click, scope, calls, errors } = await setup(t);
  await open();
  await scope.fill('R7, C25');
  await click('检查电路');
  await dialog.getByRole('checkbox').check();
  await click('运行仿真');
  const reading = dialog.locator('.cs-voltage output');
  const sample = await reading.innerText();
  const requestCount = calls.length;
  for (const language of ['en', 'zh']) {
    for (const theme of ['light', 'dark', 'system']) {
      // Simulate another workbench window updating the same profile.
      await page.evaluate(
        ({ language, theme }) => {
          const key = 'pcbcraft.workbench.v1';
          const newValue = JSON.stringify({
            ...JSON.parse(localStorage.getItem(key)),
            language,
            theme,
          });
          localStorage.setItem(key, newValue);
          window.dispatchEvent(new StorageEvent('storage', { key, newValue }));
        },
        { language, theme },
      );
      const english = language === 'en';
      await dialog.getByText(english ? 'Waveform probes' : '波形探针').waitFor();
      for (const colorScheme of ['dark', 'light']) {
        await page.emulateMedia({ colorScheme });
        const dark = (theme === 'system' ? colorScheme : theme) === 'dark';
        await page.locator('html[data-theme=' + (dark ? 'dark' : 'light') + ']').waitFor();
        assert.equal(
          await dialog.locator('.cs-voltage').evaluate((el) => getComputedStyle(el).color),
          dark ? 'rgb(145, 180, 255)' : 'rgb(49, 91, 216)',
        );
        assert.equal(await reading.innerText(), sample);
        assert.equal(await scope.inputValue(), 'R7, C25');
        assert.equal(await dialog.locator('.cs-trace').count(), 2);
      }
    }
  }
  assert.equal(calls.length, requestCount);
  assert.deepEqual(errors, []);
});

test('Circuit check localizes the summary and keeps the literal net and original error', async (t) => {
  const message = '网络 电源 · FB 浮空或缺少直流回路，请检查参考地与支路';
  const { page, dialog, calls, errors } = await setup(t, {
    english: true,
    diagnostics: [{ severity: 'error', message }],
  });
  await page.setViewportSize({ width: 940, height: 630 });
  await button(page.locator('.task-tabs'), 'Simulation').click();
  const alert = dialog.getByRole('alert');
  await alert.getByText('Net 电源 · FB is floating or has no DC return path.').waitFor();
  assert.equal(await button(dialog, 'Simulate').isEnabled(), false);
  await alert.getByText('Original diagnostic').click();
  await alert.getByText(message).waitFor();
  assert.equal(await alert.evaluate((el) => el.scrollWidth > el.clientWidth), false);
  assert.deepEqual(calls, []);
  assert.deepEqual(errors, []);
});

test('原理图仿真 · 原理图入口、边界复核、探针联动与失效', async (t) => {
  const { page, dialog, shot, open, click, scope, calls, errors, csv, doc } = await setup(t);
  await button(page.locator('.menubar'), '设计').click();
  await button(page.locator('.dropdown'), '原理图电路仿真…').click();
  await scope.fill('R7, C25');
  assert.equal(await dialog.getByLabel('激励网络').inputValue(), '3V3');
  assert.equal(await dialog.getByLabel('节点电压').inputValue(), 'RESET');
  assert.equal(await dialog.getByLabel('支路电流').inputValue(), 'R7');
  assert.equal(await dialog.getByLabel('节点电压').locator('option[value="OTHER"]').count(), 0);
  assert.equal(await button(dialog, '运行仿真').isEnabled(), false);
  await click('检查电路');
  await dialog.getByText('U1.4 · CHIP_PU').waitFor();
  await shot('sheet-boundary');
  assert.deepEqual(calls.at(-1).references, ['R7', 'C25']);
  assert.deepEqual(calls.at(-1).analysis, {
    kind: 'tran',
    voltage_v: 3.3,
    rise_s: 0.0001,
    step_s: 0.00001,
    stop_s: 0.05,
  });
  assert.equal(calls.at(-1).expected_revision, 5);
  assert.equal(calls.at(-1).preview, true);
  assert.equal(await button(dialog, '运行仿真').isEnabled(), false);
  await dialog.getByRole('checkbox').check();
  await click('运行仿真');
  await dialog.getByText('10 ms', { exact: true }).waitFor();
  assert.equal(calls.at(-1).expected_fingerprint, 'ee123');
  assert.equal(calls.at(-1).preview, false);
  assert.equal(await dialog.locator('.cs-trace').count(), 2);
  const cursor = dialog.getByRole('slider');
  const reading = dialog.locator('.cs-voltage output');
  const before = await reading.innerText();
  await cursor.press('End');
  assert.notEqual(await reading.innerText(), before);
  await dialog.getByText('50 ms', { exact: true }).waitFor();
  await page.evaluate(() => {
    window.holdSave = true;
  });
  await click('导出 CSV');
  await page.waitForFunction(() => !!window.finishSave);
  assert.equal(await scope.isEnabled(), false);
  assert.equal(await dialog.getByLabel('电压 (V)').isEnabled(), false);
  assert.equal(await button(dialog, '运行仿真').isEnabled(), false);
  await page.evaluate(() => window.finishSave());
  await dialog.getByText(/probes\.csv/).waitFor();
  assert.equal(csv.at(-1).trim().split('\r\n').length, 5002);
  assert.match(csv.at(-1), /^sample_index,time_s,"V\(RESET\)_V","I\(R7\)_A"/);
  await dialog.getByLabel('电压 (V)').fill('3.2');
  assert.equal(await button(dialog, '运行仿真').isEnabled(), false);
  assert.equal(await button(dialog, '导出 CSV').isEnabled(), false);
  assert.equal(await dialog.locator('.cs-trace').count(), 0);
  await scope.fill('U1');
  await click('检查电路');
  await dialog
    .getByRole('alert')
    .getByText(/未建模/)
    .waitFor();
  await scope.fill('');
  assert.equal(await dialog.getByLabel('支路电流').locator('option[value="R8"]').count(), 0);
  await click('运行仿真');
  await click('I(R7)');
  await dialog.waitFor({ state: 'hidden' });
  await page.waitForFunction(() =>
    JSON.parse(document.querySelector('.editor-canvas canvas').dataset.view).selection.includes(
      'c0',
    ),
  );
  await open();
  assert.equal(await scope.inputValue(), 'R7');
  await scope.fill('');
  await click('从选区填入');
  assert.equal(await scope.inputValue(), 'R7');
  await scope.fill('');
  await click('运行仿真');
  await cursor.waitFor();
  doc.revision++;
  await page.evaluate(() => window.refreshSheet());
  await cursor.waitFor({ state: 'hidden' });
  assert.equal(await button(dialog, '导出 CSV').isEnabled(), false);
  assert.deepEqual(errors, []);
});

test('Schematic simulation · OP, DC, AC, complex CSV and compact layout', async (t) => {
  const { page, dialog, shot, open, click, scope, calls, errors, csv } = await setup(t, {
    english: true,
  });
  await open();
  await scope.fill('R7, C25');
  await click('Check circuit');
  await dialog.getByRole('checkbox').check();
  await click('Simulate');
  await dialog.getByRole('slider').waitFor();
  await shot('sheet-en-dark');
  await scope.fill('U1');
  await click('Check circuit');
  const alert = dialog.getByRole('alert');
  await alert.getByText('No circuit model · U1').waitFor();
  assert.doesNotMatch(await alert.innerText(), /未建模/);
  await alert.getByText('Original diagnostic').click();
  await alert.getByText(/未建模 · U1/).waitFor();
  await shot('sheet-en-diagnostic');
  await scope.fill('');
  await dialog.getByLabel('Rise (ms)').fill('51');
  assert.equal(await button(dialog, 'Simulate').isEnabled(), false);
  await dialog.getByLabel('Rise (ms)').fill('0');
  assert.equal(await button(dialog, 'Simulate').isEnabled(), true);
  await click('OP');
  await click('Simulate');
  await dialog.getByText('3.3 V').waitFor();
  assert.equal(await dialog.getByRole('slider').count(), 0);
  await click('DC');
  await dialog.getByLabel('Step (V)').fill('-0.1');
  assert.equal(await button(dialog, 'Simulate').isEnabled(), false);
  await dialog.getByLabel('Step (V)').fill('0.1');
  await click('Simulate');
  await dialog.getByRole('slider', { name: 'Source cursor' }).waitFor();
  assert.deepEqual(calls.at(-1).analysis, { kind: 'dc', start_v: 0, stop_v: 3.3, step_v: 0.1 });
  await click('AC');
  await click('Simulate');
  await dialog.getByRole('slider', { name: 'Frequency cursor' }).waitFor();
  assert.deepEqual(calls.at(-1).analysis, {
    kind: 'ac',
    amplitude_v: 1,
    start_hz: 1,
    stop_hz: 1000,
    points_per_decade: 10,
  });
  await button(dialog, 'Magnitude').first().click();
  await dialog.getByText('-45°', { exact: true }).waitFor();
  await click('Save CSV');
  await dialog.getByText(/probes\.csv/).waitFor();
  assert.match(
    csv.at(-1),
    /^sample_index,frequency_Hz,"V\(RESET\)_real_V","V\(RESET\)_imag_V","I\(R7\)_real_A","I\(R7\)_imag_A"/,
  );
  await page.setViewportSize({ width: 650, height: 640 });
  await dialog.locator('.cs-trace').first().scrollIntoViewIfNeeded();
  await shot('sheet-en-compact');
  assert.ok(await dialog.evaluate((d) => d.scrollWidth <= d.clientWidth + 1));
  await dialog.getByLabel('Branch current').selectOption('');
  await dialog.getByLabel('Voltage probe').selectOption('');
  assert.equal(await button(dialog, 'Simulate').isEnabled(), false);
  assert.deepEqual(errors, []);
});

test('混合模型 · 偏置与供电、全图自动预检、模型端口和失效', async (t) => {
  const { dialog, shot, open, click, calls, errors } = await setup(t, { spice: true });
  await open();
  await click('交流');
  const supply = dialog.getByLabel('辅助供电');
  const volts = dialog.getByLabel('供电值 (V)');
  const bias = dialog.getByLabel('直流偏置 (V)');
  const simulate = button(dialog, '运行仿真');
  assert.equal(await volts.isEnabled(), false);
  assert.equal(await supply.locator('option[value="3V3"], option[value="GND"]').count(), 0);
  await supply.selectOption('OTHER');
  await volts.fill('');
  assert.equal(await simulate.isEnabled(), false);
  await volts.fill('5');
  await bias.fill('2.5');
  await dialog.getByLabel('支路电流').selectOption('U1');
  await click('运行仿真');
  await dialog.getByText(/请核对模型来源和端口/).waitFor();
  assert.equal(calls.length, 1);
  assert.equal(calls[0].preview, true);
  assert.equal(calls[0].analysis.bias_v, 2.5);
  assert.deepEqual(calls[0].supply, { net: 'OTHER', voltage_v: 5 });
  assert.equal(await dialog.locator('.cs-trace').count(), 0);
  await dialog.getByText('IN → 2 · RESET').waitFor();
  await dialog.getByText(/流入端口 IN · 引脚 2/).waitFor();
  await dialog.getByText(/来源.*Synthetic fixture/).waitFor();
  await shot('sheet-models-review');
  await dialog.getByText(/查看完整摘要/).click();
  await dialog.getByText('ab'.repeat(32)).waitFor();
  await dialog.getByText('cd'.repeat(32)).waitFor();
  await click('运行仿真');
  await dialog.getByRole('slider').waitFor();
  assert.deepEqual(calls[1], { ...calls[0], preview: false, expected_fingerprint: 'ee123' });
  await dialog.locator('.cs-model-detail > summary').click();
  await dialog.getByText('V+ → 4 · OTHER').waitFor();
  await bias.fill('-0.5');
  assert.equal(await dialog.locator('.cs-trace').count(), 0);
  await dialog.getByLabel('激励网络').selectOption('OTHER');
  assert.equal(await simulate.isEnabled(), false);
  await supply.selectOption('');
  await click('检查电路');
  await dialog.getByText(/请核对模型来源和端口/).waitFor();
  assert.equal(calls.at(-1).analysis.bias_v, -0.5);
  assert.ok(!('supply' in calls.at(-1)));
  assert.deepEqual(errors, []);
});

test('Reviewed model · all modes, boundary approval and compact layout', async (t) => {
  const { page, dialog, shot, open, click, calls, scope, errors } = await setup(t, {
    english: true,
    spice: true,
  });
  await open();
  await scope.fill('R7, C25, U1');
  await dialog.getByLabel('DC supply').selectOption('OTHER');
  await dialog.getByLabel('Supply (V)').fill('5');
  for (const mode of ['Transient', 'OP', 'DC', 'AC']) {
    await click(mode);
    if (mode === 'AC') await dialog.getByLabel('DC bias (V)').fill('1.25');
    await click('Check circuit');
    await dialog.getByRole('checkbox').waitFor();
    assert.equal(await button(dialog, 'Simulate').isEnabled(), false);
    assert.deepEqual(calls.at(-1).supply, { net: 'OTHER', voltage_v: 5 });
    assert.equal(calls.at(-1).analysis.bias_v, mode === 'AC' ? 1.25 : undefined);
  }
  await dialog.getByRole('checkbox').check();
  await click('Simulate');
  await dialog.getByRole('slider').waitFor();
  await dialog.locator('.cs-model-detail > summary').waitFor();
  await shot('sheet-models-result');
  await page.setViewportSize({ width: 440, height: 640 });
  await dialog.locator('.cs-model-detail > summary').click();
  await dialog.getByText(/View full digest/).click();
  assert.ok(await dialog.evaluate((d) => d.scrollWidth <= d.clientWidth + 1));
  assert.deepEqual(errors, []);
});

test('容差角点 · 参数预检、合格区间、样本导出与标称波形', async (t) => {
  const { open, click, scope, dialog, shot, calls, csv, errors } = await setup(t);
  await open();
  await scope.fill('R7, C25');
  await click('参数研究');
  await dialog.getByLabel('类型').selectOption('corners');
  await click('＋ 添加');
  await dialog.getByLabel('C25 容差 (%)').fill('10');
  await dialog.getByLabel('下限 (V)').fill('3.27');
  await dialog.getByLabel('上限 (V)').fill('3.2');
  assert.equal(await button(dialog, '检查电路').isEnabled(), false);
  await dialog.getByLabel('上限 (V)').fill('3.3');
  assert.equal(await button(dialog, '运行仿真').isEnabled(), false);
  await click('检查电路');
  await dialog.getByText(/4 组样本，另算标称解/).waitFor();
  await dialog.getByRole('checkbox').check();
  await click('运行仿真');
  await dialog.getByText(/2 \/ 4 合格 · 50%/).waitFor();
  const plan = {
    kind: 'corners',
    parts: [
      { reference: 'R7', tolerance_pct: 5 },
      { reference: 'C25', tolerance_pct: 10 },
    ],
    probe: 'voltage',
    measure: 'last',
    lower: 3.27,
    upper: 3.3,
  };
  assert.deepEqual(calls.at(-1).study, plan);
  assert.equal(calls.at(-1).expected_fingerprint, JSON.stringify(plan));
  await shot('study-corners');
  assert.equal(await dialog.locator('.cs-study-table tbody tr').count(), 4);
  await click('样本 CSV');
  await dialog.getByText(/probes\.csv/).waitFor();
  const rows = csv.at(-1).trim().split('\r\n');
  assert.equal(rows.length, 5);
  assert.equal(rows[0], 'run,"part R7 (Ω)","part C25 (F)","V(RESET)_last_V",pass');
  assert.equal(rows.at(-1), '4,10500,0.0000011,3.25,0');
  await click('标称波形');
  await dialog.getByRole('slider').waitFor();
  await dialog.getByLabel('C25 容差 (%)').fill('11');
  assert.equal(await button(dialog, '运行仿真').isEnabled(), false);
  assert.equal(await dialog.locator('.cs-trace').count(), 0);
  assert.equal(await button(dialog, '样本 CSV').count(), 0);
  assert.deepEqual(errors, []);
});

test('Monte Carlo · bounds, ordered candidates, current and compact results', async (t) => {
  const { open, click, dialog, shot, calls, csv, errors, page } = await setup(t, {
    spice: true,
    english: true,
  });
  await open();
  await click('AC');
  await click('Parameter study');
  await dialog.getByLabel('Method').selectOption('monte_carlo');
  assert.equal(await dialog.getByLabel('Part 1').locator('option').count(), 2);
  await click('＋ Add');
  assert.equal(await button(dialog, '＋ Add').isEnabled(), false);
  const check = button(dialog, 'Check circuit');
  for (const [field, invalid, valid] of [
    ['Samples', '4097', '64'],
    ['Samples', '1', '64'],
    ['Seed', '4294967296', '42'],
    ['Seed', '', '0'],
    ['R7 tolerance (%)', '100', '5'],
  ]) {
    await dialog.getByLabel(field, { exact: true }).fill(invalid);
    assert.equal(await check.isEnabled(), false, field);
    await dialog.getByLabel(field, { exact: true }).fill(valid);
  }
  await dialog.getByLabel('Study probe').selectOption('current');
  await dialog.getByLabel('Measure', { exact: true }).selectOption('min');
  await click('Check circuit');
  await dialog.getByText(/64 runs plus/).waitFor();
  await shot('study-mc');
  await click('Simulate');
  await dialog.getByText('No limits', { exact: true }).waitFor();
  assert.deepEqual(calls.at(-1).study, {
    kind: 'monte_carlo',
    parts: [
      { reference: 'R7', tolerance_pct: 5 },
      { reference: 'C25', tolerance_pct: 5 },
    ],
    samples: 64,
    seed: 0,
    probe: 'current',
    measure: 'min',
  });
  await page.setViewportSize({ width: 440, height: 640 });
  await click('Next');
  assert.equal(await dialog.locator('.cs-study-table tbody td').first().innerText(), '13');
  assert.ok(await dialog.evaluate((d) => d.scrollWidth <= d.clientWidth + 1));
  await click('Samples CSV');
  await dialog.getByText(/probes\.csv/).waitFor();
  assert.equal(csv.at(-1).trim().split('\r\n').length, 65);
  await dialog.getByLabel('Method').selectOption('sweep');
  await dialog.getByLabel('Points', { exact: true }).fill('1002');
  assert.equal(await check.isEnabled(), false);
  await dialog.getByLabel('Points', { exact: true }).fill('2');
  await dialog.getByLabel('Measure', { exact: true }).selectOption('max');
  await click('Check circuit');
  await dialog.getByText(/2 runs plus/).waitFor();
  assert.equal(calls.at(-1).study.parts.length, 1);
  assert.equal(calls.at(-1).study.measure, 'max');
  assert.deepEqual(errors, []);
});

// Use only a synthetic Stage.SchDoc from tools/check_circuitcraft.py. Keep
// Test.IntLib alongside it and point PCBCRAFT_SPICE_LIBRARY at its test models.
if (process.env.PCBC_CIRCUIT_STAGE)
  test('Live synthetic common-source stage · bias, fixed supply and port order', async (t) => {
    const stage = path.resolve(process.env.PCBC_CIRCUIT_STAGE);
    const home = path.dirname(stage);
    const live = engine(t, { HOME: home, USERPROFILE: home });
    const library = path.join(home, 'Test.IntLib');
    const { sha256, current_sha256 } = await live('parts.install', {
      path: library,
      preview: true,
    });
    assert.equal(current_sha256, 'none');
    await live('parts.install', {
      path: library,
      preview: false,
      expected_sha256: sha256,
      expected_current: 'none',
    });
    await live('document.open', { path: stage });
    const { dialog, shot, open, click, errors, csv } = await setup(t, { live });
    await open();
    await dialog.getByLabel('激励网络').selectOption('IN');
    await dialog.getByLabel('辅助供电').selectOption('VDD');
    await dialog.getByLabel('供电值 (V)').fill('5');
    await dialog.getByLabel('支路电流').selectOption('M1');
    await dialog.getByLabel('节点电压').selectOption('OUT');
    await click('交流');
    await dialog.getByLabel('直流偏置 (V)').fill('1.5');
    await dialog.getByLabel('幅值 (V)').fill('0.01');
    await click('运行仿真');
    await dialog.getByText(/请核对模型来源和端口/).waitFor();
    await dialog.getByText('D → 3 · OUT').waitFor();
    await dialog.getByText(/流入端口 D · 引脚 3/).waitFor();
    await shot('sheet-live-model-review');
    await click('运行仿真');
    await dialog.getByRole('slider').waitFor();
    await shot('sheet-live-model-result');
    await click('导出 CSV');
    await dialog.getByText(/probes\.csv/).waitFor();
    const [, ...rows] = csv.at(-1).trim().split('\r\n');
    assert.equal(rows.length, 31);
    for (const row of rows) {
      const [, , v, imagV, i, imagI] = row.split(',').map(Number);
      // gm = 0.5 mS at a 0.5 V overdrive, R = 10 kΩ and ac drive = 10 mV.
      assert.ok(Math.abs(v + 0.05) < 1e-10 && Math.abs(i - 5e-6) < 1e-12);
      assert.equal(imagV, 0);
      assert.equal(imagI, 0);
    }
    await click('参数研究');
    await dialog.getByLabel('类型').selectOption('sweep');
    assert.equal(await dialog.getByLabel('位号 1').locator('option').count(), 1);
    await dialog.getByLabel('下限 (V)').fill('0.049');
    await click('检查电路');
    await dialog.getByText(/9 组样本，另算标称解/).waitFor();
    await click('运行仿真');
    await dialog.locator('.cs-study-table').waitFor();
    await shot('study-live-mos');
    await click('样本 CSV');
    await dialog.getByText(/probes\.csv/).waitFor();
    const [, ...points] = csv.at(-1).trim().split('\r\n');
    assert.equal(points.length, 9);
    for (const [j, point] of points.entries()) {
      const [idx, r, v, pass] = point.split(',').map(Number);
      assert.equal(idx, j + 1);
      assert.ok(Math.abs(r - (9500 + 125 * j)) < 1e-8);
      assert.ok(Math.abs(v - r * 5e-6) < 1e-10);
      assert.equal(pass, +(v >= 0.049));
    }
    // Same verified temporary model, driven with a small signal around the
    // original 1.5 V bias. Noise runs must leave the study draft untouched.
    await click('工况与探针');
    await click('噪声');
    await click('运行仿真');
    await dialog.getByText(/请核对模型来源和端口/).waitFor();
    await click('运行仿真');
    await dialog.getByText('沟道热噪声', { exact: true }).waitFor();
    const contributors = dialog.locator('.cs-noise-source');
    assert.equal(await contributors.count(), 2);
    assert.equal(await contributors.first().locator('button').innerText(), 'M1');
    await shot('noise-live-zh');
    await dialog.getByRole('button', { name: /输入等效/ }).click();
    await dialog.getByRole('slider').press('End');
    await dialog.page().evaluate(() => {
      const key = 'pcbcraft.workbench.v1';
      const newValue = JSON.stringify({
        ...JSON.parse(localStorage.getItem(key)),
        language: 'en',
        theme: 'dark',
      });
      localStorage.setItem(key, newValue);
      window.dispatchEvent(new StorageEvent('storage', { key, newValue }));
    });
    await dialog.getByText('Channel thermal', { exact: true }).waitFor();
    await dialog.getByText('1000 Hz', { exact: true }).waitFor();
    await shot('noise-live-en');
    await click('Save CSV');
    await dialog.getByText(/probes\.csv/).waitFor();
    const density = Math.sqrt(4 * 1.380649e-23 * 300.15 * (1 / 1e4 + (2 / 3) * 0.0005)) * 1e4;
    const [, ...noiseRows] = csv.at(-1).trim().split('\r\n');
    assert.equal(noiseRows.length, 31);
    for (const [k, row] of noiseRows.entries()) {
      const [, hz, av, out, input, outRms, inRms] = row.split(',').map(Number);
      assert.ok(Math.abs(hz - 10 ** (k / 10)) < 1e-10);
      assert.ok(Math.abs(av - 5) < 1e-10);
      assert.ok(Math.abs(out - density) < 1e-17);
      assert.ok(Math.abs(input - density / 5) < 1e-17);
      if (k === 0) {
        assert.ok(Math.abs(outRms - density * Math.sqrt(999)) < 1e-16);
        assert.ok(Math.abs(inRms - (density * Math.sqrt(999)) / 5) < 1e-16);
      }
    }
    await click('Sources CSV');
    await dialog.getByText(/probes\.csv/).waitFor();
    const [, mos, resistor] = csv.at(-1).trim().split('\r\n');
    assert.match(mos, /^"M1",.*"channel_thermal"/);
    assert.match(resistor, /^"R1",.*"thermal"/);
    assert.ok(Math.abs(Number(mos.split(',')[4]) - 1000 / 13) < 1e-8);
    await click('AC');
    await click('Parameter study · 1');
    assert.equal(await dialog.getByLabel('Method').inputValue(), 'sweep');
    assert.deepEqual(errors, []);
  });

if (process.env.PCBC_CIRCUIT_SHEET)
  test('Live AIR31 · real schematic and CircuitCraft RC response', async (t) => {
    const live = engine(t);
    await live('document.open', { path: process.env.PCBC_CIRCUIT_SHEET });
    const { dialog, shot, open, click, scope, errors, csv } = await setup(t, { live });
    await open();
    await scope.fill('R7, C25');
    await click('检查电路');
    await dialog.getByRole('checkbox').check();
    await shot('sheet-air31-review');
    await click('运行仿真');
    await dialog.getByText('2.07991 V', { exact: true }).waitFor();
    await dialog.getByText('-122.009 µA', { exact: true }).waitFor();
    await shot('sheet-air31');
    await click('导出 CSV');
    await dialog.getByText(/probes\.csv/).waitFor();
    await click('参数研究');
    const method = dialog.getByLabel('类型');
    await method.selectOption('corners');
    await click('＋ 添加');
    await dialog.getByLabel('C25 容差 (%)').fill('10');
    await dialog.getByLabel('下限 (V)').fill('3.27');
    await dialog.getByLabel('上限 (V)').fill('3.30');
    for (const [kind, runs] of [
      ['corners', 4],
      ['monte_carlo', 16],
    ]) {
      if (kind === 'monte_carlo') {
        await method.selectOption(kind);
        await dialog.getByLabel('样本数').fill(String(runs));
        await dialog.getByLabel('随机种子').fill('42');
      }
      assert.equal(await button(dialog, '运行仿真').isEnabled(), false);
      await click('检查电路');
      await dialog.getByRole('checkbox').check();
      await click('运行仿真');
      await dialog.locator('.cs-study-table').waitFor();
      await shot('study-air31-' + kind);
      await click('样本 CSV');
      await dialog.getByText(/probes\.csv/).waitFor();
      const [header, ...points] = csv.at(-1).trim().split('\r\n');
      assert.equal(points.length, runs);
      for (const point of points) {
        const [, a, b, v, pass] = point.split(',').map(Number);
        const [r, c] = header.indexOf('part R7') < header.indexOf('part C25') ? [a, b] : [b, a];
        assert.ok(r >= 9500 && r <= 10500 && c >= 8.99e-7 && c <= 1.101e-6);
        const tau = r * c;
        const expected =
          3.3 * (1 - (Math.exp(-0.05 / tau) * Math.expm1(0.0001 / tau) * tau) / 0.0001);
        assert.ok(Math.abs(expected - v) < 1e-6);
        assert.equal(pass, +(v >= 3.27 && v <= 3.3));
      }
    }
    assert.deepEqual(errors, []);
  });
