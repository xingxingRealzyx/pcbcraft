import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';

const root = fileURLToPath(new URL('../', import.meta.url));
const mm = 1_000_000;
const body = readFileSync(
  path.join(root, '../docs/ui-ux/NE555-器件模型/resources/SOIC-8.step'),
  'utf8',
);
// Keep the first SOIC solid as a standalone part. Its top face (#263)
// overrides the green base style (#65) with an orange sRGB surface.
const styled =
  body.slice(0, body.indexOf('#3 =')) +
  body.slice(body.indexOf('#11 ='), body.indexOf('#15 =')) +
  body.slice(body.indexOf('#57 ='), body.indexOf('#490 =')) +
  `#9000 = MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',(#9001,#9011),#485);
#9001 = STYLED_ITEM('color',(#9002),#65);
#9002 = PRESENTATION_STYLE_ASSIGNMENT((#9003));
#9003 = SURFACE_STYLE_USAGE(.BOTH.,#9004);
#9004 = SURFACE_SIDE_STYLE('',(#9005));
#9005 = SURFACE_STYLE_FILL_AREA(#9006);
#9006 = FILL_AREA_STYLE('',(#9007));
#9007 = FILL_AREA_STYLE_COLOUR('',#9008);
#9008 = COLOUR_RGB('',0.25,0.75,0.);
#9011 = STYLED_ITEM('color',(#9012),#263);
#9012 = PRESENTATION_STYLE_ASSIGNMENT((#9013));
#9013 = SURFACE_STYLE_USAGE(.BOTH.,#9014);
#9014 = SURFACE_SIDE_STYLE('',(#9015));
#9015 = SURFACE_STYLE_FILL_AREA(#9016);
#9016 = FILL_AREA_STYLE('',(#9017));
#9017 = FILL_AREA_STYLE_COLOUR('',#9018);
#9018 = COLOUR_RGB('',0.5,0.2,0.);
ENDSEC;
END-ISO-10303-21;
`;
const digest = createHash('sha256').update(body).digest('hex');
const model = {
  manifest: {
    facets: {
      body: {
        status: 'ready',
        source: { path: 'body', sha256: digest },
        translation_xyz: [0, 0, 0],
        rotation_xyz: [0, 0, 0],
      },
    },
  },
  resources: { body },
};
const sample = {
  id: 's',
  name: 'Studio.PcbDoc',
  revision: 7,
  kind: 'pcb',
  data: {
    models: { SO8: model },
    board_thickness_nm: 1.2 * mm,
    objects: [
      {
        type: 'outline',
        id: 'bg',
        points: [
          [-16, -12],
          [16, -12],
          [16, 10],
          [14, 12],
          [-16, 12],
        ].map(([x, y]) => [x * mm, y * mm]),
      },
      { type: 'outline', id: 'cutout', x: 7 * mm, y: 6 * mm, w: 1.5 * mm, h: 3 * mm, rotation: 30 },
      {
        type: 'footprint',
        id: 'ic',
        x: -7 * mm,
        y: 0,
        name: 'U1',
        model_key: 'SO8',
        library: 'SOIC-8',
      },
      {
        type: 'footprint',
        id: 'q',
        x: 3 * mm,
        y: -3 * mm,
        name: 'U2',
        w: 10 * mm,
        h: 10 * mm,
        library: 'LQFP-64',
        value: 'STM32F405',
      },
      {
        type: 'footprint',
        id: 'chip',
        x: 3 * mm,
        y: -3 * mm,
        name: 'U3',
        w: 3 * mm,
        h: 2.5 * mm,
        layer: 'B.Cu',
        library: 'LGA-14',
      },
      {
        type: 'footprint',
        id: 'j',
        x: 3 * mm,
        y: 9 * mm,
        name: 'J1',
        rotation: 180,
        w: 6 * mm,
        h: 4 * mm,
        library: 'SM04B-SRSS',
      },
      {
        type: 'footprint',
        id: 'r',
        x: 4 * mm,
        y: -2 * mm,
        name: 'R1',
        w: 1.6 * mm,
        h: 0.8 * mm,
        rotation: 30,
        library: 'R_0603',
      },
      {
        type: 'track',
        id: 't',
        x: -12 * mm,
        y: -9 * mm,
        x2: 12 * mm,
        y2: -9 * mm,
        width: 0.24 * mm,
        layer: 'F.Cu',
      },
      { type: 'text', id: 'legend', x: -6 * mm, y: 7 * mm, text: 'PCBCraft', layer: 'Top Overlay' },
      {
        type: 'pad',
        id: 'h',
        x: 10.5 * mm,
        y: -9 * mm,
        shape: 'oval',
        mount: 'thru_hole',
        rotation: 90,
        w: 1 * mm,
        h: 2.1 * mm,
        drill: 0.6 * mm,
        drill_x: 0.6 * mm,
        drill_y: 1.7 * mm,
      },
      ...[-13, 13].flatMap((x) =>
        [-9, 9].map((y) => ({
          type: 'pad',
          id: 'h' + x + '_' + y,
          x: x * mm,
          y: y * mm,
          drill: 2 * mm,
          mount: 'np_thru_hole',
        })),
      ),
    ],
  },
};
test(
  'two-sided board, slots, STEP assembly, interference review and binary exports',
  { timeout: 100000 },
  async (t) => {
    const dir = process.env.PCBC_UI_SCREENSHOTS || mkdtempSync(path.join(tmpdir(), 'pcb-studio-'));
    mkdirSync(dir, { recursive: true });
    if (!process.env.PCBC_UI_SCREENSHOTS)
      t.after(() => rmSync(dir, { force: true, recursive: true }));
    // The GLB exporter is lazy-loaded late in this test. A concurrent Vite
    // instance must not replace its optimized modules midway through export.
    const cacheDir = mkdtempSync(path.join(tmpdir(), 'pcb-studio-cache-'));
    const server = await createServer({
      cacheDir,
      root,
      logLevel: 'error',
      server: { hmr: false, port: 0, host: '127.0.0.1', strictPort: false },
      optimizeDeps: {
        include: ['react', 'react-dom/client', 'three/addons/exporters/GLTFExporter.js'],
      },
      plugins: [
        {
          name: 'test-board-studio',
          resolveId(id) {
            if (id === '/test-board.js') return id;
          },
          load(id) {
            if (id === '/test-board.js')
              return `export {Mesh, PlaneGeometry, MeshBasicMaterial} from 'three';
          import {createElement} from 'react';
          import {createRoot} from 'react-dom/client';
          import '/src/style.css';
          import Studio from '/src/BoardStudio.tsx';
          import StepSolid from '/src/StepSolid.tsx';
          import {boardProfile} from '/src/studio/profile.ts';
          const root=createRoot(document.getElementById('root'));
          window.draw=(doc)=>root.render(createElement(Studio,{key:doc.id,doc,onClose:()=>root.unmount()}));
          window.preview=(step)=>root.render(createElement(StepSolid,{step}));
          window.boardProfile=boardProfile;`;
          },
        },
      ],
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
    const page = await browser.newPage({ viewport: { width: 1320, height: 800 } });
    page.setDefaultTimeout(20000);
    const errors = [];
    page.on('pageerror', (e) => errors.push(String(e)));
    await page.route('**/studio.html', (route) =>
      route.fulfill({ contentType: 'text/html', body: '<div id="root"></div>' }),
    );
    await page.goto(server.resolvedUrls.local[0] + 'studio.html');
    // Draw the farther plane last, so a depth tie reveals the wrong colour.
    // Test the actual WebGL buffer on both sides of a rotating board.
    const failures = await page.evaluate(async () => {
      const { scene, defaults } = await import('/src/studio/scene.ts');
      const { Mesh, PlaneGeometry, MeshBasicMaterial } = await import('/test-board.js');
      const canvas = document.createElement('canvas');
      canvas.style.cssText = 'width:160px;height:160px';
      document.body.append(canvas);
      const doc = {
        data: {
          board_thickness_nm: 1600000,
          objects: [{ type: 'outline', x: 0, y: 0, w: 80000000, h: 60000000 }],
        },
      };
      const studio = scene(doc, canvas, { ...defaults }, (board) => {
        for (const side of [1, -1]) {
          for (const front of [true, false]) {
            const plane = new Mesh(
              new PlaneGeometry(30, 30),
              new MeshBasicMaterial({ color: front ? 0x00ff00 : 0xff0000, toneMapped: false }),
            );
            plane.position.z = side * (front ? 1.801 : 1.8);
            if (side < 0) plane.rotation.x = Math.PI;
            plane.renderOrder = front ? 1 : 2;
            board.add(plane);
          }
        }
      });
      const ctx = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
      ctx.canvas.width = ctx.canvas.height = 160;
      const bad = [];
      try {
        await studio.ready;
        for (const view of ['iso', 'reverse']) {
          studio.prepareFrames(view, true);
          for (let i = 0; i < 12; i++) {
            studio.frame(ctx, view, i / 12);
            const data = ctx.getImageData(76, 76, 8, 8).data;
            if (data.some((c, n) => n % 4 === 1 && c < 245)) bad.push([view, i]);
          }
        }
      } finally {
        studio.dispose();
        canvas.remove();
      }
      return bad;
    });
    assert.deepEqual(failures, [], 'rear surface leaked through the 1 µm marking');
    const geom = await page.evaluate(async (doc) => {
      await import('/test-board.js');
      const { boardProfile } = window;
      window.draw(doc);
      const { panels, holes } = boardProfile(doc);
      const slot = panels[0].find((r) => r.every(([x, y]) => x > 9e6 && x < 12e6 && y < 0));
      let open = '';
      try {
        boardProfile({ data: { objects: [{ type: 'outline', x: 0, y: 0, x2: 10, y2: 10 }] } });
      } catch (e) {
        open = String(e);
      }
      return {
        holes,
        open,
        slotWidth: Math.max(...slot.map(([x]) => x)) - Math.min(...slot.map(([x]) => x)),
      };
    }, sample);
    assert.equal(geom.holes, 5);
    assert.equal(geom.slotWidth, 1_700_000);
    assert.match(geom.open, /断点/);
    // Inspect the actual colour and packed roughness maps before lighting/tone mapping.
    const surfaces = await page.evaluate(async (mm) => {
      const { finishes, substrate } = await import('/src/studio/substrate.ts');
      const line = { x: -mm, y: 0, x2: mm, y2: 0, width: mm / 4 };
      const doc = {
        data: {
          objects: [
            { type: 'outline', x: 0, y: 0, w: 4 * mm, h: 4 * mm },
            { type: 'silk', layer: 'Top Overlay', ...line },
          ],
        },
      };
      const profile = window.boardProfile(doc);
      const imported = {
        data: {
          imported_kicad: true,
          drawing: [{ layer: 'B.SilkS', pts: [[-mm, 0], [mm, 0]], width: line.width }],
        },
      };
      function read(name, mask = true, silk = true, back = false) {
        const finish = finishes.findIndex((f) => f.name === name);
        const { group } = substrate(back ? imported : doc, profile, { finish, mask, silk });
        const mat = group.getObjectByName(back ? 'B.Cu' : 'F.Cu').material;
        const pixel = (texture, x) =>
          [...texture.image.getContext('2d').getImageData(x, texture.image.height / 2, 1, 1).data];
        return {
          centre: pixel(mat.map, mat.map.image.width / 2).slice(0, 3),
          roughness: pixel(mat.roughnessMap, 0)[1],
        };
      }
      return {
        white: read('白色'),
        back: read('白色', true, true, true),
        hidden: read('白色', true, false),
        bare: read('白色', false),
        green: read('绿色'),
        matte: read('哑绿'),
      };
    }, mm);
    assert.deepEqual(surfaces.white.centre, [21, 25, 31]);
    assert.deepEqual(surfaces.back, surfaces.white);
    assert.deepEqual(surfaces.hidden.centre, [241, 242, 236]);
    assert.deepEqual(surfaces.green.centre, [255, 249, 230]);
    assert.deepEqual(surfaces.bare.centre, surfaces.green.centre);
    assert.ok(surfaces.matte.roughness > surfaces.green.roughness);
    await page.waitForFunction(
      () =>
        document
          .querySelector('[data-ready=true],.studio-overlay')
          ?.textContent?.includes('正在生成') === false,
    );
    assert.equal(
      await page.locator('.studio-overlay').count(),
      0,
      await page.locator('.studio-view').textContent(),
    );
    const button = (name) => page.getByRole('button', { name, exact: true });
    await page.getByText(/1 个 STEP/).waitFor();
    await page.getByText('1 组', { exact: true }).waitFor();
    await page.screenshot({ path: path.join(dir, 'board-studio.png') });
    const palette = page.getByRole('group', { name: '阻焊颜色' }).getByRole('button');
    assert.deepEqual(await palette.allTextContents(), [
      '绿色', '紫色', '红色', '黄色', '蓝色', '白色', '黑色', '粉色', '哑绿', '哑黑',
    ]);
    await button('底面').click();
    await button('白色').click();
    await page.getByText('白色 · 黑色丝印').waitFor();
    const mask = page.getByRole('checkbox', { name: '阻焊' });
    await mask.uncheck();
    await page.getByText('阻焊隐藏 · 白色丝印').waitFor();
    assert.equal(await page.locator('.studio-swatches button:disabled').count(), 10);
    await mask.check();
    assert.equal(await button('白色').getAttribute('aria-pressed'), 'true');
    await button('蓝色').click();
    await page.getByRole('checkbox', { name: '丝印' }).uncheck();
    await button('哑绿').click();
    await page.getByText('哑绿 · 丝印隐藏').waitFor();
    await button('等轴').click();
    async function download(name) {
      const [dl] = await Promise.all([
        page.waitForEvent('download', { timeout: 50000 }),
        button(name).click(),
      ]);
      const target = path.join(dir, dl.suggestedFilename());
      await dl.saveAs(target);
      return readFileSync(target);
    }
    const assembly = JSON.parse(await download('检查报告 JSON'));
    assert.equal(assembly.format, 'pcbcraft.assembly/1');
    assert.deepEqual(assembly.parts.find((p) => p.ref === 'U2').origin_mm, [3, -3]);
    assert.equal(assembly.parts.find((p) => p.ref === 'U3').side, 'bottom');
    const image = await download('高清 PNG');
    assert.equal(image.readUInt32BE(16), 3200);
    const glb = await download('导出 GLB');
    assert.equal(glb.subarray(0, 4).toString(), 'glTF');
    const data = JSON.parse(glb.subarray(20, 20 + glb.readUInt32LE(12)).toString());
    assert.ok(data.nodes.find((n) => n.name === 'U1'));
    assert.ok(data.nodes.find((n) => n.name === 'B.Cu'));
    const report = data.nodes.find((n) => n.extras?.report).extras.report;
    assert.deepEqual(report.contacts[0].sort(), ['R1', 'U2']);
    assert.equal(report.parts[0].kind, 'step');
    assert.ok(data.images.length >= 4);
    if (!process.env.PCBC_STUDIO_NO_VIDEO && (await button('录制旋转视频 · 10 秒').isEnabled())) {
      const video = await download('录制旋转视频 · 10 秒');
      assert.ok(video.length > 2000);
    }
    const colored = structuredClone(sample);
    colored.id = 'colored';
    const part = colored.data.models.SO8;
    part.resources.body = styled;
    part.manifest.facets.body.source.sha256 = createHash('sha256').update(styled).digest('hex');
    await page.evaluate((doc) => window.draw(doc), colored);
    await page.getByText(/1 个 STEP/).waitFor();
    const binary = await download('导出 GLB');
    const json = JSON.parse(binary.subarray(20, 20 + binary.readUInt32LE(12)));
    const painted = json.meshes
      .flatMap((m) => m.primitives)
      .filter((p) => 'COLOR_0' in p.attributes);
    assert.equal(painted.length, 1);
    const material = json.materials[painted[0].material].pbrMetallicRoughness;
    assert.ok(!material.baseColorFactor || material.baseColorFactor.every((v) => v === 1));
    const { COLOR_0, POSITION, TEXCOORD_0 } = painted[0].attributes;
    assert.equal(json.accessors[COLOR_0].count, json.accessors[POSITION].count);
    assert.equal(json.accessors[TEXCOORD_0].count, json.accessors[POSITION].count);
    const coating = json.textures[material.metallicRoughnessTexture.index];
    assert.equal(json.images[coating.source].mimeType, 'image/png');
    assert.equal(json.samplers[coating.sampler].magFilter, 9728); // NEAREST
    assert.equal(json.samplers[coating.sampler].minFilter, 9728);
    // glTF carries linear RGB. A second sRGB decode would darken both styles.
    const round = (x) => Number(x.toFixed(4));
    assert.deepEqual(json.accessors[COLOR_0].min.map(round), [0.0509, 0.0331, 0]);
    assert.deepEqual(json.accessors[COLOR_0].max.map(round), [0.214, 0.5225, 0]);
    if (process.env.PCBC_STUDIO_BOARD) {
      const board = JSON.parse(readFileSync(process.env.PCBC_STUDIO_BOARD, 'utf8'));
      await page.evaluate((doc) => window.draw(doc), board);
      await page.locator('[data-ready=true]').waitFor();
      await page.screenshot({ path: path.join(dir, 'board-import.png') });
    }
    await button('关闭三维预览').click();
    await page.getByRole('dialog').waitFor({ state: 'hidden' });
    await page.reload();
    await page.evaluate(async (step) => {
      await import('/test-board.js');
      window.preview(step);
    }, styled);
    await page.waitForFunction(() => {
      const c = document.querySelector('.body-view canvas');
      if (!c || !Number(c.dataset.triangles)) return false;
      const rgba = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
      let top = 0,
        side = 0;
      for (let i = 0; i < rgba.length; i += 4) {
        if (rgba[i + 3] < 250) continue;
        // The canvas should show the shaded orange top and green side in sRGB.
        if (rgba[i] > 110 && rgba[i] < 130 && rgba[i + 1] < 55) top++;
        if (rgba[i + 1] > 130 && rgba[i] < 65) side++;
      }
      return top > 100 && side > 100;
    });
    assert.deepEqual(errors, []);
  },
);

test('STEP meshes distinguish surface contact, enclosure, broad-phase false positives and estimates', async (t) => {
  const server = await createServer({
    root,
    logLevel: 'error',
    server: { hmr: false, host: '127.0.0.1', port: 0, strictPort: false },
    plugins: [
      {
        name: 'review-geometry',
        resolveId(id) {
          if (id === '/mesh-test.js') return id;
        },
        load(id) {
          if (id === '/mesh-test.js')
            return `
        import {BoxGeometry, Group, Mesh} from 'three';
        import {inspectMeshes} from '/src/studio/interference.ts';
        import {assemblyReport} from '/src/studio/assembly.ts';
        import {boardProfile} from '/src/studio/profile.ts';
        export async function check(doc) {
          const group=new Group();
          function body(id,w,x,kind='step'){
            const part=new Group();part.userData={placementId:id,kind};part.name=id;
            part.position.x=x;
            part.add(new Mesh(new BoxGeometry(w,w,w)));group.add(part);return part;
          }
          body('A',4,0);
          body('B',1,0);
          body('C',1,2).rotation.z=0.3;
          const fork=body('D',1,0);
          fork.children[0].position.y=4;
          const other=fork.children[0].clone();other.position.y=-4;fork.add(other);
          body('E',1,0,'bounds');
          const signal=new AbortController().signal;
          const checks=await inspectMeshes(group,[[0,1],[0,2],[0,3],[0,4]],signal);
          const result=await assemblyReport(doc,boardProfile(doc),signal,new Group());
          return {checks,step:result.mesh_checks,parts:result.parts};
        }`;
        },
      },
    ],
  });
  await server.listen();
  t.after(() => server.close());
  const browser = await chromium.launch({ executablePath: process.env.PCBC_CHROMIUM || undefined });
  t.after(() => browser.close());
  const page = await browser.newPage();
  await page.route('**/probe.html', (route) =>
    route.fulfill({ contentType: 'text/html', body: '<div />' }),
  );
  await page.goto(server.resolvedUrls.local[0] + 'probe.html');
  const doc = structuredClone(sample);
  const u = doc.data.objects.find((o) => o.id === 'ic');
  doc.data.objects.push({ ...u, id: 'second', name: 'U7', x: u.x + mm / 2, rotation: 12 });
  const result = await page.evaluate(
    async (doc) => (await import('/mesh-test.js')).check(doc),
    doc,
  );
  assert.deepEqual(
    result.checks.map((c) => c.finding),
    ['contained', 'surface_contact', 'no_intersection_found', 'estimated'],
  );
  assert.equal(result.parts.filter((o) => o.kind === 'step').length, 2);
  assert.ok(result.step.some((c) => c.finding === 'surface_contact' && c.ids.includes('second')));
  assert.ok(result.step.some((c) => c.finding === 'estimated'));
});
