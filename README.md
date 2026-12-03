# scut

Cut a section out of an MP3 without re-encoding.

## Install

```bash
cargo install --locked --path .
```

## Use

```bash
scut -i input.mp3 -s 1:23 -e 2:45
```

`-i/--input` is the source, `-s/--start` and `-e/--end` are the cut points, and `-o/--output` is optional.

Times are `MM:SS` or seconds. Start must be before end. Without `-o`, scut writes `<name>_cut_YYYYMMDD_HHMMSS.mp3` in the current directory.

## Limits

- Cuts are frame-aligned, not sample-accurate.
- MPEG-1, MPEG-2, and MPEG-2.5 Layer III only; CBR and VBR, no free-format bitrate.
- Tags are copied; Xing/Info headers are rewritten. VBRI is rejected.

## License

MIT
