//! Dependency operations intentionally run at the real manifest. Blood owns
//! resolution, the lockfile format, capability checks and its download cache.
use crate::{emit, status_code};
use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Args)]
pub struct Options {
    /// Package or workspace directory to operate in
    #[arg(short = 'C', long, default_value = ".", global = true)]
    project: PathBuf,
    /// Request machine-readable output from Blood
    #[arg(long, global = true)]
    json: bool,
    /// Use only dependencies already available locally
    #[arg(long, global = true)]
    offline: bool,
    #[command(subcommand)]
    operation: Operation,
}

#[derive(Subcommand)]
enum Operation {
    /// Add a first-party, Git or local workspace dependency
    Add {
        /// e.g. csv, github:owner/project@v1.0.0 or ../lib
        source: String,
        /// Dependency name (use this when the directory and package differ)
        #[arg(long)]
        name: Option<String>,
        /// Add to test_deps
        #[arg(long)]
        test: bool,
        /// Subdirectory of a Git repository
        #[arg(long)]
        path: Option<String>,
        /// Pin a Git tag
        #[arg(long, group = "revision")]
        tag: Option<String>,
        /// Track a Git branch
        #[arg(long, group = "revision")]
        branch: Option<String>,
        /// Pin a Git revision
        #[arg(long, group = "revision")]
        rev: Option<String>,
        #[arg(long)]
        hash: Option<String>,
        /// Grant capabilities explicitly (repeatable)
        #[arg(long)]
        caps: Vec<String>,
        #[arg(long)]
        allow_ffi: bool,
        #[arg(long)]
        allow_callback: Vec<String>,
        /// Preview changes without saving them
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove a dependency
    #[command(visible_alias = "rm")]
    Remove {
        name: String,
        #[arg(long)]
        test: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Update all dependencies or one named package
    Update {
        name: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Resolve dependencies and write package.lock
    Lock,
    /// Download and verify locked dependencies
    #[command(visible_alias = "install")]
    Fetch,
    /// Show the dependency paths leading to a package
    Why { name: String },
    /// Inspect a dependency and its capabilities
    Info { name: String },
    /// Export a plain Blood source package into a new directory
    Export { output: PathBuf },
}

pub fn run(options: Options, compiler: &Path) -> Result<u8> {
    let Options {
        project,
        json,
        offline,
        operation,
    } = options;
    ensure!(project.is_dir(), "no such directory: {}", project.display());
    if let Operation::Export { output } = operation {
        ensure!(
            !json,
            "--json is only available for Blood package operations"
        );
        emit(&project, Some(&output), None)?;
        return Ok(0);
    }
    let mut cmd = Command::new(compiler);
    cmd.current_dir(project).arg("--no-color");
    if json {
        cmd.arg("--json");
    }
    cmd.arg("pkg");
    let network = matches!(
        operation,
        Operation::Add { .. } | Operation::Update { .. } | Operation::Lock | Operation::Fetch
    );
    match operation {
        Operation::Add {
            source,
            name,
            test,
            path,
            tag,
            branch,
            rev,
            hash,
            caps,
            allow_ffi,
            allow_callback,
            dry_run,
        } => {
            cmd.args(["add", &source]);
            for (flag, value) in [
                ("--name", name),
                ("--path", path),
                ("--tag", tag),
                ("--branch", branch),
                ("--rev", rev),
                ("--hash", hash),
            ] {
                if let Some(value) = value {
                    cmd.arg(format!("{flag}={value}"));
                }
            }
            for cap in caps {
                cmd.arg(format!("--caps={cap}"));
            }
            for callback in allow_callback {
                cmd.arg(format!("--allow-callback={callback}"));
            }
            if allow_ffi {
                cmd.arg("--allow-ffi");
            }
            if test {
                cmd.arg("--test");
            }
            if dry_run {
                cmd.arg("--dry-run");
            }
        }
        Operation::Remove {
            name,
            test,
            dry_run,
        } => {
            cmd.args(["remove", &name]);
            if test {
                cmd.arg("--test");
            }
            if dry_run {
                cmd.arg("--dry-run");
            }
        }
        Operation::Update { name, dry_run } => {
            cmd.arg("update").args(name);
            if dry_run {
                cmd.arg("--dry-run");
            }
        }
        Operation::Lock => {
            cmd.arg("lock");
        }
        Operation::Fetch => {
            cmd.arg("fetch");
        }
        Operation::Why { name } => {
            cmd.args(["why", &name]);
        }
        Operation::Info { name } => {
            cmd.args(["info", &name]);
        }
        Operation::Export { .. } => unreachable!(),
    }
    if offline && network {
        cmd.arg("--offline");
    }
    Ok(status_code(cmd.status().with_context(|| {
        format!("cannot start {}", compiler.display())
    })?))
}
