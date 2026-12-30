# Film sound

The Vireo film in `docs/preview/vireo-film.mp4` uses the tracks in this folder.

- `make_bed.py` builds `bed.mp3`, a quiet ambient music bed.
- `make_whoosh_clicks.py` builds `sfx-clicks.mp3`, with whooshes on scene cuts and three mouse clicks.

Run either script from this folder with Python and ffmpeg installed:

```sh
python make_bed.py
python make_whoosh_clicks.py
```

`make_bed.py` needs numpy. `make_whoosh_clicks.py` needs numpy.
