//! File I/O for the formatter. Validate the entire selection before writing.
use crate::project::{extension, files};
use anyhow::{Context, Result, ensure};
use bloodpp::format_source;
use clap::Args;
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Args)]
pub struct Options {
    /// Source files, directories (recursive) or - for standard input
    #[arg(default_value = ".")]
    paths: Vec<PathBuf>,
    /// List unformatted paths and exit with status 1 without modifying them
    #[arg(long, conflicts_with = "stdout")]
    check: bool,
    /// Print a single formatted file without writing it
    #[arg(long)]
    stdout: bool,
}

pub fn run(opts: Options) -> Result<u8> {
    let stdin = Path::new("-");
    if opts.paths.iter().any(|s| s == stdin) {
        ensure!(
            opts.paths.len() == 1,
            "stdin cannot be mixed with file arguments"
        );
        let mut source = String::new();
        io::stdin().read_to_string(&mut source)?;
        let formatted =
            format_source(&source).map_err(|e| anyhow::anyhow!(e.display("stdin", &source)))?;
        if opts.check {
            return Ok(u8::from(source != formatted));
        }
        io::stdout().write_all(formatted.as_bytes())?;
        return Ok(0);
    }
    let mut seen = BTreeSet::new();
    let mut paths = Vec::new();
    for input in opts.paths {
        if !input.is_dir() {
            ensure!(
                matches!(extension(&input), "bpp" | "bloodpp"),
                "expected .bpp or .bloodpp input: {}",
                input.display()
            );
        }
        for path in files(&input)? {
            if matches!(extension(&path), "bpp" | "bloodpp")
                && seen.insert(
                    path.canonicalize()
                        .with_context(|| format!("cannot open {}", path.display()))?,
                )
            {
                ensure!(
                    !path.is_symlink() || opts.check || opts.stdout,
                    "refusing to replace symbolic link {}",
                    path.display()
                );
                paths.push(path);
            }
        }
    }
    ensure!(
        !opts.stdout || paths.len() == 1,
        "--stdout expects exactly one file"
    );
    let mut pending = Vec::new();
    for path in paths {
        let source =
            fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
        let formatted = format_source(&source)
            .map_err(|e| anyhow::anyhow!(e.display(&path.display().to_string(), &source)))?;
        if opts.stdout {
            io::stdout().write_all(formatted.as_bytes())?;
            return Ok(0);
        }
        if source != formatted {
            pending.push((path, source, formatted));
        }
    }
    if opts.check {
        for (path, _, _) in &pending {
            println!("{}", path.display());
        }
        return Ok(u8::from(!pending.is_empty()));
    }
    for (path, original, formatted) in pending {
        let permissions = fs::metadata(&path)?.permissions();
        ensure!(
            !permissions.readonly(),
            "read-only file: {}",
            path.display()
        );
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(formatted.as_bytes())?;
        temp.as_file().set_permissions(permissions)?;
        ensure!(
            fs::read_to_string(&path)? == original,
            "changed while formatting: {}",
            path.display()
        );
        temp.persist(&path)?;
        println!("Formatted {}", path.display());
    }
    Ok(0)
}
