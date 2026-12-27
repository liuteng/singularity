"""No account or network service required. Fake Codex stdio, real Rust HTTP and SSE."""

import concurrent.futures
import http.client
import json
import os
import re
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

fake = r"""
import json,sys,time
threads=0
def send(data):print(json.dumps(data),flush=True)
for line in sys.stdin:
    msg=json.loads(line)
    method=msg.get("method")
    p=msg.get("params",{})
    with open(LOG,"a") as f:f.write(method+"\n")
    if "id" not in msg:continue
    result={}
    if method=="initialize":assert p["clientInfo"]["version"]==VERSION
    if method=="account/read":result={"account":{"type":"chatgpt"}}
    if method=="config/read":result={"config":{"mcp_servers":{"local":{}}}}
    if method=="thread/start":
        assert p["config"]["mcp_servers.local.enabled"] is False
        assert p["sandbox"]=="read-only" and p["ephemeral"]
        with open(LOG,"a") as f:f.write("model "+p["model"]+"\n")
        threads+=1
        result={"thread":{"id":str(threads)}}
    if method=="turn/start":
        thread=p["threadId"]
        turn=str(msg["id"])
        def event(name,**kw):
            send({"method":name,"params":{"threadId":thread,"turnId":turn,**kw}})
        event("item/started",item={"type":"agentMessage","phase":"commentary","id":"draft"})
        event("item/agentMessage/delta",itemId="draft",delta="NEVER_EMIT")
        event("item/agentMessage/delta",itemId="final",delta="你好")
        if "CANCEL_ME" in p["input"][0]["text"]:time.sleep(.3)
        result={"turn":{"id":turn}}
    send({"id":msg["id"],"result":result})
    if method=="turn/start":
        if "CANCEL_ME" in p["input"][0]["text"]:continue
        event("item/completed",item={"type":"agentMessage","phase":"final_answer","text":"你好！"})
        event("turn/completed",turn={"id":turn,"status":"completed"})
"""
with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    log = root / "rpc.log"
    cli = root / "codex"
    manifest = Path(__file__).resolve().parents[1] / "Cargo.toml"
    version = re.search(r'^version\s*=\s*"([^"]+)"', manifest.read_text(), re.MULTILINE)[1]
    cli.write_text(
        "#!"
        + sys.executable
        + "\nVERSION="
        + repr(version)
        + "\nLOG="
        + repr(str(log))
        + "\n"
        + fake
    )
    cli.chmod(0o700)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    env = dict(
        os.environ,
        PORT=str(port),
        SG_DIR=folder,
        SG_LOOPBACK="1",
        CODEX_HOME=folder,
        LOCAL_CODEX_BIN=str(cli),
    )
    for key in ["SG_STATION", "SG_RELAY", "SG_DEMO"]:
        env.pop(key, None)
    binary = Path(
        os.environ.get("SG_NATIVE", "target/debug/examples/native")
    ).resolve()
    p = subprocess.Popen([binary], env=env, cwd=folder)

    def post(path, body, session=""):
        c = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        h = {"Content-Type": "application/json"}
        if session:
            h["x-session-id"] = session
        c.request("POST", path, json.dumps(body), h)
        r = c.getresponse()
        assert r.status == 200, (r.status, r.read())
        return r, c

    try:
        for _ in range(100):
            if log.exists():
                break
            time.sleep(0.05)
        routes = {
            "claude-opus-5-6": "gpt-6.3-astra",
            "claude-opus-5-5": "gpt-6.2-astra",
            "claude-sonnet-5-6": "gpt-6.2-sol",
            "claude-fable-5-2": "gpt-6.1-terra",
            "claude-sonnet-5-5": "gpt-6.1-sol",
            "claude-mythos-5-2": "gpt-6-astra",
            "claude-sonnet-5": "gpt-6-sol",
            "claude-haiku-5-5": "gpt-6-luna",
            "claude-haiku-4-5-20251001": "gpt-5.6-luna",
        }
        cache = root / "models_cache.json"
        visible = list(routes.values())
        cache.write_text(json.dumps({
            "models": [{"slug": name, "visibility": "list"} for name in visible]
            + [{"slug": "hidden", "visibility": "hide"}, {"slug": visible[0], "visibility": "list"}]
            + [{"slug": name, "visibility": "list"} for name in ["default", "codex", "claude-codex"]]
        }))
        path = "/claude/v1/messages"
        question = {
            "model": "claude-sonnet-5-6",
            "messages": [{"role": "user", "content": "hello"}],
            "max_tokens": 64,
        }

        def concurrent_turn(i):
            r, c = post(path, question, "s" + str(i))
            assert json.load(r)["content"] == [{"type": "text", "text": "你好！"}]
            c.close()

        with concurrent.futures.ThreadPoolExecutor(12) as pool:
            list(pool.map(concurrent_turn, range(12)))
        assert log.read_text().splitlines().count("initialize") == 1
        print("PASS 12 concurrent turns, one process, early deltas, no commentary")
        for sid, expected in [("s1", "reused"), ("isolated", "new")]:
            r, c = post(path, dict(question, stream=True), sid)
            assert r.getheader("x-singularity-session") == expected
            events = [json.loads(line[6:]) for line in r if line.startswith(b"data: ")]
            assert events[-1]["type"] == "message_stop"
            assert (
                "".join(e["delta"]["text"] for e in events if e["type"] == "content_block_delta")
                == "你好！"
            )
            c.close()
        r, c = post("/openai/v1/chat/completions", dict(question, model="gpt-6.2-sol"))
        assert json.load(r)["choices"][0]["message"]["content"] == "你好！"
        c.close()
        r, c = post("/openai/v1/responses", dict(model="gpt-6.2-sol", input="hi"))
        previous = json.load(r)["id"]
        c.close()
        r, c = post(
            "/openai/v1/responses",
            dict(model="gpt-6.2-sol", input="next", previous_response_id=previous, stream=True),
        )
        assert r.getheader("x-singularity-session") == "reused"
        assert b"response.completed" in r.read()
        c.close()
        print("PASS session isolation, SSE, Chat and Responses continuation")
        desktop_input = [
            {"type": "additional_tools", "role": "developer", "tools": []},
            {"role": "user", "content": "test"},
            {"type": "function_call_output", "id": "fco_1", "name": "probe",
             "namespace": "sg", "output": [{"type": "input_text", "text": "result"}]},
        ]
        r, c = post("/openai/v1/responses", dict(model="gpt-6.2-sol", input=desktop_input, stream=True))
        assert b"response.completed" in r.read()
        c.close()
        print("PASS Desktop standalone function output through Responses SSE")
        r, c = post(
            path, dict(question, stream=True, messages=[{"role": "user", "content": "CANCEL_ME"}])
        )
        r.readline()
        r.close()
        c.close()
        for _ in range(50):
            if "turn/interrupt" in log.read_text():
                break
            time.sleep(0.05)
        assert log.read_text().splitlines().count("turn/interrupt") == 1
        concurrent_turn(22)
        print("PASS disconnect interrupts late turn exactly once, other sessions survive")

        # Compare public model IDs with the actual thread/start model, including after a hot edit.
        def catalog(url="/claude/v1/models", status=200):
            c = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
            c.request("GET", url)
            r = c.getresponse()
            data = json.load(r)
            c.close()
            assert r.status == status, data
            return data

        def selected(url, body, public, actual, session=""):
            r, c = post(url, body, session)
            assert json.load(r)["model"] == public
            assert r.getheader("x-singularity-session") == "new"
            c.close()
            routes = [s[6:] for s in log.read_text().splitlines() if s.startswith("model ")]
            assert routes[-1] == actual, (routes[-1], actual)

        models = catalog("/openai/v1/models")["data"]
        assert [m["id"] for m in models] == visible
        assert all(m["owned_by"] == "openai" for m in models)
        assert catalog("/openai/v1/models/" + visible[0]) == models[0]
        aliases = catalog()["data"]
        assert [m["id"] for m in aliases] == list(routes)
        for alias, target in routes.items():
            assert catalog("/claude/v1/models/" + alias)["id"] == alias
            selected(path, dict(question, model=alias), alias, target)
        catalog("/claude/v1/models/claude-sonnet-4-6", 404)
        print("PASS nine distinct Claude aliases reach the matching OpenAI thread/start models")

        def reject(url, body):
            c = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
            c.request("POST", url, json.dumps(body), {"Content-Type": "application/json"})
            r = c.getresponse()
            data = json.load(r)
            c.close()
            assert r.status == 400 and "model" in data["error"]["message"].lower(), (url, data)

        config = root / "model-mappings.json"
        config.write_text(json.dumps({"codex_default": visible[0], "claude_default": "claude-opus-5-6"}))
        missing = {"messages": question["messages"], "max_tokens": 64}
        starts = log.read_text().splitlines().count("thread/start")
        for url in ["/openai/v1/chat/completions", "/openai/v1/responses", path, path + "/count_tokens"]:
            body = {"input": "hello"} if url.endswith("responses") else missing
            reject(url, body)
            for invalid in [None, False, 17, "", "  ", "default", "codex", "claude-codex", "missing"]:
                reject(url, dict(body, model=invalid))
        assert starts == log.read_text().splitlines().count("thread/start")
        for api in ("openai", "claude"):
            for id_ in ("default", "codex", "claude-codex"):
                catalog(f"/{api}/v1/models/{id_}", 404)
        print("PASS all four endpoints reject missing, reserved and unknown model IDs before inference")

        settings = {
            "overrides": {"claude-sonnet-5-6": "gpt-6.3-astra"},
            "custom": {"claude-lab": "gpt-6.2-sol", "claude-offline": "missing"},
        }
        config.write_text(json.dumps(settings))
        page = catalog("/claude/v1/models?limit=1")
        assert page["first_id"] == "claude-sonnet-5-6" and page["has_more"]
        assert len(catalog("/claude/v1/models?after_id=claude-sonnet-5-6")["data"]) == 8
        assert catalog("/claude/v1/models/claude-lab")["id"] == "claude-lab"
        assert catalog("/openai/v1/models")["data"] == models
        catalog("/openai/v1/models/claude-lab", 404)
        catalog("/claude/v1/models/claude-offline", 404)
        selected(path, dict(missing, model="sonnet"), "sonnet", "gpt-6.3-astra")
        lab = dict(missing, model="claude-lab")
        selected(path, lab, "claude-lab", "gpt-6.2-sol", "mapped")
        settings["custom"]["claude-lab"] = "gpt-6.3-astra"
        config.write_text(json.dumps(settings))
        selected(path, lab, "claude-lab", "gpt-6.3-astra", "mapped")
        assert len(catalog()["data"]) == 8
        r, c = post(path + "/count_tokens", lab)
        assert json.load(r)["input_tokens"] > 0
        c.close()
        config.unlink()
        catalog("/claude/v1/models/claude-lab", 404)
        selected(path, question, "claude-sonnet-5-6", "gpt-6.2-sol")
        empty = {"data": [], "has_more": False, "first_id": None, "last_id": None}
        cache.write_text('{"models":[{"slug":"local-b","visibility":"list"}]}')
        assert catalog() == empty
        config.write_text(json.dumps({"custom": {"claude-team": "local-b"}}))
        assert [m["id"] for m in catalog()["data"]] == ["claude-team"]
        cache.unlink()
        assert catalog("/openai/v1/models") == {"object": "list", "data": []}
        assert catalog() == empty
        reject(path, question)
        print("PASS custom aliases, provider ordering, live edits, session separation and empty catalogs")
    finally:
        p.terminate()
        p.wait(timeout=4)

    # A CLI can be executable but incompatible with the app-server protocol.
    broken = root / "broken"
    broken.mkdir()
    stub = broken / "codex"
    stub.write_text("#!/bin/sh\necho tried >> \"$CODEX_HOME/attempts\"\nexit 1\n")
    stub.chmod(0o700)
    env.update(PATH=os.pathsep.join([str(broken), str(broken), folder]), PORT="0")
    for pin, expected in [(stub, "启动失败"), (root / "missing", "未安装 Codex"), (None, "已登录")]:
        env.pop("LOCAL_CODEX_BIN", None)
        if pin:
            env["LOCAL_CODEX_BIN"] = str(pin)
        startup = root / "startup"
        with startup.open("w") as out:
            process = subprocess.Popen([binary], env=env, cwd=folder, stdout=out)
            try:
                for _ in range(150):
                    if f"Codex {expected}" in startup.read_text():
                        break
                    time.sleep(0.05)
                else:
                    raise AssertionError((pin, startup.read_text()))
            finally:
                process.terminate()
                process.wait(timeout=4)
    assert (root / "attempts").read_text().splitlines() == ["tried", "tried"]
    assert log.read_text().splitlines().count("initialize") == 2
    print("PASS explicit CLI pin, duplicate PATH entries and App Server fallback")
