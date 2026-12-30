#!/usr/bin/env python3
"""Whooshes for scene cuts and mouse-button clicks for the cursor moments. No music."""
import os
import subprocess
import wave

import numpy as np

SR = 48000
DUR = 40.0
N = int(SR * DUR)
OUT = os.path.dirname(os.path.abspath(__file__))


def rms(x):
    return float(np.sqrt(np.mean(x * x) + 1e-15))


def add(buf, sig, start, level=1.0):
    i0 = int(round(start * SR))
    if i0 < 0:
        sig = sig[-i0:]
        i0 = 0
    i1 = min(N, i0 + len(sig))
    if i1 > i0:
        buf[i0:i1] += sig[: i1 - i0] * level


def whoosh(dur=0.65, seed=1, bright=1.0, pan_from=-0.6, pan_to=0.6):
    """Air whoosh built from two moving band-limited noise layers."""
    r = np.random.default_rng(seed)
    n = int(dur * SR)
    t = np.arange(n, dtype=np.float64) / SR
    u = t / dur

    # Low-mid body air, cutoff rises then falls.
    nz = r.standard_normal(n)
    fc = 260.0 + 2400.0 * bright * np.exp(-(((u - 0.55) / 0.27) ** 2))
    a_lp = 1.0 - np.exp(-2 * np.pi * fc / SR)
    a_hp = 1.0 - np.exp(-2 * np.pi * 150.0 / SR)
    lp = 0.0
    hp = 0.0
    low = np.zeros(n)
    for i in range(n):
        lp += a_lp[i] * (nz[i] - lp)
        hp += a_hp * (lp - hp)
        low[i] = lp - hp
    low /= np.max(np.abs(low)) + 1e-9

    # Brighter air layer on top, slightly later peak.
    nz2 = r.standard_normal(n)
    fc2 = 900.0 + 5200.0 * bright * np.exp(-(((u - 0.58) / 0.22) ** 2))
    a_l2 = 1.0 - np.exp(-2 * np.pi * fc2 / SR)
    a_h2 = 1.0 - np.exp(-2 * np.pi * 1500.0 / SR)
    lp2 = 0.0
    hp2 = 0.0
    high = np.zeros(n)
    for i in range(n):
        lp2 += a_l2[i] * (nz2[i] - lp2)
        hp2 += a_h2 * (lp2 - hp2)
        high[i] = lp2 - hp2
    high /= np.max(np.abs(high)) + 1e-9

    env = np.sin(np.pi * np.clip(u, 0.0, 1.0)) ** 1.8
    sig = (low * 0.9 + high * 0.32) * env
    sig *= np.clip(t / 0.02, 0, 1) * np.clip((dur - t) / 0.03, 0, 1)
    sig /= np.max(np.abs(sig)) + 1e-9

    pan = pan_from + (pan_to - pan_from) * u
    gl = 1.0 - np.maximum(0.0, pan)
    gr = 1.0 + np.minimum(0.0, pan)
    return np.stack([sig * gl, sig * gr], axis=1) * 0.7071


def mouse_click(seed=1, bright=1.0):
    """Two-part mechanical mouse click: switch press, then release."""
    r = np.random.default_rng(seed)
    dur = 0.17
    n = int(dur * SR)
    t = np.arange(n, dtype=np.float64) / SR
    out = np.zeros(n)
    for off, amp, det in ((0.0, 1.0, 1.0), (0.064, 0.68, 1.16)):
        m = n - int(off * SR)
        tt = np.arange(m) / SR
        # Resonant plastic switch ticks.
        tick = (
            0.85 * np.sin(2 * np.pi * 2850.0 * bright * det * tt + 0.3) * np.exp(-tt / 0.0026)
            + 0.60 * np.sin(2 * np.pi * 4300.0 * bright * det * tt + 1.1) * np.exp(-tt / 0.0038)
            + 0.35 * np.sin(2 * np.pi * 6100.0 * bright * det * tt + 0.7) * np.exp(-tt / 0.0022)
        )
        # Hollow body thock.
        thock = 0.55 * np.sin(2 * np.pi * 430.0 * bright * det * tt + 0.2) * np.exp(-tt / 0.011)
        # Short broadband snap.
        nz = r.standard_normal(m + 2)
        snap = np.diff(nz, n=2)
        snap /= np.max(np.abs(snap)) + 1e-9
        snap *= np.exp(-tt / 0.0020) * 0.55
        burst = (tick + thock + snap) * np.clip(tt / 0.0004, 0, 1)
        i0 = int(off * SR)
        out[i0 : i0 + m] += burst * amp
    out *= np.clip((dur - t) / 0.012, 0, 1) * np.clip(t / 0.0003, 0, 1)
    return out / (np.max(np.abs(out)) + 1e-9)


sfx = np.zeros((N, 2))

# Whooshes on scene cuts. Peaks sit just after each cut.
for i, cut in enumerate((8.0, 10.0, 14.0, 20.0, 32.0)):
    dur = 0.62
    add(sfx, whoosh(dur, seed=310 + i, bright=0.92, pan_from=-0.6, pan_to=0.6), cut + 0.03 - 0.55 * dur, 0.62)
for i, cut in enumerate((4.0, 16.0, 26.0, 35.0)):
    dur = 0.74
    add(sfx, whoosh(dur, seed=330 + i, bright=1.04, pan_from=-0.68, pan_to=0.68), cut + 0.03 - 0.55 * dur, 0.82)
for i, cut in enumerate((22.0, 23.0, 24.0, 25.0)):
    dur = 0.44
    add(sfx, whoosh(dur, seed=350 + i, bright=1.14, pan_from=-0.45, pan_to=0.45), cut + 0.02 - 0.55 * dur, 0.56)

# Mouse cursor clicks: search bar, Open popup, and its close-up.
for ts, level, pan, seed, bright in (
    (5.68, 0.72, 0.18, 401, 1.04),
    (11.54, 0.76, -0.14, 402, 0.98),
    (14.42, 0.78, -0.04, 403, 1.01),
):
    sig = mouse_click(seed=seed, bright=bright)
    gl = 1.0 - max(0.0, pan)
    gr = 1.0 + min(0.0, pan)
    add(sfx, np.stack([sig * gl, sig * gr], axis=1), ts, level)

peak = float(np.max(np.abs(sfx)))
print(f"effects peak {peak:.3f}, rms {rms(sfx):.4f}")
sfx = sfx / peak * 0.78

# Report activity windows.
frame = int(0.02 * SR)
step = frame / SR
peak = np.max(np.abs(sfx), axis=1)
active = []
run = None
for i in range(0, N - frame + 1, frame):
    now = i / SR
    if float(peak[i : i + frame].max()) > 0.005:
        if run is None:
            run = [now, now + step]
        else:
            run[1] = now + step
    elif run is not None and now - run[1] > 0.08:
        active.append(tuple(run))
        run = None
if run is not None:
    active.append(tuple(run))
print(f"active windows ({len(active)}):", ", ".join(f"{a:.2f}-{b:.2f}" for a, b in active))

wav_path = os.path.join(OUT, "sfx-clicks.wav")
pcm = (np.clip(sfx, -1.0, 1.0) * 32767.0).astype("<i2")
with wave.open(wav_path, "wb") as w:
    w.setnchannels(2)
    w.setsampwidth(2)
    w.setframerate(SR)
    w.writeframes(pcm.tobytes())

mp3_path = os.path.join(OUT, "sfx-clicks.mp3")
subprocess.run(
    ["ffmpeg", "-y", "-loglevel", "error", "-i", wav_path, "-ar", "48000", "-c:a", "libmp3lame", "-b:a", "192k", mp3_path],
    check=True,
)
print("wrote", mp3_path)
