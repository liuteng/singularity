"""Real model acceptance, with synthetic tool output. No tools execute."""

import http.client
import json

from live_gateway import gateway, test_model


def post(kind, body):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=130)
    c.request("POST", "/openai/v1/" + kind, json.dumps(body), {"Content-Type": "application/json"})
    r = c.getresponse()
    assert r.status == 200, (r.status, r.read()[:300])
    reuse = r.getheader("x-singularity-session")
    if body.get("stream"):
        items = []
        for line in r:
            if line.startswith(b"data: ") and line.strip() != b"data: [DONE]":
                items.append(json.loads(line[6:]))
        data = items
    else:
        data = json.load(r)
    c.close()
    return reuse, data


prompt = "In ONE turn request both functions Alpha and Beta, exactly once each. Send label x to Alpha and label y to Beta. Only after results arrive, reply with the code from Alpha then the code from Beta separated by a slash. Do not infer the codes."
tools = [
    {
        "name": name,
        "description": "Fetch a test code",
        "parameters": {
            "type": "object",
            "properties": {"label": {"type": "string"}},
            "required": ["label"],
        },
    }
    for name in ["Alpha", "Beta"]
]
codes = {"Alpha": "WAVE-481", "Beta": "LEAF-652"}

with gateway() as port:
    model = test_model(port, "openai")
    for kind in ["chat/completions", "responses"]:
        body = dict(model=model, parallel_tool_calls=True, tool_choice="required", stream=True)
        if kind == "responses":
            body.update(input=prompt, tools=[dict(t, type="function") for t in tools])
        else:
            body.update(
                messages=[{"role": "user", "content": prompt}],
                tools=[{"type": "function", "function": t} for t in tools],
            )
        _, events = post(kind, body)
        body.update(stream=False, tool_choice="auto")
        if kind == "responses":
            response = events[-1]["response"]
            calls = [i for i in response["output"] if i["type"] == "function_call"]
            assert len(calls) == 2 and len({x["call_id"] for x in calls}) == 2
            assert {x["name"] for x in calls} == set(codes)
            body.update(
                previous_response_id=response["id"],
                input=[
                    dict(type="function_call_output", call_id=c["call_id"], output=codes[c["name"]])
                    for c in reversed(calls)
                ],
            )
        else:
            calls = [t for e in events for t in e["choices"][0]["delta"].get("tool_calls", [])]
            assert [c.pop("index") for c in calls] == [0, 1] and len({c["id"] for c in calls}) == 2
            assert {c["function"]["name"] for c in calls} == set(codes)
            content = "".join(e["choices"][0]["delta"].get("content", "") for e in events)
            body["messages"].append(
                dict(role="assistant", content=content or None, tool_calls=calls)
            )
            body["messages"].extend(
                dict(role="tool", tool_call_id=c["id"], content=codes[c["function"]["name"]])
                for c in reversed(calls)
            )
        reuse, final = post(kind, body)
        answer = (
            final["output"][0]["content"][0]["text"]
            if kind == "responses"
            else final["choices"][0]["message"]["content"]
        )
        print(kind, len(calls), reuse, answer[:60], flush=True)
        assert reuse == "reused" and "WAVE-481/LEAF-652" in answer.replace(" ", "")
