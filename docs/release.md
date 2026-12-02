# Release 0.1.0

Released 2026-12-02.

## Artifact

- Linux x86_64 release binary: 437,360 bytes (about 0.42 MiB).
- Rust: 1.98.0, edition 2021.
- Release profile: `strip = true`, thin LTO, one codegen unit.
- Dependencies: none. `cargo tree -e normal`, `cargo tree -e dev`, and
  `cargo tree -e build` each list only `scut` itself.

## Verification

- `cargo fmt --check`: passed.
- `cargo clippy --all-targets -- -D warnings`: passed.
- `cargo test`: 75 passed, 0 failed, 1 ignored (the opt-in performance check).
- `cargo test --doc`: 1 passed.
- `cargo doc --no-deps`: passed.
- `cargo build --release`: passed.
- `cargo tree -e normal`, `-e dev`, `-e build`: only `scut`.
- `tests/performance.rs` (release): one-hour stream indexed in 0.70 s, cut in
  0.72 s, 9.3 MiB peak memory, against budgets of 2 s, 5 s, and 128 MiB.
- Empty-`PATH` smoke test: `--help`, `--version`, and a native cut succeeded.
- Atomic-output smoke test: a successful cut replaced an existing destination;
  an invalid range left it unchanged; no temporary files remained.
- Alias smoke test: `-o input.mp3` was rejected and the input hash was unchanged.
- CI workflow: Linux, macOS, and Windows matrix; validated with `actionlint`.

The CI jobs run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test`, and `cargo build --release` on each platform.
