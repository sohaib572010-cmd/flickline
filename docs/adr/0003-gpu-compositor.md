# ADR-0003: GPU compositor on wgpu

Status: accepted (2026-11-29)

## Decision
wgpu 30 (Vulkan first, GL fallback), WGSL shaders, working space premultiplied linear
`Rgba16Float`, output Rec.709 SDR.

Details decided during implementation:
* **Layer pipeline**: *prepare* (YUV→RGB with matrix/range/transfer, crop, flip, rotate90,
  chroma key, color adjustments, LUT, curves, HSL, wheels, SDF mask) into a clip-resolution
  texture → effect stack (ping-pong) → optional animation blur (dual Kawase) → transformed
  quad. The clip texture is sized to the layer's on-screen size (never larger than the
  source), with 4-tap supersampling on >2× downscales instead of mip generation.
* **Normal blend** uses fixed-function premultiplied "over" directly into the accumulator
  (no extra pass). The other 16 blend modes render the layer to a canvas-size target and run
  a composite pass (W3C compositing formulas).
* **Blend modes and color adjustments are evaluated on sRGB-encoded (display) values**,
  matching how users expect Multiply/Screen/Overlay and contrast to look in consumer editors;
  exposure and white balance are applied in linear light. Conversions happen in-shader.
* **Uniforms** come from one 8 MiB arena buffer written once per frame (256-byte aligned
  slots), so a frame does not allocate GPU buffers.
* **Source textures** are cached by frame key with a byte budget; evicted textures are
  recycled (never one touched in the current frame). This removed 50 ms p99 spikes on the
  Intel iGPU when every frame uploads new planes (see PROGRESS.md).
* Text is shaped by cosmic-text and rasterized on the CPU (swash), with stroke/glow from an
  exact Euclidean distance transform and shadow from a 3-pass box blur; the raster is
  cached by (content, style, scale bucket, glyph-animation state). A GPU glyph atlas with
  jump-flooding (PLAN §9.6) is a later optimization; CPU raster of typical titles is <1 ms.
* HDR (PQ/HLG) sources use a simple luminance-preserving knee tone map to SDR (BT.2390-like).

Golden tests render identically (PSNR ≥ 40 dB) on the NVIDIA RTX 2050, Intel ADL GT2 and
llvmpipe.
