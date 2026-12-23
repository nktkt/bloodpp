//! Parse upstream Blood sources as Blood++ and check that each translation is
//! byte-identical. This harness reads text only and never runs upstream code.

use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn collect(root: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let ft = entry.file_type()?;
        if ft.is_dir() && !entry.file_name().to_string_lossy().starts_with('.') {
            collect(&entry.path(), paths)?;
        } else if ft.is_file() && entry.path().extension().is_some_and(|ext| ext == "blood") {
            paths.push(entry.path());
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let root = env::args_os()
        .nth(1)
        .context("pass the path to a clean Blood v0.0.19 checkout")?;
    let mut paths = Vec::new();
    collect(Path::new(&root), &mut paths)?;
    ensure!(!paths.is_empty(), "no Blood sources found");
    paths.sort();
    let mut failed = 0;
    for path in &paths {
        let text = fs::read_to_string(path).with_context(|| path.display().to_string())?;
        match bloodpp::compile(&text) {
            Ok(code) if text == code.text => {
                let formatted = match bloodpp::format_source(&text) {
                    Ok(formatted) => formatted,
                    Err(e) => {
                        eprintln!("{}: {}", path.display(), e.message);
                        failed += 1;
                        continue;
                    }
                };
                if bloodpp::format_source(&formatted).is_ok_and(|twice| twice == formatted) {
                    continue;
                }
                eprintln!("{}: formatter is not idempotent", path.display());
            }
            Ok(code) => {
                let first = text
                    .bytes()
                    .zip(code.text.bytes())
                    .position(|(a, b)| a != b)
                    .unwrap_or(text.len().min(code.text.len()));
                let (row, col) = bloodpp::line_col(&text, first);
                eprintln!("{}:{row}:{col}: unexpected rewrite", path.display());
            }
            Err(err) => eprintln!("{}", err.display(&path.display().to_string(), &text)),
        }
        failed += 1;
    }
    println!(
        "{} of {} files preserved byte for byte",
        paths.len() - failed,
        paths.len()
    );
    ensure!(failed == 0, "{failed} files changed or rejected");
    Ok(())
}
