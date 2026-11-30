# ADR-0004: FFmpeg for media I/O

Status: accepted with an interim backend (2026-11-29)

## Decision
FFmpeg 9 via `ffmpeg-next` 9.x for in-process demux/decode/encode with VAAPI/CUDA hardware
acceleration and software fallback.

## Interim: CLI backend
The FFmpeg development headers (`ffmpeg-devel`) are not installed on the development
machine yet, so `ffmpeg-next` cannot be built. `cl-media` therefore defines a `MediaBackend`
abstraction with two implementations:

* `cli` (default): drives the installed `ffmpeg`/`ffprobe` binaries — `ffprobe -of json`
  for probing, a persistent `ffmpeg … -f rawvideo -pix_fmt yuv420p pipe:` process per
  decoder for sequential decode (re-spawned with an accurate `-ss` seek on jumps), raw PCM
  pipes for audio, sprite-sheet thumbnails, waveform peaks, proxies and encoding by piping
  raw frames to `ffmpeg`.
* `ffmpeg-next` (feature `native`, enabled once headers exist): in-process decode with
  hardware acceleration and a decoder pool.

The rest of the engine only sees `MediaBackend`, so switching is a feature flag. The CLI
backend is fully functional (render, export, thumbnails, waveforms) but has higher seek
latency (process spawn ≈ 30–60 ms) than in-process decoding.
