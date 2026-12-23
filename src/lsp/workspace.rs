//! Resolve file URIs without confusing UTF-8 file names with UTF-16 positions.
//! A standalone buffer (including an untitled one) gets its own isolated root.
use super::{Document, Documents};
use crate::project;
use bloodpp::navigation::{Navigation, Site};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

pub(super) fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~:".contains(&b) {
            uri.push(char::from(b));
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

fn file_path(uri: &str) -> Option<PathBuf> {
    let uri = uri.strip_prefix("file://")?;
    let uri = uri
        .strip_prefix("localhost/")
        .map_or_else(|| uri.to_owned(), |s| format!("/{s}"));
    if !uri.starts_with('/') {
        return None;
    }
    let mut path = Vec::new();
    let mut chars = uri.bytes();
    while let Some(b) = chars.next() {
        if b == b'%' {
            let hi = char::from(chars.next()?).to_digit(16)?;
            let lo = char::from(chars.next()?).to_digit(16)?;
            path.push((hi * 16 + lo) as u8);
        } else {
            path.push(b);
        }
    }
    let path = PathBuf::from(String::from_utf8(path).ok()?);
    if let Ok(resolved) = path.canonicalize() {
        return Some(resolved);
    }
    if let Some(dir) = path.parent()
        && let Ok(resolved) = dir.canonicalize()
        && let Some(name) = path.file_name()
    {
        return Some(resolved.join(name));
    }
    Some(path)
}

pub(super) fn input(uri: &str) -> PathBuf {
    file_path(uri).unwrap_or_else(|| {
        let mut hash = DefaultHasher::new();
        uri.hash(&mut hash);
        PathBuf::from(format!("<untitled-{:016x}>.bpp", hash.finish()))
    })
}

pub(super) fn root(path: &Path) -> PathBuf {
    if path.is_absolute() {
        let mut package = None;
        for dir in path.ancestors().skip(1) {
            if dir.join("workspace.blood").is_file() {
                return dir.to_path_buf();
            }
            if package.is_none() && dir.join("package.blood").is_file() {
                package = Some(dir);
            }
        }
        if let Some(package) = package {
            return package.to_path_buf();
        }
    }
    path.to_path_buf()
}

pub(super) type Group<'a> = BTreeMap<PathBuf, (&'a str, &'a Document)>;

pub(super) fn groups(docs: &Documents) -> BTreeMap<PathBuf, Group<'_>> {
    let mut result = BTreeMap::<PathBuf, Group>::new();
    for (uri, doc) in docs {
        let path = input(uri);
        result
            .entry(root(&path))
            .or_default()
            .insert(path, (uri, doc));
    }
    result
}

fn position(text: &str, offset: usize) -> Value {
    let prefix = &text[..offset];
    let line = prefix.bytes().filter(|&b| b == b'\n').count();
    let character = prefix
        .rsplit('\n')
        .next()
        .unwrap_or("")
        .encode_utf16()
        .count();
    json!({"line":line,"character":character})
}

pub(super) fn navigate(
    method: &str,
    uri: &str,
    params: &Value,
    docs: &Documents,
) -> Result<Value, String> {
    let Some(doc) = docs.get(uri) else {
        return Ok(Value::Null);
    };
    let Some(offset) = doc.offset(&params["position"]) else {
        return Ok(Value::Null);
    };
    let mut index = Navigation::default();
    let mut texts = BTreeMap::new();
    let source = root(&input(uri));
    let groups = groups(docs);
    let Some(open) = groups.get(&source) else {
        return Ok(Value::Null);
    };
    for (name, document) in open.values() {
        let _ = index.add(name, &document.text);
    }
    // Read closed siblings only for operations that can cross a file boundary.
    if source.is_dir()
        && matches!(
            method,
            "textDocument/definition" | "textDocument/references"
        )
    {
        for path in project::files(&source).map_err(|e| e.to_string())? {
            if open.contains_key(&path)
                || !matches!(project::extension(&path), "blood" | "bloodpp" | "bpp")
                || matches!(
                    path.file_name().and_then(|s| s.to_str()),
                    Some("package.blood" | "workspace.blood")
                )
            {
                continue;
            }
            let name = file_uri(&path);
            if let Ok(text) = fs::read_to_string(path)
                && index.add(&name, &text).is_ok()
            {
                texts.insert(name, text);
            }
        }
    }
    let location = |site: Site| {
        let range = if let Some(doc) = docs.get(&site.uri) {
            doc.range(site.span)
        } else {
            let text = &texts[&site.uri];
            json!({"start":position(text,site.span.start),"end":position(text,site.span.end)})
        };
        json!({"uri":site.uri,"range":range})
    };
    Ok(match method {
        "textDocument/definition" => index.definition(uri, offset).map_or(Value::Null, location),
        "textDocument/references" => Value::Array(
            index
                .references(
                    uri,
                    offset,
                    params["context"]["includeDeclaration"]
                        .as_bool()
                        .unwrap_or(true),
                )
                .into_iter()
                .map(location)
                .collect(),
        ),
        "textDocument/prepareRename" => index.rename_span(uri, offset).map_or(
            Value::Null,
            |span| json!({"range":doc.range(span.clone()),"placeholder":&doc.text[span]}),
        ),
        "textDocument/rename" => {
            let name = params["newName"].as_str().ok_or("Missing newName")?;
            let edits = index
                .rename(uri, offset, name)?
                .into_iter()
                .map(|site| json!({"range":doc.range(site.span),"newText":name}))
                .collect::<Vec<_>>();
            json!({"changes":{(uri):edits}})
        }
        _ => Value::Null,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uri_roundtrip() {
        let path = Path::new("/name x/日本語/hello#1%2F.bpp");
        let uri = file_uri(path);
        assert!(uri.contains("%23"));
        assert_eq!(file_path(&uri).as_deref(), Some(path));
        assert!(file_path("file://host/file.bpp").is_none());
        assert!(file_path("file:///bad%GG").is_none());
        assert!(file_path("untitled:Untitled-1").is_none());
    }
}
