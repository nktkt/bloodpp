//! Portable, content-aware polling. Changes made during a running build are
//! picked up by the next snapshot. No two builds for this watcher overlap.
use crate::{BuildArgs, Format, Session, cache, project};
use anyhow::{Result, ensure};
use clap::{Args, ValueEnum};
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Mode {
    /// Build the executable and run the tests
    All,
    /// Only type-check
    Check,
    /// Only build
    Build,
    /// Only run the tests
    Test,
}

#[derive(Args)]
pub struct Options {
    #[command(flatten)]
    build: BuildArgs,
    /// Choose what to do when source files change
    #[arg(short, long, value_enum, default_value = "all")]
    mode: Mode,
    /// Native executable path (default target/bloodpp/NAME)
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Polling interval in milliseconds
    #[arg(long,default_value_t=200,value_parser=clap::value_parser!(u64).range(10..))]
    interval: u64,
    /// Wait this many milliseconds after the last change before starting
    #[arg(long, default_value_t = 150)]
    debounce: u64,
    /// Stop after N cycles, including the initial cycle
    #[arg(long,value_parser=clap::value_parser!(u64).range(1..))]
    count: Option<u64>,
}

fn snapshot(source: &Path) -> Result<u64> {
    let mut hash = DefaultHasher::new();
    for path in project::files(source)? {
        path.hash(&mut hash);
        if path.is_file() {
            fs::read(&path)?.hash(&mut hash);
        }
    }
    Ok(hash.finish())
}

fn cycle(opts: &Options, compiler: &Path, cache: &cache::Options) -> Result<u8> {
    let session = Session::open(&opts.build.source, compiler.to_owned(), cache)?;
    if opts.mode == Mode::Check {
        return session.invoke(&mut session.command("check"), false);
    }
    if matches!(opts.mode, Mode::All | Mode::Build) {
        let path = opts
            .output
            .clone()
            .unwrap_or_else(|| Path::new("target/bloodpp").join(&session.project.name));
        let result = session.build(&opts.build, &path, Format::Exe, None, None, false)?;
        if opts.mode == Mode::Build || result != 0 {
            return Ok(result);
        }
    }
    let mut cmd = session.command("test");
    if opts.build.release {
        cmd.arg("--release");
    }
    session.invoke(&mut cmd, false)
}

pub fn run(opts: Options, compiler: &Path, cache: &cache::Options) -> Result<u8> {
    let source = &opts.build.source;
    ensure!(source.exists(), "{} does not exist", source.display());
    ensure!(
        opts.output.is_none() || matches!(opts.mode, Mode::All | Mode::Build),
        "-o requires --mode build or all"
    );
    let interval = Duration::from_millis(opts.interval);
    let debounce = Duration::from_millis(opts.debounce);
    let mut digest = snapshot(source)?;
    let mut round = 0;
    loop {
        round += 1;
        eprintln!("[watch] cycle {round} starting ({})", source.display());
        let code = match cycle(&opts, compiler, cache) {
            Ok(code) => code,
            Err(err) => {
                eprintln!("[watch] {err:#}");
                1
            }
        };
        eprintln!(
            "[watch] cycle {round} {} (exit {code})",
            if code == 0 { "passed" } else { "failed" }
        );
        if opts.count == Some(round) {
            return Ok(code);
        }
        let mut pending: Option<Instant> = None;
        loop {
            thread::sleep(interval);
            match snapshot(source) {
                Ok(next) if next != digest => {
                    digest = next;
                    pending = Some(Instant::now());
                }
                Ok(_) => {}
                Err(e) => {
                    // Editors can rename an input between discovery and read.
                    if e.downcast_ref::<std::io::Error>()
                        .is_none_or(|e| e.kind() != std::io::ErrorKind::NotFound)
                    {
                        eprintln!("[watch] cannot read inputs: {e:#}");
                    }
                    continue;
                }
            }
            if pending.is_some_and(|time| time.elapsed() >= debounce) {
                break;
            }
        }
    }
}
