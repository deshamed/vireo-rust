#!/usr/bin/env python3
"""Quiet ambient music bed for the Vireo film. Soft pads, sub, mellow arp, sparse bells."""
import os
import re
import subprocess
import wave

import numpy as np

SR = 48000
DUR = 40.0
N = int(SR * DUR)
OUT = os.path.dirname(os.path.abspath(__file__))
TARGET_I = -19.0
rng = np.random.default_rng(712)


def hz(m):
    return 440.0 * 2.0 ** ((m - 69.0) / 12.0)


def rms(x):
    return float(np.sqrt(np.mean(x * x) + 1e-15))


def stereo(sig, pan=0.0):
    gl = 1.0 - max(0.0, pan)
    gr = 1.0 + min(0.0, pan)
    return np.stack([sig * gl, sig * gr], axis=1)


def add(buf, sig, start, gain=1.0, pan=0.0):
    if sig.ndim == 1:
        sig = stereo(sig, pan)
    i0 = int(round(start * SR))
    if i0 < 0:
        sig = sig[-i0:]
        i0 = 0
    i1 = min(N, i0 + len(sig))
    if i1 > i0:
        buf[i0:i1] += sig[: i1 - i0] * gain


def band(x, lo=None, hi=None, slope=4):
    n = len(x)
    X = np.fft.rfft(x)
    f = np.fft.rfftfreq(n, 1.0 / SR)
    H = np.ones_like(f)
    if lo:
        H *= 1.0 / (1.0 + (lo / np.maximum(f, 1e-6)) ** slope)
    if hi:
        H *= 1.0 / (1.0 + (f / hi) ** slope)
    return np.fft.irfft(X * H, n)


def shift(x, seconds):
    k = int(round(seconds * SR))
    y = np.zeros_like(x)
    if k < len(x):
        y[k:] = x[: len(x) - k]
    return y


def convolve(x, h):
    L = 1 << (len(x) + len(h) - 2).bit_length()
    return np.fft.irfft(np.fft.rfft(x, L) * np.fft.rfft(h, L), L)[: len(x)]


CHORDS = {
    "Dm": [50, 57, 60, 64, 69],
    "Bb": [46, 53, 57, 60, 62],
    "F": [53, 57, 60, 64, 67],
    "C": [48, 55, 60, 62, 64],
}
ROOTS = {"Dm": 38, "Bb": 34, "F": 41, "C": 36}
ARPS = {
    "Dm": [62, 65, 69, 72, 76, 72, 69, 65],
    "Bb": [58, 62, 65, 69, 72, 69, 65, 62],
    "F": [65, 69, 72, 76, 79, 76, 72, 69],
    "C": [60, 64, 67, 74, 76, 74, 67, 64],
}
LEADS = {
    "Dm": [(0.0, 74, 0.5), (0.75, 77, 0.25), (1.0, 76, 0.45), (1.5, 74, 0.4)],
    "Bb": [(0.0, 74, 0.5), (0.75, 77, 0.25), (1.0, 81, 0.45), (1.5, 79, 0.4)],
    "F": [(0.0, 72, 0.5), (0.75, 76, 0.25), (1.0, 79, 0.45), (1.5, 76, 0.4)],
    "C": [(0.0, 71, 0.5), (0.75, 74, 0.25), (1.0, 79, 0.45), (1.5, 76, 0.4)],
}
BARS = ["Dm", "Bb", "F", "C"] * 4 + ["Bb", "F", "C", "Dm"]


def chord_at(t):
    return BARS[int(t // 2.0) % len(BARS)]


def synth_pad(notes, dur, attack, release, gain, bright=1.0):
    n = int(dur * SR)
    t = np.arange(n, dtype=np.float64) / SR
    env = np.clip(t / attack, 0, 1) ** 1.5 * np.clip((dur - t) / release, 0, 1) ** 1.5
    L = np.zeros(n)
    R = np.zeros(n)
    for m in notes:
        f0 = hz(m)
        for cents, p in ((-9, -0.85), (0, 0.0), (9, 0.85)):
            f = f0 * 2.0 ** (cents / 1200.0)
            tone = np.zeros(n)
            for h in range(1, 9):
                amp = bright / (h ** 1.55)
                tone += amp * np.sin(
                    2 * np.pi * f * h * t + h * 0.7 + 0.7 * np.sin(2 * np.pi * 0.11 * t + h)
                )
            L += tone * (1.0 - max(0.0, p))
            R += tone * (1.0 + min(0.0, p))
    scale = gain * 0.5 / (len(notes) * 3.0)
    return np.stack([L, R], axis=1) * env[:, None] * scale


def synth_bass(m, dur, vel=1.0):
    n = int(dur * SR)
    t = np.arange(n) / SR
    f = hz(m)
    sig = (
        np.sin(2 * np.pi * f * t)
        + 0.24 * np.sin(4 * np.pi * f * t)
        + 0.08 * np.sin(6 * np.pi * f * t)
    )
    env = np.clip(t / 0.02, 0, 1) * np.clip((dur - t) / 0.08, 0, 1) ** 0.8
    return sig * env * (0.7 + 0.3 * np.exp(-t / 0.15)) * vel * 0.42


def synth_pluck(m, dur=0.7, bright=0.8, vel=1.0):
    n = int(dur * SR)
    t = np.arange(n) / SR
    f = hz(m)
    sig = np.zeros(n)
    for h in range(1, 9):
        amp = bright / (h ** 1.15)
        tau = 0.24 / (1.0 + 0.5 * (h - 1)) + 0.03
        sig += amp * np.exp(-t / tau) * np.sin(
            2 * np.pi * f * h * t * (1.0 + 0.0006 * h * h) + h * 0.3
        )
    attack = np.clip(t / 0.012, 0, 1)
    fade = np.clip((dur - t) / 0.06, 0, 1)
    return sig * attack * fade * 0.36 * vel


def synth_bell(m, dur=2.2, bright=0.75, vel=1.0):
    n = int(dur * SR)
    t = np.arange(n) / SR
    f = hz(m)
    sig = np.zeros(n)
    partials = [(1.0, 1.0, 0.9), (2.0, 0.46, 0.6), (3.01, 0.26, 0.4), (4.17, 0.14, 0.28), (5.43, 0.07, 0.2)]
    for ratio, amp, tau in partials:
        sig += amp * np.exp(-t / tau) * np.sin(2 * np.pi * f * ratio * t + ratio)
    return sig * np.clip(t / 0.006, 0, 1) * np.clip((dur - t) / 0.2, 0, 1) * 0.32 * bright * vel


def synth_lead(m, dur, vel=1.0):
    total = dur + 0.32
    n = int(total * SR)
    t = np.arange(n) / SR
    f = hz(m)
    vib = 1.0 + 0.0024 * np.sin(2 * np.pi * 4.8 * t) * np.clip(t / 0.3, 0, 1)
    phase = 2 * np.pi * np.cumsum(f * vib) / SR
    sig = np.sin(phase) + 0.20 * np.sin(2 * phase) + 0.08 * np.sin(3 * phase)
    env = (
        np.clip(t / 0.06, 0, 1)
        * np.clip((total - t) / 0.26, 0, 1)
        * (0.75 + 0.25 * np.exp(-t / 0.7))
    )
    return sig * env * 0.34 * vel


print("building ambient bed ...")
pad_bus = np.zeros((N, 2))
bass_bus = np.zeros((N, 2))
arp_bus = np.zeros((N, 2))
lead_bus = np.zeros((N, 2))
bell_bus = np.zeros((N, 2))
kick_bus = np.zeros((N, 2))
hat_bus = np.zeros((N, 2))
air_bus = np.zeros((N, 2))
shimmer_bus = np.zeros((N, 2))

# Pads ------------------------------------------------------------------------
for b, ch in enumerate(BARS):
    start = b * 2.0
    if b == 0:
        start, dur, atk, rel, g, br = 0.0, 3.3, 1.9, 1.3, 1.0, 0.95
    elif b == 1:
        start, dur, atk, rel, g, br = -0.1, 3.0, 1.1, 1.0, 0.86, 0.95
    else:
        start, dur, atk, rel, g, br = start - 0.28, 2.75, 0.65, 0.95, 0.62, 0.95
    if b in (16, 17):
        g, atk, br = 0.92, 0.8, 1.04
    if b == 18:
        g = 0.72
    if b == 19:
        dur, rel, g = 2.7, 1.6, 0.74
    add(pad_bus, synth_pad(CHORDS[ch], dur, atk, rel, g, br), start)

# Soft sub bass ---------------------------------------------------------------
for b, ch in enumerate(BARS):
    root = ROOTS[ch]
    base = b * 2.0
    if b < 2:
        for k in (0, 2, 4, 6):
            add(bass_bus, synth_bass(root, 0.42, 0.7), base + k * 0.25, 0.26)
    elif b == 16:
        continue
    elif b == 17:
        for k, ts in enumerate((0.75, 1.0, 1.25, 1.5, 1.75)):
            add(bass_bus, synth_bass(root, 0.3, 0.75), base + ts, 0.32 + 0.035 * k)
    elif b == 19:
        add(bass_bus, synth_bass(root, 1.2, 0.85), 38.0, 0.52)
        add(bass_bus, synth_bass(root, 0.9, 0.7), 38.6, 0.34)
    else:
        gain = 0.62 if 4.0 <= base < 8.0 else 0.72
        if b == 7:
            gain = 0.6
        if b == 18:
            gain = 0.6
        for k in range(8):
            m = root + (7 if k == 7 else 0)
            vel = [1.0, 0.7, 0.85, 0.7, 0.95, 0.7, 0.85, 0.78][k]
            add(bass_bus, synth_bass(m, 0.3, vel), base + k * 0.25, gain)

# Mellow arp ------------------------------------------------------------------
def arp_vel(k):
    return [1.0, 0.55, 0.78, 0.6, 0.92, 0.56, 0.76, 0.64][k % 8]


def arp_gain(t):
    if t < 8.0:
        return 0.62
    if t < 14.0:
        return 0.78
    if t < 16.0:
        return 0.68
    if t < 22.0:
        return 0.86
    if t < 26.0:
        return 0.95
    if t < 32.0:
        return 0.9
    if t < 35.0:
        return 0.5
    if t < 38.0:
        return 0.72
    return 0.45


t = 4.0
while t < 39.26:
    ch = chord_at(t)
    base = int(t // 2.0) * 2.0
    if 32.0 <= t < 35.0:
        k = int(round((t - base) / 0.25))
        if k % 2 != 0:
            t += 0.25
            continue
    idx = int(round((t - base) / 0.25)) % 8
    note = ARPS[ch][idx]
    g = arp_gain(t)
    pan = -0.32 if idx % 2 == 0 else 0.32
    add(arp_bus, synth_pluck(note, 0.72, 0.92, arp_vel(idx)), t, g, pan=pan)
    if 16.0 <= t < 32.0 or 35.0 <= t < 38.0:
        add(arp_bus, synth_pluck(note + 12, 0.5, 0.8, arp_vel(idx) * 0.7), t, g * 0.3, pan=-pan)
    if 22.0 <= t < 26.0:
        add(arp_bus, synth_pluck(note + 12, 0.36, 0.7, 0.6), t + 0.125, g * 0.28, pan=pan * 0.6)
    t += 0.25

# Lead motif, soft and sparse -------------------------------------------------
for b in (8, 9, 10, 13, 14, 15):
    ch = BARS[b]
    base = b * 2.0
    for ts, m, ln in LEADS[ch]:
        add(lead_bus, synth_lead(m, ln, 0.9), base + ts, 0.8, pan=-0.06)
for ts, m, ln, vel in (
    (35.45, 77, 0.55, 0.62),
    (36.0, 76, 0.45, 0.6),
    (36.25, 72, 0.45, 0.6),
    (36.75, 74, 0.45, 0.6),
    (37.0, 79, 0.55, 0.62),
    (37.5, 76, 0.45, 0.58),
    (38.0, 74, 1.1, 0.55),
    (38.65, 69, 0.95, 0.36),
):
    add(lead_bus, synth_lead(m, ln, vel), ts, 0.8, pan=0.05)

# Bells -----------------------------------------------------------------------
for ts, m, vel in (
    (0.45, 74, 1.0),
    (1.0, 69, 0.8),
    (1.5, 77, 0.9),
    (2.15, 74, 0.85),
    (2.65, 81, 0.78),
    (3.15, 77, 0.85),
    (3.65, 76, 0.7),
    (32.15, 74, 1.0),
    (32.7, 69, 0.8),
    (33.2, 77, 0.82),
    (33.75, 74, 0.78),
    (34.25, 77, 0.75),
    (34.6, 81, 0.7),
    (38.95, 74, 0.55),
    (39.3, 81, 0.36),
):
    add(bell_bus, synth_bell(m, 2.2, 0.75, vel), ts, 0.95, pan=(-0.26 if int(ts * 10) % 2 == 0 else 0.26))

# High shimmer layer ----------------------------------------------------------
SHIMMER = {
    "Dm": [81, 84, 88],
    "Bb": [77, 81, 84],
    "F": [84, 88, 91],
    "C": [79, 84, 88],
}
for b in range(2, 16):
    add(shimmer_bus, synth_pad(SHIMMER[BARS[b]], 2.6, 0.9, 1.0, 0.42, 0.75), b * 2.0 - 0.2)
for b in (17, 18, 19):
    add(
        shimmer_bus,
        synth_pad(SHIMMER[BARS[b]], 2.8 if b < 19 else 2.6, 0.9, 1.5 if b == 19 else 1.0, 0.42, 0.75),
        b * 2.0 - 0.2,
    )

# Soft heartbeat kick and whisper hat ----------------------------------------
def make_soft_kick():
    dur = 0.5
    n = int(dur * SR)
    tt = np.arange(n) / SR
    f = 44.0 + 62.0 * np.exp(-tt / 0.045)
    phase = 2 * np.pi * np.cumsum(f) / SR
    sig = np.tanh(1.2 * np.sin(phase) * np.exp(-tt / 0.19)) * 0.85
    sig *= np.clip(tt / 0.006, 0, 1) * np.clip((dur - tt) / 0.06, 0, 1)
    return sig


KICK = make_soft_kick()
HAT_SRC = band(rng.standard_normal(int(SR * 10)), 7500, 13500, 4)


def hat_hit(tau, length, seed, gain=1.0):
    r = np.random.default_rng(seed)
    n = int(length * SR)
    tt = np.arange(n) / SR
    off = int(r.integers(0, len(HAT_SRC) - n - 1))
    sig = HAT_SRC[off : off + n] * np.exp(-tt / tau)
    sig *= np.clip((length - tt) / 0.015, 0, 1)
    return sig * gain


kick_times = []
for ts in np.arange(4.0, 8.0, 0.5):
    kick_times.append((float(ts), 0.42))
for ts in np.arange(8.0, 14.0, 0.5):
    kick_times.append((float(ts), 0.62))
for ts in np.arange(14.0, 16.0, 0.5):
    kick_times.append((float(ts), 0.52))
for ts in np.arange(16.0, 32.0, 0.5):
    g = 0.82
    if 22.0 <= ts < 26.0:
        g = 0.95
    kick_times.append((float(ts), g))
for ts in np.arange(35.0, 38.0, 0.5):
    kick_times.append((float(ts), 0.62))
duck = np.zeros(N)
for ts, g in kick_times:
    add(kick_bus, KICK, ts, g)
    n = int(0.45 * SR)
    i0 = int(ts * SR)
    i1 = min(N, i0 + n)
    if i1 > i0:
        e = 0.9 * np.exp(-np.arange(i1 - i0) / (0.15 * SR))
        duck[i0:i1] = np.maximum(duck[i0:i1], e)
pad_bus *= (1.0 - 0.11 * duck)[:, None]

hat_idx = 0
for ts in np.arange(8.0, 38.0, 0.125):
    if 32.0 <= ts < 35.0:
        continue
    k = int(round(ts / 0.125))
    if 8.0 <= ts < 32.0:
        if k % 4 == 2:
            g = 0.55
        elif k % 4 == 0:
            g = 0.24
        else:
            g = 0.16
    else:
        g = 0.28 if k % 4 == 2 else 0.14
    pan = 0.22 if k % 2 == 0 else -0.22
    add(hat_bus, stereo(hat_hit(0.03, 0.1, 2000 + hat_idx, g), pan), ts)
    hat_idx += 1

# Soft air swells before key cuts --------------------------------------------
def air_swell(dur, seed):
    r = np.random.default_rng(seed)
    n = int(dur * SR)
    tt = np.arange(n) / SR
    u = tt / dur
    nz = band(np.concatenate([np.zeros(64), r.standard_normal(n)]), 500, 3800, 2)[64:]
    sig = nz / (np.max(np.abs(nz)) + 1e-9) * (u ** 2.2)
    sig *= np.clip((dur - tt) / 0.04, 0, 1)
    pan = -0.5 + u
    gl = 1.0 - np.maximum(0.0, pan)
    gr = 1.0 + np.minimum(0.0, pan)
    return np.stack([sig * gl, sig * gr], axis=1)


for i, (te, dur) in enumerate(((4.0, 1.6), (10.0, 1.2), (16.0, 1.4), (20.0, 1.4), (26.0, 1.6), (32.0, 2.0), (35.0, 1.4))):
    add(air_bus, air_swell(dur, 500 + i), te - dur)

# Balance buses ---------------------------------------------------------------
TARGETS = {
    "pad": (pad_bus, 0.056),
    "shim": (shimmer_bus, 0.011),
    "bass": (bass_bus, 0.038),
    "arp": (arp_bus, 0.045),
    "lead": (lead_bus, 0.034),
    "bell": (bell_bus, 0.026),
    "kick": (kick_bus, 0.016),
    "hat": (hat_bus, 0.009),
    "air": (air_bus, 0.006),
}
for name, (bus, target) in TARGETS.items():
    r = rms(bus)
    bus *= target / max(r, 1e-9)
    print(f"  {name:4s} raw {r:.4f} -> {target:.4f}  peak {np.max(np.abs(bus)):.3f}")

# Reverb and delay ------------------------------------------------------------
ir_n = int(2.4 * SR)
ir_t = np.arange(ir_n) / SR
pre = int(0.02 * SR)
irs = []
for ch in range(2):
    nz = np.random.default_rng(920 + ch).standard_normal(ir_n)
    nz = band(nz, 200, 4200, 3) * np.exp(-ir_t * 2.9)
    nz[:pre] = 0
    nz /= np.sqrt(np.sum(nz * nz) + 1e-12)
    irs.append(nz)
send = 0.68 * pad_bus + 0.5 * shimmer_bus + 0.58 * arp_bus + 0.6 * lead_bus + 0.62 * bell_bus + 0.3 * air_bus
wet = np.stack([convolve(send[:, 0], irs[0]), convolve(send[:, 1], irs[1])], axis=1) * 0.36
send_delay = 0.5 * arp_bus + 0.5 * lead_bus
mix = pad_bus + shimmer_bus + bass_bus + arp_bus + lead_bus + bell_bus + kick_bus + hat_bus + air_bus + wet
mix += shift(send_delay[:, ::-1], 0.375) * 0.24
mix += shift(send_delay[:, ::-1], 0.75) * 0.10

# Envelope: quiet fade in, gentle ending fade ---------------------------------
tt = np.arange(N) / SR
fade = np.clip(tt / 1.1, 0, 1) ** 1.5
fade *= np.clip((40.0 - tt) / 1.7, 0, 1) ** 1.6
mix *= fade[:, None]
peak0 = float(np.max(np.abs(mix)))
print(f"bed raw peak {peak0:.3f}, rms {rms(mix):.4f}")
mix = mix / peak0 * 0.86


def write_wav(path, data):
    pcm = (np.clip(data, -1.0, 1.0) * 32767.0).astype("<i2")
    with wave.open(path, "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes(pcm.tobytes())


wav_raw = os.path.join(OUT, "bed-raw.wav")
write_wav(wav_raw, mix)


def measure_loudness(path):
    cmd = ["ffmpeg", "-hide_banner", "-nostats", "-i", path, "-af", "ebur128=peak=true", "-f", "null", "-"]
    res = subprocess.run(cmd, capture_output=True, text=True)
    text = res.stderr
    i_vals = re.findall(r"I:\s+(-?\d+(?:\.\d+)?)\s+LUFS", text)
    p_vals = re.findall(r"Peak:\s+(-?\d+(?:\.\d+)?)\s+dBFS", text)
    return float(i_vals[-1]), float(p_vals[-1]) if p_vals else None


i_raw, pk_raw = measure_loudness(wav_raw)
print(f"bed raw loudness {i_raw:.2f} LUFS, true peak {pk_raw:.2f} dBFS")
gain_db = TARGET_I - i_raw
print(f"applying gain {gain_db:+.2f} dB to hit {TARGET_I:.1f} LUFS")

mp3_path = os.path.join(OUT, "bed.mp3")
subprocess.run(
    [
        "ffmpeg", "-y", "-loglevel", "error", "-i", wav_raw,
        "-af", f"volume={gain_db:.2f}dB,treble=g=2.5:f=3200:t=s", "-ar", "48000",
        "-c:a", "libmp3lame", "-b:a", "192k", mp3_path,
    ],
    check=True,
)
i_fin, pk_fin = measure_loudness(mp3_path)
print(f"bed.mp3 loudness {i_fin:.2f} LUFS, true peak {pk_fin:.2f} dBFS")
os.remove(wav_raw)
print("wrote", mp3_path)
