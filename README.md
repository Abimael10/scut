# scut

Cut a section out of an MP3 without re-encoding it. scut parses and indexes MPEG audio frames itself, then copies the selected frames byte for byte. It has no crate dependencies and needs no external programs.

## Requirements

- Rust 2021 edition

ffmpeg is not needed to build or run scut.

## Build

```bash
cargo build --release
```

The binary ends up at `target/release/scut`.

## Usage

```bash
scut -i input.mp3 -s 1:23 -e 2:45
scut --input input.mp3 --start 1:23 --end 2:45 --output clip.mp3
```

`-i/--input` is the source file, `-s/--start` and `-e/--end` are the cut points, and `-o/--output` is optional. Long options also accept `--flag=value`, and short options accept attached values such as `-iinput.mp3`.

Without `--output`, scut creates `<name>_cut_YYYYMMDD_HHMMSS.mp3` in the current directory. The timestamp is UTC.

Times can be written as `MM:SS` or as a number of seconds. In `MM:SS`, the seconds part must be between 0 and 59. The start time must be before the end time. Leading zeros and spaces around the value are accepted.

```bash
scut -i input.mp3 -s 0:30 -e 1:15
scut -i input.mp3 -s 30 -e 75
```

## How it works

scut reads MPEG Layer III frame headers, builds an index of frame positions and sample counts, and copies whole frames into the output. The first frame is the first one starting at or after `--start`; the range ends before the first frame starting at or after `--end`. Audio is never decoded or re-encoded.

Cuts are frame-aligned, not sample-accurate. A frame is about 26 ms at 44.1 kHz, so the result can differ from the requested range by less than one frame. Because MP3 frames share a bit reservoir, a cut can also begin with a short transient.

Supported input:

- MPEG-1, MPEG-2, and MPEG-2.5 Layer III
- Constant and variable bitrate
- ID3v2 tags at the start and ID3v1 tags at the end, copied unchanged
- Xing and Info headers, rewritten for the output

Unsupported input is rejected with a clear error:

- MPEG Layer I and Layer II
- Free-format bitrate
- VBRI headers
- Malformed, truncated, or inconsistent streams
- ID3v2 tags at the end of the file
- Tag editing, gapless trimming, and multiple output files

The input file is left unchanged. An existing output file is replaced.

## Tests

```bash
cargo test
```

Tests generate their own MP3 fixtures in Rust. They do not use ffmpeg, ffprobe, or any external audio tool.

## License

MIT
