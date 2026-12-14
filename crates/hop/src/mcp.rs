use futures::StreamExt;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::cli::{ask_hop, ask_seat, describe_seat};
use crate::control::Request;
use crate::error::HopError;
use crate::paths::Paths;
use crate::steer::HopReport;

const PROTOCOL_VERSION: &str = "2025-06-18";

pub async fn serve(paths: &Paths) -> Result<(), HopError> {
    let lines = futures::stream::unfold(
        BufReader::new(tokio::io::stdin()).lines(),
        |mut lines| async move {
            let line = lines.next_line().await.ok().flatten()?;
            Some((line, lines))
        },
    );
    lines
        .then(|line| answer_line(paths, line))
        .filter_map(futures::future::ready)
        .then(|reply| async move {
            let mut stdout = tokio::io::stdout();
            stdout.write_all(format!("{reply}\n").as_bytes()).await?;
            stdout.flush().await
        })
        .take_while(|written| futures::future::ready(written.is_ok()))
        .for_each(|_| futures::future::ready(()))
        .await;
    Ok(())
}

async fn answer_line(paths: &Paths, line: String) -> Option<Value> {
    let message = match serde_json::from_str::<Value>(&line) {
        Ok(message) => message,
        Err(error) => return Some(failure(Value::Null, -32700, &error.to_string())),
    };
    let id = message.get("id").cloned()?;
    let method = message["method"].as_str().unwrap_or_default();
    Some(match method {
        "initialize" => success(id, initialized(&message)),
        "ping" => success(id, json!({})),
        "tools/list" => success(id, json!({ "tools": tools() })),
        "tools/call" => success(id, call(paths, &message["params"]).await),
        other => failure(id, -32601, &format!("unknown method {other}")),
    })
}

fn initialized(message: &Value) -> Value {
    let version = message["params"]["protocolVersion"]
        .as_str()
        .unwrap_or(PROTOCOL_VERSION);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "screen-hop", "version": env!("CARGO_PKG_VERSION") },
        "instructions": "Moves Shane's screen between his linked machines. hop_seat says which machine he is sitting at; hop_to shows another machine's screen there; hop_back returns to what was in front before. No confirmation is needed."
    })
}

fn tools() -> Value {
    json!([
        {
            "name": "hop_to",
            "description": "Show another machine's screen on the machine Shane is sitting at, as if he clicked a wake-up from it. Works from any linked machine.",
            "inputSchema": {
                "type": "object",
                "properties": { "machine": { "type": "string", "description": "Machine name from the screen-hop policy, for example sthdev or mac-mini" } },
                "required": ["machine"]
            }
        },
        {
            "name": "hop_back",
            "description": "On the machine Shane is sitting at, leave the screen-hop viewer and return to what was in front before.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "hop_seat",
            "description": "Which machine Shane is sitting at, from the most recent real keyboard or mouse input on each linked machine.",
            "inputSchema": { "type": "object", "properties": {} }
        }
    ])
}

async fn call(paths: &Paths, params: &Value) -> Value {
    match params["name"].as_str().unwrap_or_default() {
        "hop_to" => match params["arguments"]["machine"].as_str() {
            Some(machine) => hopped(
                ask_hop(
                    paths,
                    &Request::HopTo {
                        machine: machine.to_owned(),
                        dry_run: false,
                    },
                )
                .await,
            ),
            None => tool_error("hop_to needs a machine"),
        },
        "hop_back" => hopped(ask_hop(paths, &Request::HopBack { dry_run: false }).await),
        "hop_seat" => match ask_seat(paths).await {
            Ok(report) => json!({
                "content": [{ "type": "text", "text": describe_seat(&report) }],
                "structuredContent": report,
                "isError": false
            }),
            Err(error) => tool_error(&error.to_string()),
        },
        other => tool_error(&format!("unknown tool {other}")),
    }
}

fn hopped(report: HopReport) -> Value {
    json!({
        "content": [{ "type": "text", "text": report.message }],
        "structuredContent": report,
        "isError": report.outcome.exit_code() != 0
    })
}

fn tool_error(text: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": true })
}

fn success(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn failure(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}
