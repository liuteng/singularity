use super::*;
pub struct Output<'a> {
    pub req: &'a RequestData,
    pub tx: mpsc::Sender<Chunk>,
    pub id: String,
    seq: usize,
    started: bool,
    decoder: TextDecoder,
    emitted: String,
}
// Decode only top-level text. Skip nested calls and escaped JSON in arguments.
#[derive(Default)]
struct TextDecoder {
    depth: usize,
    quoted: bool,
    escape: bool,
    value: bool,
    text: bool,
    token: String,
    pending: String,
}
impl TextDecoder {
    fn push(&mut self, part: &str) -> String {
        let mut out = String::new();
        for c in part.chars() {
            if !self.quoted {
                match c {
                    '{' | '[' => self.depth += 1,
                    '}' | ']' => self.depth = self.depth.saturating_sub(1),
                    '"' => self.quoted = true,
                    ':' => self.value = true,
                    ',' => {
                        self.text = false;
                        self.value = false;
                    }
                    _ => {}
                }
                continue;
            }
            if c == '"' && !self.escape {
                if !self.value {
                    self.text = self.depth == 1 && self.token == "text";
                }
                self.token.clear();
                self.quoted = false;
                continue;
            }
            if !self.value {
                self.token.push(c)
            } else if self.text {
                if c == '\\' || !self.pending.is_empty() {
                    self.pending.push(c);
                    if let Ok(s) = serde_json::from_str::<String>(&format!("\"{}\"", self.pending))
                    {
                        out.push_str(&s);
                        self.pending.clear()
                    }
                } else {
                    out.push(c)
                }
            }
            self.escape = c == '\\' && !self.escape;
        }
        out
    }
}
impl<'a> Output<'a> {
    pub fn new(req: &'a RequestData, tx: mpsc::Sender<Chunk>) -> Self {
        Self {
            req,
            tx,
            id: format!(
                "{}{}",
                match req.kind {
                    Kind::Claude => "msg_",
                    Kind::Chat => "chatcmpl-",
                    Kind::Responses => "resp_",
                },
                id()
            ),
            seq: 0,
            started: false,
            decoder: TextDecoder::default(),
            emitted: String::new(),
        }
    }
    fn event(&mut self, name: &str, mut value: V) -> Result<()> {
        if !self.req.stream {
            return Ok(());
        }
        let prefix = if name.is_empty() {
            String::new()
        } else {
            value["type"] = json!(name);
            if self.req.kind == Kind::Responses {
                value["sequence_number"] = json!(self.seq);
                self.seq += 1;
            }
            format!("event: {name}\n")
        };
        self.send(format!("{prefix}data: {value}\n\n"))
    }
    fn send(&self, data: String) -> Result<()> {
        self.tx
            .try_send(Ok(Bytes::from(data)))
            .map_err(|_| anyhow::anyhow!("client too slow"))
    }
    fn base(&self) -> V {
        let r = self.req;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        match r.kind {
            Kind::Claude => {
                json!({"id":self.id,"type":"message","role":"assistant","model":r.public,"content":[],"stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":r.estimate,"output_tokens":0}})
            }
            Kind::Chat => {
                json!({"id":self.id,"model":r.public,"object":"chat.completion.chunk","created":now})
            }
            Kind::Responses => {
                json!({"id":self.id,"model":r.public,"object":"response","created_at":now,"status":"in_progress","output":[],"usage":null,"error":null})
            }
        }
    }
    pub fn begin(&mut self) -> Result<()> {
        let base = self.base();
        match self.req.kind {
            Kind::Claude => self.event("message_start", json!({"message":base})),
            Kind::Chat => self.chat(json!({"role":"assistant","content":""}), V::Null),
            Kind::Responses => {
                self.event("response.created", json!({"response":base}))?;
                self.event("response.in_progress", json!({"response":base}))
            }
        }
    }
    fn chat(&mut self, delta: V, reason: V) -> Result<()> {
        let mut v = self.base();
        v["choices"] = json!([{"index":0,"delta":delta,"finish_reason":reason}]);
        self.event("", v)
    }
    pub fn delta(&mut self, part: &str) -> Result<()> {
        if !self.req.stream {
            return Ok(());
        }
        if self.req.tools.is_empty() {
            return self.text(part);
        }
        let part = self.decoder.push(part);
        self.text(&part)
    }
    fn text(&mut self, part: &str) -> Result<()> {
        if part.is_empty() {
            return Ok(());
        }
        let item = format!("msg_{}", self.id);
        if !self.started {
            match self.req.kind {
                Kind::Claude => self.event(
                    "content_block_start",
                    json!({"index":0,"content_block":{"type":"text","text":""}}),
                )?,
                Kind::Responses => {
                    self.event("response.output_item.added",json!({"output_index":0,"item":{"id":item,"type":"message","role":"assistant","status":"in_progress","content":[]}}))?;
                    self.event("response.content_part.added",json!({"output_index":0,"content_index":0,"item_id":item,"part":{"type":"output_text","text":"","annotations":[]}}))?;
                }
                _ => {}
            }
            self.started = true;
        }
        self.emitted.push_str(part);
        match self.req.kind {
            Kind::Claude => self.event(
                "content_block_delta",
                json!({"index":0,"delta":{"type":"text_delta","text":part}}),
            ),
            Kind::Chat => self.chat(json!({"content":part}), V::Null),
            Kind::Responses => self.event(
                "response.output_text.delta",
                json!({"item_id":item,"output_index":0,"content_index":0,"delta":part}),
            ),
        }
    }
    pub fn finish(&mut self, raw: String, usage: V) -> Result<V> {
        let r = self.req;
        let (text, calls) = if r.tools.is_empty() {
            (raw, vec![])
        } else {
            let result: V = serde_json::from_str(&raw)?;
            let calls = parallel::decode(r, &result)?;
            (
                result["text"].as_str().context("Missing text")?.to_owned(),
                calls,
            )
        };
        ensure!(!text.is_empty() || !calls.is_empty(), "Missing result");
        let tail = text.strip_prefix(&self.emitted).context("Invalid stream")?;
        self.text(tail)?;
        let mut result = self.base();
        let mut content = Vec::new();
        let mut output = vec![];
        let input_tokens = usage["inputTokens"].as_u64().unwrap_or(r.estimate as u64);
        let output_tokens = usage["outputTokens"]
            .as_u64()
            .unwrap_or(text.len().div_ceil(3) as u64);
        let has_tool = !calls.is_empty();
        if self.started {
            content.push(json!({"type":"text","text":text}));
            match r.kind {
                Kind::Claude => self.event("content_block_stop", json!({"index":0}))?,
                Kind::Responses => {
                    let item = format!("msg_{}", self.id);
                    let part = json!({"type":"output_text","text":text,"annotations":[]});
                    self.event(
                        "response.output_text.done",
                        json!({"item_id":item,"output_index":0,"content_index":0,"text":text}),
                    )?;
                    self.event(
                        "response.content_part.done",
                        json!({"item_id":item,"output_index":0,"content_index":0,"part":part}),
                    )?;
                    let msg = json!({"id":item,"type":"message","role":"assistant","status":"completed","content":[part]});
                    self.event(
                        "response.output_item.done",
                        json!({"output_index":0,"item":msg}),
                    )?;
                    output.push(msg);
                }
                _ => {}
            }
        }
        let mut chat_message = json!({"role":"assistant","content":text});
        for (ordinal, (pos, input)) in calls.into_iter().enumerate() {
            let name = &r.names[pos];
            let index = content.len();
            let id = format!(
                "{}{}",
                if r.kind == Kind::Claude {
                    "toolu_"
                } else {
                    "call_"
                },
                id()
            );
            content.push(json!({"type":"tool_use","id":id,"name":name,"input":input}));
            match r.kind {
                Kind::Claude => {
                    self.event("content_block_start",json!({"index":index,"content_block":{"type":"tool_use","id":id,"name":name,"input":{}}}))?;
                    self.event("content_block_delta",json!({"index":index,"delta":{"type":"input_json_delta","partial_json":input.to_string()}}))?;
                    self.event("content_block_stop", json!({"index":index}))?;
                }
                Kind::Chat => {
                    let mut call = if r.tools[pos]["type"] == "custom" {
                        json!({"id":id,"type":"custom","custom":{"name":name,"input":input["input"]}})
                    } else {
                        json!({"id":id,"type":"function","function":{"name":name,"arguments":input.to_string()}})
                    };
                    if ordinal == 0 {
                        chat_message["tool_calls"] = json!([]);
                    }
                    chat_message["tool_calls"]
                        .as_array_mut()
                        .unwrap()
                        .push(call.clone());
                    call["index"] = json!(ordinal);
                    self.chat(json!({"tool_calls":[call]}), V::Null)?;
                }
                Kind::Responses => {
                    let custom = r.tools[pos]["type"] == "custom";
                    let (ty, field, event, value) = if custom {
                        (
                            "custom_tool_call",
                            "input",
                            "custom_tool_call_input",
                            input["input"]
                                .as_str()
                                .context("Invalid custom tool")?
                                .to_string(),
                        )
                    } else {
                        (
                            "function_call",
                            "arguments",
                            "function_call_arguments",
                            input.to_string(),
                        )
                    };
                    let call_id = id;
                    let id = format!("{}_{}", if custom { "ctc" } else { "fc" }, &call_id[5..]);
                    let mut item = json!({"id":id,"type":ty,"call_id":call_id,"name":name,"status":"in_progress"});
                    if let Some(ns) = r.tools[pos]["_namespace"].as_str() {
                        let n = name.strip_prefix(&format!("{ns}.")).unwrap_or(name);
                        item["namespace"] = json!(ns);
                        item["name"] = json!(n);
                    }
                    item[field] = json!("");
                    self.event(
                        "response.output_item.added",
                        json!({"output_index":index,"item":item}),
                    )?;
                    self.event(
                        &format!("response.{event}.delta"),
                        json!({"item_id":id,"output_index":index,"delta":value}),
                    )?;
                    let mut done = json!({"item_id":id,"output_index":index,"name":item["name"]});
                    done[field] = json!(value);
                    self.event(&format!("response.{event}.done"), done)?;
                    item["status"] = json!("completed");
                    item[field] = json!(value);
                    self.event(
                        "response.output_item.done",
                        json!({"output_index":index,"item":item}),
                    )?;
                    output.push(item);
                }
            }
        }
        match r.kind {
            Kind::Claude => {
                let stop = if has_tool { "tool_use" } else { "end_turn" };
                result["stop_reason"] = json!(stop);
                result["content"] = json!(content);
                result["usage"] =
                    json!({"input_tokens":input_tokens,"output_tokens":output_tokens});
                self.event("message_delta",json!({"delta":{"stop_reason":stop,"stop_sequence":null},"usage":result["usage"]}))?;
                self.event("message_stop", json!({}))?;
            }
            Kind::Chat => {
                let stop = if has_tool { "tool_calls" } else { "stop" };
                result["object"] = json!("chat.completion");
                result["choices"] =
                    json!([{"index":0,"message":chat_message,"finish_reason":stop}]);
                result["usage"] = json!({"prompt_tokens":input_tokens,"completion_tokens":output_tokens,"total_tokens":input_tokens+output_tokens});
                self.chat(json!({}), json!(stop))?;
                if r.stream {
                    self.send("data: [DONE]\n\n".into())?;
                }
            }
            Kind::Responses => {
                result["status"] = json!("completed");
                result["output"] = json!(output);
                result["parallel_tool_calls"] = json!(r.parallel);
                result["usage"] = json!({"input_tokens":input_tokens,"output_tokens":output_tokens,"total_tokens":input_tokens+output_tokens});
                self.event("response.completed", json!({"response":result}))?;
            }
        }
        if !r.stream {
            self.send(result.to_string())?
        }
        Ok(request::message("assistant", json!(content)))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fragments() {
        let mut decoder = TextDecoder::default();
        let raw = r#"{"arguments_json":"{\"text\":\"hidden\"}","text":"你\n\u597d\ud83c\udf0d\"!","tool":""}"#;
        let actual = raw
            .chars()
            .map(|c| decoder.push(&c.to_string()))
            .collect::<String>();
        assert_eq!(actual, "你\n好🌍\"!");
    }
}
