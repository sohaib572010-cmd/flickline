// Canvas2D approximation of the GPU compositor for `pnpm dev:mock`.
// It evaluates frames with the real WASM model and draws media via browser
// elements; effects are approximated with canvas filters. The real renderer
// (cl-render, wgpu) runs in the Tauri app.
import type { FrameEval, Layer, LayerSource, VisualLayer, Color } from './model';
import { flicksToSeconds } from '../time';
import { toUtf16 } from '../textEditModel';
import { mockCase, mockFont, mockLayout } from './mockText';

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

  private drawShape(
    ctx: CanvasRenderingContext2D,
    s: Extract<LayerSource, { type: 'shape' }>,
    f: FrameEval,
    k: number,
  ): void {
    const px = (Math.min(f.width, f.height) / 1080) * k;
    const [w, h] = s.shape === 'background' ? [f.width * k, f.height * k] : [s.size.x * px, s.size.y * px];
    const [x, y] = [w / 2, h / 2];
    ctx.beginPath();
    if (s.shape === 'ellipse') ctx.ellipse(0, 0, x, y, 0, 0, Math.PI * 2);
    else if (s.shape === 'triangle' || s.shape === 'polygon' || s.shape === 'star') {
      const n = s.shape === 'triangle' ? 3 : s.points * (s.shape === 'star' ? 2 : 1);
      for (let i = 0; i < n; i++) {
        const a = (i / n) * Math.PI * 2 - Math.PI / 2;
        const r = s.shape === 'star' && i % 2 ? s.inner : 1;
        ctx.lineTo(Math.cos(a) * x * r, Math.sin(a) * y * r);
      }
      ctx.closePath();
    } else if (s.shape === 'line') ctx.rect(-x, -y * 0.2, w, h * 0.2);
    else if (s.shape === 'arrow') {
      ctx.rect(-x, -y * 0.35, w - h / 2, h * 0.35);
      ctx.moveTo(x - h / 2, -y);
      ctx.lineTo(x, 0);
      ctx.lineTo(x - h / 2, y);
    } else ctx.roundRect(-x, -y, w, h, s.corner * Math.min(x, y));
    if (s.fill?.type === 'solid') ctx.fillStyle = css(s.fill.color);
    else if (s.fill) {
      const g = ctx.createLinearGradient(-x, 0, x, 0);
      for (const c of s.fill.stops) g.addColorStop(c.pos, css(c.color));
      ctx.fillStyle = g;
    }
    if (s.fill) ctx.fill();
    if (s.stroke.enabled) {
      ctx.strokeStyle = css(s.stroke.color);
      ctx.lineWidth = s.stroke.width * px;
      ctx.stroke();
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
      const mask = l.masks?.[0];
      if (mask) {
        ctx.beginPath();
        const mw = mask.size.x * Math.min(dw, dh);
        const mh = mask.size.y * Math.min(dw, dh);
        ctx.ellipse((mask.center.x * dw) / 2, (mask.center.y * dh) / 2, mw / 2, mh / 2, 0, 0, Math.PI * 2);
        if (!mask.invert) ctx.clip();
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
      // In canvas pixels, from the same layout the editor uses.
      const st = src.style;
      const refK = Math.min(f.width, f.height) / 1080;
      const px = st.fontSize * refK;
      const m = mockLayout(src, f.width, f.height);
      const text = mockCase(src.content, st.case);
      const reveal = src.anim.glyph === 'typewriter' ? src.anim.reveal : 1;
      ctx.scale(k, k);
      ctx.textBaseline = 'alphabetic';
      ctx.textAlign = 'left';
      if (st.background.enabled) {
        const b = st.background;
        ctx.fillStyle = css(b.color, b.opacity);
        const bx = b.paddingX * refK;
        const by = b.paddingY * refK;
        ctx.beginPath();
        ctx.roundRect(
          -m.width / 2 - bx,
          -m.height / 2 - by,
          m.width + 2 * bx,
          m.height + 2 * by,
          b.roundness * (m.height / 2 + by),
        );
        ctx.fill();
      }
      const limit = Math.floor(text.length * reveal);
      const spans = src.spans.map((s) => ({
        a: toUtf16(src.content, s.start),
        b: toUtf16(src.content, s.end),
        style: s.style,
      }));
      for (const line of m.lines) {
        // One piece per span style, in logical order.
        const cuts = [line.start, line.end, ...spans.flatMap((s) => [s.a, s.b])]
          .filter((c) => c >= line.start && c <= line.end)
          .sort((a, b) => a - b);
        for (let i = 0; i + 1 < cuts.length; i++) {
          const a = cuts[i] ?? 0;
          const b = Math.min(cuts[i + 1] ?? 0, limit);
          if (b <= a) continue;
          const own = line.clusters.filter((c) => c.start >= a && c.end <= b);
          const x = Math.min(...own.map((c) => c.x));
          const style = spans.find((s) => s.a <= a && s.b > a)?.style;
          ctx.font = mockFont(st, px, style?.bold ?? st.bold, style?.italic ?? st.italic);
          const piece = text.slice(a, b);
          if (style?.background) {
            ctx.fillStyle = css(style.background);
            ctx.fillRect(x, line.y, Math.max(...own.map((c) => c.x + c.w)) - x, line.h);
          }
          if (st.shadow.enabled) {
            const ang = (st.shadow.angle * Math.PI) / 180;
            ctx.shadowColor = css(st.shadow.color, st.shadow.opacity);
            ctx.shadowBlur = st.shadow.blur * refK * k;
            ctx.shadowOffsetX = Math.cos(ang) * st.shadow.distance * refK * k;
            ctx.shadowOffsetY = Math.sin(ang) * st.shadow.distance * refK * k;
          }
          if (st.stroke.enabled) {
            ctx.lineJoin = 'round';
            ctx.lineWidth = st.stroke.width * refK * 2;
            ctx.strokeStyle = css(st.stroke.color);
            ctx.strokeText(piece, x, line.baseline);
          }
          ctx.shadowColor = 'transparent';
          ctx.fillStyle = css(style?.color ?? st.color, st.textOpacity);
          ctx.fillText(piece, x, line.baseline);
        }
      }
    } else if (src.type === 'shape') {
      this.drawShape(ctx, src, f, k);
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
