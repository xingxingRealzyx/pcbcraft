// Reuse the CC0 Newstroke data and centred layout used in the native Gerber
// exporter (pcb-render/src/font.rs), including mirroring on the bottom face.
import letters from '../../../crates/pcb-render/assets/newstroke.txt?raw';
import type { Obj } from '../model';
import { radians } from './profile';

const font = new Map<string, string>();
for (const row of letters.split(/\r?\n/)) {
  if (!row) continue;
  const [code, shape] = row.split('\t');
  font.set(String.fromCodePoint(parseInt(code, 16)), shape);
}

export function silkscreen(ctx: CanvasRenderingContext2D, o: Obj, back: boolean) {
  if (o.hidden === true) return;
  const size = Number(o.size ?? o.height ?? 1_000_000);
  const thickness = Number(o.thickness ?? 150_000);
  const lines = (o.text ?? o.name ?? '').split('\n');
  const pitch = Math.floor(size * 1.609944);
  const unit = (n: number) => Math.round((n * size) / 21);
  let baseline =
    size -
    Math.floor(thickness * 0.052) -
    Math.floor((size * 1.17 + pitch * (lines.length - 1)) / 2);
  ctx.save();
  ctx.translate(o.x, o.y);
  ctx.rotate(radians(o.rotation));
  ctx.scale((o.mirrored ?? back) ? -1 : 1, -1);
  ctx.lineWidth = thickness;
  ctx.beginPath();
  for (const line of lines) {
    const glyphs = Array.from(line, (c) => font.get(c) ?? 'F^K[KFYFY[K[');
    const advance = (g: string) => unit(g.charCodeAt(1) - g.charCodeAt(0));
    let pen = -Math.floor(glyphs.reduce((s, g) => s + advance(g), 0) / 2);
    for (const glyph of glyphs) {
      let lift = true;
      for (let i = 2; i + 1 < glyph.length; i += 2) {
        if (glyph.slice(i, i + 2) === ' R') {
          lift = true;
          continue;
        }
        const x = pen + unit(glyph.charCodeAt(i) - glyph.charCodeAt(0));
        const y = baseline + unit(glyph.charCodeAt(i + 1) - 90);
        if (lift) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
        lift = false;
      }
      pen += advance(glyph);
    }
    baseline += pitch;
  }
  ctx.stroke();
  ctx.restore();
}
