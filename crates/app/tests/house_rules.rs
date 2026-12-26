use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn files(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !matches!(name.as_str(), "target" | ".git" | ".claude") {
                files(&path, found);
            }
        } else {
            found.push(path);
        }
    }
}

fn rust_comment(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &text.as_bytes()[at..];
        if rest.starts_with(b"//") || rest.starts_with(b"/*") {
            return Some(text[..at].matches('\n').count() + 1);
        }
        if rest[0] == b'r' && rest.len() > 1 && (rest[1] == b'"' || rest[1] == b'#') {
            let marks = rest[1..].iter().take_while(|b| **b == b'#').count();
            if rest.get(1 + marks) == Some(&b'"') {
                let end = format!("\"{}", "#".repeat(marks));
                let from = at + 2 + marks;
                at = from + text[from..].find(&end).unwrap() + end.len();
                continue;
            }
        }
        if rest[0] == b'"' {
            at += 1;
            while bytes[at] != b'"' {
                at += if bytes[at] == b'\\' { 2 } else { 1 };
            }
        } else if rest[0] == b'\'' && rest.len() > 2 {
            if rest[1] == b'\\' {
                at += 2 + rest[2..].iter().position(|b| *b == b'\'').unwrap_or(0);
            } else if rest[2] == b'\'' {
                at += 2;
            }
        }
        at += 1;
    }
    None
}

#[test]
fn there_are_no_comments_in_the_code() {
    let mut all = Vec::new();
    files(&root(), &mut all);
    let mut found = Vec::new();
    for path in all {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let extension = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let line = match extension.as_str() {
            "rs" => rust_comment(&text),
            "toml" | "sh" | "yml" | "yaml" | "desktop" => hash_comment(&text),
            _ if name == "justfile" || name == "PKGBUILD" => hash_comment(&text),
            _ => None,
        };
        found.extend(line.map(|line| format!("{}:{line}", path.display())));
    }
    assert!(found.is_empty(), "comments in {found:#?}");
}

fn hash_comment(text: &str) -> Option<usize> {
    let is_comment = |line: &str| line.trim_start().starts_with('#') && !line.starts_with("#!");
    text.lines().position(is_comment).map(|line| line + 1)
}

#[test]
fn the_check_sees_comments_and_not_text() {
    let slashes = "/".repeat(2);
    assert_eq!(rust_comment(&format!("let a = 1;\n{slashes} note")), Some(2));
    assert_eq!(rust_comment(&format!("let a = \"{slashes} text\"; let b = '\"'; let c = r#\"{slashes}\"#;")), None);
}
