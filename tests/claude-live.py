"""Opt-in: real Codex turns, isolated Claude Code profile, no client tools."""

import json
import os
import shutil
import subprocess as sp
import tempfile
import uuid
from pathlib import Path

from live_gateway import gateway, test_model

claude = shutil.which("claude") or next(
    (Path.home() / "Library/Application Support/Claude/claude-code").glob(
        "*/*/claude.app/Contents/MacOS/claude"
    ),
    None,
)
if not claude:
    raise SystemExit("Claude Code is required for this test.")

with gateway() as port, tempfile.TemporaryDirectory() as d:
    model = test_model(port, "claude")
    env = {k: os.environ[k] for k in ["HOME", "PATH", "TMPDIR", "LANG", "USER"] if k in os.environ}
    env.update(
        CLAUDE_CONFIG_DIR=d + "/config",
        ANTHROPIC_BASE_URL=f"http://127.0.0.1:{port}/claude",
        ANTHROPIC_API_KEY="local",
        CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
        NO_PROXY="127.0.0.1,localhost",
    )
    sid = str(uuid.uuid4())
    for flag, prompt, expected in [
        ("--session-id", "记住测试代号青竹731。只回复：收到", "收到"),
        ("--resume", "刚才的测试代号是什么？只回复代号。", "青竹731"),
    ]:
        r = sp.run(
            [
                claude,
                "--bare",
                "-p",
                "--tools",
                "",
                "--system-prompt",
                "用中文简洁回答。",
                "--model",
                model,
                flag,
                sid,
                "--output-format",
                "json",
                prompt,
            ],
            stdin=sp.DEVNULL,
            cwd=d,
            env=env,
            capture_output=True,
            text=True,
            timeout=110,
        )
        if not r.stdout.startswith("{"):
            print(r.stderr[-450:], r.stdout[-300:])
            raise RuntimeError("Claude failed")
        result = json.loads(r.stdout)
        answer = result.get("result", "")
        print(flag, result.get("subtype"), answer[:260], flush=True)
        assert expected in answer and not result.get("is_error")
