"""Made the sounds in this folder: `python make_sounds.py .` (needs numpy).
Three styles with twenty moments each, as 48 kHz mono WAV."""
import wave, pathlib, sys
import numpy as np

SR = 48000
OUT = pathlib.Path(sys.argv[1])
NOTE = {n: 440 * 2 ** (i / 12) for i, n in enumerate(
    "A4 As4 B4 C5 Cs5 D5 Ds5 E5 F5 Fs5 G5 Gs5 A5 As5 B5 C6 Cs6 D6 Ds6 E6 F6 Fs6 G6".split())}
NOTE |= {k[:-1] + str(int(k[-1]) - 1): v / 2 for k, v in list(NOTE.items())}
NOTE |= {k[:-1] + str(int(k[-1]) - 1): v / 2 for k, v in list(NOTE.items())}
rng = np.random.default_rng(7)


def env(n, attack, decay):
    t = np.arange(n) / SR
    return np.minimum(t / attack, 1) * np.exp(-t / decay)


def metal(f, d):
    """A struck steel bar: its overtones aren't whole multiples, and the high ones die first."""
    n = int(SR * (d * 5 + 0.02)); t = np.arange(n) / SR
    s = sum(a * np.sin(2 * np.pi * f * r * t) * env(n, .0015, d / q)
            for r, a, q in [(1, 1, 1), (2.756, .45, 2.2), (5.404, .22, 4.5), (8.93, .08, 8)] if f * r < 18000)
    hit = rng.standard_normal(n) * env(n, .0005, .004)
    return s + .18 * np.diff(hit, prepend=0)


def soft(f, d):
    """A felt mallet on wood: nearly a pure tone, with a gentle start."""
    n = int(SR * (d * 5 + 0.02)); t = np.arange(n) / SR
    return (np.sin(2 * np.pi * f * t) * env(n, .006, d) + .16 * np.sin(2 * np.pi * 2 * f * t) * env(n, .006, d / 2)
            + .10 * np.sin(2 * np.pi * 4 * f * t) * env(n, .003, d / 6))


def arcade(f, d):
    """A rounded square wave, short and bright, like an old console."""
    n = int(SR * (d * 5 + 0.02)); t = np.arange(n) / SR
    s = sum(np.sin(2 * np.pi * f * k * t) / k * np.exp(-k / 9) for k in range(1, 16, 2) if f * k < 16000)
    return s * env(n, .002, d * .8)


def shutter(style):
    """Two clicks: the shutter opens and closes."""
    out = np.zeros(int(SR * .2))
    for at, tone, g in [(0, 2600, 1), (.075, 1700, .8)]:
        n = int(SR * .05); t = np.arange(n) / SR
        noise = np.convolve(rng.standard_normal(n), np.ones(5 if style != "soft" else 14) / 4, "same")
        c = noise * env(n, .0006, .007)
        if style == "metal": c = c + .7 * np.sin(2 * np.pi * tone * 1.6 * t) * env(n, .0005, .010)
        if style == "soft": c = c * 1.3 + .8 * np.sin(2 * np.pi * tone * .4 * t) * env(n, .001, .010)
        if style == "arcade": c = .5 * c + .9 * np.sign(np.sin(2 * np.pi * tone * .5 * t)) * env(n, .0006, .012)
        i = int(at * SR); out[i:i + n] += g * c
    return out


# moment: (note, starts at, ring time, loudness)
MOMENTS = {
    "saved": [("E5", 0, .07, .8), ("B5", .085, .13, 1)],
    "screenshot": "shutter",
    "started": [("A4", 0, .05, .8), ("A4", .09, .05, .8), ("E5", .18, .12, 1)],
    "bookmark": [("G6", 0, .06, 1)],
    "webcam-on": [("C5", 0, .04, .9), ("C6", .16, .07, 1)],
    "webcam-off": [("C6", 0, .04, .9), ("C5", .16, .07, 1)],
    "finished": [("A4", 0, .07, .8), ("Cs5", .08, .07, .85), ("E5", .16, .08, .9), ("A5", .24, .16, 1)],
    "copied": [("D6", 0, .025, .8), ("D6", .055, .035, 1)],
    "deleted": [("B4", 0, .05, .9), ("E4", .075, .09, 1)],
    "failed": [("Ds4", 0, .09, 1), ("Ds4", .15, .09, .9), ("A3", .30, .13, 1)],
    "stopped": [("E5", 0, .06, 1), ("A4", .09, .05, .9), ("A4", .18, .10, .9)],
    # Goes round twice, like a GIF does.
    "gif": [("Cs5", 0, .03, 1), ("Fs5", .08, .03, .8), ("Cs5", .19, .03, 1), ("Fs5", .27, .076, .8)],
    "game-found": [("D4", 0, .10, .9), ("A4", .10, .10, .9), ("D5", .20, .19, 1)],
    "voice-heard": [("Ds5", 0, .03, .9), ("Gs5", .06, .03, 1), ("Ds5", .12, .05, .9)],
    "uploaded": [("E5", 0, .03, .7), ("G5", .035, .03, .75), ("B5", .07, .03, .8), ("E6", .20, .04, .9), ("E6", .28, .10, 1)],
    "imported": [("G6", 0, .04, .8), ("D6", .07, .04, .85), ("B5", .14, .04, .9), ("G5", .21, .12, 1)],
    "put-back": [("Fs4", 0, .04, .8), ("B3", .075, .04, .9), ("Fs4", .15, .09, 1)],
    "favorite": [("A5", 0, .09, .8), ("Cs6", .03, .09, .8), ("E6", .06, .09, 1)],
    "settings": [("As4", 0, .08, .9), ("F5", 0, .08, 1)],
    "hidden": [("D5", 0, .04, 1), ("D5", .11, .04, .5), ("D5", .22, .04, .25)],
}
LEVEL = {"saved": 1, "screenshot": .9, "started": .95, "bookmark": .8, "webcam-on": .75, "webcam-off": .75,
         "finished": 1, "copied": .65, "deleted": .75, "failed": 1,
         "stopped": .95, "gif": 1, "game-found": .9, "voice-heard": .8, "uploaded": 1, "imported": .95,
         "put-back": .75, "favorite": .7, "settings": .75, "hidden": .65}


def loudness(x):
    """Loudest 50 ms, with the ear's lower sensitivity to low tones roughly taken into account."""
    f = np.fft.rfftfreq(len(x), 1 / SR); f2 = f ** 2
    a = 12194**2 * f2**2 / ((f2 + 20.6**2) * np.sqrt((f2 + 107.7**2) * (f2 + 737.9**2)) * (f2 + 12194**2)) * 1.259
    y = np.fft.irfft(np.fft.rfft(x) * a, len(x))
    w = int(SR * .05)
    return np.sqrt(np.convolve(y**2, np.ones(w) / w, "same").max())


def picture(x):
    """How loud each semitone is, every 20 ms for a second."""
    x = np.pad(x, (0, SR + 4096 - len(x)))
    window = np.hanning(4096)
    spectrum = np.abs([np.fft.rfft(x[i:i + 4096] * window) for i in range(0, SR, 960)])
    f = np.fft.rfftfreq(4096, 1 / SR)
    edges = np.geomspace(150, 8000, 70)
    p = np.sqrt([spectrum[:, (f >= a) & (f < b)].sum(1) for a, b in zip(edges, edges[1:])])
    return p / np.sqrt((p ** 2).sum())


def alike(a, b):
    """From 0 to 1. Two that were heard as the same sound had 0.78."""
    return max((a * np.roll(b, shift, 1)).sum() for shift in range(-6, 7))


def make(style, voice, name, notes):
    if notes == "shutter":
        x = shutter(style)
    else:
        parts = [(int(at * SR), g * voice(NOTE[n], d)) for n, at, d, g in notes]
        x = np.zeros(max(i + len(p) for i, p in parts))
        for i, p in parts:
            x[i:i + len(p)] += p
    x = x * (.11 * LEVEL[name] / loudness(x))
    peak = np.abs(x).max()
    if peak > .7: x *= .7 / peak
    # End where it can't be heard any more, faded so it doesn't click.
    last = np.nonzero(np.abs(x) > .002)[0][-1] + 1
    x = x[:last]; k = min(480, last); x[-k:] *= np.linspace(1, 0, k)
    assert abs(x[0]) < .02 and abs(x[-1]) < 1e-6
    with wave.open(str(OUT / f"{style}-{name}.wav"), "wb") as w:
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(SR)
        w.writeframes((x * 32767).astype("<i2").tobytes())
    print(f"{style:7}{name:12}{len(x)/SR:5.2f}s peak {np.abs(x).max():.2f} loud {loudness(x):.3f}")
    for other, p in pictures.setdefault(style, {}).items():
        assert alike(p, picture(x)) < .7, f"{style}: {name} sounds too much like {other}"
    pictures[style][name] = picture(x)


pictures = {}
OUT.mkdir(parents=True, exist_ok=True)
for style, voice in [("metal", metal), ("soft", soft), ("arcade", arcade)]:
    # The first ten came first, and noise that's drawn in another order would change them.
    for name, notes in list(MOMENTS.items())[:10]:
        make(style, voice, name, notes)
for style, voice in [("metal", metal), ("soft", soft), ("arcade", arcade)]:
    for name, notes in list(MOMENTS.items())[10:]:
        make(style, voice, name, notes)
