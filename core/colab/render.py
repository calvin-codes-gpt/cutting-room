#!/usr/bin/env python3
"""Render a Cutting Room Colab pack.

    python render.py [--encoder auto|gpu|cpu] [--work DIR] [--ffmpeg PATH]

Reads job.json and filter.txt next to this file, checks every media file is complete,
finds a suitable FFmpeg (on Linux it downloads a static build with NVIDIA support),
and writes the video into output/. On Colab the notebook in this folder runs it for you.
Standard library only.
"""
import argparse
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import time
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
CACHE = os.path.join(os.path.expanduser("~"), ".cache", "cutting-room-ffmpeg")
BUILDS = [
    # BtbN builds load the NVIDIA driver at run time, so h264_nvenc works on Colab GPUs.
    "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz",
    "https://johnvansickle.com/ffmpeg/releases/ffmpeg-release-amd64-static.tar.xz",
]


def say(msg=""):
    print(msg, flush=True)


def hms(s):
    s = max(0, int(round(s)))
    return f"{s // 3600}:{s % 3600 // 60:02d}:{s % 60:02d}" if s >= 3600 else f"{s // 60}:{s % 60:02d}"


def size(n):
    for unit in ("B", "KB", "MB", "GB"):
        if n < 1024 or unit == "GB":
            return f"{n:.0f} {unit}" if unit in ("B", "KB") else f"{n:.1f} {unit}"
        n /= 1024


# ---------- FFmpeg ----------

def ff_major(ff):
    try:
        out = subprocess.run([ff, "-hide_banner", "-version"], capture_output=True, text=True, timeout=60).stdout
    except Exception:
        return -1
    m = re.search(r"ffmpeg version n?(\d+)\.", out)
    if m:
        return int(m.group(1))
    return 99 if re.search(r"ffmpeg version N-", out) else (0 if out else -1)  # N-... = a recent git build


def has_amix_normalize(ff):
    try:
        out = subprocess.run([ff, "-hide_banner", "-h", "filter=amix"], capture_output=True, text=True, timeout=60).stdout
    except Exception:
        return False
    return "normalize" in out


def cached_ffmpeg():
    for root, _dirs, files in os.walk(CACHE):
        if "ffmpeg" in files:
            exe = os.path.join(root, "ffmpeg")
            if os.access(exe, os.X_OK) and ff_major(exe) >= 5:
                return exe
    return None


def download_ffmpeg():
    os.makedirs(CACHE, exist_ok=True)
    for url in BUILDS:
        tgt = os.path.join(CACHE, "ffmpeg.tar.xz")
        try:
            say(f"Downloading FFmpeg from {url.split('/')[2]} ...")
            urllib.request.urlretrieve(url, tgt)
            with tarfile.open(tgt) as t:
                if hasattr(tarfile, "data_filter"):
                    t.extractall(CACHE, filter="data")
                else:
                    base = os.path.realpath(CACHE)
                    for m in t.getmembers():
                        if m.issym() or m.islnk():
                            raise ValueError(f"Refusing link member in archive: {m.name}")
                        dest = os.path.realpath(os.path.join(base, m.name))
                        if os.path.commonpath([base, dest]) != base:
                            raise ValueError(f"Refusing unsafe path in archive: {m.name}")
                    t.extractall(CACHE)
            os.remove(tgt)
            for root, _dirs, files in os.walk(CACHE):
                if "ffmpeg" in files:
                    exe = os.path.join(root, "ffmpeg")
                    os.chmod(exe, 0o755)
                    if ff_major(exe) >= 5:
                        return exe
        except Exception as e:  # try the next mirror
            say(f"  That download failed: {e}")
    return None


def pick_ffmpeg(args):
    if args.ffmpeg:
        return args.ffmpeg
    if platform.system() == "Linux" and not args.system_ffmpeg:
        exe = cached_ffmpeg() or download_ffmpeg()
        if exe:
            return exe
    exe = shutil.which("ffmpeg")
    if not exe:
        sys.exit("FFmpeg was not found. Install FFmpeg 5 or newer, or pass --ffmpeg /path/to/ffmpeg.")
    if ff_major(exe) < 5 or not has_amix_normalize(exe):
        say("Warning: this FFmpeg is older than 5.0, so the music mix may fail. Use --ffmpeg to pick a newer one.")
    return exe


VIDEO_EXT = (".mp4", ".mov", ".m4v", ".mkv", ".webm", ".avi", ".mts", ".m2ts", ".mxf")
# Data-centre GPUs with NVDEC (decode) but no NVENC (encode): fine for decoding, no help encoding.
NO_ENCODER = ("A100", "H100", "H200", "A30", "A800", "H800", "B100", "B200")


def gpu_name():
    try:
        r = subprocess.run(["nvidia-smi", "--query-gpu=name", "--format=csv,noheader"], capture_output=True, text=True, timeout=30)
        return r.stdout.strip().splitlines()[0] if r.returncode == 0 and r.stdout.strip() else None
    except Exception:
        return None


def cuda_decode_works(ff):
    try:
        out = subprocess.run([ff, "-hide_banner", "-hwaccels"], capture_output=True, text=True, timeout=30).stdout
    except Exception:
        return False
    return "cuda" in out.split()


def with_gpu_decode(input_args):
    """Decode video inputs on the GPU (NVDEC); frames come back to the CPU for the filter graph."""
    out = []
    for i, a in enumerate(input_args):
        if a == "-i" and i + 1 < len(input_args) and input_args[i + 1].lower().endswith(VIDEO_EXT):
            out += ["-hwaccel", "cuda"]
        out.append(a)
    return out


def nvenc_works(ff):
    try:
        r = subprocess.run([ff, "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "color=c=black:s=320x240:d=0.5",
                            "-c:v", "h264_nvenc", "-f", "null", "-"], capture_output=True, text=True, timeout=120)
        return r.returncode == 0
    except Exception:
        return False


# ---------- the pack ----------

def load_job():
    try:
        with open(os.path.join(HERE, "job.json"), encoding="utf-8") as f:
            job = json.load(f)
    except FileNotFoundError:
        sys.exit("No job.json next to render.py. Is this a Cutting Room Colab pack?")
    if not job.get("cuttingRoomColab"):
        sys.exit("job.json is not from Cutting Room.")
    return job


def check_media(job):
    bad = []
    for m in job["media"]:
        p = os.path.join(HERE, *m["file"].split("/"))
        have = os.path.getsize(p) if os.path.exists(p) else -1
        if have != m["bytes"]:
            bad.append((m["file"], have, m["bytes"]))
    if bad:
        say("Some media files are missing or incomplete:")
        for f, have, want in bad:
            say(f"  {f}: " + ("missing" if have < 0 else f"{size(have)} of {size(want)}"))
        sys.exit("If this folder is in Google Drive it may still be uploading. Wait until Drive says it is done, then run again.")


def copy_to(work, job):
    """Copy the pack to a local disk: reading big files straight from a Drive mount is slow."""
    os.makedirs(os.path.join(work, "media"), exist_ok=True)
    total = sum(m["bytes"] for m in job["media"])
    say(f"Copying {len(job['media'])} files ({size(total)}) to local disk ...")
    t0, done = time.time(), 0
    for name in ("job.json", job["filterScript"]):
        shutil.copyfile(os.path.join(HERE, name), os.path.join(work, name))
    for m in job["media"]:
        src = os.path.join(HERE, *m["file"].split("/"))
        dst = os.path.join(work, *m["file"].split("/"))
        if not (os.path.exists(dst) and os.path.getsize(dst) == m["bytes"]):
            shutil.copyfile(src, dst)
        done += m["bytes"]
        say(f"  {m['file']}  ({100 * done / max(1, total):.0f}%)")
    say(f"Copied in {hms(time.time() - t0)}.")
    return work


def free_name(path):
    if not os.path.exists(path):
        return path
    stem, ext = os.path.splitext(path)
    i = 2
    while os.path.exists(f"{stem} ({i}){ext}"):
        i += 1
    return f"{stem} ({i}){ext}"


def encoder_args(gpu, job):
    crf, preset = str(job["video"]["crf"]), job["video"]["preset"]
    if gpu:
        return ["-c:v", "h264_nvenc", "-preset", "p5", "-tune", "hq", "-rc", "vbr", "-cq", crf, "-b:v", "0",
                "-spatial-aq", "1", "-pix_fmt", "yuv420p"]
    return ["-c:v", "libx264", "-preset", preset, "-crf", crf, "-pix_fmt", "yuv420p"]


def render(ff, major, job, root, out, gpu, log_path, gpu_decode=False):
    flag = "-/filter_complex" if major >= 7 else "-filter_complex_script"
    inputs = with_gpu_decode(job["inputArgs"]) if gpu_decode else job["inputArgs"]
    threads = str(os.cpu_count() or 2)
    cmd = [ff, "-hide_banner", "-y", "-filter_complex_threads", threads, *inputs, flag, job["filterScript"],
           "-map", "[vout]", "-map", "[aout]", *encoder_args(gpu, job), "-r", str(job["fps"]),
           "-c:a", "aac", "-b:a", job["audio"]["bitrate"], "-ar", "48000", "-movflags", "+faststart",
           "-progress", "pipe:1", "-nostats", out]
    total = float(job["duration"]) or 1.0
    say(f"Rendering: encode on {'the GPU (h264_nvenc)' if gpu else 'the CPU (libx264)'}, decode on {'the GPU' if gpu_decode else 'the CPU'}, {threads} CPU threads for the edit ...")
    t0 = time.time()
    last_print, last_pct, speed = 0.0, -1, ""
    with open(log_path, "w", encoding="utf-8", errors="replace") as log:
        log.write(" ".join(cmd) + "\n\n")
        log.flush()
        p = subprocess.Popen(cmd, cwd=root, stdout=subprocess.PIPE, stderr=log, text=True, bufsize=1)
        for line in p.stdout:
            k, _, v = line.strip().partition("=")
            if k == "speed":
                speed = v
            if k in ("out_time_us", "out_time_ms"):
                try:
                    t = int(v) / 1e6
                except ValueError:
                    continue
                pct = min(100, int(100 * t / total))
                now = time.time()
                if pct != last_pct and (now - last_print > 5 or pct - last_pct >= 5):
                    el = now - t0
                    eta = f", about {hms(el / max(t, 0.01) * (total - t))} left" if t > 1 else ""
                    say(f"  {pct:3d}%  {hms(t)} of {hms(total)}  speed {speed or '?'}{eta}")
                    last_print, last_pct = now, pct
        code = p.wait()
    return code, time.time() - t0


def tail(path, n=15):
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            lines = [l.rstrip() for l in f if l.strip()]
        return "\n".join(lines[-n:])
    except OSError:
        return ""


def main():
    ap = argparse.ArgumentParser(description="Render a Cutting Room Colab pack.")
    ap.add_argument("--encoder", choices=["auto", "gpu", "cpu"], default="auto", help="auto uses an NVIDIA GPU when there is one")
    ap.add_argument("--work", help="copy the pack to this local folder and render there (faster than a Drive mount)")
    ap.add_argument("--ffmpeg", help="path to the ffmpeg to use")
    ap.add_argument("--system-ffmpeg", action="store_true", help="on Linux, use the installed ffmpeg instead of downloading one")
    args = ap.parse_args()

    job = load_job()
    say(f"{job['name']}: {hms(job['duration'])} at {job['width']}x{job['height']}, {job['fps']} fps")
    check_media(job)
    root = copy_to(os.path.abspath(args.work), job) if args.work else HERE

    ff = pick_ffmpeg(args)
    major = ff_major(ff)
    say(f"FFmpeg: {ff}")
    name = gpu_name()
    say(f"Machine: {os.cpu_count() or '?'} CPU cores, GPU: {name or 'none'}")
    gpu = decode = False
    if args.encoder != "cpu":
        gpu = nvenc_works(ff)
        decode = bool(name) and cuda_decode_works(ff)
        if not gpu:
            if name and any(n in name.upper() for n in NO_ENCODER):
                say(f"The {name} has no video encoder chip, so the CPU encodes. For video, an L4 (or T4) is the better pick: it has one.")
            else:
                say("No NVIDIA GPU encoder available, so the CPU will do it (slower)."
                    + (" On Colab: Runtime > Change runtime type > L4 or T4 GPU." if args.encoder == "gpu" or os.path.isdir("/content") else ""))

    out_dir = os.path.join(root, "output")
    os.makedirs(out_dir, exist_ok=True)
    out = free_name(os.path.join(root, *job["output"].split("/")))
    log_path = os.path.join(out_dir, "render.log")
    # Try the fastest setup first, then step down if FFmpeg refuses it.
    tries = [(gpu, decode), (gpu, False), (False, False)]
    tries = [t for i, t in enumerate(tries) if t not in tries[:i]]
    for n, (g, d) in enumerate(tries):
        code, secs = render(ff, major, job, root, out, g, log_path, d)
        gpu = g
        if code == 0:
            break
        if n + 1 < len(tries):
            say("That setup failed (see render.log); trying a simpler one.")
    if code != 0:
        if os.path.exists(out):
            os.remove(out)
        say(tail(log_path))
        sys.exit(f"The render failed (FFmpeg exit code {code}). The full log is in {log_path}")

    final = out
    if root != HERE:
        os.makedirs(os.path.join(HERE, "output"), exist_ok=True)
        final = free_name(os.path.join(HERE, "output", os.path.basename(out)))
        say(f"Copying the video back to {os.path.dirname(final)} ...")
        shutil.copyfile(out, final)
        shutil.copyfile(log_path, os.path.join(HERE, "output", "render.log"))
    with open(os.path.join(HERE, "output", "last-render.json"), "w", encoding="utf-8") as f:
        json.dump({"file": os.path.basename(final), "seconds": round(secs, 1), "encoder": "h264_nvenc" if gpu else "libx264",
                   "editHash": job.get("editHash"), "finished": time.strftime("%Y-%m-%dT%H:%M:%S")}, f, indent=1)
    say(f"Done in {hms(secs)}: {final} ({size(os.path.getsize(final))})")


if __name__ == "__main__":
    main()
