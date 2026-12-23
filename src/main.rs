//! Native command-line driver. All compiler invocations use argv directly.

mod cache;
mod fmt;
mod lsp;
mod pkg;
mod project;
mod repl;
mod watch;

use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand, ValueEnum};
use project::{Project, Unit};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, ExitStatus},
};

#[derive(Parser)]
#[command(
    name = "bloodpp",
    version,
    about = "Blood++ compiler and development tools",
    after_help = "Guide: https://github.com/nktkt/bloodpp"
)]
struct Cli {
    /// Path to the official Blood compiler
    #[arg(long, global = true, env = "BLOODPP_BLOOD")]
    blood: Option<PathBuf>,
    #[command(flatten)]
    cache: cache::Options,
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Create an application, library or workspace
    New {
        path: PathBuf,
        #[arg(long)]
        lib: bool,
        /// Create a workspace with members under packages/
        #[arg(long, conflicts_with_all=["lib","name"])]
        workspace: bool,
        #[arg(long)]
        name: Option<String>,
    },
    /// Translate a source file, stdin (-) or an entire package to Blood
    #[command(alias = "transpile")]
    Emit {
        source: PathBuf,
        /// Output file or a new package directory (default for files is stdout)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Write a UTF-8 byte-offset source map for a single input
        #[arg(long)]
        map: Option<PathBuf>,
    },
    /// Clear the incremental cache for one project or standalone file
    Clean {
        #[arg(default_value = ".")]
        source: PathBuf,
    },
    /// Check syntax, types, effects and ownership
    Check {
        #[arg(default_value = ".")]
        source: PathBuf,
    },
    /// Run the Blood linter on translated sources
    Lint {
        #[arg(default_value = ".")]
        source: PathBuf,
    },
    /// Run Blood tests from an isolated, translated package
    Test {
        #[arg(default_value = ".")]
        source: PathBuf,
        #[arg(short = 'k', long)]
        filter: Option<String>,
        #[arg(long)]
        list: bool,
        #[arg(long)]
        release: bool,
        /// Additional blood test flags, after --
        #[arg(last = true, allow_hyphen_values = true)]
        args: Vec<OsString>,
    },
    /// Build a native executable, library, WebAssembly module or LLVM IR
    Build {
        #[command(flatten)]
        build: BuildArgs,
        /// Destination path (default executable in target/bloodpp)
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long, value_enum, default_value = "exe")]
        emit: Format,
        /// Blood target triple
        #[arg(long)]
        target: Option<String>,
        /// Header output path for exported functions
        #[arg(long)]
        emit_header: Option<PathBuf>,
    },
    /// Compile and run, preserving the caller's working directory and stdio
    Run {
        #[command(flatten)]
        build: BuildArgs,
        /// Arguments for the compiled program, after --
        #[arg(last = true, allow_hyphen_values = true)]
        args: Vec<OsString>,
    },
    /// Format Blood++ sources in place or check their formatting
    Fmt(fmt::Options),
    /// Build and test on startup and after changes
    Watch(watch::Options),
    /// Manage dependencies and export Blood packages
    Pkg(pkg::Options),
    /// Evaluate Blood++ interactively or run a sequence of entries
    Repl(repl::Options),
    /// Start the Blood++ language server over standard input/output
    Lsp(lsp::Options),
    /// Print compiler versions and check the Blood installation
    Doctor,
}

#[derive(Args)]
struct BuildArgs {
    /// Standalone source file or package/workspace root
    #[arg(default_value = ".")]
    source: PathBuf,
    /// Use Blood's optimizing compiler
    #[arg(long, conflicts_with = "dev")]
    release: bool,
    /// Use the fast development compiler (default for executables)
    #[arg(long)]
    dev: bool,
    /// Fully qualified entry point, e.g. sample.main
    #[arg(long)]
    entry: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Format {
    Exe,
    Dylib,
    Cdylib,
    Staticlib,
    Ir,
}

fn resolve_blood(configured: Option<PathBuf>) -> PathBuf {
    if let Some(path) = configured {
        return if path.components().count() > 1 {
            std::path::absolute(&path).unwrap_or(path)
        } else {
            path
        };
    }
    if let Some(paths) = env::var_os("PATH")
        && let Some(found) = env::split_paths(&paths)
            .map(|dir| dir.join("blood"))
            .find(|file| file.is_file())
    {
        return std::path::absolute(&found).unwrap_or(found);
    }
    if let Some(home) = env::var_os("HOME") {
        let installed = PathBuf::from(home).join(".blood/bin/blood");
        if installed.is_file() {
            return installed;
        }
    }
    "blood".into()
}

fn status_code(status: ExitStatus) -> u8 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return (128 + signal).min(255) as u8;
        }
    }
    status.code().unwrap_or(1) as u8
}

fn ensure_parent(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    Ok(())
}

fn atomic_output(path: &Path, data: &[u8]) -> Result<()> {
    ensure_parent(path)?;
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(data)?;
    file.persist(path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

fn distinct(a: &Path, b: &Path) -> Result<()> {
    let abs = |p: &Path| -> Result<PathBuf> {
        let full = std::path::absolute(p)?;
        if full.exists() {
            return Ok(full.canonicalize()?);
        }
        if let Some(parent) = full.parent()
            && parent.exists()
            && let Some(file) = full.file_name()
        {
            return Ok(parent.canonicalize()?.join(file));
        }
        Ok(full)
    };
    ensure!(
        abs(a)? != abs(b)?,
        "input and output paths must differ: {}",
        a.display()
    );
    Ok(())
}

fn emit(source: &Path, output: Option<&Path>, map: Option<&Path>) -> Result<()> {
    if source.is_dir() {
        ensure!(map.is_none(), "--map accepts a single source file");
        let dir = output.context("specify -o <new directory> for a package")?;
        ensure!(!dir.exists(), "refusing to overwrite {}", dir.display());
        let project = Project::read(source)?;
        ensure_parent(dir)?;
        let parent = dir
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let temp = tempfile::tempdir_in(parent)?;
        project.stage(temp.path())?;
        fs::rename(temp.path(), dir)?;
        return Ok(());
    }
    let unit = if source == Path::new("-") {
        let mut input = String::new();
        io::stdin().read_to_string(&mut input)?;
        Unit::parse(Path::new("stdin.bpp"), input)?
    } else {
        Unit::read(source)?
    };
    if let Some(output) = output {
        distinct(output, source)?;
    }
    if let Some(map) = map {
        distinct(map, source)?;
        if let Some(output) = output {
            distinct(output, map)?;
        }
        atomic_output(map, &serde_json::to_vec_pretty(&unit.map())?)?;
    }
    match output {
        Some(path) => atomic_output(path, unit.generated.text.as_bytes()),
        None => Ok(io::stdout().write_all(unit.generated.text.as_bytes())?),
    }
}

struct Session {
    project: Project,
    store: cache::Store,
    compiler: PathBuf,
}

impl Session {
    fn open(source: &Path, compiler: PathBuf, options: &cache::Options) -> Result<Self> {
        let mut store = cache::Store::open(source, &compiler, options)?;
        let project = Project::load(source, &Default::default(), Some(&mut store))?;
        store.prune()?;
        let (written, removed) = project.stage(&store.path)?;
        if options.cache_stats {
            store.report(written, removed);
        }
        Ok(Self {
            project,
            store,
            compiler,
        })
    }

    fn command(&self, verb: &str) -> Command {
        let mut cmd = Command::new(&self.compiler);
        cmd.current_dir(&self.store.path)
            .env_remove("BLOOD_DB")
            .env_remove("BLOOD_STORE_BRANCH")
            .args(["--no-color", verb]);
        cmd
    }

    fn invoke(&self, cmd: &mut Command, quiet: bool) -> Result<u8> {
        let output = cmd.output().with_context(|| {
            format!(
                "cannot start {}. Install Blood 0.0.19 or pass --blood PATH",
                self.compiler.display()
            )
        })?;
        if !quiet || !output.status.success() {
            print!("{}", self.project.remap(&output.stdout, &self.store.path));
        }
        eprint!("{}", self.project.remap(&output.stderr, &self.store.path));
        Ok(status_code(output.status))
    }

    fn build(
        &self,
        build: &BuildArgs,
        path: &Path,
        format: Format,
        target: Option<String>,
        header: Option<PathBuf>,
        quiet: bool,
    ) -> Result<u8> {
        ensure!(
            !build.dev || (format == Format::Exe && target.is_none()),
            "--dev requires a native executable"
        );
        self.project.ensure_output(path)?;
        let mut cmd = self.command("build");
        if let Some(entry) = &build.entry {
            cmd.arg(entry);
        }
        if build.release || format != Format::Exe || target.is_some() {
            cmd.arg("--release");
        } else {
            cmd.arg("--dev");
        }
        if let Some(target) = target {
            cmd.args(["--target", &target]);
        }
        if let Some(header) = header {
            self.project.ensure_output(&header)?;
            distinct(&header, path)?;
            distinct(&header, &build.source)?;
            ensure_parent(&header)?;
            cmd.arg("--emit-header").arg(std::path::absolute(header)?);
        }
        if format != Format::Exe {
            cmd.args(["--emit", format.to_possible_value().unwrap().get_name()]);
        }
        ensure_parent(path)?;
        cmd.arg("-o").arg(std::path::absolute(path)?);
        self.invoke(&mut cmd, quiet)
    }
}

fn execute(cli: Cli) -> Result<u8> {
    let compiler = resolve_blood(cli.blood);
    match cli.command {
        Action::New {
            path,
            lib,
            name,
            workspace,
        } => project::create(&path, lib, name, workspace)?,
        Action::Emit {
            source,
            output,
            map,
        } => emit(&source, output.as_deref(), map.as_deref())?,
        Action::Clean { source } => cache::clean(&source, &cli.cache)?,
        Action::Fmt(opts) => return fmt::run(opts),
        Action::Pkg(opts) => return pkg::run(opts, &compiler),
        Action::Watch(opts) => return watch::run(opts, &compiler, &cli.cache),
        Action::Repl(opts) => return repl::run(opts, compiler),
        Action::Lsp(opts) => return lsp::run(compiler, opts),
        Action::Doctor => {
            println!(
                "bloodpp {}\nBlood executable: {}",
                env!("CARGO_PKG_VERSION"),
                compiler.display()
            );
            let result = Command::new(&compiler)
                .arg("--version")
                .output()
                .context("Blood is missing. Install Blood 0.0.19 or pass --blood PATH")?;
            ensure!(result.status.success(), "Blood version check failed");
            let version = String::from_utf8_lossy(&result.stdout);
            print!("{version}");
            if !version.contains("0.0.19") {
                eprintln!("warning: tested with Blood 0.0.19");
            }
        }
        Action::Check { ref source } | Action::Lint { ref source } => {
            let session = Session::open(source, compiler, &cli.cache)?;
            let verb = if matches!(cli.command, Action::Check { .. }) {
                "check"
            } else {
                "lint"
            };
            return session.invoke(&mut session.command(verb), false);
        }
        Action::Test {
            source,
            filter,
            list,
            release,
            args,
        } => {
            let session = Session::open(&source, compiler, &cli.cache)?;
            let mut cmd = session.command("test");
            if let Some(filter) = filter {
                cmd.args(["-k", &filter]);
            }
            if list {
                cmd.arg("--list");
            }
            if release {
                cmd.arg("--release");
            }
            return session.invoke(cmd.args(args), false);
        }
        Action::Build {
            build,
            output,
            emit,
            target,
            emit_header,
        } => {
            let session = Session::open(&build.source, compiler, &cli.cache)?;
            ensure!(
                emit == Format::Exe || output.is_some(),
                "use -o to name a library or IR output"
            );
            let path =
                output.unwrap_or_else(|| Path::new("target/bloodpp").join(&session.project.name));
            distinct(&path, &build.source)?;
            return session.build(&build, &path, emit, target, emit_header, false);
        }
        Action::Run { build, args } => {
            let session = Session::open(&build.source, compiler, &cli.cache)?;
            let bin = tempfile::tempdir()?;
            let exe = bin.path().join("bloodpp-program");
            let code = session.build(&build, &exe, Format::Exe, None, None, true)?;
            if code != 0 {
                return Ok(code);
            }
            drop(session);
            return Ok(status_code(
                Command::new(exe)
                    .args(args)
                    .status()
                    .context("cannot execute compiled program")?,
            ));
        }
    }
    Ok(0)
}

fn main() -> ExitCode {
    match execute(Cli::parse()) {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("bloodpp: {err:#}");
            ExitCode::FAILURE
        }
    }
}
