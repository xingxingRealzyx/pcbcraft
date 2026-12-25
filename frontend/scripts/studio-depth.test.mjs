import test from 'node:test';
import assert from 'node:assert/strict';
import { Box3, BoxGeometry, Mesh, MeshStandardMaterial, PerspectiveCamera, Vector3 } from 'three';
import { separateMarkings } from '../src/studio/markingDepth.ts';
import { fitDepthRange } from '../src/studio/depth.ts';

function verifyFrustum(camera, box) {
  const { min, max } = box;
  const before = camera.matrixWorld.clone();
  fitDepthRange(camera, box);
  assert.ok(camera.near > 0 && camera.far > camera.near && Number.isFinite(camera.far));
  assert.deepEqual(camera.matrixWorld, before);
  for (const x of [min.x, max.x])
    for (const y of [min.y, max.y])
      for (const z of [min.z, max.z]) {
        const p = new Vector3(x, y, z);
        if (p.clone().applyMatrix4(camera.matrixWorldInverse).z > -0.005) continue;
        const depth = p.project(camera).z;
        assert.ok(depth > -1 && depth < 1, 'clipped assembly corner at ' + [x, y, z]);
      }
}

test('depth follows oblique orbits, large panels, offset parts and close inspection', () => {
  const cam = new PerspectiveCamera(32, 1.2);
  for (const size of [0.1, 1, 10, 100]) {
    const box = new Box3(new Vector3(-48, -5, -29), new Vector3(35, 24, 27));
    box.min.multiplyScalar(size);
    box.max.multiplyScalar(size);
    for (const radius of [200, 18, 0.4]) {
      for (let i = 0; i < 24; i++) {
        cam.position.setFromSphericalCoords(size * radius, (Math.PI * (i + 1)) / 25, i);
        cam.lookAt(new Vector3(3, 0, 4).multiplyScalar(size));
        cam.updateMatrixWorld();
        verifyFrustum(cam, box);
      }
    }
  }
});

test('a one-micron raised marking stays distinct across a full 24-bit orbit', () => {
  const cam = new PerspectiveCamera(32, 1.2);
  const box = new Box3(new Vector3(-40, -4, -30), new Vector3(40, 16, 30));
  for (let i = 0; i < 180; i++) {
    const angle = (i * Math.PI) / 90;
    cam.position.setFromSphericalCoords(180, 0.7 - 0.17 * Math.cos(angle), angle);
    cam.lookAt(0, 0, 0);
    fitDepthRange(cam, box);
    const depth = (y) => new Vector3(0, y, 0).project(cam).z;
    assert.ok(((depth(0) - depth(0.001)) * 0xffffff) / 2 > 32);
  }
});

function box(material, size, at) {
  const g = new BoxGeometry(...size).translate(...at);
  g.clearGroups();
  return new Mesh(g, material);
}

test('only outward marking triangles receive an offset, with unchanged geometry and shared base', () => {
  for (const axis of [0, 1, 2])
    for (const sign of [-1, 1]) {
      const shared = new MeshStandardMaterial();
      const body = box(shared, [2, 2, 2], [0, 0, 0]);
      const size = [0.25, 0.35, 0.3],
        at = [0, 0, 0];
      size[axis] = 0.001;
      at[axis] = sign * 1.0005;
      const ink = box(shared, size, at);
      const g = ink.geometry;
      const positions = g.attributes.position.array.slice();
      const indices = g.index.array.slice();
      separateMarkings([body, ink]);
      assert.equal(shared.polygonOffset, false);
      assert.equal(ink.material[0], shared);
      assert.equal(ink.material[1].polygonOffset, true);
      assert.equal(ink.material[1].polygonOffsetFactor, -1);
      assert.ok(ink.material[1].polygonOffsetUnits < 0);
      assert.equal(body.material, shared);
      assert.deepEqual(positions, g.attributes.position.array);
      assert.deepEqual(indices, g.index.array);
      let visited = 0,
        selected = 0;
      for (const group of g.groups) {
        assert.equal(group.start, visited);
        for (let i = 0; i < group.count; i++) {
          const n = g.attributes.normal.getComponent(indices[visited++], axis);
          assert.equal(group.materialIndex === 1, n === sign);
        }
        if (group.materialIndex === 1) selected += group.count;
      }
      assert.equal(visited, indices.length);
      assert.equal(selected, 6);
    }
});

test('floating, buried, thick or overhanging solids retain their physical depth', () => {
  const mat = new MeshStandardMaterial();
  const meshes = [
    box(mat, [2, 2, 2], [0, 0, 0]),
    box(mat, [0.2, 0.3, 0.001], [0, 0, 1.05]),
    box(mat, [0.2, 0.3, 0.001], [0, 0, 0.1]),
    box(mat, [0.2, 0.3, 0.01], [0, 0, 1.005]),
    box(mat, [0.2, 0.3, 0.001], [1.02, 0, 1.0005]),
    box(mat, [0.2, 0.3, 0.001], [0, 0, -1.0005]),
    box(mat, [2, 2, 2], [0, 0, -2.001]),
  ];
  separateMarkings(meshes);
  for (const m of meshes) {
    assert.equal(m.material, mat);
    assert.deepEqual(m.geometry.groups, []);
  }
});
