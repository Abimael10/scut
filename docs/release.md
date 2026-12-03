# Release facts

- Dependencies: zero normal, development, and build dependencies.
- Release binary: 433,072 bytes on Linux x86_64 with `strip`, thin LTO, and one codegen unit.
- Tests: 73 passing, one ignored release performance test, and no doc tests.
- One-hour 44.1 kHz CBR check: 13.3 ms to index, 46.4 ms to cut, 6.3 MiB peak memory.
- Source: 1,827 lines including tests, down from 2,154 (15.18%).
- Gate: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo test --doc`, `cargo doc --no-deps`, and `cargo build --release`.
- The binary runs `--help`, `--version`, and a cut with an empty `PATH`.
