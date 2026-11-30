// Canvas2D approximation of the GPU compositor for `pnpm dev:mock`.
// It evaluates frames with the real WASM model and draws media via browser
// elements; effects are approximated with canvas filters. The real renderer
// (cl-render, wgpu) runs in the Tauri app.
import type { FrameEval, Layer, LayerSource, VisualLayer, TextStyle, Color } from './model';
import { flicksToSeconds } from '../time';

export interface MediaElements {
  get(id: string): HTMLVideoElement | HTMLImageElement | undefined;
}

const css = (c: Color, a = 1): string =>
  `rgba(${Math.round(c.r * 255)},${Math.round(c.g * 255)},${Math.round(c.b * 255)},${c.a * a})`;

function fitSize(sw: number, sh: number, dw: number, dh: number): [number, number] {
  if (sw <= 0 || sh <= 0) return [dw, dh];
  const k = Math.min(dw / sw, dh / sh);
  return [sw * k, sh * k];
}

const BLEND: Record<string, GlobalCompositeOperation> = {
  normal: 'source-over',
  darken: 'darken',
  multiply: 'multiply',
  colorBurn: 'color-burn',
  lighten: 'lighten',
  screen: 'screen',
  colorDodge: 'color-dodge',
  add: 'lighter',
  overlay: 'overlay',
  softLight: 'soft-light',
  hardLight: 'hard-light',
  difference: 'difference',
  exclusion: 'exclusion',
  hue: 'hue',
  saturation: 'saturation',
  color: 'color',
  luminosity: 'luminosity',
};

function effectFilter(id: string): string {
  if (id.includes('bw') || id.includes('mono') || id.includes('oldtv')) return 'grayscale(1) contrast(1.1)';
  if (id.includes('sepia')) return 'sepia(1)';
  if (id.includes('invert')) return 'invert(1)';
  if (id.includes('blur')) return 'blur(4px)';
  if (id.includes('glow')) return 'brightness(1.15) saturate(1.2)';
  return '';
}

function filterFor(l: VisualLayer): string {
  const parts: string[] = [];
  if (l.adjust) {
    const a = l.adjust;
    parts.push(
      `brightness(${1 + a.exposure / 200}) contrast(${1 + a.contrast / 100}) saturate(${1 + a.saturation / 100})`,
    );
  }
  if (l.filter) parts.push('saturate(1.15) contrast(1.05)');
  for (const e of l.effects) parts.push(effectFilter(e.effectId));
  if (l.blur > 0.01) parts.push(`blur(${(l.blur * 12).toFixed(1)}px)`);
  return parts.filter(Boolean).join(' ') || 'none';
}

function textMetrics(
  ctx: CanvasRenderingContext2D,
  content: string,
  style: TextStyle,
  px: number,
): { lines: string[]; w: number; h: number } {
  ctx.font = `${style.italic ? 'italic ' : ''}${style.bold ? '700 ' : ''}${px}px ${style.fontFamily === 'Sans' ? 'sans-serif' : style.fontFamily}`;
  const lines = content.split('\n');
  const w = Math.max(...lines.map((l) => ctx.measureText(l).width), px * 0.3);
  return { lines, w, h: lines.length * px * style.lineSpacing };
}

export class MockCompositor {
  private canvas: HTMLCanvasElement;
  private ctx: CanvasRenderingContext2D | null;

  constructor(private media: MediaElements) {
    this.canvas = document.createElement('canvas');
    this.ctx = this.canvas.getContext('2d');
  }

  render(f: FrameEval, width: number, height: number): HTMLCanvasElement {
    const c = this.canvas;
    if (c.width !== width || c.height !== height) {
      c.width = width;
      c.height = height;
    }
    const ctx = this.ctx;
    if (!ctx) return c;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.globalCompositeOperation = 'source-over';
    ctx.globalAlpha = 1;
    ctx.filter = 'none';
    ctx.fillStyle = f.background.type === 'color' ? css(f.background.color) : '#000';
    ctx.fillRect(0, 0, width, height);
    const k = width / f.width;
    for (const layer of f.layers) this.drawLayer(ctx, layer, f, k);
    return c;
  }

  private drawLayer(ctx: CanvasRenderingContext2D, layer: Layer, f: FrameEval, k: number): void {
    if (layer.type === 'visual') this.drawVisual(ctx, layer, f, k, 1);
    else if (layer.type === 'transition') {
      this.drawVisual(ctx, layer.a, f, k, 1 - layer.progress);
      this.drawVisual(ctx, layer.b, f, k, layer.progress);
    } else if (layer.kind.type === 'effect') {
      const fl = effectFilter(layer.kind.effect.effectId);
      if (fl) {
        ctx.save();
        ctx.filter = fl;
        ctx.drawImage(this.canvas, 0, 0);
        ctx.restore();
      }
    }
  }

  private sourceSize(src: LayerSource): [number, number, CanvasImageSource | null] {
    if (src.type === 'media') {
      const el = this.media.get(src.media);
      if (!el) return [16, 9, null];
      if (el instanceof HTMLVideoElement) {
        const want = flicksToSeconds(src.sourceTime);
        if (Math.abs(el.currentTime - want) > 0.08 && el.paused) el.currentTime = want;
        return [el.videoWidth || 16, el.videoHeight || 9, el.readyState >= 2 ? el : null];
      }
      return [el.naturalWidth || 16, el.naturalHeight || 9, el.complete ? el : null];
    }
    return [0, 0, null];
  }

  private drawVisual(ctx: CanvasRenderingContext2D, l: VisualLayer, f: FrameEval, k: number, alphaMul: number): void {
    const cw = f.width * k;
    const ch = f.height * k;
    ctx.save();
    ctx.globalAlpha = Math.max(0, Math.min(1, l.opacity * alphaMul));
    ctx.globalCompositeOperation = BLEND[l.blend] ?? 'source-over';
    ctx.filter = filterFor(l);
    ctx.translate(cw * 0.5 * (1 + l.transform.position.x), ch * 0.5 * (1 + l.transform.position.y));
    ctx.rotate((l.transform.rotation * Math.PI) / 180);
    ctx.scale(l.transform.scale.x * (l.flipH ? -1 : 1), l.transform.scale.y * (l.flipV ? -1 : 1));
    ctx.rotate((l.rotate90 * Math.PI) / 2);
    const src = l.source;
    if (src.type === 'media') {
      const [sw, sh, img] = this.sourceSize(src);
      const rot = l.rotate90 % 2 === 1;
      const [bw, bh] = fitSize(
        rot ? sh * l.crop.rect.h : sw * l.crop.rect.w,
        rot ? sw * l.crop.rect.w : sh * l.crop.rect.h,
        cw,
        ch,
      );
      const [dw, dh] = rot ? [bh, bw] : [bw, bh];
      if (l.mask) {
        ctx.beginPath();
        const mw = l.mask.size.x * Math.min(dw, dh);
        const mh = l.mask.size.y * Math.min(dw, dh);
        ctx.ellipse((l.mask.center.x * dw) / 2, (l.mask.center.y * dh) / 2, mw / 2, mh / 2, 0, 0, Math.PI * 2);
        if (!l.mask.invert) ctx.clip();
      }
      if (img)
        ctx.drawImage(
          img,
          l.crop.rect.x * sw,
          l.crop.rect.y * sh,
          l.crop.rect.w * sw,
          l.crop.rect.h * sh,
          -dw / 2,
          -dh / 2,
          dw,
          dh,
        );
      else {
        ctx.fillStyle = '#1f3a3d';
        ctx.fillRect(-dw / 2, -dh / 2, dw, dh);
      }
    } else if (src.type === 'text') {
      const refK = (Math.min(f.width, f.height) / 1080) * k;
      const px = src.style.fontSize * refK;
      const m = textMetrics(ctx, src.content, src.style, px);
      const reveal = src.anim.glyph === 'typewriter' ? src.anim.reveal : 1;
      ctx.textBaseline = 'middle';
      ctx.textAlign = src.style.align === 'left' ? 'left' : src.style.align === 'right' ? 'right' : 'center';
      const x0 = src.style.align === 'left' ? -m.w / 2 : src.style.align === 'right' ? m.w / 2 : 0;
      if (src.style.background.enabled) {
        const b = src.style.background;
        ctx.fillStyle = css(b.color, b.opacity);
        const px2 = b.paddingX * refK;
        const py2 = b.paddingY * refK;
        ctx.beginPath();
        ctx.roundRect(-m.w / 2 - px2, -m.h / 2 - py2, m.w + 2 * px2, m.h + 2 * py2, b.roundness * (m.h / 2 + py2));
        ctx.fill();
      }
      m.lines.forEach((line, i) => {
        const shown = reveal < 1 ? line.slice(0, Math.floor(line.length * reveal)) : line;
        const y = -m.h / 2 + (i + 0.5) * px * src.style.lineSpacing;
        if (src.style.shadow.enabled) {
          ctx.shadowColor = css(src.style.shadow.color, src.style.shadow.opacity);
          ctx.shadowBlur = src.style.shadow.blur * refK;
          const a = (src.style.shadow.angle * Math.PI) / 180;
          ctx.shadowOffsetX = Math.cos(a) * src.style.shadow.distance * refK;
          ctx.shadowOffsetY = Math.sin(a) * src.style.shadow.distance * refK;
        }
        if (src.style.stroke.enabled) {
          ctx.lineJoin = 'round';
          ctx.lineWidth = src.style.stroke.width * refK * 2;
          ctx.strokeStyle = css(src.style.stroke.color);
          ctx.strokeText(shown, x0, y);
        }
        ctx.shadowColor = 'transparent';
        ctx.fillStyle = css(src.style.color);
        ctx.fillText(shown, x0, y);
      });
    } else if (src.type === 'sticker') {
      const px = 0.4 * Math.min(cw, ch);
      ctx.font = `${px}px "Noto Color Emoji", sans-serif`;
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillText(src.stickerId.replace('builtin:', ''), 0, 0);
    } else {
      ctx.globalAlpha *= 0.9;
      ctx.fillStyle = '#333';
      ctx.fillRect(-cw / 2, -ch / 2, cw, ch);
    }
    ctx.restore();
  }
}
