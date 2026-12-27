// Tools run in the calling client. The provider only proposes calls.
use super::*;
use std::collections::{HashMap, HashSet};

pub fn schema(names: &[String], forced: bool, parallel: bool) -> V {
    let mut calls = json!({"type":"array","items":{
        "type":"object","properties":{"tool":{"type":"string","enum":names},"arguments_json":{"type":"string"}},
        "required":["tool","arguments_json"],"additionalProperties":false
    }});
    if forced {
        calls["minItems"] = json!(1)
    }
    if !parallel {
        calls["maxItems"] = json!(1)
    }
    json!({"type":"object","properties":{"text":{"type":"string"},"calls":calls},
        "required":["text","calls"],"additionalProperties":false})
}

pub fn decode(r: &RequestData, result: &V) -> Result<Vec<(usize, V)>> {
    let calls = result["calls"].as_array().context("Expected calls array")?;
    ensure!(r.parallel || calls.len() <= 1, "Parallel tools disabled");
    ensure!(!r.forced || !calls.is_empty(), "Tool required");
    // Validate the whole batch before exposing any executable block.
    calls
        .iter()
        .map(|call| {
            let name = call["tool"].as_str().context("Missing tool name")?;
            let index = r
                .names
                .iter()
                .position(|n| n == name)
                .context("Unknown tool")?;
            let args: V = serde_json::from_str(
                call["arguments_json"]
                    .as_str()
                    .context("Missing arguments")?,
            )?;
            ensure!(args.is_object(), "Invalid arguments");
            if r.tools[index]["type"] == "custom" {
                ensure!(args["input"].is_string(), "Expected custom tool input");
            }
            Ok((index, args))
        })
        .collect()
}

pub(super) fn blocks<'a>(message: &'a V, kind: &'a str) -> impl Iterator<Item = &'a V> {
    message["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(move |b| b["type"] == kind)
}

// Match the last assistant batch even if the client submits results in separate
// consecutive user messages. Never infer an association by position.
pub fn results(history: &[V]) -> Result<(usize, Vec<V>)> {
    let last = history.len() - 1;
    let Some(i) = history.iter().rposition(|m| m["role"] == "assistant") else {
        return Ok((last, vec![]));
    };
    let calls = blocks(&history[i], "tool_use").collect::<Vec<_>>();
    if calls.is_empty() || i == last {
        return Ok((last, vec![]));
    }
    let mut pending = HashMap::new();
    for call in &calls {
        let id = call["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .context("Missing tool_use id")?;
        ensure!(pending.insert(id, *call).is_none(), "Duplicate tool_use id");
    }
    let mut seen = HashSet::new();
    let mut bindings = Vec::new();
    for msg in &history[i + 1..] {
        for result in blocks(msg, "tool_result") {
            ensure!(
                msg["role"] == "user",
                "tool_result must be in a user message"
            );
            let id = result["tool_use_id"]
                .as_str()
                .context("Missing tool_use_id")?;
            ensure!(seen.insert(id), "Duplicate tool_result");
            let call = pending.remove(id).context("Unknown tool_use_id")?;
            bindings.push(json!({"id":id,"name":call["name"],"input":call["input"]}));
        }
    }
    ensure!(
        pending.is_empty(),
        "Missing tool_result for one or more calls"
    );
    Ok((i + 1, bindings))
}
pub fn trace(kind: Kind, stage: &str, count: usize, failed: usize) {
    if std::env::var_os("SG_TOOL_DIAGNOSTICS").is_some() && count > 0 {
        eprintln!("{kind:?} {stage} count={count} errors={failed}");
    }
}
pub fn record_results(r: &RequestData) {
    if !r.bindings.is_empty() {
        let failed = r.history[r.start..]
            .iter()
            .flat_map(|m| blocks(m, "tool_result"))
            .filter(|b| b["is_error"] == true)
            .count();
        trace(r.kind, "matched", r.bindings.len(), failed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(stream: bool, serial: bool) -> RequestData {
        let call = Call {
            path: "/claude/v1/messages".into(),
            post: true,
            session: None,
            client_scope: None,
            json: "{}".into(),
        };
        RequestData::new(
            json!({"model":"claude-sonnet-5-6","stream":stream,
              "messages":[{"role":"user","content":"test"}],
              "tools":[{"name":"A","input_schema":{}},{"name":"B","input_schema":{}}],
              "tool_choice":{"type":"any","disable_parallel_tool_use":serial}
            }),
            &call,
            "test",
            Kind::Claude,
            "gpt-6.2-sol".into(),
        )
        .unwrap()
    }
    fn batch() -> V {
        json!({"text":"ready","calls":[{"tool":"A","arguments_json":"{\"n\":1}"},{"tool":"B","arguments_json":"{\"n\":2}"}]})
    }
    #[test]
    fn validate_before_emitting_tools() {
        let serial = request(true, true);
        assert!(decode(&serial, &batch()).is_err());
        assert_eq!(
            serial.params(0)["outputSchema"]["properties"]["calls"]["maxItems"],
            1
        );
        let req = request(true, false);
        assert!(decode(&req, &json!({"calls":[]})).is_err());
        let mut invalid = batch();
        invalid["calls"][1]["tool"] = json!("other");
        let (tx, mut rx) = mpsc::channel(32);
        assert!(
            Output::new(&req, tx)
                .finish(invalid.to_string(), V::Null)
                .is_err()
        );
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn blocks_and_reverse_results() {
        for stream in [true, false] {
            let r = request(stream, false);
            let (tx, mut rx) = mpsc::channel(32);
            let mut out = Output::new(&r, tx);
            out.begin().unwrap();
            let raw = batch().to_string();
            for c in raw.chars() {
                out.delta(&c.to_string()).unwrap()
            }
            let assistant = out.finish(raw, V::Null).unwrap();
            let content = &assistant["content"];
            assert_eq!(content[0]["text"], "ready");
            assert_ne!(content[1]["id"], content[2]["id"]);
            assert_eq!(content[2]["input"]["n"], 2);
            if stream {
                let mut indices = vec![];
                let mut stops = 0;
                while let Ok(Ok(bytes)) = rx.try_recv() {
                    let data = std::str::from_utf8(&bytes)
                        .unwrap()
                        .split_once("data: ")
                        .unwrap()
                        .1;
                    let v: V = serde_json::from_str(data).unwrap();
                    if v["type"] == "content_block_start" {
                        indices.push(v["index"].as_u64().unwrap())
                    }
                    if v["type"] == "message_stop" {
                        stops += 1
                    }
                }
                assert_eq!(indices, [0, 1, 2]);
                assert_eq!(stops, 1);
            } else {
                let body: V = serde_json::from_slice(&rx.try_recv().unwrap().unwrap()).unwrap();
                assert_eq!(body["content"], *content);
                assert_eq!(body["stop_reason"], "tool_use");
            }
            let mut h = vec![assistant.clone()];
            for index in [2, 1] {
                h.push(json!({"role":"user","content":[{"type":"tool_result","tool_use_id":content[index]["id"],"is_error":index==2,"content":[{"type":"text","text":"result"}]}]}));
            }
            let (start, bindings) = results(&h).unwrap();
            assert_eq!(start, 1);
            assert_eq!(bindings[0]["name"], "B");
            assert_eq!(bindings[1]["name"], "A");
            assert!(results(&h[..2]).is_err());
            h[2] = h[1].clone();
            assert!(results(&h).is_err());
            h[2]["content"][0]["tool_use_id"] = json!("other");
            assert!(results(&h).is_err());
        }
    }
}
