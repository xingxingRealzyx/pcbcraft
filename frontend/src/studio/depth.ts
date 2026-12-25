import type { Box3, PerspectiveCamera } from 'three';

// World units are millimetres. STEP markings can be just 1 µm above a
// package. Fit the projection on every draw, including orbit and zoom,
// using the visible geometry already measured when the assembly changed.
export function fitDepthRange(camera: PerspectiveCamera, bounds: Box3) {
  if (bounds.isEmpty()) return;
  camera.updateWorldMatrix(true, false);
  const m = camera.matrixWorldInverse.elements;
  const { min, max } = bounds;
  // Project the box onto the view axis (the camera faces local -Z).
  // Include sideways pans: distance to the orbit target is insufficient.
  const z = -m[14] - m[2] * min.x - m[6] * min.y - m[10] * min.z;
  const xSpan = -m[2] * (max.x - min.x);
  const ySpan = -m[6] * (max.y - min.y);
  const zSpan = -m[10] * (max.z - min.z);
  const front = z + Math.min(0, xSpan) + Math.min(0, ySpan) + Math.min(0, zSpan);
  const back = z + Math.max(0, xSpan) + Math.max(0, ySpan) + Math.max(0, zSpan);
  const span = Math.max(max.x - min.x, max.y - min.y, max.z - min.z, 0.001);
  // A close inspection can put the camera inside the box. Keep a small
  // positive near plane, and reserve space behind the board for the shadow.
  const near = Math.max(Math.min(0.005, span * 0.0001), front * 0.95);
  const far = Math.max(near * 2, back + span * 0.4);
  if (camera.near === near && camera.far === far) return;
  camera.near = near;
  camera.far = far;
  camera.updateProjectionMatrix();
}
