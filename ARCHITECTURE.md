# Architecture

## SOLID Principles Implementation

### Single Responsibility Principle

Each module has one responsibility:

- `errors.rs` - Error type definitions
- `time.rs` - Time parsing and validation
- `cli.rs` - Command-line argument parsing
- `audio.rs` - Audio file operations
- `main.rs` - Application flow coordination

### Open/Closed Principle

Modules are open for extension without modification:

```rust
// time.rs - extending with HH:MM:SS doesn't modify existing logic
match parts.len() {
    1 => { /* seconds */ }
    2 => { /* MM:SS */ }
    3 => { /* HH:MM:SS - new */ }
}
```

### Liskov Substitution Principle

All functions return `Result<T, ScutError>` for consistent error handling:

```rust
fn parse_time(s: &str) -> Result<u32>
fn validate_time_range(start: u32, end: u32) -> Result<()>
fn validate_input_file(path: &str) -> Result<()>
```

### Interface Segregation Principle

Functions take only required parameters:

```rust
// Good: minimal signature
pub fn parse_time(time_str: &str) -> Result<u32>

// Avoided: unnecessary coupling
pub fn parse_time(args: &Args) -> Result<u32>
```

### Dependency Inversion Principle

`main.rs` depends on abstractions (function signatures), not implementations:

```rust
// High-level depends on abstractions
use audio::{check_ffmpeg, validate_input_file, AudioCutter};
use time::{parse_time, validate_time_range};

// Implementation details hidden in modules
```

## Module Design

### Error Handling (`errors.rs`)

Single enum for all domain errors:

```rust
pub enum ScutError {
    InvalidTimeFormat(String),
    InvalidTimeRange { start: u32, end: u32 },
    FileNotFound(String),
    InvalidInput(String),
    AudioProcessingFailed(String),
}
```

### Time Operations (`time.rs`)

Two focused functions:

- `parse_time(str)` - Parse MM:SS or SS to seconds
- `validate_time_range(start, end)` - Ensure start < end

### CLI Parsing (`cli.rs`)

Uses `clap` derive API for declarative argument definitions.

### Audio Processing (`audio.rs`)

Core struct using ffmpeg stream copy:

```rust
pub struct AudioCutter {
    input_path: String,
    output_path: String,
    start_seconds: u32,
    end_seconds: u32,
}
```

Command: `ffmpeg -y -i INPUT -ss START -to END -c copy OUTPUT`

Note: `-ss` and `-to` are placed **after** `-i` to maintain absolute timestamps from the file start. This ensures precise cuts (e.g., 18:18 to 19:00 = exactly 42 seconds).

## Design Decisions

### Stream Copy vs Transcoding

Uses `ffmpeg -c copy` for:
- Preserves quality (bit-perfect)
- 100x+ faster than transcoding
- Minimal CPU usage

Trade-off: Limited to MP3→MP3 (extensible for format conversion).

### Synchronous Execution

Uses `Command::output()` instead of async:
- Simpler code
- Adequate for single-file operations
- Extensible with rayon/tokio for batch processing

### Minimal Dependencies

Runtime: `clap`, `chrono` only
- Fast compilation (~3s incremental)
- Small binary (1.3 MB)
- Reduced attack surface

## Testing Strategy

TDD workflow:
1. Write test defining behavior
2. Implement minimal code
3. Verify test passes
4. Refactor if needed

Coverage (27 tests total):
- `time_tests.rs` - 9 tests (parsing, validation)
- `cli_tests.rs` - 5 tests (argument parsing)
- `audio_tests.rs` - 7 tests (file ops, duration calculation)
- Integration - 6 tests (end-to-end)

## Extension Points

Future enhancements can be added without modifying core:

- **Batch processing**: Use rayon for parallel cuts
- **Multiple segments**: Extend CLI to accept segment list
- **Format conversion**: Add `--transcode` flag and format parameter
- **Configuration**: Add config file support via serde

Each extension follows Open/Closed principle.
