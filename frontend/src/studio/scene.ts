import * as T from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { lighting } from './lighting';
import { fitDepthRange } from './depth';
import type { Doc } from '../model';
import { boardProfile, type Profile } from './profile';
import { substrate, type Surface } from './substrate';
import { assemblyReport, setVisibility } from './assembly';
import { capture, glb, record } from './media';

export type View = 'top' | 'bottom' | 'iso' | 'reverse' | 'side';
export type Settings = Surface & { components: boolean; estimates: boolean };
export const defaults: Settings = {
  finish: 0,
  mask: true,
  silk: true,
  components: true,
  estimates: true,
};

function disposeModel(root: T.Object3D) {
  const resources = new Set<T.Texture | T.Material | T.BufferGeometry>();
  root.traverse((o) => {
    if (o instanceof T.Mesh) {
      resources.add(o.geometry);
      const mats = Array.isArray(o.material) ? o.material : [o.material];
      for (const mat of mats) {
        resources.add(mat);
        for (const v of Object.values(mat)) if (v instanceof T.Texture) resources.add(v);
      }
    }
  });
  resources.forEach((r) => r.dispose());
}

// Render on demand so idle documents don't keep the GPU busy. During exports
// set a fixed pixel size, then restore the user's exact camera and viewport.
export function scene(
  doc: Doc,
  canvas: HTMLCanvasElement,
  settings: Settings,
  decorate?: (pcb: T.Group, profile: Profile) => void,
) {
  const profile = boardProfile(doc);
  const pcb = substrate(doc, profile, settings);
  decorate?.(pcb.group, profile);
  const abort = new AbortController();
  const renderer = new T.WebGLRenderer({ canvas, antialias: true, alpha: false });
  const world = new T.Scene();
  const camera = new T.PerspectiveCamera(32, 1);
  const studio = lighting(renderer, world, profile);
  const controls = new OrbitControls(camera, canvas);
  controls.enableDamping = false;
  controls.zoomToCursor = true;
  controls.rotateSpeed = 0.72;
  const board = new T.Group(),
    components = new T.Group();
  board.name = doc.name;
  board.rotation.x = -Math.PI / 2;
  components.name = 'Assembly';
  board.add(pcb.group, components);
  world.add(board);
  studio.refresh(board);
  const selected = new T.Box3Helper(new T.Box3(), 0xffce70);
  selected.visible = false;
  world.add(selected);
  const draw = () => {
    if (abort.signal.aborted) return;
    fitDepthRange(camera, studio.bounds);
    studio.aim(camera);
    renderer.render(world, camera);
  };
  let loaded = false;
  function update(options: Settings) {
    const visibilityChanged =
      !loaded || options.components !== settings.components || options.estimates !== settings.estimates;
    if (
      options.mask !== settings.mask ||
      options.silk !== settings.silk ||
      options.finish !== settings.finish
    ) {
      pcb.update(options);
    }
    settings = options;
    setVisibility(components, settings);
    if (visibilityChanged) studio.refresh(board);
    selected.visible = false;
    draw();
  }
  const ready = assemblyReport(doc, profile, abort.signal, components).then((report) => {
    abort.signal.throwIfAborted();
    board.traverse((obj) => {
      if (obj instanceof T.Mesh) {
        obj.castShadow = true;
        obj.receiveShadow = true;
      }
    });
    board.userData = { report };
    update(settings);
    loaded = true;
    view('iso');
    return report;
  });
  function resize(w: number, h: number) {
    renderer.setSize(Math.max(1, w), Math.max(1, h), false);
    camera.aspect = Math.max(w, 1) / Math.max(h, 1);
    camera.updateProjectionMatrix();
  }
  function view(mode: View) {
    selected.visible = false;
    const box = new T.Box3().setFromObject(board);
    const center = box.getCenter(new T.Vector3());
    const direction = new T.Vector3(
      ...{
        top: [0, 1, 0.00001],
        bottom: [0, -1, -0.00001],
        side: [0, 0.06, -1],
        iso: [0.51, 1, 0.82],
        reverse: [-0.51, -1, -0.82],
      }[mode],
    ).normalize();
    const right = new T.Vector3().crossVectors(camera.up, direction).normalize();
    const up = new T.Vector3().crossVectors(direction, right).normalize();
    const tangent = Math.tan((camera.fov * Math.PI) / 360);
    // Fit all eight box corners including the projected depth term. A fixed
    // diagonal distance clips square boards and wastes space on narrow PCBs.
    let distance = 0;
    const margin = mode === 'iso' || mode === 'reverse' ? 1.2 : 1.18;
    for (const x of [box.min.x, box.max.x])
      for (const y of [box.min.y, box.max.y])
        for (const z of [box.min.z, box.max.z]) {
          const p = new T.Vector3(x, y, z).sub(center);
          const extent = Math.max(Math.abs(p.dot(right)) / camera.aspect, Math.abs(p.dot(up)));
          distance = Math.max(distance, p.dot(direction) + (margin * extent) / tangent);
        }
    controls.target.copy(center);
    camera.position.copy(direction).multiplyScalar(distance).add(center);
    controls.update();
    draw();
  }
  // Read back pixels in the same task as the draw, before WebGL clears its buffer.
  // A frame index determines the camera, independent of GPU speed and wall time.
  function frame(ctx: CanvasRenderingContext2D, mode: View, turn?: number) {
    if (turn !== undefined) {
      const angle = turn * Math.PI * 2;
      const elevation =
        { iso: 0.88, top: 1.34, bottom: -1.34, side: 0.22, reverse: -0.88 }[mode] +
        0.17 * Math.cos(angle);
      const radius = camera.position.distanceTo(controls.target);
      camera.position.setFromSphericalCoords(radius, Math.PI / 2 - elevation, angle + 0.55);
      camera.position.add(controls.target);
      camera.lookAt(controls.target);
    }
    draw();
    ctx.drawImage(canvas, 0, 0);
  }
  function prepareFrames(mode: View, video: boolean) {
    controls.enabled = false;
    view(mode);
    if (video) {
      const sphere = new T.Box3().setFromObject(board).getBoundingSphere(new T.Sphere());
      const half = Math.atan(Math.tan((camera.fov * Math.PI) / 360) * Math.min(1, camera.aspect));
      camera.position.set(0, 0, (sphere.radius * 1.04) / Math.sin(half)).add(controls.target);
    }
  }
  function fitCanvas() {
    const ratio = Math.min(2, window.devicePixelRatio || 1);
    resize(Math.round(canvas.clientWidth * ratio), Math.round(canvas.clientHeight * ratio));
    draw();
  }
  camera.position.set(0, 1, 1);
  fitCanvas();
  view('iso');
  controls.addEventListener('change', draw);
  const observer = new ResizeObserver(() => {
    if (controls.enabled) fitCanvas();
  });
  observer.observe(canvas);
  function inspect(reference: string, pair?: [string, string]) {
    const part = components.children.find((v) =>
      pair ? v.userData.placementId === pair[0] : v.name === reference,
    );
    if (!part || !part.visible || !components.visible) return;
    selected.box.setFromObject(part).expandByScalar(0.12);
    const mate = pair && components.children.find((v) => v.userData.placementId === pair[1]);
    if (mate?.visible) selected.box.union(new T.Box3().setFromObject(mate).expandByScalar(0.12));
    selected.visible = true;
    controls.target.copy(selected.box.getCenter(new T.Vector3()));
    const factor = part.position.z < 0 ? -1 : 1;
    const radius = selected.box.getSize(new T.Vector3()).length();
    camera.position
      .copy(controls.target)
      .add(new T.Vector3(0.34, 1, 0.54).multiplyScalar(factor * Math.max(5, radius * 2.3)));
    controls.update();
    draw();
  }
  async function output(kind: 'glb' | 'png' | 'video', onProgress: (p: number) => void) {
    await ready;
    abort.signal.throwIfAborted();
    if (kind === 'glb') return glb(board);
    controls.enabled = false;
    const initial = camera.position.clone(),
      target = controls.target.clone(),
      highlight = selected.visible;
    selected.visible = false;
    try {
      if (kind === 'png') {
        const k = 3200 / Math.max(canvas.height, canvas.width);
        resize(Math.round(canvas.width * k), Math.round(canvas.height * k));
        draw();
        return await capture(canvas);
      }
      resize(1920, 1080);
      const dist = new T.Box3().setFromObject(board).getSize(new T.Vector3()).length() * 2.02;
      const orbit = (t: number) => {
        const angle = Math.PI * 2 * t;
        const elevation = 0.92 + 0.31 * Math.cos(angle);
        const r = dist * Math.cos(elevation);
        camera.position.set(r * Math.sin(angle), dist * Math.sin(elevation), r * Math.cos(angle));
        camera.lookAt(0, 0, 0);
        draw();
        onProgress(Math.round(100 * t));
      };
      orbit(0);
      return await record(canvas, abort.signal, orbit);
    } finally {
      if (!abort.signal.aborted) {
        controls.enabled = true;
        selected.visible = highlight;
        camera.position.copy(initial);
        controls.target.copy(target);
        controls.update();
        fitCanvas();
      }
    }
  }
  function dispose() {
    abort.abort();
    observer.disconnect();
    controls.removeEventListener('change', draw);
    controls.dispose();
    disposeModel(board);
    selected.dispose();
    studio.dispose();
    renderer.dispose();
  }
  return { ready, view, inspect, update, output, prepareFrames, frame, dispose };
}
export type Scene = ReturnType<typeof scene>;
export type Report = Awaited<Scene['ready']>;
