//! Debounced native checks run off the protocol thread. Each root has a
//! private, incremental Blood store and an overlay of every unsaved buffer.
use super::{Document, Documents, Output, publish, workspace};
use crate::{cache::Store, project::Project};
use anyhow::{Context, Result};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        LazyLock,
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::Duration,
};

pub(super) type Snapshot = (u64, Documents);

pub(super) fn worker<W: Write>(
    queue: Receiver<Snapshot>,
    out: Output<W>,
    compiler: PathBuf,
    delay: Duration,
) -> Result<()> {
    let mut stores = BTreeMap::<PathBuf, Store>::new();
    let mut reported_error = false;
    while let Ok(mut latest) = queue.recv() {
        loop {
            match queue.recv_timeout(delay) {
                Ok(next) => latest = next,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
        let (epoch, docs) = latest;
        let groups = workspace::groups(&docs);
        stores.retain(|root, _| groups.contains_key(root));
        for (root, buffers) in groups {
            if out.lock().unwrap().0 != epoch {
                break;
            }
            let mut diagnostics = BTreeMap::new();
            if buffers.values().all(|(_, doc)| doc.translation.is_ok()) {
                if !stores.contains_key(&root) {
                    stores.insert(root.clone(), Store::temporary()?);
                }
                let store = &stores[&root];
                if let Err(error) = check(&compiler, &root, &buffers, store, &mut diagnostics) {
                    if !reported_error {
                        let mut writer = out.lock().unwrap();
                        super::write(
                            &mut writer.1,
                            json!({"jsonrpc":"2.0","method":"window/logMessage","params":{"type":2,"message":format!("Blood++ type checking unavailable: {error:#}")}}),
                        )?;
                        reported_error = true;
                    }
                } else {
                    reported_error = false;
                }
            }
            // Serialize the generation check with actual writes. An older
            // result must never overwrite the result of a newer notification.
            let mut writer = out.lock().unwrap();
            if writer.0 != epoch {
                break;
            }
            for (uri, doc) in buffers.values() {
                if doc.translation.is_ok() {
                    let errors = diagnostics.remove(*uri).unwrap_or_default();
                    publish(&mut writer.1, uri, &doc.version, Value::Array(errors))?;
                }
            }
        }
    }
    Ok(())
}

fn check(
    compiler: &Path,
    root: &Path,
    buffers: &workspace::Group<'_>,
    store: &Store,
    diagnostics: &mut BTreeMap<String, Vec<Value>>,
) -> Result<()> {
    let overlays = buffers
        .iter()
        .map(|(k, (_, v))| (k.clone(), v.text.clone()))
        .collect();
    let project = Project::load(root, &overlays, None)?;
    project.stage(&store.path)?;
    let out = Command::new(compiler)
        .env_remove("BLOOD_DB")
        .env_remove("BLOOD_STORE_BRANCH")
        .current_dir(&store.path)
        .args(["--no-color", "--json", "--all-errors", "check"])
        .output()
        .with_context(|| format!("cannot start {}", compiler.display()))?;
    if out.status.success() {
        return Ok(());
    }
    let response: Value = serde_json::from_slice(&out.stdout)
        .or_else(|_| serde_json::from_slice(&out.stderr))
        .unwrap_or(Value::Null);
    let mut messages: Vec<&str> = response["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if messages.is_empty() {
        messages.push(response["message"].as_str().unwrap_or(&stderr));
    }
    for message in messages {
        if message.trim().is_empty() {
            continue;
        }
        static LOCATION: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?m)^\s*-->\s*(.+\.blood):(\d+):(\d+)").unwrap());
        static CONTEXT: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r" at (.+\.blood):(\d+):(\d+)").unwrap());
        static CODE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\brejected ([a-zA-Z_0-9]+)").unwrap());
        let code = CODE
            .captures(message)
            .and_then(|c| c.get(1))
            .map_or("blood", |m| m.as_str());
        let first = message.lines().next().unwrap_or(message);
        let summary = project.remap(first.as_bytes(), &store.path);
        if let Some(caps) = LOCATION
            .captures(message)
            .or_else(|| CONTEXT.captures(first))
        {
            let filename = Path::new(&caps[1]);
            let path = filename.strip_prefix(&store.path).unwrap_or(filename);
            if let Some(unit) = project.units.get(path) {
                if let Some((uri, doc)) = buffers.get(&unit.path) {
                    let (row, col) = unit
                        .location(caps[2].parse()?, caps[3].parse()?)
                        .unwrap_or((1, 1));
                    diagnostics
                        .entry(uri.to_string())
                        .or_default()
                        .push(diagnostic(doc, row, col, code, &summary));
                }
                continue;
            }
        }
        // Some package/manifest errors have no source location.
        for (uri, doc) in buffers.values() {
            diagnostics
                .entry(uri.to_string())
                .or_default()
                .push(diagnostic(doc, 1, 1, code, &summary));
        }
    }
    Ok(())
}

fn diagnostic(doc: &Document, row: usize, col: usize, code: &str, message: &str) -> Value {
    let start = doc
        .line_starts
        .get(row.saturating_sub(1))
        .copied()
        .unwrap_or(0);
    let line = doc.text[start..].split('\n').next().unwrap_or("");
    let col = line
        .char_indices()
        .nth(col.saturating_sub(1))
        .map_or(line.len(), |v| v.0);
    let remaining = &line[col..];
    let id = remaining
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .map(char::len_utf8)
        .sum::<usize>();
    let width = id.max(remaining.chars().next().map_or(0, char::len_utf8));
    json!({"range":doc.range(start+col..start+col+width),"message":message,"severity":1,"source":"blood","code":code})
}
