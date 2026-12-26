use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;
use zestbay_ctl::Request;

use crate::ask;

const LOADING: Duration = Duration::from_secs(20);
const LINKING: Duration = Duration::from_secs(5);
const PAUSE: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, PartialEq)]
pub struct ChainPlugin {
    pub format: String,
    pub uri: String,
    pub params: Vec<(usize, f32)>,
}

fn until(limit: Duration, mut attempt: impl FnMut() -> Result<Option<Value>, String>) -> Result<Value, String> {
    let start = Instant::now();
    loop {
        let result = attempt();
        match result {
            Ok(Some(value)) => return Ok(value),
            Err(e) if start.elapsed() > limit => return Err(e),
            Ok(None) if start.elapsed() > limit => return Err("ZestBay did not finish in time".into()),
            _ => std::thread::sleep(PAUSE),
        }
    }
}

fn add(socket: &Path, plugin: &ChainPlugin, added: &mut Vec<String>) -> Result<(), String> {
    let request = Request::PluginAdd { query: plugin.uri.clone(), format: Some(plugin.format.clone()) };
    let answer = ask(socket, &request)?;
    let name = answer["name"].as_str().ok_or("ZestBay did not name the plugin")?.to_string();
    added.push(name.clone());
    let show = Request::PluginShow { plugin: name.clone() };
    let shown = until(LOADING, || ask(socket, &show).map(|v| v["nodeId"].is_u64().then_some(v)))?;
    let known = shown["params"].as_array().map(Vec::as_slice).unwrap_or_default();
    for (index, value) in &plugin.params {
        let Some(param) = known.iter().find(|p| p["index"].as_u64() == Some(*index as u64)) else { continue };
        let now = param["value"].as_f64().unwrap_or(f64::NAN) as f32;
        let symbol = param["symbol"].as_str().filter(|s| !s.is_empty());
        if now != *value {
            let param = symbol.map_or_else(|| index.to_string(), String::from);
            ask(socket, &Request::Param { plugin: name.clone(), param, value: Some(format!("={value}")) })?;
        }
    }
    Ok(())
}

fn connect(socket: &Path, names: &[String]) -> Result<(), String> {
    for pair in names.windows(2) {
        let request = Request::Connect { output: pair[0].clone(), input: pair[1].clone() };
        until(LINKING, || ask(socket, &request).map(Some))?;
    }
    Ok(())
}

pub fn build(socket: &Path, plugins: &[ChainPlugin]) -> Result<Vec<String>, String> {
    let mut added = Vec::new();
    let result = plugins.iter().try_for_each(|p| add(socket, p, &mut added)).and_then(|()| connect(socket, &added));
    match result {
        Ok(()) => Ok(added),
        Err(e) => {
            for name in added {
                let _ = ask(socket, &Request::PluginRemove { plugin: name });
            }
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc::channel;

    use super::*;

    fn plugin(uri: &str, params: Vec<(usize, f32)>) -> ChainPlugin {
        ChainPlugin { format: "CLAP".into(), uri: uri.into(), params }
    }

    fn answer(line: &str) -> String {
        let request: Request = serde_json::from_str(line).unwrap();
        let data = match request {
            Request::PluginAdd { query, .. } if query == "missing" => {
                return "{\"ok\":false,\"error\":\"no plugin matches\"}\n".into();
            }
            Request::PluginAdd { query, .. } => serde_json::json!({ "name": format!("{query} 1") }),
            Request::PluginShow { .. } => serde_json::json!({
                "nodeId": 40,
                "params": [{ "index": 0, "symbol": "param_9", "value": 0.5 }, { "index": 1, "symbol": "", "value": 0.0 }],
            }),
            _ => Value::Null,
        };
        format!("{}\n", serde_json::json!({ "ok": true, "data": data }))
    }

    #[test]
    fn a_chain_is_built_and_taken_back_when_a_plugin_is_missing() {
        let socket = std::env::temp_dir().join(format!("zeststepper-chain-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let (seen_tx, seen) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                (&stream).write_all(answer(&line).as_bytes()).unwrap();
                seen_tx.send(serde_json::from_str::<Request>(&line).unwrap()).unwrap();
            }
        });
        let names = build(&socket, &[plugin("eq", vec![(0, 0.5), (1, -3.0), (7, 1.0)]), plugin("verb", vec![(0, 0.75)])]);
        assert_eq!(names.unwrap(), ["eq 1", "verb 1"]);
        let set = |p: &str, param: &str, value: &str| Request::Param {
            plugin: p.into(),
            param: param.into(),
            value: Some(value.into()),
        };
        let is_change = |r: &Request| matches!(r, Request::Param { .. } | Request::Connect { .. });
        let changes: Vec<Request> = seen.try_iter().filter(is_change).collect();
        let link = Request::Connect { output: "eq 1".into(), input: "verb 1".into() };
        assert_eq!(changes, [set("eq 1", "1", "=-3"), set("verb 1", "param_9", "=0.75"), link]);
        assert!(build(&socket, &[plugin("eq", vec![]), plugin("missing", vec![])]).is_err());
        assert_eq!(seen.try_iter().last(), Some(Request::PluginRemove { plugin: "eq 1".into() }));
        std::fs::remove_file(socket).unwrap();
    }
}
