use std::collections::{HashMap, HashSet};
use std::process::Command;

use serde_json::Value;

const FREE: [&str; 17] = [
    "MIT", "MIT-0", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "Zlib", "BSD-2-Clause", "BSD-3-Clause", "0BSD", "ISC",
    "BSL-1.0", "CC0-1.0", "Unlicense", "Unicode-3.0", "MPL-2.0", "MPL-2.0+", "LGPL-2.1-or-later", "LGPL-3.0-or-later",
];
const OWN: &str = "GPL-3.0-only";

fn is_allowed(expression: &str, allowed: &dyn Fn(&str) -> bool) -> bool {
    let text = expression.replace('/', " OR ");
    let mut depth = 0;
    let mut parts = vec![(String::new(), "")];
    for word in text.replace('(', " ( ").replace(')', " ) ").split_whitespace() {
        depth -= (word == ")") as i32;
        match word {
            "AND" | "OR" if depth == 0 => parts.push((String::new(), if word == "AND" { "AND" } else { "OR" })),
            _ => {
                let last = &mut parts.last_mut().unwrap().0;
                last.push_str(if last.is_empty() { "" } else { " " });
                last.push_str(word);
            }
        }
        depth += (word == "(") as i32;
    }
    let one = |part: &str| match part.strip_prefix("( ").and_then(|p| p.strip_suffix(" )")) {
        Some(inner) => is_allowed(inner, allowed),
        None => allowed(part),
    };
    parts.chunk_by(|_, next| next.1 == "AND").any(|all| all.iter().all(|p| one(&p.0)))
}

fn metadata() -> Value {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let platform = format!("{}-unknown-linux-gnu", std::env::consts::ARCH);
    let output = Command::new(cargo)
        .args(["metadata", "--offline", "--format-version", "1", "--filter-platform", &platform])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    serde_json::from_slice(&output.stdout).unwrap()
}

fn licences(data: &Value) -> HashMap<&str, (&str, &str)> {
    let packages = data["packages"].as_array().unwrap().iter();
    packages
        .map(|p| (p["id"].as_str().unwrap(), (p["name"].as_str().unwrap(), p["license"].as_str().unwrap_or("none"))))
        .collect()
}

fn needed_by<'a>(data: &'a Value, name: &str, known: &HashMap<&'a str, (&'a str, &'a str)>) -> HashSet<&'a str> {
    let nodes = data["resolve"]["nodes"].as_array().unwrap();
    let is_shipped = |d: &Value| d["dep_kinds"].as_array().unwrap().iter().any(|k| k["kind"].is_null());
    let links: HashMap<&str, Vec<&str>> = nodes
        .iter()
        .map(|n| {
            let deps = n["deps"].as_array().unwrap().iter().filter(|d| is_shipped(d));
            (n["id"].as_str().unwrap(), deps.map(|d| d["pkg"].as_str().unwrap()).collect())
        })
        .collect();
    let mut waiting: Vec<&str> = known.iter().filter(|(_, p)| p.0 == name).map(|(id, _)| *id).collect();
    let mut found = HashSet::new();
    while let Some(id) = waiting.pop() {
        if found.insert(id) {
            waiting.extend(&links[id]);
        }
    }
    found
}

#[test]
fn licence_expressions_are_read() {
    let mit = |l: &str| l == "MIT";
    assert!(is_allowed("MIT", &mit) && is_allowed("X OR MIT", &mit) && is_allowed("X/MIT", &mit));
    assert!(!is_allowed("X AND MIT", &mit) && !is_allowed("X", &mit));
    assert!(is_allowed("(X OR MIT) AND MIT", &mit) && !is_allowed("(X OR MIT) AND X", &mit));
    assert!(is_allowed("X AND MIT OR MIT", &mit));
}

#[test]
fn every_dependency_may_be_used() {
    let data = metadata();
    let known = licences(&data);
    let check = |program: &str, also: &[&str]| {
        let allowed = |l: &str| FREE.contains(&l) || also.contains(&l);
        let needed = needed_by(&data, program, &known);
        assert!(needed.len() > 5, "{program} has {} packages", needed.len());
        let bad: Vec<_> = needed.iter().map(|id| known[id]).filter(|(_, l)| !is_allowed(l, &allowed)).collect();
        assert!(bad.is_empty(), "{program} cannot use {bad:?}");
    };
    check("zestloops", &[OWN]);
    check("zestloops-plugin-host", &[]);
}
