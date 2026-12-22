use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

#[tokio::main]
async fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut port = branchquay::DEFAULT_ADMIN_PORT;
    if let Some(index) = args.iter().position(|arg| arg == "--port") {
        if index + 1 >= args.len() {
            bail!("--port requires a number");
        }
        port = args[index + 1].parse::<u16>().context("Invalid port")?;
        if port == 0 || port == u16::MAX {
            bail!("Port must be between 1 and 65534");
        }
        args.drain(index..=index + 1);
    }
    let action = args.first().map(String::as_str).unwrap_or("help");
    if action == "serve" {
        let http = args.iter().any(|arg| arg == "--http");
        if args.iter().skip(1).any(|arg| arg != "--http") {
            bail!("Unknown serve option");
        }
        let (sender, receiver) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            #[cfg(unix)]
            {
                if let Ok(mut signal) =
                    tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                {
                    tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = signal.recv() => {} }
                } else {
                    let _ = tokio::signal::ctrl_c().await;
                }
            }
            #[cfg(not(unix))]
            let _ = tokio::signal::ctrl_c().await;
            let _ = sender.send(());
        });
        return branchquay::serve(port, !http, receiver).await;
    }
    if action == "mcp" {
        return branchquay::client::mcp(port);
    }
    if action == "help" || action == "--help" || action == "-h" {
        println!("BranchQuay\n\nUsage: branchquay [--port PORT] serve [--http]\n       branchquay [--port PORT] state | scan | add PATH [DEPTH] | remove PATH\n       branchquay [--port PORT] trust ID | revoke ID | start ID | stop ID | logs ID | mcp\n       branchquay [--port PORT] engine [use ID | start [CPU MEMORY_GIB]] | runtime ID MODE");
        return Ok(());
    }
    let argument = || args.get(1).context("Missing argument");
    let result: Value = match action {
        "state" => branchquay::client::request(port, "GET", "/api/state", None)?,
        "logs" => {
            let id = argument()?;
            if !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            {
                bail!("Invalid ID");
            }
            branchquay::client::request(port, "GET", &format!("/api/logs/{id}"), None)?
        }
        "engine" => match &args[1..] {
            [] => branchquay::client::request(port, "GET", "/api/engine", None)?,
            [op, id] if op == "use" => branchquay::client::request(
                port,
                "POST",
                "/api/engine/select",
                Some(json!({"id":id})),
            )?,
            [op] if op == "start" => {
                branchquay::client::request(port, "POST", "/api/engine/start", Some(json!({})))?
            }
            [op, cpu, memory] if op == "start" => branchquay::client::request(
                port,
                "POST",
                "/api/engine/start",
                Some(json!({"cpu":cpu.parse::<u32>()?,"memory":memory.parse::<u32>()?})),
            )?,
            _ => bail!("Expected engine, engine use ID or engine start [CPU MEMORY_GIB]"),
        },
        "runtime" => {
            let mode = args.get(2).context("Expected runtime ID MODE")?;
            branchquay::client::request(
                port,
                "POST",
                "/api/runtime",
                Some(json!({"id":argument()?,"runtime":(mode!="auto").then_some(mode)})),
            )?
        }
        "scan" => branchquay::client::request(port, "POST", "/api/scan", Some(json!({})))?,
        "add" => {
            let path =
                std::fs::canonicalize(argument()?).context("Project folder does not exist")?;
            let depth = args
                .get(2)
                .map(|s| s.parse::<usize>())
                .transpose()
                .context("Invalid depth")?
                .unwrap_or(2);
            branchquay::client::request(
                port,
                "POST",
                "/api/add",
                Some(json!({"path":path,"depth":depth})),
            )?
        }
        "remove" => branchquay::client::request(
            port,
            "POST",
            "/api/remove",
            Some(json!({"path":std::path::absolute(argument()?)?})),
        )?,
        "trust" | "revoke" | "start" | "stop" => branchquay::client::request(
            port,
            "POST",
            &format!("/api/{action}"),
            Some(json!({"id":argument()?})),
        )?,
        _ => bail!("Unknown command: {action}"),
    };
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}
