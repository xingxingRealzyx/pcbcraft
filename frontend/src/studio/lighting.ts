import * as T from 'three';
import type { Profile } from './profile';

// The softboxes exist only while baking the environment. A dark gap between
// luminous strips is important for seeing the edges of polished contacts.
function environment(renderer: T.WebGLRenderer) {
  const room = new T.Scene();
  room.background = new T.Color(0.105, 0.123, 0.155);
  const plane = new T.PlaneGeometry();
  const materials: T.MeshBasicMaterial[] = [];
  function panel(x: number, y: number, z: number, w: number, h: number, power: number, tint: number) {
    const material = new T.MeshBasicMaterial({
      color: new T.Color(tint).multiplyScalar(power),
      toneMapped: false,
    });
    materials.push(material);
    const card = new T.Mesh(plane, material);
    card.position.set(x, y, z);
    card.scale.set(w, h, 1);
    card.lookAt(0, 0, 0);
    room.add(card);
  }
  for (const side of [1, -1]) {
    panel(-2.7 * side, 2.8 * side, -1.45 * side, 3.4, 1.55, 4.8, 0xfff9f2);
    panel(2.5 * side, 1.75 * side, -3 * side, 0.74, 4.6, 7, 0xd7e8ff);
    panel(0.8 * side, 0.4 * side, 3.8 * side, 3.6, 1.25, 2.3, 0xf2f8ff);
    panel(3.8 * side, -0.3 * side, 0.8 * side, 0.68, 4.2, 4, 0xfff5e8);
  }
  const pmrem = new T.PMREMGenerator(renderer);
  try {
    return pmrem.fromScene(room, 0.035);
  } finally {
    pmrem.dispose();
    plane.dispose();
    materials.forEach((m) => m.dispose());
  }
}

function backdrop() {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 512;
  const c = canvas.getContext('2d')!;
  const ramp = c.createRadialGradient(190, 135, 0, 190, 135, 475);
  ramp.addColorStop(0, '#495868');
  ramp.addColorStop(0.56, '#293746');
  ramp.addColorStop(1, '#111922');
  c.fillStyle = ramp;
  c.fillRect(0, 0, 512, 512);
  const texture = new T.CanvasTexture(canvas);
  texture.colorSpace = T.SRGBColorSpace;
  return texture;
}

// A low frequency shadow from the milled silhouette anchors the assembly in
// the studio. No floor occludes the reverse view or enters the assembly GLB.
function shadowCard(profile: Profile, span: number) {
  const canvas = document.createElement('canvas');
  const density = 512 / span;
  const width = profile.width + span * 0.42;
  const height = profile.height + span * 0.42;
  canvas.width = Math.ceil(width * density);
  canvas.height = Math.ceil(height * density);
  const ctx = canvas.getContext('2d')!;
  ctx.translate(canvas.width / 2, canvas.height / 2);
  ctx.scale(density, -density);
  ctx.beginPath();
  for (const panel of profile.panels) {
    for (const ring of panel) {
      ring.forEach(([x, y], i) => {
        const p = profile.local(x, y);
        if (i === 0) ctx.moveTo(...p);
        else ctx.lineTo(...p);
      });
      ctx.closePath();
    }
  }
  for (const [blur, opacity] of [[27, 0.48], [9, 0.44]]) {
    ctx.filter = 'blur(' + blur + 'px)';
    ctx.globalAlpha = opacity;
    ctx.fill('evenodd');
  }
  const map = new T.CanvasTexture(canvas);
  const card = new T.Mesh(
    new T.PlaneGeometry(width, height),
    new T.MeshBasicMaterial({
      map,
      transparent: true,
      depthWrite: false,
      side: T.DoubleSide,
      toneMapped: false,
    }),
  );
  card.material.forceSinglePass = true;
  card.rotation.x = -Math.PI / 2;
  return card;
}

export function lighting(renderer: T.WebGLRenderer, world: T.Scene, profile: Profile) {
  renderer.toneMapping = T.ACESFilmicToneMapping;
  renderer.toneMappingExposure = 0.87;
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = T.PCFShadowMap;
  renderer.shadowMap.autoUpdate = false;
  const env = environment(renderer);
  const background = backdrop();
  world.background = background;
  world.environment = env.texture;
  world.environmentIntensity = 0.73;
  world.environmentRotation.y = 0.43;

  const span = Math.max(profile.width, profile.height);
  const card = shadowCard(profile, span);
  world.add(card);
  const keys = [1, -1].map((side) => {
    // Keep the reflected key off the default orbit. Otherwise a broad
    // planar face can flash white as the camera crosses the light.
    const key = new T.DirectionalLight(0xfff6e9, 3.1);
    key.position.set(-0.94, 1.62, -1.89).multiplyScalar(side * span * 2);
    key.castShadow = true;
    key.shadow.mapSize.set(2048, 2048);
    key.shadow.radius = 4;
    key.shadow.normalBias = Math.min(0.03, span * 0.00035);
    key.shadow.bias = -0.000055;
    const rim = new T.DirectionalLight(0xd3e8ff, 1.16);
    rim.position.set(0.55, 0.23, 1).multiplyScalar(side);
    world.add(key, rim);
    return key;
  });
  const bounds = new T.Box3();
  const meshBox = new T.Box3();
  const direction = new T.Vector3();
  return {
    bounds,
    refresh(board: T.Group) {
      // Fit tall packages too. The shadow maps stay valid during camera
      // motion and only need a redraw after assembly or visibility changes.
      bounds.makeEmpty();
      board.updateWorldMatrix(true, true);
      board.traverseVisible((o) => {
        if (!(o instanceof T.Mesh)) return;
        if (!o.geometry.boundingBox) o.geometry.computeBoundingBox();
        bounds.union(meshBox.copy(o.geometry.boundingBox).applyMatrix4(o.matrixWorld));
      });
      const extent = new T.Vector3().copy(bounds.min).negate().max(bounds.max);
      const reach = Math.max(span * 0.77, extent.length() * 1.08);
      for (const light of keys) {
        light.position.setLength(reach * 2.5);
        const c = light.shadow.camera;
        c.left = c.bottom = -reach;
        c.right = c.top = reach;
        c.near = reach;
        c.far = reach * 4;
        c.updateProjectionMatrix();
      }
      renderer.shadowMap.needsUpdate = true;
    },
    aim(camera: T.PerspectiveCamera) {
      const elevation = camera.getWorldDirection(direction).y;
      const side = elevation < 0 ? 1 : -1;
      const y = side > 0 ? bounds.min.y : bounds.max.y;
      card.position.set(0.024 * span * side, y - span * 0.012 * side, 0.012 * span * side);
      card.material.opacity = 0.78 * T.MathUtils.smoothstep(Math.abs(elevation), 0.18, 0.65);
      card.visible = card.material.opacity > 0;
    },
    dispose() {
      keys.forEach((light) => light.shadow.dispose());
      card.material.map?.dispose();
      card.material.dispose();
      card.geometry.dispose();
      background.dispose();
      env.dispose();
    },
  };
}
