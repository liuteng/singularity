"""Share an isolated loopback gateway between opt-in real-model test scripts."""

import http.client
import json
import re
import os
import socket
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path


def test_model(port, api):
    """Choose a concrete model from the selected test provider."""
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
    try:
        conn.request("GET", f"/{api}/v1/models", headers={"Sec-Fetch-Site": "none"})
        response = conn.getresponse()
        if response.status != 200:
            raise RuntimeError(f"{api} discovery failed with HTTP {response.status}")
        ids = [m["id"] for m in json.load(response)["data"]]
    finally:
        conn.close()
    if not ids:
        raise RuntimeError(f"No available {api} model on the selected provider")
    preferred = "claude-sonnet-5-6" if api == "claude" else "gpt-6.2-sol"
    model = preferred if preferred in ids else ids[0]
    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9._-]*", model) or model in {"codex", "default", "claude-codex"}:
        raise RuntimeError("Expected a concrete model ID")
    return model


@contextmanager
def gateway():
    if len(sys.argv) == 2:
        yield int(sys.argv[1])
        return
    if len(sys.argv) != 1:
        raise SystemExit(f"Usage: {sys.argv[0]} [existing-loopback-port]")

    default = (
        Path(__file__).resolve().parents[1] / "target/debug/examples/native"
    )
    binary = Path(os.environ.get("SG_NATIVE", default)).resolve()
    if not binary.is_file():
        raise SystemExit("Build the native example first or set SG_NATIVE.")
    with tempfile.TemporaryDirectory() as root:
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        env = {k: v for k, v in os.environ.items() if not k.startswith("SG_")}
        env.update(SG_DIR=root, SG_LOOPBACK="1", SG_TOOL_DIAGNOSTICS="1", PORT=str(port))
        app = subprocess.Popen([binary], env=env, cwd=root)
        try:
            for _ in range(100):
                if app.poll() is not None:
                    raise RuntimeError(f"Gateway exited with code {app.returncode}")
                conn = http.client.HTTPConnection("127.0.0.1", port, timeout=2)
                try:
                    conn.request("GET", "/health")
                    if conn.getresponse().status == 200:
                        break
                except ConnectionRefusedError:
                    pass
                finally:
                    conn.close()
                time.sleep(0.1)
            else:
                raise TimeoutError("Gateway did not become ready")
            yield port
        finally:
            app.terminate()
            try:
                app.wait(timeout=5)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait()
