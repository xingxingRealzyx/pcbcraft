import { useLayoutEffect, useState } from 'react';
import { MM } from './model';

// Geometry stays in board mm on the GPU. Changing the view or highlighting
// a net only changes uniform values on existing fill meshes. Canvas2D still
// owns the surface, so selection, annotations and exports have a single source.
export type GraphicsMode = 'auto' | 'webgl2' | 'canvas2d';
type Camera = { cx: number; cy: number; scale: number };
type GL = WebGL2RenderingContext;
type RenderProgram = {
  program: WebGLProgram;
  camera: WebGLUniformLocation | null;
  screen: WebGLUniformLocation | null;
};

const camera = `
uniform vec4 camera;
uniform vec3 screen;
vec2 project(vec2 p) {
  return (p-camera.xy)*camera.z*vec2(camera.w,1.);
}
`;

const zoneVertex = `#version 300 es
layout(location=0) in vec2 position;
${camera}
void main() {
  gl_Position=vec4(2.*project(position)/screen.xy,0.,1.);
}`;

const zoneFragment = `#version 300 es
precision highp float;
uniform vec4 color;
out vec4 outColor;
void main(){outColor=vec4(color.rgb*color.a,color.a);}`;

// Each instance is a round-capped line. A zero-length one draws a drill
// or annulus. The one-pixel fringe is coverage, independent of display DPI.
const segmentVertex = `#version 300 es
layout(location=0) in vec4 endpoints;
layout(location=1) in vec2 size;
layout(location=2) in vec3 color;
${camera}
out vec2 point;
flat out vec2 metrics;
flat out vec3 ink;
void main() {
  vec2 start=project(endpoints.xy);
  vec2 axis=project(endpoints.zw)-start;
  float span=length(axis);
  vec2 u=span>0.?axis/span:vec2(1.,0.);
  float radius=max(size.x*camera.z*.5,size.y*screen.z);
  float edge=radius+1.;
  float x=(gl_VertexID & 1)==0?-edge:span+edge;
  float y=gl_VertexID<2?-edge:edge;
  point=vec2(x,y);
  metrics=vec2(span,radius);
  ink=color;
  gl_Position=vec4(2.*(start+x*u+y*vec2(-u.y,u.x))/screen.xy,0.,1.);
}`;
const segmentFragment = `#version 300 es
precision highp float;
in vec2 point;
flat in vec2 metrics;
flat in vec3 ink;
out vec4 outColor;
void main(){
  float x=point.x-clamp(point.x,0.,metrics.x);
  float distanceToLine=length(vec2(x,point.y));
  float coverage=clamp(metrics.y+.5-distanceToLine,0.,min(1.,2.*metrics.y));
  outColor=vec4(ink*coverage,coverage);
}`;

function link(gl: GL, vertex: string, fragment: string): RenderProgram {
  const program = gl.createProgram();
  if (!program) throw Error('无法分配渲染程序');
  for (const [kind, src] of [
    [gl.VERTEX_SHADER, vertex],
    [gl.FRAGMENT_SHADER, fragment],
  ] as const) {
    const shader = gl.createShader(kind);
    if (!shader) throw Error('无法分配着色器');
    gl.shaderSource(shader, src);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
    gl.deleteShader(shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    const log = gl.getProgramInfoLog(program);
    gl.deleteProgram(program);
    throw Error(log || 'WebGL2 编译失败');
  }
  return {
    program,
    camera: gl.getUniformLocation(program, 'camera'),
    screen: gl.getUniformLocation(program, 'screen'),
  };
}

type Mesh = { buffer: WebGLBuffer; count: number };
const STRIDE = 9;
export class CopperRenderer {
  readonly software: boolean;
  private readonly surface = document.createElement('canvas');
  private readonly gl: GL;
  private readonly fills: RenderProgram;
  private readonly strokes: RenderProgram;
  private readonly tint: WebGLUniformLocation | null;
  private readonly instances: WebGLBuffer;
  private readonly meshes = new Map<unknown, Mesh | null>();
  private scene?: object;
  private points = new Float32Array(STRIDE * 512);
  private used = 0;
  private ctx!: CanvasRenderingContext2D;
  private reason = '';
  triangles = 0;
  segments = 0;
  private lost = () => this.fail('WebGL2 上下文已丢失');
  private fail(reason: string) {
    if (this.reason) return;
    this.reason = reason;
    this.onError(reason);
  }
  constructor(
    auto: boolean,
    private readonly onError: (reason: string) => void,
  ) {
    const gl = this.surface.getContext('webgl2', {
      alpha: true,
      premultipliedAlpha: true,
      antialias: true,
      depth: false,
      stencil: false,
    });
    if (!gl) throw Error('设备未提供 WebGL2');
    this.gl = gl;
    try {
      const debug = gl.getExtension('WEBGL_debug_renderer_info');
      const device = gl.getParameter(debug?.UNMASKED_RENDERER_WEBGL ?? gl.RENDERER);
      this.software = /swiftshader|llvmpipe|software|softpipe|warp/i.test(device);
      if (auto && this.software) throw Error('检测到软件渲染，可手动选择 WebGL2');
      this.fills = link(gl, zoneVertex, zoneFragment);
      this.tint = gl.getUniformLocation(this.fills.program, 'color');
      this.strokes = link(gl, segmentVertex, segmentFragment);
      const vbo = gl.createBuffer();
      if (!vbo) throw Error('无法分配走线缓存');
      this.instances = vbo;
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
      this.surface.addEventListener('webglcontextlost', this.lost);
    } catch (e) {
      gl.getExtension('WEBGL_lose_context')?.loseContext();
      throw e;
    }
  }

  dispose() {
    this.surface.removeEventListener('webglcontextlost', this.lost);
    const gl = this.gl;
    gl.deleteBuffer(this.instances);
    this.clearMeshes();
    gl.deleteProgram(this.fills.program);
    gl.deleteProgram(this.strokes.program);
    gl.getExtension('WEBGL_lose_context')?.loseContext();
  }

  private clearMeshes() {
    for (const mesh of this.meshes.values()) if (mesh) this.gl.deleteBuffer(mesh.buffer);
    this.meshes.clear();
  }

  begin(
    ctx: CanvasRenderingContext2D,
    scene: object,
    view: Camera,
    direction: number,
    ratio: number,
  ) {
    const gl = this.gl;
    this.triangles = 0;
    this.segments = 0;
    this.used = 0;
    if (this.reason) return false;
    if (gl.isContextLost()) {
      this.lost();
      return false;
    }
    if (this.scene !== scene) {
      this.clearMeshes();
      this.scene = scene;
    }
    this.ctx = ctx;
    const { width, height } = ctx.canvas;
    if (width * height > 16777216) return false;
    if (this.surface.width !== width || this.surface.height !== height) {
      this.surface.width = width;
      this.surface.height = height;
    }
    if (gl.drawingBufferWidth !== width || gl.drawingBufferHeight !== height) return false;
    gl.viewport(0, 0, width, height);
    for (const p of [this.fills, this.strokes]) {
      gl.useProgram(p.program);
      gl.uniform4f(p.camera, view.cx / MM, view.cy / MM, view.scale * ratio, direction);
      gl.uniform3f(p.screen, width, height, ratio);
    }
    return true;
  }

  // Accumulate adjacent strokes and vias in painter's order. Flush at a 2D
  // boundary (text, mask, hit handles) rather than compositing per segment.
  stroke(
    x: number,
    y: number,
    u: number,
    v: number,
    width: number,
    minRadius: number,
    color: string,
  ) {
    if (this.reason) return;
    if (this.used === this.points.length) {
      const more = new Float32Array(this.used * 2);
      more.set(this.points);
      this.points = more;
    }
    const buf = this.points;
    const rgb = parseInt(color.slice(1), 16);
    let n = this.used;
    buf[n++] = x / MM;
    buf[n++] = y / MM;
    buf[n++] = u / MM;
    buf[n++] = v / MM;
    buf[n++] = width / MM;
    buf[n++] = minRadius;
    buf[n++] = (rgb >>> 16) / 255;
    buf[n++] = ((rgb >>> 8) & 255) / 255;
    buf[n++] = (rgb & 255) / 255;
    this.used = n;
    this.segments++;
  }

  flush() {
    if (!this.used || this.reason) return;
    const gl = this.gl;
    gl.useProgram(this.strokes.program);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.instances);
    gl.bufferData(gl.ARRAY_BUFFER, this.points.subarray(0, this.used), gl.STREAM_DRAW);
    for (const [attr, size, offset] of [
      [0, 4, 0],
      [1, 2, 4],
      [2, 3, 6],
    ]) {
      gl.enableVertexAttribArray(attr);
      gl.vertexAttribPointer(attr, size, gl.FLOAT, false, STRIDE * 4, offset * 4);
      gl.vertexAttribDivisor(attr, 1);
    }
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, this.used / STRIDE);
    this.used = 0;
    this.composite();
  }

  private upload(polys: unknown[][]): Mesh | null {
    // Only the native triangulated fill representation is non-overlapping.
    // Complex imported polygons retain the 2D renderer's even-odd semantics.
    if (
      !polys.length ||
      polys.length > 2000000 ||
      polys.some((t) => !Array.isArray(t) || t.length !== 3)
    )
      return null;
    const points = new Float32Array(polys.length * 6);
    let i = 0;
    for (const tri of polys)
      for (const p of tri) {
        if (!Array.isArray(p) || !Number.isFinite(p[0]) || !Number.isFinite(p[1])) return null;
        points[i++] = p[0] / MM;
        points[i++] = p[1] / MM;
      }
    const gl = this.gl;
    const buffer = gl.createBuffer();
    if (!buffer) return null;
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    gl.bufferData(gl.ARRAY_BUFFER, points, gl.STATIC_DRAW);
    if (gl.getError() !== gl.NO_ERROR) {
      gl.deleteBuffer(buffer);
      return null;
    }
    return { buffer, count: points.length / 2 };
  }

  fill(polys: unknown[][], color: string, opacity: number) {
    if (this.reason) return false;
    if (!this.meshes.has(polys)) this.meshes.set(polys, this.upload(polys));
    const mesh = this.meshes.get(polys);
    if (!mesh) return false;
    const gl = this.gl;
    gl.useProgram(this.fills.program);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.bindBuffer(gl.ARRAY_BUFFER, mesh.buffer);
    gl.disableVertexAttribArray(1);
    gl.disableVertexAttribArray(2);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribDivisor(0, 0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    const rgb = parseInt(color.slice(1), 16);
    gl.uniform4f(
      this.tint,
      (rgb >>> 16) / 255,
      ((rgb >>> 8) & 255) / 255,
      (rgb & 255) / 255,
      opacity,
    );
    gl.drawArrays(gl.TRIANGLES, 0, mesh.count);
    this.triangles += mesh.count / 3;
    this.composite();
    return true;
  }

  private composite() {
    if (this.gl.isContextLost()) {
      this.lost();
      return;
    }
    this.ctx.save();
    try {
      this.ctx.resetTransform();
      this.ctx.globalAlpha = 1;
      this.ctx.drawImage(this.surface, 0, 0);
    } catch (e) {
      this.fail(String(e));
    } finally {
      this.ctx.restore();
    }
  }
}

export function useCopperRenderer(mode: GraphicsMode, enabled: boolean) {
  const [state, set] = useState<{ renderer?: CopperRenderer; reason?: string }>({});
  useLayoutEffect(() => {
    if (!enabled || mode === 'canvas2d') {
      set({});
      return;
    }
    let live = true;
    let renderer: CopperRenderer | undefined;
    const failed = (reason: string) => {
      if (!live) return;
      set({ reason });
      renderer?.dispose();
      renderer = undefined;
    };
    try {
      renderer = new CopperRenderer(mode === 'auto', failed);
      set({ renderer });
    } catch (e) {
      failed(String(e));
    }
    return () => {
      live = false;
      renderer?.dispose();
    };
  }, [mode, enabled]);
  return state;
}
