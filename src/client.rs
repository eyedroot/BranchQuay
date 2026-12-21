use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Write},
    process::Command,
};

pub fn request(port: u16, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
    let url = format!("http://127.0.0.1:{port}{path}");
    let mut command = Command::new("/usr/bin/curl");
    command.args([
        "--disable",
        "--noproxy",
        "*",
        "--silent",
        "--show-error",
        "--max-time",
        if matches!(path, "/api/start" | "/api/engine/start") {
            "1800"
        } else {
            "120"
        },
        "--request",
        method,
        "--header",
        "X-BranchQuay: 1",
        "--write-out",
        "\n%{http_code}",
    ]);
    if let Some(body) = body {
        command.args([
            "--header",
            "Content-Type: application/json",
            "--data-binary",
            &body.to_string(),
        ]);
    }
    let output = command.arg(url).output().context("Could not run curl")?;
    if !output.status.success() {
        bail!(
            "Could not connect to BranchQuay: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let output = String::from_utf8(output.stdout)?;
    let (body, status) = output.rsplit_once('\n').context("Invalid HTTP response")?;
    let value: Value = serde_json::from_str(body).unwrap_or_else(|_| json!({"message":body}));
    if !status.starts_with('2') {
        bail!("HTTP {status}: {value}");
    }
    Ok(value)
}

pub fn mcp(port: u16) -> Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        let input: Value = match serde_json::from_str(&line) {
            Ok(input) => input,
            Err(_) => {
                writeln!(
                    stdout,
                    "{}",
                    json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}})
                )?;
                stdout.flush()?;
                continue;
            }
        };
        let Some(id) = input.get("id").cloned() else {
            continue;
        };
        let method = input["method"].as_str().unwrap_or_default();
        let response = match method {
            "initialize" => {
                json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"branchquay","version":env!("CARGO_PKG_VERSION")}}})
            }
            "ping" => json!({"jsonrpc":"2.0","id":id,"result":{}}),
            "tools/list" => json!({"jsonrpc":"2.0","id":id,"result":{"tools":[
                {"name":"state","description":"List local projects and status","inputSchema":{"type":"object","properties":{}}},
                {"name":"start","description":"Start a trusted project","inputSchema":{"type":"object","properties":{"id":{"type":"string"}},"required":["id"]}},
                {"name":"stop","description":"Stop a project","inputSchema":{"type":"object","properties":{"id":{"type":"string"}},"required":["id"]}}
            ]}}),
            "tools/call" => {
                let name = input["params"]["name"].as_str().unwrap_or_default();
                let result = match name {
                    "state" => request(port, "GET", "/api/state", None).map(|mut state| {
                        if let Some(projects) = state["projects"].as_array_mut() {
                            for project in projects {
                                if let Some(fields) = project.as_object_mut() {
                                    fields.remove("command");
                                }
                            }
                        }
                        state
                    }),
                    "start" | "stop" => match input["params"]["arguments"]["id"].as_str() {
                        Some(project) => request(
                            port,
                            "POST",
                            &format!("/api/{name}"),
                            Some(json!({"id":project})),
                        ),
                        None => Err(anyhow::anyhow!("id is required")),
                    },
                    _ => Err(anyhow::anyhow!("Unknown tool")),
                };
                match result {
                    Ok(value) => {
                        json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":value.to_string()}]}})
                    }
                    Err(error) => {
                        json!({"jsonrpc":"2.0","id":id,"result":{"isError":true,"content":[{"type":"text","text":error.to_string()}]}})
                    }
                }
            }
            _ => {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}})
            }
        };
        writeln!(stdout, "{response}")?;
        stdout.flush()?;
    }
    Ok(())
}
