// WebGL2 I420 presenter (PLAN §13): uploads Y/U/V planes into R8 textures
// and converts BT.709 limited-range YUV to RGB in a fragment shader. Keeps a
// small ring of frames and presents the one matching the playback clock;
// never shows a blank frame when the next one is late.
import type { PreviewFrame } from '../../core/ipc/backend';

const VS = `#version 300 es
in vec2 p; out vec2 uv;
uniform vec4 rect; // x, y, w, h in clip space
void main() { uv = vec2(p.x, 1.0 - p.y); gl_Position = vec4(rect.xy + p * rect.zw, 0.0, 1.0); }`;

const FS = `#version 300 es
precision highp float;
in vec2 uv; out vec4 o;
uniform sampler2D ty, tu, tv;
void main() {
  float y = (texture(ty, uv).r - 16.0/255.0) * (255.0/219.0);
  float u = (texture(tu, uv).r - 128.0/255.0) * (255.0/224.0);
  float v = (texture(tv, uv).r - 128.0/255.0) * (255.0/224.0);
  o = vec4(y + 1.5748*v, y - 0.18732*u - 0.46812*v, y + 1.8556*u, 1.0);
}`;

export class I420Presenter {
  private gl: WebGL2RenderingContext;
  private prog: WebGLProgram;
  private tex: WebGLTexture[] = [];
  private size = { w: 0, h: 0 };
  private rectLoc: WebGLUniformLocation | null;
  public uploadMs = 0;

  static create(canvas: HTMLCanvasElement): I420Presenter | null {
    const gl = canvas.getContext('webgl2', {
      antialias: false,
      alpha: false,
      preserveDrawingBuffer: true,
      desynchronized: false,
    });
    return gl ? new I420Presenter(gl) : null;
  }

  private constructor(gl: WebGL2RenderingContext) {
    this.gl = gl;
    const sh = (type: number, src: string): WebGLShader => {
      const s = gl.createShader(type);
      if (!s) throw new Error('shader');
      gl.shaderSource(s, src);
      gl.compileShader(s);
      return s;
    };
    const prog = gl.createProgram();
    gl.attachShader(prog, sh(gl.VERTEX_SHADER, VS));
    gl.attachShader(prog, sh(gl.FRAGMENT_SHADER, FS));
    gl.linkProgram(prog);
    this.prog = prog;
    gl.useProgram(prog);
    const buf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), gl.STATIC_DRAW);
    const loc = gl.getAttribLocation(prog, 'p');
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
    ['ty', 'tu', 'tv'].forEach((n, i) => gl.uniform1i(gl.getUniformLocation(prog, n), i));
    this.rectLoc = gl.getUniformLocation(prog, 'rect');
    for (let i = 0; i < 3; i++) {
      const t = gl.createTexture();
      gl.activeTexture(gl.TEXTURE0 + i);
      gl.bindTexture(gl.TEXTURE_2D, t);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      this.tex.push(t);
    }
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  }

  private alloc(w: number, h: number): void {
    const gl = this.gl;
    const dims = [
      [w, h],
      [Math.ceil(w / 2), Math.ceil(h / 2)],
      [Math.ceil(w / 2), Math.ceil(h / 2)],
    ];
    dims.forEach(([tw, th], i) => {
      const t = this.tex[i];
      if (!t || tw === undefined || th === undefined) return;
      gl.activeTexture(gl.TEXTURE0 + i);
      gl.bindTexture(gl.TEXTURE_2D, t);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, tw, th, 0, gl.RED, gl.UNSIGNED_BYTE, null);
    });
    this.size = { w, h };
  }

  upload(f: Extract<PreviewFrame, { kind: 'i420' }>): void {
    const gl = this.gl;
    const t0 = performance.now();
    if (f.width !== this.size.w || f.height !== this.size.h) this.alloc(f.width, f.height);
    const ch = Math.ceil(f.height / 2);
    const cw = Math.ceil(f.width / 2);
    const ySize = f.yStride * f.height;
    const cSize = f.cStride * ch;
    const planes: [number, number, number, number, number][] = [
      [0, f.width, f.height, f.yStride, 0],
      [1, cw, ch, f.cStride, ySize],
      [2, cw, ch, f.cStride, ySize + cSize],
    ];
    for (const [i, w, h, stride, off] of planes) {
      gl.activeTexture(gl.TEXTURE0 + i);
      gl.bindTexture(gl.TEXTURE_2D, this.tex[i] ?? null);
      gl.pixelStorei(gl.UNPACK_ROW_LENGTH, stride);
      gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, w, h, gl.RED, gl.UNSIGNED_BYTE, f.data, off);
    }
    gl.pixelStorei(gl.UNPACK_ROW_LENGTH, 0);
    this.uploadMs = performance.now() - t0;
  }

  get hasFrame(): boolean {
    return this.size.w > 0 && this.size.h > 0;
  }

  /** Draws into the letterboxed rect (pixels within the canvas). */
  draw(canvasW: number, canvasH: number, x: number, y: number, w: number, h: number): void {
    const gl = this.gl;
    gl.viewport(0, 0, canvasW, canvasH);
    // Distinct dark-slate stage surround (#111114) so a black canvas frame stays visible.
    gl.clearColor(17 / 255, 17 / 255, 20 / 255, 1);
    gl.clear(gl.COLOR_BUFFER_BIT);
    if (!this.size.w) return;
    gl.useProgram(this.prog);
    gl.uniform4f(
      this.rectLoc,
      (x / canvasW) * 2 - 1,
      1 - ((y + h) / canvasH) * 2,
      (w / canvasW) * 2,
      (h / canvasH) * 2,
    );
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
  }
}

/** Ring of recent frames; picks the one to show for a clock time. */
export class FrameRing {
  private frames: PreviewFrame[] = [];
  constructor(private cap = 8) {}

  push(f: PreviewFrame): boolean {
    const flushed = f.kind === 'i420' && !!f.flush;
    if (flushed) {
      // Live edit invalidated all pre-edit lookahead frames.
      this.frames = [f];
      return true;
    }
    // If a newer frame arrives for an already-buffered timestamp (e.g. paused
    // edit or seek rewind), discard older frames at or past that pts so stale
    // pre-edit frames never flash back.
    if (this.frames.length && (this.frames[this.frames.length - 1]?.pts ?? -Infinity) >= f.pts) {
      this.frames = this.frames.filter((old) => old.pts < f.pts);
    }
    this.frames.push(f);
    if (this.frames.length > this.cap) this.frames.shift();
    return false;
  }

  /**
   * Playing: the latest frame with pts <= clock. Paused: whatever the engine
   * rendered last for the paused playhead, even if the UI's playhead differs,
   * so an edit is always visible. Only look-ahead frames left over from
   * playback are held back until the exact paused frame arrives.
   */
  pick(clock: number, playing: boolean): PreviewFrame | undefined {
    if (!playing) {
      const newest = this.frames[this.frames.length - 1];
      if (!newest || newest.kind === 'canvas' || newest.still) return newest;
      for (let i = this.frames.length - 1; i >= 0; i--) {
        const f = this.frames[i];
        if (f && f.pts <= clock + 1) return f;
      }
      return newest;
    }
    let best: PreviewFrame | undefined;
    for (const f of this.frames) if (f.pts <= clock + 1) best = f;
    return best ?? this.frames[0];
  }

  clear(): void {
    this.frames = [];
  }

  get length(): number {
    return this.frames.length;
  }
}
