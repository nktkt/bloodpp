//! Build an isolated Blood package without writing generated files into the
//! input project. Keep each unit's original text and map for diagnostics.

use anyhow::{Context, Result, bail, ensure};
use bloodpp::{Generated, compile, entry_point, line_col};
use regex::{Captures, Regex};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

pub struct Unit {
    pub path: PathBuf,
    pub source: String,
    pub generated: Generated,
}

impl Unit {
    pub fn read(path: &Path) -> Result<Self> {
        let source = fs::read_to_string(path)
            .with_context(|| format!("cannot read {} as UTF-8", path.display()))?;
        Self::parse(path, source)
    }

    pub fn parse(path: &Path, source: String) -> Result<Self> {
        let generated = match extension(path) {
            "blood" => Generated::identity(source.clone()),
            "bloodpp" | "bpp" => compile(&source)
                .map_err(|e| anyhow::anyhow!(e.display(&path.display().to_string(), &source)))?,
            _ => bail!(
                "expected a .bpp, .bloodpp or .blood file, got {}",
                path.display()
            ),
        };
        Ok(Self {
            path: path.to_owned(),
            source,
            generated,
        })
    }

    pub fn map(&self) -> Value {
        let spans: Vec<_> = self
            .generated
            .segments
            .iter()
            .map(|s| json!({"generated": s.generated, "original": s.original, "copied": s.copied}))
            .collect();
        json!({"version": 1, "source": self.path, "unit": "utf8-byte", "segments": spans})
    }

    fn location(&self, row: usize, column: usize) -> Option<(usize, usize)> {
        let mut lines = self.generated.text.split_inclusive('\n');
        let before = lines
            .by_ref()
            .take(row.checked_sub(1)?)
            .map(str::len)
            .sum::<usize>();
        let line = lines.next()?;
        let relative = line
            .char_indices()
            .nth(column.checked_sub(1)?)
            .map_or(line.len(), |v| v.0);
        let offset = self.generated.original_offset(before + relative);
        Some(line_col(&self.source, offset))
    }
}

fn extension(path: &Path) -> &str {
    path.extension().and_then(|s| s.to_str()).unwrap_or("")
}

pub struct Project {
    pub name: String,
    units: BTreeMap<PathBuf, Unit>,
    assets: Vec<(PathBuf, PathBuf)>,
    manifest: Option<String>,
}

impl Project {
    pub fn read(input: &Path) -> Result<Self> {
        ensure!(input.exists(), "{} does not exist", input.display());
        let abs = input.canonicalize()?;
        let name = if input.is_file() {
            abs.file_stem()
        } else {
            abs.file_name()
        }
        .and_then(|s| s.to_str())
        .unwrap_or("app")
        .to_owned();
        let mut project = Self {
            name,
            units: BTreeMap::new(),
            assets: Vec::new(),
            manifest: None,
        };
        if input.is_dir() {
            ensure!(
                input.join("package.blood").is_file() || input.join("workspace.blood").is_file(),
                "{} has no package.blood or workspace.blood. Pass a source file or run 'bloodpp new <dir>'.",
                input.display()
            );
            project.visit(input, Path::new(""))?;
        } else {
            let unit = Unit::read(input)?;
            let (package, entry) = entry_point(&unit.generated).map_err(|e| {
                anyhow::anyhow!(e.display(&input.display().to_string(), &unit.source))
            })?;
            project.manifest = Some(format!(
                "Package {{ name: {package:?}, entry: {entry:?} }}\n"
            ));
            project.units.insert("main.blood".into(), unit);
        }
        Ok(project)
    }

    fn visit(&mut self, root: &Path, dir: &Path) -> Result<()> {
        let mut files = fs::read_dir(root.join(dir))?.collect::<std::io::Result<Vec<_>>>()?;
        files.sort_by_key(|f| f.file_name());
        for entry in files {
            let filename = entry.file_name();
            let Some(name) = filename.to_str() else {
                continue;
            };
            if name.starts_with('.') || matches!(name, "target" | "node_modules" | "__pycache__") {
                continue;
            }
            let relative = dir.join(&filename);
            let ft = entry.file_type()?;
            if ft.is_dir() {
                self.visit(root, &relative)?;
            } else if ft.is_file() {
                let path = root.join(&relative);
                match extension(&relative) {
                    "bloodpp" | "bpp" | "blood" => {
                        let dest = relative.with_extension("blood");
                        ensure!(
                            !self.units.contains_key(&dest),
                            "multiple files would generate {}",
                            dest.display()
                        );
                        ensure!(
                            extension(&relative) == "blood"
                                || !matches!(
                                    dest.file_name().and_then(|n| n.to_str()),
                                    Some("workspace.blood" | "package.blood")
                                ),
                            "reserved manifest filename {}",
                            dest.display()
                        );
                        self.units.insert(dest, Unit::read(&path)?);
                    }
                    "lock" | "c" | "h" | "cpp" | "hpp" | "s" | "S" | "a" | "m" | "mm" => {
                        self.assets.push((path, relative));
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    pub fn ensure_output(&self, path: &Path) -> Result<()> {
        if path.exists() {
            for unit in self.units.values() {
                super::distinct(&unit.path, path)?;
            }
        }
        Ok(())
    }

    pub fn stage(&self, dir: &Path) -> Result<()> {
        for (relative, unit) in &self.units {
            let path = dir.join(relative);
            ensure!(
                !path.exists(),
                "generated path collision: {}",
                relative.display()
            );
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, &unit.generated.text)?;
        }
        for (src, relative) in &self.assets {
            let path = dir.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(src, path)?;
        }
        if let Some(manifest) = &self.manifest {
            fs::write(dir.join("package.blood"), manifest)?;
        }
        Ok(())
    }

    /// Blood 0.0.19 prints locations twice, followed by a source excerpt.
    /// Replace both the coordinates and the excerpt, including multiline expansions.
    pub fn remap(&self, bytes: &[u8], dir: &Path) -> String {
        static LOCATION: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"([^\s()]+\.blood):(\d+):(\d+)").unwrap());
        static EXCERPT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\d+ \| ").unwrap());
        let text = String::from_utf8_lossy(bytes).replace(&format!("{}/", dir.display()), "");
        let mut result = String::new();
        let mut excerpt = None;
        for line in text.split_inclusive('\n') {
            if EXCERPT.is_match(line)
                && let Some((row, original)) = excerpt.take()
            {
                result.push_str(&format!("{row} | {original}\n"));
                continue;
            }
            let line = LOCATION.replace_all(line, |caps: &Captures<'_>| {
                let Some(unit) = self.units.get(Path::new(&caps[1])) else {
                    return caps[0].to_owned();
                };
                let Some((row, col)) =
                    unit.location(caps[2].parse().unwrap_or(0), caps[3].parse().unwrap_or(0))
                else {
                    return caps[0].to_owned();
                };
                if line.trim_start().starts_with("-->") {
                    excerpt = Some((row, unit.source.lines().nth(row - 1).unwrap_or("")));
                }
                format!("{}:{row}:{col}", unit.path.display())
            });
            result.push_str(&line);
        }
        result
    }
}

pub fn create(path: &Path, lib: bool, name: Option<String>) -> Result<()> {
    let name = name.unwrap_or_else(|| {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .replace('-', "_")
    });
    ensure!(
        !name.is_empty()
            && name.starts_with(|c: char| c.is_ascii_lowercase())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit()),
        "package name should match [a-z][a-z0-9_]*. Use --name to override it"
    );
    ensure!(
        !path.exists(),
        "refusing to overwrite existing path {}",
        path.display()
    );
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let tmp = tempfile::tempdir_in(parent)?;
    let entry = if lib {
        String::new()
    } else {
        format!("    entry: \"{name}.main\"\n")
    };
    fs::write(
        tmp.path().join("package.blood"),
        format!(
            "Package {{\n    name: \"{name}\"\n    version: \"0.1.0\"\n    toolchain: \"0.0.19\"\n{entry}}}\n"
        ),
    )?;
    fs::write(
        tmp.path().join(".gitignore"),
        ".blood/\n.bloodpp/\ntarget/\n",
    )?;
    let base = include_str!("../templates/base.bpp").replace("__PACKAGE__", &name);
    let body = if lib {
        base
    } else {
        base + include_str!("../templates/entry.bpp")
    };
    fs::write(
        tmp.path().join(if lib { "lib.bpp" } else { "main.bpp" }),
        body,
    )?;
    fs::rename(tmp.path(), path)?;
    println!("Created {} in {}", name, path.display());
    Ok(())
}
