//! Runs one operation of the shipped Rust modules over a corpus file, for
//! `blood/tools` to compare with the Blood port. The two binaries speak the
//! same protocol:
//!
//! - `run <op> <corpus> <out>` writes what the operation returns for each
//!   record, compared byte for byte.
//! - `bench <op> <corpus> <rounds>` times the operation alone, parsing and
//!   writing left out, and prints one line of nanoseconds a round.
//!
//! - `noop` does nothing, to time the start of the process.
//! - `tables <dir>` writes the port's generated files (`tables.rs`).
//!
//! A corpus is records of `[u32 little endian length][bytes]`. The fields of
//! a text record are separated by U+001F, the items of a list by U+001E; an
//! audio record is little endian numbers, described at each operation.

mod ops;
mod shipped;
mod tables;
mod wire;

// The shipped files name each other from the crate's root.
use shipped::{audio_toolkit, engine, insights, meetings};

#[cfg(feature = "count-allocs")]
mod counting;

#[cfg(feature = "mimalloc")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["run", op, corpus, out] => ops::run(op, corpus, out),
        ["bench", op, corpus, rounds] => ops::bench(op, corpus, rounds),
        ["noop"] => Ok(()),
        ["tables", dir] => write_tables(std::path::Path::new(dir)),
        _ => Err(
            "usage: run <op> <corpus> <out> | bench <op> <corpus> <rounds> | tables <dir> | noop"
                .into(),
        ),
    };
    if let Err(error) = result {
        eprintln!("murmur-oracle: {error}");
        std::process::exit(2);
    }
}

fn write_tables(dir: &std::path::Path) -> Result<(), String> {
    for (name, content) in [
        ("unicode_data.blood", tables::unicode_data()),
        ("common_words.blood", tables::common_words()),
    ] {
        std::fs::write(dir.join(name), content).map_err(|error| error.to_string())?;
    }
    Ok(())
}
