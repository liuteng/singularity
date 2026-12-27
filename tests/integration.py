"""Three isolated nodes and a real Iroh directory on loopback. Optional local relay, GPUI and explicit real Codex modes."""

import http.client
import json
import os
import socket
import subprocess as sp
import sys
import tempfile
import time
from pathlib import Path

from local_process import start_station, startup_line

binary = Path(os.environ.get("SG_BINARY", "target/debug/singularity-station")).resolve()
procs = []
relay_binary = os.getenv("SG_TEST_RELAY")
real = os.getenv("SG_TEST_CODEX") == "1"
assert not (real and os.getenv("SG_TEST_DESKTOP"))
relay = None


def port(udp=False):
    with socket.socket(type=socket.SOCK_DGRAM if udp else socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def run(n, *args, background=False, fail=False):
    env = dict(
        os.environ,
        SG_DIR=str(root / n),
        SG_BIND=station,
        SG_STATION=station,
        SG_DEMO="1",
        SG_LOOPBACK="1",
        PORT=str(ports.get(n, 0)),
    )
    env.pop("SG_RELAY", None)
    env.pop("SG_RELAY_ONLY", None)
    if relay:
        env["SG_RELAY"] = relay
        if n == "c":
            env["SG_RELAY_ONLY"] = "1"
    if real and n in "bc":
        env.pop("SG_DEMO", None)
    if background:
        p = sp.Popen(
            (["/usr/bin/arch", "-x86_64"] if os.environ.get("SG_MIXED") and n == "b" else [])
            + [binary, *args],
            env=env,
        )
        procs.append(p)
        return p
    result = sp.run([binary, *args], env=env, capture_output=True, text=True)
    assert (result.returncode != 0) == fail, result.stderr
    return result.stdout.strip()


def req(n, path="/openai/v1/models", body=None, status=200, live=False):
    c = http.client.HTTPConnection("127.0.0.1", ports[n], timeout=150)
    c.request(
        "POST" if body is not None else "GET",
        path,
        json.dumps(body) if body is not None else None,
        {
            "Authorization": "Bearer " + (root / n / "token").read_text(),
            "Content-Type": "application/json",
        },
    )
    r = c.getresponse()
    assert r.status == status, (r.status, r.read())
    if live:
        return r
    data = json.loads(r.read())
    c.close()
    return data


def wait_for_relay(proc, address):
    for _ in range(150):
        if proc.poll() is not None:
            raise RuntimeError(f"relay exited with {proc.returncode}")
        try:
            with socket.create_connection(address, timeout=0.5):
                return
        except OSError:
            time.sleep(0.1)
    raise TimeoutError("relay startup timeout")


def wait(ok):
    for i in range(180):
        if ok():
            return
        time.sleep(0.2)
    raise RuntimeError("heartbeat timeout")


with tempfile.TemporaryDirectory() as temp:
    root = Path(temp)
    station = "127.0.0.1:" + str(port(True))
    ports = {k: port() for k in "abc"}
    ids = {k: run(k, "init") for k in "sabc"}
    (root / "s/members").write_text("".join(ids[n] + " " + n + "\n" for n in "abc"))
    try:
        if relay_binary:
            relay_port = port()
            bind = f"127.0.0.1:{relay_port}"
            relay = "http://" + bind + "/"
            cfg = root / "relay.toml"
            cfg.write_text(
                f'relay_urls=["{relay}"]\nhttp_bind_addr="{bind}"\nenable_quic_addr_discovery=false\nenable_metrics=false\n'
            )
            rp = sp.Popen([relay_binary, "--config-path", cfg])
            procs.append(rp)
            wait_for_relay(rp, ("127.0.0.1", relay_port))
        server_env = dict(
            os.environ, SG_BIND=station, SG_DIR=str(root / "s"), SG_JOIN_ID=ids["s"], SG_LOOPBACK="1"
        )
        server_env.pop("SG_RELAY_ONLY", None)
        server_env.pop("SG_RELAY", None)
        if relay:
            server_env["SG_RELAY"] = relay
        procs.append(start_station(binary, server_env))
        for n in "abc":
            (root / n / "station.id").write_text(ids["s"])
            (root / n / "allow").write_text("*" if n != "c" else "")
            child = run(n, "node", background=True)
            if n == "b":
                provider = child

        def roster(n):
            p = root / n / "online.json"
            return json.loads(p.read_text()) if p.exists() else {}

        wait(lambda: all(len(roster(n)) == 3 for n in "abc"))
        print("PASS: all three nodes discover each other")
        run("a", "select", ids["c"], fail=True)
        assert not roster("a")[ids["c"]]["access"]
        assert roster("c")[ids["a"]]["access"]
        print("PASS: visible private node denies selection")
        (root / "c/allow").write_text(ids["a"])
        wait(lambda: roster("a").get(ids["c"], {}).get("access"))
        assert roster("c")[ids["a"]]["access"]
        assert not roster("b")[ids["c"]]["access"]
        print("PASS one-way and mutual grants are scoped to the right peers")
        run("a", "select", ids["b"])
        run("b", "select", ids["a"])

        def panel(target=None, key="admin", expected=200):
            c = http.client.HTTPConnection("127.0.0.1", ports["a"], timeout=8)
            c.request(
                "POST" if target else "GET",
                "/_station",
                target,
                {
                    "Authorization": "Bearer " + (root / "a" / key).read_text(),
                    "Origin": "http://127.0.0.1:" + str(ports["a"]),
                },
            )
            result = c.getresponse()
            assert result.status == expected, result.status
            body = result.read()
            c.close()
            return json.loads(body) if expected == 200 else None

        if desktop := os.getenv("SG_TEST_DESKTOP"):
            folder = root / "desktop"
            folder.mkdir(mode=0o700)
            (folder / "lan").write_text("off")
            dp = port()
            settings = {"port": dp, "station": station, "station_id": ids["s"]}
            if relay:
                settings["relay"] = relay
            (folder / "settings.json").write_text(json.dumps(settings))
            env = dict(os.environ, SG_DEMO="1", SG_LOOPBACK="1", SG_DIR=str(folder))
            for key in ["SG_STATION", "SG_STATION_ID", "SG_RELAY", "SG_RELAY_ONLY"]:
                env.pop(key, None)
            proc = sp.Popen([desktop], env=env, stdout=sp.PIPE, text=True)
            procs.append(proc)
            line = startup_line(proc)
            assert line and line[0] == "node", line
            did = line[1]
            with (root / "s/members").open("a") as out:
                out.write(did + " desktop\n")
            (root / "c/allow").write_text(ids["a"] + "\n" + did)
            wait(lambda: roster("desktop").get(ids["c"], {}).get("access"))
            for n in "bc":
                run("desktop", "select", ids[n])
                conn = http.client.HTTPConnection("127.0.0.1", dp, timeout=25)
                conn.request("GET", "/openai/v1/models")
                assert json.loads(conn.getresponse().read())["data"][0]["node"] == ids[n]
                conn.close()
            print(
                "PASS: GPUI reads imported settings, discovers and routes to B and C without a local key"
            )
            proc.terminate()
            proc.wait(timeout=10)
        if real:
            for n in "bc":
                run("a", "select", ids[n])
                expected = "relay" if relay and n == "c" else "direct"
                assert req("a")["object"] == "list"
                assert panel()["path"] == expected, panel()["path"]
                value = 317 if n == "b" else 811
                r = req(
                    "a",
                    "/openai/v1/responses",
                    {
                        "model": "gpt-6.3-astra",
                        "input": [
                            {"type": "function_call_output", "id": "fco_test", "name": "probe",
                             "namespace": "sg", "output": f"Sample number: {value}"},
                            {"role": "user", "content": "Only reply with the sample number from probe plus 7. Do not use tools."},
                        ],
                    },
                )
                assert str(value + 7) in str(
                    [item["content"] for item in r["output"] if item["type"] == "message"]
                )
                print("PASS: real remote Codex", n, expected, value + 7)
            sys.exit(0)
        assert req("a")["data"][0]["node"] == ids["b"]
        assert req("b", "/claude/v1/models")["data"][0]["node"] == ids["a"]
        print("PASS: A and B access each other without recursive forwarding")
        req("a", "/openai/v1/chat/completions", {"stream": True}, status=400)
        r = req("a", "/openai/v1/chat/completions", {"stream": True, "model": "gpt-6.3-astra"}, live=True)
        assert ids["b"] in r.readline().decode()
        panel(ids["c"], "token", 401)
        assert panel()["target"] == ids["b"] and panel()["path"] == "direct"
        assert panel(ids["c"])["target"] == ids["c"]
        print("PASS: live control panel can switch, regular API key cannot")
        req("a", "/claude/v1/messages", {"model": "claude-codex"}, status=400)
        assert req("a", "/claude/v1/messages", {"model": "claude-opus-5-6"})["node"] == ids["c"]
        start = time.monotonic()
        assert req("a")["data"][0]["node"] == ids["c"]
        assert panel()["path"] == ("relay" if relay else "direct"), panel()["path"]
        assert time.monotonic() - start < 2.5
        print("PASS: selected path", panel()["path"], "reused without another grace period")
        assert "[DONE]" in r.read().decode()
        print("PASS: same port, both protocols switch to C; stream from B completed")
        (root / "c/allow").write_text("")
        wait(lambda: not roster("a").get(ids["c"], {}).get("access", True))
        req("a", status=403)
        assert roster("c")[ids["a"]]["access"]
        print("PASS: revoked selection fails closed, opposite direction unaffected")
        run("a", "select", ids["b"])
        provider.terminate()
        provider.wait()
        wait(lambda: ids["b"] not in roster("a"))
        req("a", status=503)
        run("a", "select", "local")
        assert req("a")["data"][0]["node"] == ids["a"]
        print("PASS: offline target returns 503 until explicitly switched")
        # Real Rust bridge with intentionally missing CLI and a synthetic catalog.
        d = root / "d"
        run("d", "init")
        (d / "station.id").write_text(ids["s"])
        with (root / "s/members").open("a") as out:
            out.write(run("d", "init") + " d\n")
        (d / "allow").write_text(ids["a"])
        (d / "models_cache.json").write_text(
            '{"models":[{"visibility":"list","slug":"gpt-6.2-sol"}]}'
        )
        env = dict(
            os.environ,
            SG_DIR=str(d),
            LOCAL_CODEX_BIN=str(d / "absent"),
            CODEX_HOME=str(d),
            SG_STATION=station,
            SG_LOOPBACK="1",
            PORT="0",
        )
        env.pop("SG_DEMO", None)
        env.pop("SG_RELAY", None)
        procs.append(sp.Popen([binary, "node"], env=env))
        did = run("d", "init")
        wait(lambda: did in roster("a"))
        run("a", "select", did)
        models = req("a")
        assert models["object"] == "list"
        assert [m["id"] for m in models["data"]] == ["gpt-6.2-sol"]
        assert models["data"][0]["owned_by"] == "openai"
        req("a", "/openai/v1/models/codex", status=404)
        req("a", "/claude/v1/models/claude-codex", status=404)
        assert req("a", "/claude/v1/models")["data"][0]["id"] == "claude-sonnet-5-6"
        for path in ["/models", "/claude/models", "/claude/v1/v1/models/?limit=1"]:
            assert req("a", path)["first_id"] == "claude-sonnet-5-6"
        assert req("a", "/claude/v1/models/claude-sonnet-5-6")["id"] == "claude-sonnet-5-6"
        msg = {
            "model": "claude-sonnet-5-6",
            "max_tokens": 8,
            "messages": [{"role": "user", "content": "hello"}],
        }
        assert req("a", "/claude/v1/messages/count_tokens", msg)["input_tokens"] > 0
        config = d / "model-mappings.json"
        config.write_text(
            json.dumps(
                {
                    "custom": {"claude-team": "gpt-6.2-sol"},
                    "overrides": {"claude-fable-5-2": "gpt-6.2-sol"},
                }
            )
        )
        assert [m["id"] for m in req("a", "/claude/v1/models")["data"]] == ["claude-team"]
        count = "/claude/v1/messages/count_tokens"
        assert req("a", count, dict(msg, model="claude-fable-5-2"))["input_tokens"] > 0
        assert req("a", count, dict(msg, model="claude-team"))["input_tokens"] > 0
        del msg["model"]
        req("a", count, msg, status=400)
        req("a", "/claude/v1/models/claude-sonnet-4-5", status=404)
        config.unlink()
        req("a", "/claude/v1/models/claude-team", status=404)
        req("a", "/openai/v1/responses", {"model":"gpt-6.2-sol","input":"test"}, status=503)
        # The real provider has no CLI. Valid Desktop outputs must reach the
        # same readiness check. An item ID alone must never bind a result.
        output = {"type": "function_call_output", "id": "fco_test", "output": "sample"}
        body = {"model": "gpt-6.2-sol", "input": [dict(output, name="probe", namespace="sg")]}
        req("a", "/openai/v1/responses", body, status=503)
        body["input"] = [output]
        error = req("a", "/openai/v1/responses", body, status=400)["error"]["message"]
        assert "input[0]" in error and "call_id" in error
        print("PASS: remote Desktop standalone output and invalid ID handling")
        print("PASS: remote mappings, one alias per model, explicit requests and missing-CLI 503")
        (d / "models_cache.json").write_text('{"models":[]}')
        assert req("a") == {"object": "list", "data": []}
        for path in ["/claude/v1/models", "/models", "/anthropic/v1/models?limit=1"]:
            assert req("a", path) == {
                "data": [], "has_more": False, "first_id": None, "last_id": None
            }
        req("a", count, dict(msg, model="claude-codex"), status=400)
        req("a", "/openai/v1/responses", {"model": "codex", "input": "test"}, status=400)
        print("PASS: empty remote catalogs reject default aliases")
    finally:
        for p in procs:
            if p.poll() is None:
                p.terminate()
        for p in procs:
            p.wait()
