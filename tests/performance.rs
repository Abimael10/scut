mod support;

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use scut::{cut, inspect};
use support::{make_frame, FrameSpec, TempDir};

/// Frames in one hour at 44.1 kHz: 3600 * 44100 / 1152, rounded up.
const ONE_HOUR_FRAMES: usize = 137_813;
const FRAME_LEN: u64 = 417;
const INDEX_BUDGET: Duration = Duration::from_secs(2);
const CUT_BUDGET: Duration = Duration::from_secs(5);
const MEMORY_BUDGET: u64 = 128 * 1024 * 1024;

fn write_one_hour(path: &Path) {
    assert!(!path.as_os_str().is_empty(), "input path is not empty");
    let spec = FrameSpec::mpeg1(128);
    let file = File::create(path).expect("create input");
    let mut writer = BufWriter::with_capacity(64 * 1024, file);
    for index in 0..ONE_HOUR_FRAMES {
        writer
            .write_all(&make_frame(spec, index as u8))
            .expect("write frame");
    }
    writer.flush().expect("flush input");
    assert!(path.exists(), "input file exists");
}

#[cfg(target_os = "linux")]
fn peak_memory_bytes() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let mut peak = None;
    for line in status.lines() {
        let Some(rest) = line.strip_prefix("VmHWM:") else {
            continue;
        };
        let kilobytes = rest.split_whitespace().next()?.parse::<u64>().ok()?;
        peak = Some(kilobytes.saturating_mul(1024));
    }
    peak
}

#[cfg(not(target_os = "linux"))]
fn peak_memory_bytes() -> Option<u64> {
    None
}

#[test]
#[ignore = "performance check: run with cargo test --release --test performance -- --ignored --nocapture"]
fn one_hour_index_and_cut_stay_within_budget() {
    let dir = TempDir::new();
    let input = dir.path().join("one-hour.mp3");
    let output = dir.path().join("one-hour-cut.mp3");
    write_one_hour(&input);

    let index_start = Instant::now();
    let info = inspect(&input).expect("index one hour");
    let index_elapsed = index_start.elapsed();

    let cut_start = Instant::now();
    let result = cut(&input, &output, 0, 3600).expect("cut one hour");
    let cut_elapsed = cut_start.elapsed();

    let peak = peak_memory_bytes();
    println!("frames: {}", info.frame_count);
    println!("index: {index_elapsed:?}");
    println!("cut (index + copy): {cut_elapsed:?}");
    match peak {
        Some(bytes) => println!("peak memory: {:.1} MiB", bytes as f64 / (1024.0 * 1024.0)),
        None => println!("peak memory: unavailable on this platform"),
    }

    assert_eq!(info.frame_count, ONE_HOUR_FRAMES);
    assert_eq!(result.frame_count, ONE_HOUR_FRAMES);
    assert!(
        index_elapsed < INDEX_BUDGET,
        "indexing took {index_elapsed:?}, budget is {INDEX_BUDGET:?}"
    );
    assert!(
        cut_elapsed < CUT_BUDGET,
        "cutting took {cut_elapsed:?}, budget is {CUT_BUDGET:?}"
    );
    if let Some(bytes) = peak {
        assert!(
            bytes <= MEMORY_BUDGET,
            "peak memory was {bytes} bytes, budget is {MEMORY_BUDGET} bytes"
        );
    }
    assert_eq!(
        fs::metadata(&output).expect("output metadata").len(),
        ONE_HOUR_FRAMES as u64 * FRAME_LEN
    );
}
