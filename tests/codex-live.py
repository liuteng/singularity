"""Opt-in: start the Codex CLI in a disposable profile, with no MCP or project files."""

import json
import os
import shutil
import subprocess as sp
import tempfile
from pathlib import Path

from live_gateway import gateway, test_model

bundled = Path("/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex")
cli = os.getenv("LOCAL_CODEX_BIN") or (bundled if bundled.is_file() else shutil.which("codex"))
if not cli:
    raise SystemExit("Codex CLI is required for this test.")

with gateway() as port, tempfile.TemporaryDirectory() as d:
    model = test_model(port, "openai")
    root = Path(d)
    home = root / "profile"
    home.mkdir()
    work = root / "empty"
    work.mkdir()
    (home / "config.toml").write_text(f"""model_provider="sg"
model="{model}"
model_reasoning_effort="low"
[model_providers.sg]
name="Singularity"
base_url="http://127.0.0.1:{port}/openai/v1"
wire_api="responses"

""")
    env = {k: os.environ[k] for k in ["PATH", "HOME", "TMPDIR", "USER", "LANG"] if k in os.environ}
    env.update(CODEX_HOME=str(home), NO_PROXY="127.0.0.1")
    prompt = "Singularity acceptance. Use one Code Mode call with Promise.all for two independent parallel exec_command tool calls. Return both outputs. The first command must be echo $((317*43)) and the second echo $((811+592)). Do not combine commands, read files, write files, use network or calculate yourself. After both results arrive output only the two numbers separated by a slash."
    r = sp.run(
        [
            cli,
            "exec",
            "--ephemeral",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--json",
            prompt,
        ],
        cwd=work,
        env=env,
        stdin=sp.DEVNULL,
        capture_output=True,
        text=True,
        timeout=125,
    )
    calls = []
    for line in r.stdout.splitlines():
        try:
            event = json.loads(line)
        except ValueError:
            continue
        item = event.get("item", {})
        if event.get("type") == "item.completed" and item.get("type") == "command_execution":
            calls.append(item.get("aggregated_output", "").strip())
        if event.get("type") == "error":
            print(event.get("message", "")[:200])
    print("exit", r.returncode, "tool results", calls, "answer correct", "13631/1403" in r.stdout)
    if not calls:
        print(r.stdout[-450:])
    r.check_returncode()
    assert sorted(calls) == sorted(["13631", "1403"]) and "13631/1403" in r.stdout
