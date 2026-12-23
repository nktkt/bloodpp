//! Each accepted entry is checked by Blood. Retained state is reconstructed
//! inside a function without host services. Service calls run in a separate
//! one-shot main and never become part of the state replay.
use crate::{cache::Store, project::Project, status_code};
use anyhow::{Context, Result, bail, ensure};
use bloodpp::{Fragment, SymbolKind, default_numbers, fragment, outline};
use clap::Args;
use regex::Regex;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, IsTerminal, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::LazyLock,
};

const HELP: &str = "\
Enter an expression, binding, statement, class or function. Close brackets to finish a multiline entry.
:type EXPR     Check the inferred type without executing the expression
:exec CODE     Execute a statement once, with host services
:load FILE     Start from declarations in a source file (main becomes repl_main)
:show          Print accepted declarations and state
:undo          Remove the last retained entry
:cancel        Discard unfinished input
:reset         Clear the session
:quit          End the session (also :q or EOF)
:help          Show this text";

#[derive(Args)]
pub struct Options {
    /// Start with declarations from a source file
    file: Option<PathBuf>,
    /// Evaluate one entry and exit (repeat for a sequence)
    #[arg(
        short = 'e',
        long = "eval",
        value_name = "CODE",
        allow_hyphen_values = true
    )]
    entries: Vec<String>,
    /// Suppress the welcome message and prompts
    #[arg(short, long)]
    quiet: bool,
}

#[derive(Clone)]
struct Cell {
    kind: Fragment,
    text: String,
}

#[derive(Default)]
struct History {
    base: String,
    cells: Vec<Cell>,
}

impl History {
    fn parts(&self) -> (String, String) {
        let mut defs = if self.base.is_empty() {
            "namespace shell\n".to_owned()
        } else {
            self.base.clone()
        };
        let mut state = String::new();
        for cell in &self.cells {
            match cell.kind {
                Fragment::Declaration => {
                    defs.push_str(&cell.text);
                    defs.push('\n');
                }
                Fragment::Expression => {
                    state.push_str(&format!("let _ = std.text.show((\n{}\n))\n", cell.text))
                }
                _ => {
                    state.push_str(&cell.text);
                    state.push('\n');
                }
            }
        }
        (defs, state)
    }

    fn program(&self, cell: &Cell, mode: Mode) -> String {
        let (mut defs, mut state) = self.parts();
        let body = &cell.text;
        if mode == Mode::Type {
            return format!(
                "{defs}\npriv struct BloodppTypeProbe {{}}\npub fn main() {SERVICES} {{\n{state}let bloodpp_inferred = (\n{body}\n)\nlet _: BloodppTypeProbe = bloodpp_inferred\n}}\n"
            );
        }
        match cell.kind {
            Fragment::Declaration => {
                defs.push_str(body);
                defs.push('\n');
            }
            Fragment::Statement => {
                state.push_str(body);
                state.push('\n');
            }
            Fragment::Expression => {
                let expr = format!("std.text.show((\n{body}\n))");
                if mode == Mode::Replay {
                    defs.push_str(&format!(
                        "\npriv fn bloodpp_cell() -> str {{\n{state}{expr}\n}}\n"
                    ));
                    state = "let bloodpp_display = bloodpp_cell()\n".to_owned();
                } else {
                    state.push_str(&format!("let bloodpp_display = {expr}\n"));
                }
                state.push_str("if bloodpp_display != \"()\" { std.sys.Stdio.write_out(\"$bloodpp_display\\n\")? }\n");
            }
            _ => {}
        }
        let services = if mode == Mode::Once || cell.kind == Fragment::Expression {
            SERVICES
        } else {
            ""
        };
        format!("{defs}\npub fn main() {services} {{\n{state}}}\n")
    }
}

const SERVICES: &str = "needs { std.sys.Stdio, std.sys.Env, std.sys.Fs, std.sys.Clock, std.sys.Random } fails { std.sys.IoError }";

#[derive(Clone, Copy, Eq, PartialEq)]
enum Mode {
    Replay,
    Once,
    Type,
}

struct Shell {
    compiler: PathBuf,
    store: Store,
    history: History,
    terminal: bool,
}

impl Shell {
    fn command(&self, verb: &str) -> Command {
        let mut command = Command::new(&self.compiler);
        command
            .current_dir(&self.store.path)
            .env_remove("BLOOD_DB")
            .env_remove("BLOOD_STORE_BRANCH")
            .args(["--no-color", verb]);
        command
    }

    fn check(&self, source: String) -> Result<(Project, Option<String>)> {
        let input = Path::new("<repl>.bpp");
        let project = Project::load(input, &BTreeMap::from([(input.to_owned(), source)]), None)?;
        project.stage(&self.store.path)?;
        let out = self
            .command("check")
            .output()
            .with_context(|| format!("cannot start {}", self.compiler.display()))?;
        let failure = (!out.status.success()).then(|| {
            format!(
                "{}{}",
                project.remap(&out.stdout, &self.store.path),
                project.remap(&out.stderr, &self.store.path)
            )
        });
        Ok((project, failure))
    }

    fn execute(&self, project: &Project) -> Result<()> {
        let exe = self.store.path.parent().unwrap().join("repl-program");
        let out = self
            .command("build")
            .args(["--dev", "-o"])
            .arg(&exe)
            .output()?;
        ensure!(
            out.status.success(),
            "{}{}",
            project.remap(&out.stdout, &self.store.path),
            project.remap(&out.stderr, &self.store.path)
        );
        let mut command = Command::new(exe);
        if !self.terminal {
            command.stdin(Stdio::null());
        }
        let status = command.status()?;
        ensure!(
            status.success(),
            "entry exited with status {}",
            status_code(status)
        );
        Ok(())
    }

    fn load(&mut self, path: &Path) -> Result<()> {
        let mut text =
            fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        let symbols = outline(&text)
            .map_err(|e| anyhow::anyhow!(e.display(&path.display().to_string(), &text)))?;
        if let Some(main) = symbols
            .iter()
            .find(|s| s.kind == SymbolKind::Function && s.name == "main")
        {
            text.replace_range(main.name_span.clone(), "repl_main");
        }
        if !text
            .lines()
            .any(|line| line.trim_start().starts_with("namespace "))
        {
            text.insert_str(0, "namespace shell\n");
        }
        text.push('\n');
        let history = History {
            base: text,
            cells: vec![],
        };
        let empty = Cell {
            kind: Fragment::Empty,
            text: String::new(),
        };
        let (_, error) = self.check(history.program(&empty, Mode::Replay))?;
        if let Some(error) = error {
            bail!("{}", error.trim_end());
        }
        self.history = history;
        Ok(())
    }

    fn evaluate(&mut self, mut cell: Cell, mut mode: Mode) -> Result<()> {
        static TYPE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"expected `(?:[\w.]+\.)?BloodppTypeProbe`, found `([^`]+)`").unwrap()
        });
        let mut annotated = false;
        loop {
            let (project, error) = self.check(self.history.program(&cell, mode))?;
            if let Some(message) = error {
                if message.contains("untyped_literal") && !annotated {
                    annotated = true;
                    let numbers =
                        default_numbers(&cell.text).map_err(|e| anyhow::anyhow!(e.message))?;
                    if numbers != cell.text {
                        cell.text = numbers;
                        continue;
                    }
                }
                if mode == Mode::Type
                    && let Some(caps) = TYPE.captures(&message)
                {
                    println!("{}", &caps[1]);
                    return Ok(());
                }
                if mode == Mode::Replay
                    && cell.kind != Fragment::Declaration
                    && (message.contains("service_wiring")
                        || message.contains("unhandled_failure")
                        || message.contains("failure_not_declared"))
                {
                    mode = Mode::Once;
                    continue;
                }
                bail!("{}", message.trim_end());
            }
            ensure!(
                mode != Mode::Type,
                "could not infer the type of this expression"
            );
            if cell.kind != Fragment::Declaration {
                self.execute(&project)?;
            }
            if mode == Mode::Replay {
                self.history.cells.push(cell);
            }
            return Ok(());
        }
    }

    fn submit(&mut self, entry: &str) -> Result<bool> {
        let text = entry.trim();
        if let Some(command) = text.strip_prefix(':') {
            let (name, arg) = command
                .split_once(char::is_whitespace)
                .map_or((command, ""), |(a, b)| (a, b.trim()));
            match name {
                "quit" | "q" => return Ok(false),
                "help" | "h" => println!("{HELP}"),
                "reset" => self.history = History::default(),
                "cancel" => {}
                "undo" => {
                    self.history.cells.pop();
                }
                "show" => {
                    print!("{}", self.history.base);
                    for cell in &self.history.cells {
                        println!("{}", cell.text);
                    }
                }
                "load" => {
                    ensure!(!arg.is_empty(), "usage: :load FILE");
                    self.load(Path::new(arg))?;
                }
                "exec" | "type" => {
                    ensure!(!arg.is_empty(), "usage: :{name} CODE");
                    let (kind, mode) = if name == "type" {
                        (Fragment::Expression, Mode::Type)
                    } else {
                        (Fragment::Statement, Mode::Once)
                    };
                    self.evaluate(
                        Cell {
                            kind,
                            text: arg.to_owned(),
                        },
                        mode,
                    )?;
                }
                _ => bail!("unknown command :{name}. Try :help"),
            }
        } else {
            let kind = fragment(text).map_err(|e| anyhow::anyhow!(e.display("<repl>", text)))?;
            match kind {
                Fragment::More => bail!("incomplete input"),
                Fragment::Empty => {}
                _ => self.evaluate(
                    Cell {
                        kind,
                        text: text.to_owned(),
                    },
                    Mode::Replay,
                )?,
            }
        }
        Ok(true)
    }
}

pub fn run(opts: Options, compiler: PathBuf) -> Result<u8> {
    let terminal = io::stdin().is_terminal() && opts.entries.is_empty();
    let mut shell = Shell {
        compiler,
        store: Store::temporary()?,
        history: History::default(),
        terminal,
    };
    if let Some(path) = opts.file {
        shell.load(&path)?;
    }
    if !opts.entries.is_empty() {
        for entry in opts.entries {
            if !shell.submit(&entry)? {
                break;
            }
        }
        return Ok(0);
    }
    let prompt = terminal && !opts.quiet;
    if prompt {
        println!(
            "Blood++ {}  (:help for commands, :quit to exit)",
            env!("CARGO_PKG_VERSION")
        );
    }
    let mut line = String::new();
    let mut failed = false;
    let mut input = io::stdin().lock();
    loop {
        if prompt {
            print!("{}", if line.is_empty() { "bpp> " } else { "...> " });
            io::stdout().flush()?;
        }
        let start = line.len();
        if input.read_line(&mut line)? == 0 {
            ensure!(line.trim().is_empty(), "incomplete input");
            break;
        }
        if start > 0 && matches!(line[start..].trim(), ":cancel" | ":reset" | ":q" | ":quit") {
            line.drain(..start);
        }
        if !line.trim_start().starts_with(':') && matches!(fragment(&line), Ok(Fragment::More)) {
            continue;
        }
        match shell.submit(&line) {
            Ok(false) => break,
            Ok(true) => {}
            Err(err) => {
                eprintln!("bloodpp: {err:#}");
                failed = true;
            }
        }
        line.clear();
    }
    Ok(u8::from(failed && !terminal))
}
