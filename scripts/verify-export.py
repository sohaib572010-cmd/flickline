#!/usr/bin/env python3
"""Checks real exports of the showcase project from end to end.

    cargo build --release -p cl-cli
    scripts/verify-export.py [name…]      # default: every format below

Builds the project and its media in target/showcase, exports it and measures the
files: frame count, length, streams and colour tags, 12 frames against
`render-frame`, picture against sound (one source flashes and beeps every
second), loudness against the uncompressed mix, and that an export that is
broken off leaves an existing file alone.
"""
import array, json, math, os, re, signal, subprocess, sys, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CLI = f"{ROOT}/target/release/flickline-cli"
W = f"{ROOT}/target/showcase"
PROJECT = f"{W}/showcase.json"
FORMATS = {  # name: (preset, file, more arguments, smallest PSNR)
    "h264-hw": ("1080p-h264", "h264-hw.mp4", [], 35),
    "h264-sw": ("1080p-h264", "h264-sw.mp4", ["--no-hw"], 35),
    "hevc-hw": ("1080p-hevc", "hevc-hw.mp4", [], 35),
    "hevc-sw": ("1080p-hevc", "hevc-sw.mp4", ["--no-hw"], 35),
    "vp9": ("720p-vp9", "vp9.webm", ["--no-hw"], 0),
    "prores": ("1080p-prores", "prores.mov", ["--no-hw"], 35),
    "wav": ("1080p-h264", "mix.wav", [], 0),
}
# Where the flashing source is seen; its sound starts a second earlier in the last one (J cut).
FLASH = [(0, 11.4), (30, 36), (50, 60)]
GRAIN = 15.5  # film grain, which every lossy codec smooths away
TIMES = [0.5, 3.5, 7.5, 11.8, 15.5, 21.5, 24.5, 28.5, 32.5, 41.5, 46.5, 57.5]


def out(*a, **k):
    return subprocess.run([str(x) for x in a], check=True, capture_output=True, **k)


def text(*a):
    r = subprocess.run([str(x) for x in a], check=True, capture_output=True, text=True)
    return r.stdout + r.stderr


def reference():
    os.makedirs(f"{W}/ref", exist_ok=True)
    for t in TIMES:
        out(CLI, "render-frame", PROJECT, "--time", t, "--out", f"{W}/ref/{t}.png")


def psnr(path, t, shift=0):
    """The export's frame at `t` (plus `shift` frames) against the rendered picture, in the 4:2:0 of the file."""
    n = round(t * 30) + shift
    same = "setpts=0,format=yuv420p"
    r = text("ffmpeg", "-hide_banner", "-ss", f"{(n - 0.5) / 30:.4f}", "-i", path, "-i", f"{W}/ref/{t}.png", "-lavfi",
             f"[0:v]trim=end_frame=1,{same}[a];[1:v]scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd,{same}[b];[a][b]psnr",
             "-f", "null", "-")
    v = re.search(r"average:(\S+)", r).group(1)
    return math.inf if v == "inf" else float(v)


def flashes(path):
    """Start of every white picture, from a corner nothing else covers."""
    r = text("ffmpeg", "-hide_banner", "-i", path, "-vf",
             "crop=iw/8:ih/8:0:0,format=yuv420p,signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-", "-an", "-f", "null", "-")
    found, before = [], False
    for t, y in re.findall(r"pts_time:(\S+)\s+lavfi.signalstats.YAVG=(\S+)", r):
        now = float(y) > 225
        if now and not before:
            found.append(float(t))
        before = now
    return [t for t in found if any(a - 0.05 <= t < b for a, b in FLASH)]


def beeps(path):
    rate = 48000
    raw = out("ffmpeg", "-loglevel", "error", "-i", path, "-vn", "-af", "highpass=f=1600:p=2,lowpass=f=2500:p=2", "-ac", 1,
              "-ar", rate, "-f", "s16le", "-").stdout
    a = array.array("h", raw)
    step, found, quiet = 48, [], rate
    for i in range(0, len(a) - step, step):
        if max(map(abs, a[i:i + step])) > 1500:
            if quiet > 200:
                found.append(i / rate)
            quiet = 0
        else:
            quiet += 1
    return found


def loudness(path):
    r = text("ffmpeg", "-hide_banner", "-nostats", "-i", path, "-vn", "-af", "ebur128=peak=true", "-f", "null", "-")
    r = r[r.rindex("Summary:"):]
    return float(re.search(r"I:\s+(\S+) LUFS", r).group(1)), float(re.search(r"Peak:\s+(\S+) dBFS", r).group(1))


def check(name, bad):
    preset, file, more, floor = FORMATS[name]
    path = f"{W}/{file}"
    t0 = time.time()
    out(CLI, "export", PROJECT, "--preset", preset, "--out", path, *more)
    took = time.time() - t0
    info = json.loads(out("ffprobe", "-v", "error", "-count_packets", "-show_streams", "-show_format", "-of", "json", path).stdout)
    length = float(info["format"]["duration"])
    line = [f"{took:5.1f} s", f"{os.path.getsize(path) / 1e6:.0f} MB"]
    fail = lambda m: bad.append(f"{name}: {m}")
    if abs(length - 60) > 1 / 30:
        fail(f"length {length}")
    if name == "wav":
        if [s["codec_type"] for s in info["streams"]] != ["audio"]:
            fail("streams")
    else:
        v = next(s for s in info["streams"] if s["codec_type"] == "video")
        if len(info["streams"]) != 2:
            fail(f"{len(info['streams'])} streams")
        if v["nb_read_packets"] != "1800":
            fail(f"{v['nb_read_packets']} frames")
        tags = [v.get(k) for k in ("color_range", "color_space", "color_transfer", "color_primaries")]
        if tags != ["tv", "bt709", "bt709", "bt709"]:
            fail(f"colour tags {tags}")
        line.append(f"{v['codec_name']} {v['width']}x{v['height']}")
        if floor:
            all_ = {t: psnr(path, t) for t in TIMES}
            worst = min(all_, key=all_.get)
            line.append(f"PSNR ≥ {all_[worst]:.1f} dB (at {worst} s)")
            for t, p in all_.items():
                if p < (28 if t == GRAIN else floor):
                    fail(f"frame at {t} s: PSNR {p:.1f}")
                if t != 28.5 and p <= max(psnr(path, t, -1), psnr(path, t, 1)):  # a still picture there
                    fail(f"another frame at {t} s")
        f, b = flashes(path), beeps(path)
        if len(f) != 28:
            fail(f"{len(f)} flashes: {f}")
        off = [min((x - t for x in b), key=abs) for t in f]
        line.append(f"sound − picture {min(off) * 1000:+.0f}…{max(off) * 1000:+.0f} ms")
        if max(map(abs, off)) > 1 / 30:
            fail(f"sound off by {max(off, key=abs) * 1000:.0f} ms")
        if not any(abs(x - 49) < 1 / 30 for x in b):
            fail("the J cut is not heard")
    lufs, peak = loudness(path)
    line.append(f"{lufs:.1f} LUFS, peak {peak:.1f} dBTP")
    mix = f"{W}/mix.wav"
    if name != "wav" and os.path.exists(mix):
        l0, p0 = loudness(mix)
        if abs(lufs - l0) > 0.5:
            fail(f"loudness {lufs} instead of {l0}")
        if abs(peak - p0) > 0.5:
            fail(f"peak {peak} instead of {p0}")
    print(f"{name:8} " + ", ".join(line), flush=True)


def broken_off(bad):
    path = f"{W}/kept.mp4"
    with open(path, "wb") as f:
        f.write(b"an older file")
    p = subprocess.Popen([CLI, "export", PROJECT, "--out", path], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(5)
    running = p.poll() is None
    p.send_signal(signal.SIGKILL)
    p.wait()
    if not running or open(path, "rb").read() != b"an older file":
        bad.append("an export that was broken off changed the existing file")
    print("kept     an export that is broken off leaves the old file alone", flush=True)


def main():
    names = sys.argv[1:] or ["wav", *[n for n in FORMATS if n != "wav"], "kept"]
    if not os.path.exists(PROJECT):
        out(CLI, "gen-showcase", W)
    if any(n in FORMATS and FORMATS[n][3] for n in names) and not all(os.path.exists(f"{W}/ref/{t}.png") for t in TIMES):
        reference()
    bad = []
    for n in names:
        broken_off(bad) if n == "kept" else check(n, bad)
    for b in bad:
        print("FAIL", b)
    sys.exit(bool(bad))


main()
