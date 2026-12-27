// Canonicalize the two OpenAI wire formats before session matching. IDs are
// preserved verbatim. A Responses item id is never used as its call_id.
use super::*;

fn required<'a>(item: &'a V, key: &str) -> Result<&'a str> {
    item[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .with_context(|| format!("Missing or invalid tool field `{key}`"))
}
fn arguments(value: &V) -> Result<V> {
    // Clients replay both JSON strings and already-decoded objects in history.
    let args = match value {
        V::Null => json!({}),
        V::String(s) if s.trim().is_empty() => json!({}),
        V::String(s) => serde_json::from_str(s).context("Invalid JSON in `arguments`")?,
        v => v.clone(),
    };
    ensure!(args.is_object(), "Expected an object in `arguments`");
    Ok(args)
}
fn tool_use(item: &V, chat: bool) -> Result<V> {
    let id = required(item, if chat { "id" } else { "call_id" })?;
    let custom = matches!(item["type"].as_str(), Some("custom_tool_call" | "custom"));
    let def = if !chat {
        item
    } else if custom {
        &item["custom"]
    } else {
        &item["function"]
    };
    let name = required(def, "name")?;
    let name = match item["namespace"].as_str() {
        Some(n) if !n.is_empty() => format!("{n}.{name}"),
        _ => name.into(),
    };
    let input = if custom {
        json!({"input":def["input"].as_str().context("Expected custom input")?})
    } else {
        arguments(&def["arguments"])?
    };
    Ok(json!({"type":"tool_use","id":id,"name":name,"input":input}))
}
fn result(id: &str, value: &V) -> Result<V> {
    ensure!(!value.is_null(), "Missing tool output");
    Ok(json!({"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":value}]}))
}
fn response_output(item: &V) -> Result<V> {
    if item["type"] == "function_call_output" && item["call_id"].is_null() {
        // Desktop's turn/start.toolOutput can introduce a named output without
        // a preceding call. Keep it as user data, never as a pending call result.
        let name =
            required(item, "name").context("Expected `call_id` or a standalone output `name`")?;
        let output = &item["output"];
        ensure!(
            output.is_string() || output.is_array(),
            "Expected text or blocks in `output`"
        );
        let mut block = json!({"type":"function_call_output","name":name,"output":output});
        if let Some(ns) = item["namespace"].as_str() {
            block["namespace"] = json!(ns);
        }
        return Ok(json!({"role":"user","content":[block]}));
    }
    result(required(item, "call_id")?, &item["output"])
}
fn text_blocks(content: &V) -> Vec<V> {
    match content {
        V::String(t) if !t.is_empty() => vec![json!({"type":"text","text":t})],
        V::Array(a) => a
            .iter()
            .map(|b| {
                if b["type"] == "output_text" {
                    json!({"type":"text","text":b["text"]})
                } else {
                    b.clone()
                }
            })
            .collect(),
        _ => Vec::new(),
    }
}
fn chat_message(message: V, index: usize) -> Result<V> {
    if message["role"] == "tool" {
        return required(&message, "tool_call_id")
            .and_then(|id| result(id, &message["content"]))
            .map_err(|e| anyhow::anyhow!("messages[{index}] {e}"));
    }
    if message["role"] == "assistant"
        && let Some(calls) = message["tool_calls"].as_array()
    {
        let mut blocks = text_blocks(&message["content"]);
        for (j, call) in calls.iter().enumerate() {
            blocks.push(
                tool_use(call, true)
                    .map_err(|e| anyhow::anyhow!("messages[{index}].tool_calls[{j}] {e}"))?,
            );
        }
        return Ok(json!({"role":"assistant","content":blocks}));
    }
    Ok(message)
}

fn response_item(out: &mut Vec<V>, item: V) -> Result<()> {
    match item["type"].as_str() {
        Some("reasoning") => {}
        Some("function_call" | "custom_tool_call") => {
            let call = tool_use(&item, false)?;
            // Assistant content is canonicalized on insertion. Append in place
            // so a parallel batch never recopies all previous arguments.
            if let Some(blocks) = out
                .last_mut()
                .filter(|m| m["role"] == "assistant")
                .and_then(|m| m["content"].as_array_mut())
            {
                blocks.push(call);
            } else {
                out.push(json!({"role":"assistant","content":[call]}));
            }
        }
        Some("function_call_output" | "custom_tool_call_output") => {
            out.push(response_output(&item)?)
        }
        _ if item["role"] == "assistant" => {
            out.push(json!({"role":"assistant","content":text_blocks(&item["content"])}));
        }
        _ => out.push(item),
    }
    Ok(())
}

pub(super) fn history(input: Vec<V>, kind: Kind) -> Result<Vec<V>> {
    let mut out = Vec::with_capacity(input.len());
    for (i, item) in input.into_iter().enumerate() {
        if kind == Kind::Chat {
            out.push(chat_message(item, i)?);
        } else {
            response_item(&mut out, item).map_err(|e| anyhow::anyhow!("input[{i}] {e}"))?;
        }
    }
    Ok(out)
}

// The thread retains the arguments. Cache only what continuation needs.
pub(super) fn pending(assistant: &V) -> Vec<V> {
    parallel::blocks(assistant, "tool_use")
        .enumerate()
        .map(|(index, call)| {
            json!({
                "id": call["id"],
                "name": call["name"],
                "previous_call_index": index
            })
        })
        .collect()
}

pub(super) fn continuation(calls: &[V], history: &[V]) -> Result<Vec<V>> {
    let mut pending = std::collections::HashMap::with_capacity(calls.len());
    for call in calls {
        pending.insert(required(call, "id")?, call);
    }
    let mut matched = Vec::with_capacity(calls.len());
    for item in history
        .iter()
        .flat_map(|m| parallel::blocks(m, "tool_result"))
    {
        let id = required(item, "tool_use_id")?;
        let call = pending.remove(id).context("Unknown or repeated call_id")?;
        matched.push(call.clone());
    }
    ensure!(pending.is_empty(), "Missing tool outputs");
    Ok(matched)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn req(kind: Kind, parallel: bool) -> RequestData {
        let call = Call {
            path: "/openai/v1/responses".into(),
            post: true,
            session: None,
            client_scope: None,
            json: "{}".into(),
        };
        let data = json!({"model":"gpt-6.2-sol","parallel_tool_calls":parallel,"messages":[{"role":"user","content":"test"}],"input":"test",
            "tools":[{"type":"function","name":"A","parameters":{}},{"type":"custom","name":"B"}]});
        RequestData::new(data, &call, "local", kind, "gpt-6.2-sol".into()).unwrap()
    }
    #[test]
    fn desktop_standalone_output_is_not_a_call_result() {
        let input = vec![
            json!({"type":"function_call","call_id":"call_1","name":"probe","arguments":"{}"}),
            json!({"type":"function_call_output","id":"fco_1","name":"probe","namespace":"sg","output":"context"}),
            json!({"type":"function_call_output","call_id":"call_1","output":"actual"}),
        ];
        let items = history(input, Kind::Responses).unwrap();
        let items = items.as_slice();
        assert_eq!(
            items[1],
            json!({"role":"user","content":[
                {"type":"function_call_output","name":"probe","namespace":"sg","output":"context"}
            ]})
        );
        let calls = pending(&items[0]);
        assert!(parallel::results(&items[..2]).is_err());
        assert!(continuation(&calls, &items[1..2]).is_err());
        assert!(continuation(&[], &items[1..2]).unwrap().is_empty());
        assert_eq!(parallel::results(items).unwrap().1.len(), 1);
        assert_eq!(
            continuation(&calls, &items[1..]).unwrap()[0]["id"],
            "call_1"
        );
    }
    #[test]
    fn consecutive_calls_remain_one_batch_across_reasoning() {
        let mut input = vec![json!({"role":"assistant","content":"ready"})];
        for i in 0..64 {
            input.push(json!({"type":"reasoning"}));
            input.push(json!({
                "type":"function_call", "call_id":format!("call_{i}"),
                "namespace":"sg", "name":"probe", "arguments":{"n":i}
            }));
        }
        let messages = history(input, Kind::Responses).unwrap();
        assert_eq!(messages.len(), 1);
        let blocks = messages[0]["content"].as_array().unwrap();
        assert_eq!(blocks.len(), 65);
        assert_eq!(blocks[0], json!({"type":"text","text":"ready"}));
        assert_eq!(blocks[64]["input"]["n"], 63);
        let calls = pending(&messages[0]);
        assert_eq!(
            calls[63],
            json!({"id":"call_63","name":"sg.probe","previous_call_index":63})
        );
    }

    #[test]
    fn chat_reports_the_invalid_call_without_echoing_arguments() {
        let input = vec![json!({"role":"assistant","tool_calls":[
            {"id":"one","function":{"name":"probe","arguments":{}}},
            {"id":"two","function":{"name":"probe","arguments":"private"}}
        ]})];
        let error = history(input, Kind::Chat).unwrap_err().to_string();
        assert_eq!(
            error,
            "messages[0].tool_calls[1] Invalid JSON in `arguments`"
        );
    }

    #[test]
    fn replayed_function_arguments_are_objects() {
        for value in [V::Null, json!(" "), json!({}), json!("{}")] {
            assert_eq!(arguments(&value).unwrap(), json!({}));
        }
        for value in [json!(r#"{"n":1}"#), json!({"n":1})] {
            assert_eq!(arguments(&value).unwrap(), json!({"n":1}));
        }
        for invalid in [json!("bad"), json!("[]"), json!([]), json!(42)] {
            assert!(arguments(&invalid).is_err());
        }
    }
    #[test]
    fn item_ids_cannot_replace_call_ids() {
        for item in [
            json!({"type":"function_call_output","id":"fco_1","output":"private"}),
            json!({"type":"custom_tool_call_output","id":"ctco_1","name":"A","output":"private"}),
            json!({"type":"function_call_output","call_id":"","name":"A","output":"private"}),
            json!({"type":"function_call","id":"fc_1","name":"A","arguments":"{}"}),
        ] {
            let err = history(
                vec![json!({"role":"user","content":"hello"}), item],
                Kind::Responses,
            )
            .unwrap_err()
            .to_string();
            assert!(err.contains("input[1]") && err.contains("call_id"), "{err}");
            assert!(!err.contains("private"));
        }
    }
    #[test]
    fn both_protocols_preserve_ids_and_indices() {
        for kind in [Kind::Responses, Kind::Chat] {
            let req = req(kind, true);
            let (tx, mut rx) = mpsc::channel(20);
            let mut out = Output::new(&req, tx);
            let reply = json!({"text":"hello","calls":[
                {"tool":"A","arguments_json":"{}"},
                {"tool":"B","arguments_json":r#"{"input":"abc"}"#}
            ]});
            let assistant = out.finish(reply.to_string(), V::Null).unwrap();
            let data: V = serde_json::from_slice(&rx.try_recv().unwrap().unwrap()).unwrap();
            let pending = pending(&assistant);
            assert_eq!(pending.len(), 2);
            let input = if kind == Kind::Chat {
                let msg = &data["choices"][0]["message"];
                assert_eq!(msg["tool_calls"].as_array().unwrap().len(), 2);
                vec![
                    msg.clone(),
                    json!({"role":"tool","tool_call_id":pending[1]["id"],"content":"second"}),
                    json!({"role":"tool","tool_call_id":pending[0]["id"],"content":"first"}),
                ]
            } else {
                let mut input = data["output"].as_array().unwrap().clone();
                assert_ne!(input[1]["id"], input[1]["call_id"]);
                input.push(json!({"type":"custom_tool_call_output","call_id":pending[1]["id"],"output":"second"}));
                input.push(json!({"type":"function_call_output","call_id":pending[0]["id"],"output":"first"}));
                input
            };
            let items = history(input, kind).unwrap();
            let items = items.as_slice();
            assert_eq!(items[0], assistant);
            let (start, bindings) = parallel::results(items).unwrap();
            assert_eq!(start, 1);
            assert_eq!(bindings[0]["name"], "B");
            assert_eq!(
                continuation(&pending, &items[1..]).unwrap()[0]["previous_call_index"],
                1
            );
            assert!(continuation(&pending, &items[1..2]).is_err());
            assert!(continuation(&pending, &[items[1].clone(), items[1].clone()]).is_err());
        }
    }
    #[test]
    fn serial_mode_and_unknown_calls() {
        for kind in [Kind::Responses, Kind::Chat] {
            let serial = req(kind, false);
            assert_eq!(
                serial.params(0)["outputSchema"]["properties"]["calls"]["maxItems"],
                1
            );
            let call = json!({"tool":"A","arguments_json":"{}"});
            assert!(parallel::decode(&serial, &json!({"calls":[call, call]})).is_err());
            assert!(
                parallel::decode(
                    &serial,
                    &json!({"calls":[{"tool":"unknown","arguments_json":"{}"}]})
                )
                .is_err()
            );
        }
    }
}
