"""Isolated migration and console workflow, including real Iroh review."""

import http.client
import json
import os
import re
import socket
import subprocess
import tempfile
import urllib.parse
from pathlib import Path

from local_process import start_station

binary = Path(os.environ.get("SG_BINARY", "target/debug/singularity-station")).resolve()


def port(kind):
    with socket.socket(type=kind) as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


web = port(socket.SOCK_STREAM)
origin = f"http://127.0.0.1:{web}"
host = f"127.0.0.1:{port(socket.SOCK_DGRAM)}"
cookie = ""


def request(path, data=None, status=200, src=origin):
    global cookie
    h = http.client.HTTPConnection("127.0.0.1", web, timeout=10)
    h.request(
        "GET" if data is None else "POST",
        path,
        None if data is None else urllib.parse.urlencode(data),
        {
            "Content-Type": "application/x-www-form-urlencoded",
            "Cookie": cookie,
            "Origin": src,
            "HX-Request": "true",
        },
    )
    r = h.getresponse()
    text = r.read().decode()
    assert r.status == status, (r.status, path)
    if r.getheader("set-cookie"):
        cookie = r.getheader("set-cookie").split(";")[0]
    h.close()
    return text


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    base = {k: v for k, v in os.environ.items() if not k.startswith("SG_")}
    base.update(SG_CONSOLE_PORT=str(web), SG_PUBLIC_STATION=host, SG_BIND=host, SG_JOIN_HOST=host)

    def cli(n, cmd, code=""):
        return subprocess.check_output(
            [binary, cmd], env=dict(base, SG_DIR=str(root / n)), text=True, input=code, timeout=20
        ).strip()

    base["SG_JOIN_ID"] = cli("s", "init")
    old = cli("old", "init")
    (root / "s/members").touch()
    (root / "s/enrollment.json").write_text(
        json.dumps(dict(members={old: "已有设备"}, codes={}, pending={}))
    )
    p = start_station(binary, dict(base, SG_DIR=str(root / "s")))
    try:
        request("/", status=303)
        policy = {"op": "invitation-policy", "require_invite": "off"}
        request("/", policy, 303)
        request("/.well-known/singularity", status=404)

        def reset(pw):
            subprocess.run(
                [binary, "passwd", "admin"],
                env=dict(base, SG_DIR=str(root / "s")),
                text=True,
                input=pw,
                check=True,
            )

        cred = dict(username="admin", password=os.urandom(24).hex())
        reset(cred["password"])
        request("/login", cred, 403, "https://example.invalid")
        request("/login", cred, 303)
        assert "账号或密码错误" in request("/login", dict(cred, username="other"), 401)
        request("/login", dict(cred, password="wrong"), 401)
        assert "已有设备" in request("/")
        print("PASS migration, login, invalid password and username, Origin validation")

        assert 'aria-checked="true"' in request("/")
        request("/", policy, 403, "https://other.invalid")
        assert 'aria-checked="true"' in request("/", dict(policy, require_invite="bad"))
        assert 'aria-checked="false"' in request("/", policy)
        assert 'aria-checked="true"' in request("/", dict(policy, require_invite="on"))
        print("PASS authenticated invitation switch and protected defaults")

        def issue():
            html = request(
                "/",
                dict(
                    op="issue",
                    minutes=10,
                    uses=1,
                    count=1,
                    review="on",
                    remark="<b>test</b>",
                    section="codes",
                ),
            )
            assert "<b>test</b>" not in html
            key = re.search('name="id" value="([0-9a-f]+)"', html)[1]
            plain = re.search('data-copy="([^"]+)"', html)[1]
            assert plain in request("/?section=codes")
            return key, plain

        k, c = issue()
        assert c not in request("/", dict(section="codes", op="revoke", id=k))
        for n, op in [("a", "reject"), ("b", "approve")]:
            k, c = issue()
            did = cli(n, "init")
            assert cli(n, "join", c) == "pending"
            assert did in request("/?section=pending")
            request("/", dict(op=op, id=did, key=k))
            assert c not in request("/?section=codes")
            if op == "approve":
                assert cli(n, "join", c).startswith("joined")
                assert did in request("/?section=members")
                request("/", dict(op="remove", id=did))
            assert did not in request("/?section=members")
        reset(cred["password"])
        request("/", status=303)
        request("/login", cred, 303)
        request("/logout", {}, 303)
        request("/", status=303)
        print("PASS plaintext, revoke, reject, approve, retire, device removal and logout")
    finally:
        p.terminate()
        p.wait()


    # Simulate the local proxy's upstream connection. Host and origin still have to match.
    secure = f"https://127.0.0.1:{web}"
    info_path = "/.well-known/singularity"
    public = dict(base, SG_DIR=str(root / "s"), SG_CONSOLE_HTTPS_HOST=secure[8:])
    p = start_station(binary, public)
    try:
        info = json.loads(request(info_path))
        assert info == dict(udp_port=int(host.rsplit(":", 1)[1]), station_id=base["SG_JOIN_ID"], require_invite=True)
        request("/", policy, 303, secure)
        request("/login", cred, 303, secure)
        assert "复制站点地址" in request("/")
        request("/", policy, src=secure)
        assert json.loads(request(info_path))["require_invite"] is False
    finally:
        p.terminate()
        p.wait()
    p = start_station(binary, public)
    try:
        assert json.loads(request(info_path))["require_invite"] is False
        request("/login", cred, 303, secure)
        request("/", dict(policy, require_invite="on"), src=secure)
        assert json.loads(request(info_path))["require_invite"] is True
        print("PASS public metadata only, policy persistence, restored invitation requirement")
    finally:
        p.terminate()
        p.wait()
