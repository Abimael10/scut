# scut

Cut a section out of an MP3 without re-encoding it. scut uses ffmpeg's stream copy mode, so it is quick and does not need much memory.

## Requirements

- Rust 2021 edition
- ffmpeg on your `PATH`

On Debian or Ubuntu:

```bash
sudo apt install ffmpeg
```

On macOS use `brew install ffmpeg`, and on Arch use `sudo pacman -S ffmpeg`.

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

`-i/--input` is the source file, `-s/--start` and `-e/--end` are the cut points, and `-o/--output` is optional. Without `--output`, scut creates `<name>_cut_YYYYMMDD_HHMMSS.mp3` in the current directory.

Times can be written as `MM:SS` or as a number of seconds. In `MM:SS`, the seconds part must be between 0 and 59. The start time must be before the end time. Leading zeros and spaces around the value are accepted.

```bash
scut -i input.mp3 -s 0:30 -e 1:15
scut -i input.mp3 -s 30 -e 75
```

scut runs this command:

```text
ffmpeg -y -i INPUT -ss START -to END -c copy OUTPUT
```

Because `-c copy` is used, the audio is not re-encoded. Cuts happen on MP3 frame boundaries (about 26 ms at 44.1 kHz), so they may not land exactly on the requested time. The input file is left unchanged, and an existing output file is overwritten.

## Tests

```bash
cargo test
```

The tests use a fake ffmpeg by default. To run the test that cuts a real file, install ffmpeg and run:

```bash
SCUT_REAL_FFMPEG=1 cargo test --test cli
```

## License

MIT
