# scut

A small command line tool for cutting MP3 files without re-encoding. It uses ffmpeg's stream copy mode, so the original audio quality is preserved and memory use stays constant even for large files.

## Requirements

- A recent stable Rust toolchain (tested with Rust 1.98)
- ffmpeg on your `PATH` (tested with ffmpeg 8.0)

Install ffmpeg with your package manager, for example:

```bash
sudo apt install ffmpeg        # Ubuntu or Debian
brew install ffmpeg            # macOS
sudo pacman -S ffmpeg          # Arch Linux
```

## Install

```bash
cargo build --release
# The binary is target/release/scut
```

## Usage

```bash
scut --input song.mp3 --start 1:23 --end 2:45
scut -i song.mp3 -s 1:23 -e 2:45 -o intro.mp3
```

The short and long flags are equivalent:

| Flag | Meaning |
|---|---|
| `-i`, `--input` | Input MP3 file |
| `-s`, `--start` | Start time |
| `-e`, `--end` | End time |
| `-o`, `--output` | Output file (optional) |

### Time formats

Use `MM:SS` or `SS`. Leading zeros and surrounding spaces are fine. Seconds in `MM:SS` must be 0 to 59, and the start must be before the end.

```bash
scut -i song.mp3 -s 0:30 -e 1:15
scut -i song.mp3 -s 30 -e 75
```

### Output name

With `--output`, the path is used exactly as given. Without it, scut writes `<input stem>_cut_YYYYMMDD_HHMMSS.mp3` in the current directory, using local time.

```bash
scut -i song.mp3 -s 0 -e 30
# song_cut_20261202_143022.mp3
```

Existing output files are overwritten without a prompt because ffmpeg runs with `-y`.

### Cut accuracy

scut runs:

```text
ffmpeg -y -i INPUT -ss START -to END -c copy OUTPUT
```

`-c copy` avoids re-encoding. `-ss` and `-to` follow `-i` so they use absolute timestamps. Cuts land on MP3 frame boundaries, about 26 ms at 44.1 kHz, rather than exact samples.

The original file is never modified.

## Design

The whole program is one `src/main.rs` file: argument parsing, time validation, output naming, and one ffmpeg call. Keeping it small is intentional. Tests run the real binary against a fake ffmpeg, so the command line contract is checked from the outside.

## Testing

```bash
cargo test
```

The default suite uses a fake ffmpeg and needs no audio files. To also check a real ffmpeg cut, install ffmpeg and run:

```bash
SCUT_REAL_FFMPEG=1 cargo test --test cli
```
## License

MIT
