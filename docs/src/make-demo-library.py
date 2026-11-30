#!/usr/bin/env python3
"""Build a fictional demo library for screenshots: fake bands, lyrics and chords.

Every song is synthesized with ffmpeg (four stems + a main mix), cut into the
same 30 s Opus chunks the real pipeline makes, and given hand-written lyrics,
a chord chart and practice marks. Nothing here is real music.

Usage: python docs/src/make_demo_library.py [<output folder>]   (needs ffmpeg on PATH)
Output: <output folder>/songs/<slug>/... and <output folder>/setlists/*.json
"""
import concurrent.futures as cf
import importlib.util
import json
import math
import shutil
import subprocess
import sys
import uuid
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]  # the repository root (bin/ lives there)
OUT = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else (Path.cwd() / "demo")  # e.g. %TEMP%\mbp-demo
WORK = OUT / "_work"
SR = 48000
STEMS = ["vocals", "drums", "bass", "other"]
NOTES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]
QUALITY = {"": (0, 4, 7), "m": (0, 3, 7), "7": (0, 4, 7, 10), "m7": (0, 3, 7, 10), "maj7": (0, 4, 7, 11)}
MAJOR_SCALE = [0, 2, 4, 5, 7, 9, 11]


def ff(*args):
    result = subprocess.run(["ffmpeg", "-hide_banner", "-v", "error", "-y", *args], capture_output=True)
    if result.returncode != 0:
        raise RuntimeError(f"ffmpeg {' '.join(args[:3])}… failed:\n{result.stderr.decode('utf-8', 'replace')}")


def hz(note_index, octave):
    """Frequency of a chromatic note index (C = 0) in the given octave (A4 = 440)."""
    return 440.0 * 2 ** ((note_index + (octave - 4) * 12 - 9) / 12)


def split_chord(symbol):
    root = symbol[:2] if symbol[1:2] == "#" else symbol[:1]
    return NOTES.index(root), QUALITY[symbol[len(root):]]


def diatonic(key_root, token):
    """'I', 'ii', 'IV', 'V', 'vi', 'V7', 'ii7', 'V/vi' -> (symbol, is_dominant)."""
    degrees = {"I": 0, "ii": 1, "iii": 2, "IV": 3, "V": 4, "vi": 5}
    if token == "V/vi":
        root = (key_root + MAJOR_SCALE[5] + 7) % 12
        return NOTES[root] + "7", True
    degree, quality = (token[:-1], "7") if token.endswith("7") else (token, "")
    root = (key_root + MAJOR_SCALE[degrees[degree]]) % 12
    minor = degree in ("ii", "iii", "vi")
    symbol = NOTES[root] + ("m" if minor else "") + ("7" if quality == "7" else "")
    return symbol, quality == "7" and degree == "V"


# --- arrangements (each entry: chord token, beats) --------------------------------
INTRO = [("I", 4), ("I", 4), ("IV", 4), ("V7", 4)]
VERSE = [("I", 4), ("vi", 4), ("IV", 4), ("V", 4)] * 2 + [
    ("vi", 4), ("IV", 4), ("I", 4), ("V", 4), ("I", 4), ("V/vi", 4), ("vi", 4), ("V", 4)]
CHORUS = [("IV", 4), ("I", 4), ("V", 4), ("vi", 4)] * 2 + [
    ("IV", 4), ("I", 4), ("ii7", 2), ("V7", 2), ("I", 4), ("IV", 4), ("V", 4), ("V/vi", 4)]
BRIDGE = [("vi", 4), ("IV", 4), ("I", 4), ("V", 4)] * 2 + [
    ("vi", 4), ("V/vi", 4), ("ii7", 2), ("V7", 2), ("I", 4), ("IV", 4), ("I", 4), ("V", 4)]
OUTRO = [("I", 4), ("IV", 4), ("I", 4), ("I", 4)]
ARRANGEMENT = [
    ("intro", INTRO), ("verse", VERSE), ("chorus", CHORUS), ("verse", VERSE), ("chorus", CHORUS),
    ("bridge", BRIDGE), ("chorus", CHORUS), ("outro", OUTRO),
]
# lyric stanzas in the same order as the sung sections; time = start of section
SONGS = [
    dict(slug="neon-skyline", title="Neon Skyline", artist="The Amps", bpm=128, key="E",
         lyricist="R. Katsuragi", composer="The Amps", lang="en", stanzas=[  # bars
            ("Verse 1", 4), ("Chorus", 20), ("Verse 2", 36), ("Chorus", 52), ("Bridge", 68), ("Chorus", 84)]),
    dict(slug="kamichochin-no-yoru", title="紙提灯の夜", artist="Monday Riot", bpm=96, key="A",
         lyricist="Y. Mizuhara", composer="Monday Riot", lang="ja", stanzas=[
            ("1番 A", 4), ("1番 サビ", 20), ("2番 A", 36), ("2番 サビ", 52), ("ブリッジ", 68), ("大サビ", 84)]),
    dict(slug="slow-tide", title="Slow Tide", artist="Harbor Lights", bpm=84, key="D",
         lyricist="M. Oster", composer="Harbor Lights", lang="en", stanzas=[
            ("Verse 1", 4), ("Chorus", 20), ("Verse 2", 36), ("Chorus", 52), ("Bridge", 68), ("Chorus", 84)]),
    dict(slug="glass-guitar", title="Glass Guitar", artist="The Amps", bpm=142, key="G",
         lyricist="R. Katsuragi", composer="The Amps", lang="en", stanzas=[
            ("Verse 1", 4), ("Chorus", 20), ("Verse 2", 36), ("Chorus", 52), ("Bridge", 68), ("Chorus", 84)]),
    dict(slug="runaway-chorus", title="Runaway Chorus", artist="Velvet Static", bpm=112, key="B",
         lyricist="S. Arai", composer="Velvet Static", lang="en", stanzas=[
            ("Verse 1", 4), ("Chorus", 20), ("Verse 2", 36), ("Chorus", 52), ("Bridge", 68), ("Chorus", 84)]),
]
SETLISTS = {
    "rehearsal-12-01": ("Rehearsal 12/1", ["neon-skyline", "slow-tide", "kamichochin-no-yoru"]),
    "full-set": ("Full set", ["glass-guitar", "runaway-chorus", "neon-skyline", "slow-tide"]),
}


def lyrics_for(song):
    """Six stanzas in the order of the sung sections (verse, chorus, verse, chorus, bridge, chorus)."""
    library = {
        "neon-skyline": [
            ["Streetlights flicker as the evening train goes by", "Every window shows a version of my life",
             "I count the rooftops from the overpass", "Chasing a melody I heard in the glass"],
            ["We are the neon skyline, burning in the dark", "Every color that we are, written on the arc",
             "Turn the amplifiers up until the doubts are gone", "We are the neon skyline, and we carry on"],
            ["Coffee cups and cables on the studio floor", "A broken string still ringing for an encore",
             "You said the city never listens anyway", "So we play louder just to hear us say"],
            ["We are the neon skyline, burning in the dark", "Every color that we are, written on the arc",
             "Turn the amplifiers up until the doubts are gone", "We are the neon skyline, and we carry on"],
            ["Hold the chord and let it fade", "Every echo that we made", "Is a light that stays",
             "Long after the parade"],
            ["We are the neon skyline, burning in the dark", "Every color that we are, written on the arc",
             "Turn the amplifiers up until the doubts are gone", "We are the neon skyline, and we carry on"],
        ],
        "kamichochin-no-yoru": [
            ["川沿いの道 提灯が揺れる", "君の横顔 橙に染まる", "終電までは まだ少しある", "もう一つだけ話をしよう"],
            ["紙提灯の夜に 言えなかったことを", "風が運んでくれるまで 歌を歌おう",
             "照らして 照らして 消えないで", "この夜が明けるまでは"],
            ["自販機の灯り 二人分の影", "小さな公園 ブランコは静か", "明日のことは 考えたくない", "今はこの歌を 聞いていて"],
            ["紙提灯の夜に 言えなかったことを", "風が運んでくれるまで 歌を歌おう",
             "照らして 照らして 消えないで", "この夜が明けるまでは"],
            ["言葉にならない 音がある", "それを今 鳴らすだけ", "提灯の火が 揺れるたびに", "心が少しだけ軽くなる"],
            ["紙提灯の夜に 言えなかったことを", "風が運んでくれるまで 歌を歌おう",
             "照らして 照らして 消えないで", "この夜が明けるまでは"],
        ],
        "slow-tide": [
            ["The harbor sleeps beneath a blanket of grey", "Fishing boats are pulling anchors for the day",
             "I left my worries on the ferry deck", "And let the water take what I can't get back"],
            ["Slow tide, carry me out", "Where the lighthouse cannot reach", "Slow tide, I have no doubt",
             "There's a lesson on the beach"],
            ["Winter came and went and no one kept the score", "The café on the corner closed its door",
             "I learned that patience is a kind of song", "That you keep humming when the signal's gone"],
            ["Slow tide, carry me out", "Where the lighthouse cannot reach", "Slow tide, I have no doubt",
             "There's a lesson on the beach"],
            ["Let the buoys ring", "Let the fog come in", "I am listening", "To the undertow begin"],
            ["Slow tide, carry me out", "Where the lighthouse cannot reach", "Slow tide, I have no doubt",
             "There's a lesson on the beach"],
        ],
        "glass-guitar": [
            ["Made a guitar out of glass and gasoline", "It shattered on the first stage that I'd seen",
             "Seven years of bad luck in a paper cup", "I drank it down and then I showed up"],
            ["Play the glass guitar, play it loud and clear", "Even if it breaks, everybody here",
             "Remembers how it sounded, remembers how it rung", "Play the glass guitar until the morning comes"],
            ["The promoter paid us in batteries", "We spent them all on emergency keys",
             "Nobody danced but everybody stayed", "That's the only review I ever gave"],
            ["Play the glass guitar, play it loud and clear", "Even if it breaks, everybody here",
             "Remembers how it sounded, remembers how it rung", "Play the glass guitar until the morning comes"],
            ["Don't look down", "Don't make a sound", "The floor is gone", "So play along"],
            ["Play the glass guitar, play it loud and clear", "Even if it breaks, everybody here",
             "Remembers how it sounded, remembers how it rung", "Play the glass guitar until the morning comes"],
        ],
        "runaway-chorus": [
            ["I heard it on the radio at 2 a.m.", "A chorus running from itself again",
             "It jumped the fence and disappeared downtown", "So I went looking for that runaway sound"],
            ["Runaway chorus, come back home", "You've been out too long on your own",
             "Every station's playing your song wrong", "Runaway chorus, come back home"],
            ["I found its footprints in a parking lot", "Next to a jukebox that somebody forgot",
             "It hummed a bar and then it turned away", "Like it still had something left to say"],
            ["Runaway chorus, come back home", "You've been out too long on your own",
             "Every station's playing your song wrong", "Runaway chorus, come back home"],
            ["If you hear it call", "Don't let it fall", "Catch it when it flies", "Sing it one more time"],
            ["Runaway chorus, come back home", "You've been out too long on your own",
             "Every station's playing your song wrong", "Runaway chorus, come back home"],
        ],
    }
    return library[song["slug"]]


# --- synthesis -------------------------------------------------------------------
# ffmpeg expressions are written without commas (no mod/between/if), so they need
# no escaping inside the filter graph.
def wrap(expr, period):
    return f"({expr}-{period:.5f}*floor({expr}/{period:.5f}))"


def window(lo, hi, variable="T"):
    """1 while lo < variable < hi, 0 elsewhere (0.5 on the edges)."""
    return f"(0.5*(1+sgn(({variable}{lo:+.5f}))))*(0.5*(1+sgn(({hi:+.5f}-{variable}))))"


def bar_expression(stem, section, first, chords, bar):
    """ffmpeg aevalsrc expression (time variable T, swapped for ffmpeg's `t`) for one bar of one stem."""
    return _expression(stem, section, first, chords, bar).replace("T", "t")


def _expression(stem, section, first, chords, bar):
    """The expression, written with T as time so that nothing else needs the letter."""
    bt = bar / 4
    tones = [hz(root + iv, 4) for s, _ in chords for root, intervals in [split_chord(s)] for iv in intervals]
    roots = [hz(split_chord(s)[0], 2) for s, _ in chords]

    def sine(f, amp):
        return f"{amp:.3f}*sin(2*PI*{f:.3f}*T)"

    if stem == "drums":
        if section == "intro":
            return f"0.8*exp(-14*T)*sin(2*PI*52*T)+0.10*exp(-70*{wrap('T', bt / 2)})*random(1)"
        if section == "outro":
            return f"0.8*exp(-10*T)*sin(2*PI*52*T)+0.25*exp(-1.8*T)*random(2)"
        period = 2 * bt if section == "verse" else bt
        kick_p = wrap("T", period)
        kick = f"0.9*exp(-16*{kick_p})*sin(2*PI*52*{kick_p})"
        snare_p = wrap(f"T+{bt:.5f}", 2 * bt)
        snare = f"0.45*exp(-22*{snare_p})*random(0)"
        hat = f"0.10*exp(-70*{wrap('T', bt / 2)})*random(1)"
        crash = f"+0.30*exp(-2.5*T)*random(2)" if first and section != "verse" else ""
        return f"{kick}+{snare}+{hat}{crash}"
    if stem == "bass":
        parts = []
        t0 = 0.0
        for (symbol, beats), root in zip(chords, roots):
            t1 = t0 + beats * bt
            env = f"(0.6+0.4*exp(-9*{wrap('T', bt / 2)}))"
            parts.append(f"{window(t0, t1)}*0.55*{env}*({sine(root, 1)}+{sine(root * 2, 0.3)})")
            t0 = t1
        return "+".join(parts)
    if stem == "other":
        chord = "+".join(sine(f, 0.16 if section == "chorus" else 0.14) for f in tones[:3])
        if section == "chorus":
            return f"({chord})*(0.75+0.25*sin(2*PI*3*T))"
        if section in ("intro", "outro", "bridge"):
            return f"({chord})*(0.7+0.3*sin(2*PI*0.9*T))"
        # verse: an arpeggio in eighth notes
        step = bt / 2
        picks = [tones[i % len(tones)] for i in range(4)]
        idx = f"floor({wrap('T', 4 * step)}/{step:.5f})"
        notes = [f"{window(k - 0.5, k + 0.5, idx)}*{sine(picks[k], 1)}" for k in range(4)]
        return f"0.25*exp(-5*{wrap('T', step)})*({'+'.join(notes)})"
    # vocals: a melody from the chord tones, quarter notes in verses, eighths elsewhere
    dense = section != "verse"
    step = bt / 2 if dense else bt
    pattern = [2, 1, 0, 1, 2, 3, 2, 1] if dense else [1, 2, 0, -1]
    notes = []
    for k, pick in enumerate(pattern):
        if pick < 0:
            continue
        s = k * step
        f = tones[min(pick, len(tones) - 1)] * 2
        attack = f"(1-exp(-12*(T-{s:.5f})))*exp(-1.5*(T-{s:.5f}))"
        notes.append(f"{window(s, s + step)}*0.5*{attack}*sin(2*PI*{f:.3f}*T+5*sin(2*PI*5.5*T))")
    return "+".join(notes) if notes else "0"


def render_bar(path, stem, section, first, chords, bar):
    frames = round(bar * SR)
    if stem == "vocals" and section in ("intro", "outro"):
        ff("-f", "lavfi", "-i", f"anullsrc=r={SR}:cl=mono", "-t", f"{bar:.6f}", "-c:a", "pcm_s16le", str(path))
        return
    script = path.with_suffix(".txt")
    script.write_text(
        f"aevalsrc={bar_expression(stem, section, first, chords, bar)}:s={SR}:d={bar + 0.05:.6f},atrim=end_sample={frames}\n",
        encoding="utf-8")
    # aevalsrc cuts on a duration; trim to the exact frame count so bars concatenate seamlessly
    ff("-filter_complex_script", str(script), "-c:a", "pcm_s16le", str(path))


def make_audio(song, song_dir, bars):
    """bars: list of (section, first, chords, bar_seconds). Writes stems/*.ogg and <slug>.ogg."""
    bar = 240.0 / song["bpm"]  # one bar = four beats
    work = WORK / song["slug"]
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True)
    distinct = {}
    jobs = []
    for section, first, chords, _ in bars:
        for stem in STEMS:
            key = (stem, section, first, tuple(c for c, _ in chords))
            if key not in distinct:
                distinct[key] = work / f"bar_{len(distinct):04d}_{stem}.wav"
                jobs.append((distinct[key], stem, section, first, chords))
    print(f"  {len(jobs)} distinct bars to render")
    with cf.ThreadPoolExecutor(max_workers=8) as pool:
        list(pool.map(lambda job: render_bar(*job, bar=bar), jobs))
    duration = len(bars) * bar
    fade = f"afade=t=out:st={duration - 3:.4f}:d=3"
    for stem in STEMS:
        listing = work / f"{stem}.txt"
        listing.write_text("".join(
            f"file '{distinct[(stem, section, first, tuple(c for c, _ in chords))].name}'\n"
            for section, first, chords, _ in bars), encoding="utf-8")
        full = work / f"{stem}.wav"
        ff("-f", "concat", "-safe", "0", "-i", str(listing), "-c", "copy", str(full))
        ff("-i", str(full), "-af", f"{fade},pan=stereo|c0=c0|c1=c0", "-c:a", "libopus", "-b:a", "192k",
           str(song_dir / "stems" / f"{stem}.ogg"))
    inputs = [item for stem in STEMS for item in ("-i", str(work / f"{stem}.wav"))]
    mix = "".join(f"[{i}:a]" for i in range(4)) + \
        "amix=inputs=4:normalize=0,alimiter=limit=0.85:level=false," + fade + ",pan=stereo|c0=c0|c1=c0"
    ff(*inputs, "-filter_complex", mix, "-c:a", "libopus", "-b:a", "192k", str(song_dir / f"{song['slug']}.ogg"))
    return duration


def write_sidecars(song, song_dir, bars, duration):
    bar = 240.0 / song["bpm"]  # one bar = four beats
    flat, chart = [], []
    for number, (section, first, chords, _) in enumerate(bars, start=1):
        start = (number - 1) * bar
        end = number * bar
        bar_chords, t0 = [], start
        for symbol, beats in chords:
            chord = {"chord": symbol, "beats": beats, "start": round(t0, 4), "end": round(t0 + beats * bar / 4, 4),
                     "is_dominant": "7" in symbol}
            bar_chords.append(chord)
            flat.append(chord)
            t0 += beats * bar / 4
        names = [c["chord"] for c in bar_chords]
        next_first = bars[number][2][0][0] if number < len(bars) else None
        cadence = None
        if len(names) == 2 and names[0].endswith("m7") and names[1].endswith("7") and next_first and "7" not in next_first and "m" not in next_first:
            cadence = "2-5-1"
        elif len(names) == 1 and names[0].endswith("7") and next_first and "7" not in next_first and "m" not in next_first:
            cadence = "5-1"
        chart.append({"bar_number": number, "start": round(start, 4), "end": round(end, 4), "beats": 4,
                      "cadence": cadence, "chords": bar_chords})
    (song_dir / "chords.json").write_text(json.dumps({
        "slug": song["slug"], "key": song["key"], "key_confidence": 0.91, "bpm": float(song["bpm"]),
        "time_signature": "4/4", "model": "demo (hand written)", "bars": chart, "chords": flat,
    }, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    stanzas = lyrics_for(song)
    body = "\n\n".join(f"[{song['stanzas'][i][0]}]\n" + "\n".join(lines) for i, lines in enumerate(stanzas))
    lyrics = (f"---\ntitle: \"{song['title']}\"\nartist: \"{song['artist']}\"\nlyricist: \"{song['lyricist']}\"\n"
              f"composer: \"{song['composer']}\"\n---\n\n{body}\n")
    (song_dir / "lyrics.md").write_text(lyrics, encoding="utf-8")

    labels = ["Int"] + [name for name, _ in song["stanzas"]] + ["Out"]
    times = [0.0] + [bars_index * bar for _, bars_index in song["stanzas"]] + [100 * bar]
    markers = []
    for i, (label, time) in enumerate(zip(labels, times)):
        markers.append({"id": str(uuid.uuid5(uuid.NAMESPACE_URL, f"{song['slug']}-{label}")), "time": round(time, 4),
                        "label": label, "row": 1 if i % 3 == 2 else 0, "stanzaIndex": i - 1 if 1 <= i <= 6 else None})
    (song_dir / "practice.json").write_text(json.dumps({"markers": markers, "stanzaTags": []}, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    (song_dir / "meta.json").write_text(json.dumps({
        "slug": song["slug"], "title": song["title"], "artist": song["artist"],
        "demo": "fictional track and lyrics, synthesized audio, made for screenshots",
        "audio": {"file": f"{song['slug']}.ogg", "output_duration_seconds": round(duration, 4)},
        "lyrics": {"lyricist": song["lyricist"], "composer": song["composer"],
                   "line_count": sum(len(lines) for lines in stanzas)},
        "stems": {"files": {stem: f"stems/{stem}.ogg" for stem in STEMS}, "format": "ogg", "bitrate": "192k"},
    }, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def main():
    spec = importlib.util.spec_from_file_location("make_stem_chunks", REPO / "bin" / "make-stem-chunks.py")
    chunks = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(chunks)
    (OUT / "songs").mkdir(parents=True, exist_ok=True)
    (OUT / "setlists").mkdir(parents=True, exist_ok=True)
    for song in SONGS:
        print(f"==> {song['slug']}")
        key_root = NOTES.index(song["key"])
        bars, section_start = [], None
        for index, (section, template) in enumerate(ARRANGEMENT):
            skip_next = False
            for position, (token, beats) in enumerate(template):
                first = position == 0
                if position + 1 < len(template) and template[position + 1][1] < 4:
                    chords = [(diatonic(key_root, token)[0], beats), (diatonic(key_root, template[position + 1][0])[0], template[position + 1][1])]
                    skip_next = True
                elif skip_next:
                    skip_next = False
                    continue
                else:
                    chords = [(diatonic(key_root, token)[0], beats)]
                bars.append((section, first, chords, 60.0 / song["bpm"]))
        song_dir = OUT / "songs" / song["slug"]
        (song_dir / "stems").mkdir(parents=True, exist_ok=True)
        duration = make_audio(song, song_dir, bars)
        write_sidecars(song, song_dir, bars, duration)
        chunks.process_song(song_dir, 30.0, "opus", "128k", True)
        print(f"  {duration:.1f}s, {len(bars)} bars")
    for slug, (name, songs) in SETLISTS.items():
        (OUT / "setlists" / f"{slug}.json").write_text(
            json.dumps({"name": name, "songs": songs}, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    shutil.rmtree(WORK, ignore_errors=True)
    print("done:", OUT)


if __name__ == "__main__":
    main()

