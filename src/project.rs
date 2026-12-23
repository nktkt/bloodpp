//! Build an isolated Blood package without writing generated files into the
//! input project. Keep each unit's original text and map for diagnostics.

use anyhow::{Context, Result, bail, ensure};
use bloodpp::{Generated, compile, entry_point, line_col};
use regex::{Captures, Regex};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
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

    pub fn location(&self, row: usize, column: usize) -> Option<(usize, usize)> {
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

pub fn extension(path: &Path) -> &str {
    path.extension().and_then(|s| s.to_str()).unwrap_or("")
}

pub struct Project {
    pub name: String,
    pub units: BTreeMap<PathBuf, Unit>,
    assets: Vec<(PathBuf, PathBuf)>,
    manifest: Option<String>,
}

fn ignored(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "target" | "node_modules" | "__pycache__")
}

/// A single view of the input tree for build, watch, fmt and the language server.
/// Never follow links found while traversing a directory.
pub fn files(input: &Path) -> Result<Vec<PathBuf>> {
    fn visit(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_name().to_str().is_none_or(ignored) {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_dir() {
                visit(&path, out)?;
            } else if kind.is_file()
                && matches!(
                    extension(&path),
                    "bloodpp"
                        | "bpp"
                        | "blood"
                        | "lock"
                        | "c"
                        | "h"
                        | "cpp"
                        | "hpp"
                        | "s"
                        | "S"
                        | "a"
                        | "m"
                        | "mm"
                )
            {
                out.push(path);
            }
        }
        Ok(())
    }
    if !input.is_dir() {
        return Ok(vec![input.to_owned()]);
    }
    let mut out = vec![];
    visit(input, &mut out)?;
    out.sort();
    Ok(out)
}

impl Project {
    pub fn read(input: &Path) -> Result<Self> {
        Self::load(input, &BTreeMap::new(), None)
    }

    pub fn load(
        input: &Path,
        overlays: &BTreeMap<PathBuf, String>,
        mut cache: Option<&mut crate::cache::Store>,
    ) -> Result<Self> {
        ensure!(
            input.exists() || overlays.contains_key(input),
            "{} does not exist",
            input.display()
        );
        let abs = input.canonicalize().unwrap_or_else(|_| input.to_path_buf());
        let package = input.is_dir();
        let name = if package {
            abs.file_name()
        } else {
            abs.file_stem()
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
        let mut paths = files(input)?;
        if package {
            ensure!(
                input.join("package.blood").is_file() || input.join("workspace.blood").is_file(),
                "{} has no package.blood or workspace.blood. Pass a source file or run 'bloodpp new <dir>'.",
                input.display()
            );
            for path in overlays.keys() {
                if let Ok(relative) = path.strip_prefix(input)
                    && relative
                        .iter()
                        .all(|name| name.to_str().is_some_and(|n| !ignored(n)))
                {
                    paths.push(path.clone());
                }
            }
            paths.sort();
            paths.dedup();
        }
        for path in paths {
            let relative = if package {
                path.strip_prefix(input)?
            } else {
                Path::new("main.blood")
            };
            if package && !matches!(extension(&path), "bloodpp" | "bpp" | "blood") {
                project.assets.push((path.clone(), relative.to_owned()));
                continue;
            }
            let dest = relative.with_extension("blood");
            ensure!(
                !project.units.contains_key(&dest),
                "multiple files would generate {}",
                dest.display()
            );
            ensure!(
                extension(relative) == "blood"
                    || !matches!(
                        dest.file_name().and_then(|n| n.to_str()),
                        Some("workspace.blood" | "package.blood")
                    ),
                "reserved manifest filename {}",
                dest.display()
            );
            let source = match overlays.get(&path) {
                Some(text) => text.clone(),
                None => fs::read_to_string(&path)
                    .with_context(|| format!("cannot read {} as UTF-8", path.display()))?,
            };
            let unit = if let Some(cache) = &mut cache
                && matches!(extension(&path), "bpp" | "bloodpp")
            {
                cache.translate(&path, source)?
            } else {
                Unit::parse(&path, source)?
            };
            if !package {
                let (package, entry) = entry_point(&unit.generated).map_err(|e| {
                    anyhow::anyhow!(e.display(&input.display().to_string(), &unit.source))
                })?;
                project.manifest = Some(format!(
                    "Package {{ name: {package:?}, entry: {entry:?} }}\n"
                ));
            }
            project.units.insert(dest, unit);
        }
        Ok(project)
    }

    pub fn ensure_output(&self, path: &Path) -> Result<()> {
        if path.exists() {
            for unit in self.units.values() {
                super::distinct(&unit.path, path)?;
            }
            for (asset, _) in &self.assets {
                super::distinct(asset, path)?;
            }
        }
        Ok(())
    }

    /// Synchronize the source mirror without touching unchanged file mtimes.
    /// The official compiler owns its .blood store, including object files.
    pub fn stage(&self, dir: &Path) -> Result<(usize, usize)> {
        let mut expected = BTreeSet::new();
        let mut parents = BTreeSet::new();
        for path in self
            .units
            .keys()
            .map(PathBuf::as_path)
            .chain(self.assets.iter().map(|(_, rel)| rel.as_path()))
            .chain(self.manifest.iter().map(|_| Path::new("package.blood")))
        {
            expected.insert(path);
            parents.extend(path.ancestors().skip(1));
        }
        ensure!(
            expected.is_disjoint(&parents),
            "generated path collides with a directory"
        );
        let removed = prune(dir, Path::new(""), &expected, &parents)?;
        let mut written = 0;
        let mut existing = BTreeSet::new();
        let mut sync = |relative: &Path, bytes: &[u8]| -> Result<()> {
            let path = dir.join(relative);
            if fs::read(&path).ok().as_deref() != Some(bytes) {
                super::atomic_output(&path, bytes)?;
                written += 1;
            }
            ensure!(
                existing.insert(path.canonicalize()?),
                "generated path collision: {}",
                relative.display()
            );
            Ok(())
        };
        for (relative, unit) in &self.units {
            sync(relative, unit.generated.text.as_bytes())?;
        }
        for (src, relative) in &self.assets {
            sync(relative, &fs::read(src)?)?;
        }
        if let Some(manifest) = &self.manifest {
            sync(Path::new("package.blood"), manifest.as_bytes())?;
        }
        Ok((written, removed))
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

fn prune(
    root: &Path,
    dir: &Path,
    expected: &BTreeSet<&Path>,
    parents: &BTreeSet<&Path>,
) -> Result<usize> {
    let mut removed = 0;
    for entry in fs::read_dir(root.join(dir))? {
        let entry = entry?;
        let name = entry.file_name();
        let rel = dir.join(&name);
        let ft = entry.file_type()?;
        if ft.is_dir() {
            if name == ".blood" {
                continue;
            }
            removed += prune(root, &rel, expected, parents)?;
            if !parents.contains(rel.as_path()) {
                fs::remove_dir_all(entry.path())?;
            }
        } else if !ft.is_file() || !expected.contains(rel.as_path()) {
            fs::remove_file(entry.path())?;
            removed += 1;
        }
    }
    Ok(removed)
}

pub fn create(path: &Path, lib: bool, name: Option<String>, workspace: bool) -> Result<()> {
    let name = name.unwrap_or_else(|| {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .replace('-', "_")
    });
    ensure!(
        workspace
            || (!name.is_empty()
                && name.starts_with(|c: char| c.is_ascii_lowercase())
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit())),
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
    fs::write(
        tmp.path().join(".gitignore"),
        ".blood/\n.bloodpp/\ntarget/\n",
    )?;
    if workspace {
        fs::create_dir(tmp.path().join("packages"))?;
        fs::write(
            tmp.path().join("workspace.blood"),
            "Workspace {\n    toolchain: \"0.0.19\"\n    members: [\"packages/*\"]\n}\n",
        )?;
        fs::rename(tmp.path(), path)?;
        println!(
            "Created workspace in {}. Add packages under packages/.",
            path.display()
        );
        return Ok(());
    }
    // Blood only accepts a toolchain pin on a root manifest.
    let pin = if parent
        .canonicalize()?
        .ancestors()
        .any(|dir| dir.join("workspace.blood").is_file())
    {
        ""
    } else {
        "    toolchain: \"0.0.19\"\n"
    };
    let entry = if lib {
        String::new()
    } else {
        format!("    entry: \"{name}.main\"\n")
    };
    fs::write(
        tmp.path().join("package.blood"),
        format!("Package {{\n    name: \"{name}\"\n    version: \"0.1.0\"\n{pin}{entry}}}\n"),
    )?;
    let base = include_str!("../templates/base.bpp").replace("__PACKAGE__", &name);
    let body = if lib {
        base
    } else {
        base + "\n" + include_str!("../templates/entry.bpp")
    };
    fs::write(
        tmp.path().join(if lib { "lib.bpp" } else { "main.bpp" }),
        body,
    )?;
    fs::rename(tmp.path(), path)?;
    println!("Created {} in {}", name, path.display());
    Ok(())
}
