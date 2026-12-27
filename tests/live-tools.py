"""Opt-in real model test. Echo is a synthetic tool; nothing is executed."""

import http.client
import json

from live_gateway import gateway, test_model

tool = {
    "name": "Echo",
    "description": "Return a test code for a label.",
    "input_schema": {
        "type": "object",
        "properties": {"label": {"type": "string"}},
        "required": ["label"],
    },
}
messages = [
    {
        "role": "user",
        "content": "Call Echo twice in parallel in one round for labels river and hill. When both results arrive reply ONLY with river code, slash, hill code in that order.",
    }
]


def turn(forced):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=95)
    request = {
        "model": model,
        "messages": messages,
        "max_tokens": 128,
        "tools": [tool],
        "stream": True,
    }
    if forced:
        request["tool_choice"] = {"type": "tool", "name": "Echo"}
    c.request(
        "POST",
        "/claude/v1/messages",
        json.dumps(request),
        {"Content-Type": "application/json", "Sec-Fetch-Site": "none"},
    )
    r = c.getresponse()
    assert r.status == 200, (r.status, r.read()[:160])
    print("thread", r.getheader("x-singularity-session"), flush=True)
    if not forced:
        assert r.getheader("x-singularity-session") == "reused"
    blocks = []
    args = {}
    events = []
    for line in r:
        if not line.startswith(b"data: "):
            continue
        item = json.loads(line[6:])
        t = item["type"]
        events.append(t)
        if t == "content_block_start":
            assert item["index"] == len(blocks)
            blocks.append(item["content_block"])
        if t == "content_block_delta":
            delta = item["delta"]
            if "text" in delta:
                blocks[-1]["text"] += delta["text"]
            else:
                idx = item["index"]
                args[idx] = args.get(idx, "") + delta["partial_json"]
        if t == "message_delta":
            print("stop", item["delta"]["stop_reason"])
    print(events[:4], events[-2:])
    assert events[0] == "message_start" and events[-1] == "message_stop", events
    for idx, value in args.items():
        blocks[idx]["input"] = json.loads(value)
    c.close()
    return blocks


with gateway() as port:
    model = test_model(port, "claude")
    first = turn(True)
    calls = [b for b in first if b["type"] == "tool_use"]
    assert len(calls) == 2 and len({b["id"] for b in calls}) == 2, first
    assert {b["input"]["label"] for b in calls} == {"river", "hill"}
    codes = {"river": "BLUE-816", "hill": "RED-923"}
    results = [
        {
            "type": "tool_result",
            "tool_use_id": b["id"],
            "content": [{"type": "text", "text": codes[b["input"]["label"]]}],
        }
        for b in reversed(calls)
    ]
    messages.extend([{"role": "assistant", "content": first}, {"role": "user", "content": results}])
    second = turn(False)
    assert "BLUE-816/RED-923" in second[0]["text"].replace(" ", ""), second
    print("PASS two calls, reversed results, correct correlation and original thread")
