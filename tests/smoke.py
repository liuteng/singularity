"""Run a GPUI process in an isolated directory. No real login or inference."""

import http.client
import ipaddress
import json
import os
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

binary = Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/singularity-desktop").resolve()
with tempfile.TemporaryDirectory() as root:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    env = dict(os.environ, SG_DIR=root, SG_DEMO="1", PORT=str(port), SG_LOOPBACK="1")
    for key in ["SG_STATION", "SG_RELAY"]:
        env.pop(key, None)
    cmd = (["/usr/bin/arch", sys.argv[2]] if len(sys.argv) > 2 else []) + [str(binary)]
    output = Path(root, "startup.log")
    with output.open("wb") as log:
        app = subprocess.Popen(cmd, env=env, stdout=log)

    def call(path, expected=200, host="127.0.0.1", headers=None, post=False, body=None):
        conn = http.client.HTTPConnection(host, port, timeout=3)
        if post and body is None:
            body = {"model": "gpt-6.3-astra" if path.startswith("/openai/") else "claude-opus-5-6"}
        conn.request("POST" if post else "GET", path, json.dumps(body) if post else None, headers or {})
        resp = conn.getresponse()
        data = resp.read()
        conn.close()
        assert resp.status == expected, (path, resp.status, expected)
        return data

    try:
        for i in range(100):
            assert app.poll() is None, app.returncode
            try:
                call("/health")
                break
            except ConnectionRefusedError:
                time.sleep(0.1)
        else:
            raise TimeoutError("Gateway did not start")
        for _ in range(150):
            assert app.poll() is None, app.returncode
            if b"Singularity window ready" in output.read_bytes().splitlines():
                break
            time.sleep(0.1)
        else:
            raise TimeoutError("Gateway responded but the GPUI window did not render")
        print("PASS gateway and GPUI window frame")
        for path in ["/openai/v1/models", "/claude/v1/models"]:
            models = json.loads(call(path))["data"]
            assert models and all(m["id"] not in {"codex", "claude-codex"} for m in models)
        for path in ["/openai/v1/chat/completions", "/claude/v1/messages"]:
            call(path, 400, post=True, body={})
            call(path, 400, post=True, body={"model":"default"})
            assert json.loads(call(path, post=True))["path"] == path
        native = {"Sec-Fetch-Site": "none", "Sec-Fetch-Mode": "cors"}
        for path in [
            "/claude/v1/models",
            "/claude/models",
            "/models",
            "/v1/models",
            "/claude/v1/v1/models/?limit=1",
            "/claude/v1/models/claude-opus-5-6",
        ]:
            assert json.loads(call(path, headers=native))["data"]
        same = {"Origin": f"http://127.0.0.1:{port}", "Sec-Fetch-Site": "same-origin"}
        call("/claude/v1/models", headers=same)
        call("/claude/v1/messages", headers=native, post=True)
        call("/claude/v1/messages/count_tokens", headers=same, post=True)
        call("/claude/v1/messages", 403, headers={"Sec-Fetch-Site": "cross-site"}, post=True)
        call("/claude/v1/models", 403, headers={"Origin": "https://untrusted.example"})
        call("/_station", 404)
        call("/openai/v1/models", 403, headers={"Origin": "https://untrusted.example"})
        call("/openai/v1/models", 403, headers={"Host": f"rebind.example:{port}"})
        assert subprocess.run(cmd, env=env, capture_output=True, timeout=4).returncode != 0
        print(
            "PASS desktop, single instance, both protocols without credentials, blocked admin and browser origins"
        )
        ip = subprocess.run(
            ["ipconfig", "getifaddr", "en0"], capture_output=True, text=True
        ).stdout.strip()
        if ip and ipaddress.IPv4Address(ip).is_private:
            call("/claude/v1/models", host=ip)
            Path(root, "lan").write_text("off")
            call("/claude/v1/models", 403, host=ip)
            call("/claude/v1/models")
            print("PASS LAN interface on/off and loopback continuity")
        else:
            print("SKIP no private en0 address")
    finally:
        if app.poll() is None:
            app.terminate()
        app.wait(timeout=5)

    # Exercise macOS file identities without demo mode or the user's Codex profile.
    if sys.platform == "darwin":
        env.pop("SG_DEMO")
        env.update(CODEX_HOME=root, LOCAL_CODEX_BIN=str(Path(root, "missing-cli")))
        identity = Path(root, "identity")
        settings = Path(root, "settings.json")
        target = Path(root, "target")
        allow = Path(root, "allow")
        Path(root, "lan").write_text("off")
        Path(root, "models_cache.json").write_text(json.dumps({
            "models": [{"slug": "gpt-6.2-sol", "visibility": "list"}]
        }))
        old = {"station": "127.0.0.1:1", "station_id": "invalid", "port": port}
        settings.write_text(json.dumps(old))
        allow.write_text("*")
        target.write_text("remote")
        for case in ("new", "restart", "invalid-key", "invalid-station"):
            if case == "invalid-key":
                identity.write_bytes(b"broken")
                settings.write_text(json.dumps(old))
            if case == "invalid-station":
                identity.write_bytes(saved)
            app = subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL)
            try:
                for _ in range(100):
                    assert app.poll() is None, app.returncode
                    try:
                        if json.loads(call("/health"))["status"] == "ok":
                            break
                    except ConnectionRefusedError:
                        pass
                    time.sleep(0.1)
                else:
                    raise TimeoutError("HTTP did not start independently of identity")
                if case == "new":
                    for _ in range(100):
                        if json.loads(settings.read_text()) == {"port": port}:
                            break
                        time.sleep(0.05)
                    assert json.loads(settings.read_text()) == {"port": port}
                    assert not allow.read_text() and target.read_text() == "local"
                    saved = identity.read_bytes()
                    assert len(saved) == 32 and identity.stat().st_mode & 0o777 == 0o600
                if case.startswith("invalid"):
                    target.write_text("remote")
                    call("/openai/v1/models", 503)
                    target.write_text("local")
                for api in ("openai", "claude"):
                    assert len(json.loads(call(f"/{api}/v1/models"))["data"]) == 1
                assert identity.read_bytes() == (b"broken" if case == "invalid-key" else saved)
                print("PASS macOS identity and local gateway", case)
            finally:
                if app.poll() is None:
                    app.terminate()
                app.wait(timeout=5)
