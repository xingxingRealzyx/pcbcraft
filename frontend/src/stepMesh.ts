import engineUrl from 'occt-import-js/dist/occt-import-js.js?url';
import wasmUrl from 'occt-import-js/dist/occt-import-js.wasm?url';
import workerUrl from './step-mesh-worker.js?url&no-inline';

// Open CASCADE returns linear RGB for both solid and face styles.
export type StepMesh = {
  positions: Float32Array;
  indices: Uint32Array;
  color: number[];
  vertexColors?: Float32Array;
};

export function stepWorker(step: string) {
  const worker = new Worker(workerUrl);
  worker.postMessage({
    step,
    engine: new URL(engineUrl, location.href).href,
    wasm: new URL(wasmUrl, location.href).href,
  });
  return worker;
}
