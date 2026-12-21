import assert from 'node:assert/strict';
import { test } from 'node:test';
import { BufferGeometry } from 'three';
import { stepMaterials } from '../src/studio/stepMaterials.ts';

test('STEP faces preserve linear colour and share the assembly’s metal/roughness texture', () => {
  const material = stepMaterials();
  const colors = [
    [0.04, 0.04, 0.04], // moulded body
    [0.56, 0.54, 0.51], // brushed shell
    [0.92, 0.65, 0.15], // plated contact
    [0.31, 0.18, 0], // ceramic
    [1, 1, 1], // marking
    [1, 1, 0], // lens
  ];
  const vertexColors = new Float32Array(colors.flatMap((rgb) => [...rgb, ...rgb, ...rgb]));
  const geometry = new BufferGeometry();
  const painted = material({ vertexColors }, geometry);
  assert.strictEqual(geometry.getAttribute('color').array, vertexColors);
  assert.strictEqual(painted, material({ vertexColors }, new BufferGeometry()));
  assert.notStrictEqual(painted, stepMaterials()({ vertexColors }, new BufferGeometry()));
  assert.strictEqual(painted.metalnessMap, painted.roughnessMap);
  const { data, width } = painted.metalnessMap.image;
  const uv = geometry.getAttribute('uv');
  const faces = colors.map((color, i) => {
    const u = uv.getX(i * 3);
    assert.equal(u, uv.getX(i * 3 + 1));
    assert.equal(u, uv.getX(i * 3 + 2));
    const offset = Math.floor(u * width) * 4;
    const solid = material({ color }, new BufferGeometry());
    assert.deepEqual(solid.color.toArray(), color);
    assert.equal(data[offset + 1], Math.round(255 * solid.roughness));
    assert.equal(data[offset + 2], Math.round(255 * solid.metalness));
    return solid;
  });
  const [body, shell, pin, ceramic, ink, lens] = faces;
  for (const metal of [shell, pin]) {
    assert.ok(metal.metalness > 0.75);
    assert.ok(metal.roughness > 0.2 && metal.roughness < body.roughness);
  }
  for (const matte of [body, ceramic, ink, lens]) assert.equal(matte.metalness, 0);
});
