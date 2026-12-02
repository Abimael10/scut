# scut

Cut a section out of an MP3 without re-encoding it. scut parses and indexes MPEG audio frames itself, then copies the selected frames byte for byte. It has no crate dependencies and needs no external programs.

## Requirements

- Rust 2021 edition

No external audio tools are used at build time or run time.

## Installation

Install the `scut` command from this checkout with Cargo:

```bash
cargo install --locked --path .
```

Cargo builds an optimized binary and installs it to `~/.cargo/bin/scut`. If `~/.cargo/bin` is not on your `PATH`, add it to your shell profile:

```bash
export PATH="$HOME/.cargo/bin:$PATH"
```

Verify the installation:

```bash
scut --version
```

Run the same `cargo install` command again to update an existing installation, and `cargo uninstall scut` to remove it.

If you prefer not to install anything, build and run the binary directly from the checkout:

```bash
cargo build --release
./target/release/scut --help
```

The rest of this README uses `scut` as the installed command.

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

The output is written to a hidden temporary file in the destination directory and renamed into place only after the cut succeeds. An existing destination is replaced atomically; a failed cut leaves it unchanged and removes the temporary file.

scut refuses an output path that resolves to the input file, including relative aliases and symlinks. The input file is never modified.

## Supported input

- MPEG-1, MPEG-2, and MPEG-2.5 Layer III
- Constant and variable bitrate
- ID3v2 tags at the start and ID3v1 tags at the end, copied unchanged
- Xing and Info headers, rewritten for the output

## Limitations

- Cuts are frame-aligned, not sample-accurate. A frame is about 26 ms at 44.1 kHz, so the result can differ from the requested range by less than one frame.
- Because MP3 frames share a bit reservoir, a cut can begin with a short transient.
- Tags are treated as opaque bytes: they are copied, never edited or added. ID3v2 tags at the end of the file are not supported.
- Xing and Info headers are rewritten for the selected range. VBRI headers are rejected rather than rewritten.
- VBR streams are supported, but free-format bitrates are not.
- MPEG Layer I and Layer II are not supported.
- Malformed, truncated, or inconsistent streams are rejected.
- There is no gapless trimming, decoding, re-encoding, batch mode, or multi-file output.

## Tests

```bash
cargo test
```

Tests generate their own MP3 fixtures in Rust. They do not use any external audio tool or committed audio file.

## Performance

The repeatable performance check generates a one-hour 44.1 kHz, 128 kbps CBR stream, indexes it, and cuts the full hour:

```bash
cargo test --release --test performance -- --ignored --nocapture
```

The budgets are 2 seconds to index, 5 seconds for the cut, and 128 MiB of peak memory. On the development Linux x86_64 machine, the measured values were about 0.70 s to index, 0.72 s for the cut, and 9.3 MiB peak memory.

## Release facts

- Dependencies: zero normal, development, and build dependencies.
- Release binary: 437,360 bytes (about 0.42 MiB) on Linux x86_64 with the configured `strip`, thin LTO, and one codegen unit.
- The binary runs `--help`, `--version`, and a native cut with an empty `PATH`.

See [docs/release.md](docs/release.md) for the recorded gate results.

## License

MIT
