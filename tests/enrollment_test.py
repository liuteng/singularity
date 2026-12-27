"""Exercise real QUIC enrollment against a disposable local station."""

import concurrent.futures as cf
import http.client
import json
import os
import socket
import sqlite3
import subprocess as sp
import tempfile
from pathlib import Path

from local_process import start_station

binary = Path(os.environ.get("SG_BINARY", "target/debug/singularity-station")).resolve()
with tempfile.TemporaryDirectory() as d:
    root = Path(d)
    with socket.socket(type=socket.SOCK_DGRAM) as udp:
        udp.bind(("127.0.0.1", 0))
        host = "127.0.0.1:" + str(udp.getsockname()[1])
    base = {k: v for k, v in os.environ.items() if not k.startswith("SG_")}
    base.update(SG_BIND=host, SG_PUBLIC_STATION=host, SG_JOIN_HOST=host)

    def run(n, *args, code="", fail=False):
        r = sp.run(
            [binary, *args],
            env=dict(base, SG_DIR=str(root / n)),
            input=code,
            text=True,
            capture_output=True,
            timeout=20,
        )
        assert bool(r.returncode) == fail, (args, r.stderr)
        return r.stdout.strip()

    ids = {n: run(n, "init") for n in "sabcdef"}
    base["SG_JOIN_ID"] = ids["s"]
    (root / "s/members").write_text(ids["f"] + " legacy\n")

    with socket.socket() as auth_socket:
        auth_socket.bind(("127.0.0.1", 0))
        auth_port = auth_socket.getsockname()[1]

    def start():
        return start_station(binary, dict(base, SG_DIR=str(root / "s"), SG_RELAY_AUTH_PORT=str(auth_port)))

    def relay_allowed(key):
        client = http.client.HTTPConnection("127.0.0.1", auth_port, timeout=5)
        try:
            client.request("POST", "/relay-auth", headers={"X-Iroh-Endpoint-Id": key})
            response = client.getresponse()
            assert response.status == 200
            return json.loads(response.read())
        finally:
            client.close()

    p = start()
    try:
        assert relay_allowed(ids["s"]) and not relay_allowed(ids["c"])
        assert run("s", "require-invite") == "on"
        guest = run("guest", "init")
        run("guest", "join", "--open", fail=True)
        assert not relay_allowed(guest)
        assert run("s", "require-invite", "off") == "off"
        run("guest", "join", code="SG" + "0" * 20, fail=True)
        assert not relay_allowed(guest)
        assert run("guest", "join", "--open").startswith("joined")
        assert relay_allowed(guest)
        assert run("s", "require-invite", "on") == "on"
        run("new", "join", "--open", fail=True)
        assert relay_allowed(guest)
        run("s", "remove", guest)
        assert not relay_allowed(guest)
        print("PASS open membership, no invalid-code fallback, server enforcement and removal")
        code = run("s", "invite")
        with cf.ThreadPoolExecutor(2) as pool:

            def redeem(n):
                try:
                    return run(n, "join", code=code)
                except AssertionError as err:
                    assert "exhausted" in str(err)
                    return ""

            result = list(pool.map(redeem, "ab"))
        assert sum(bool(r) for r in result) == 1
        winner = "ab"[int(bool(result[1]))]
        with sqlite3.connect(root / "s/station.sqlite3") as sql:
            assert not sql.execute(
                "select 1 from invites where details like ?", ("%" + code + "%",)
            ).fetchone()
        (root / winner / "settings.json").unlink()
        p.terminate()
        p.wait()
        p = start()
        assert run(winner, "join", code=code).startswith("joined")
        print("PASS concurrent single use, idempotent retry across restart")
        with sqlite3.connect(root / "s/station.sqlite3") as sql:
            sql.executescript("""
                CREATE TRIGGER unchanged_device BEFORE DELETE ON devices
                BEGIN SELECT RAISE(ABORT, 'unrelated device deletion'); END;
                CREATE TRIGGER unchanged_invite BEFORE DELETE ON invites
                BEGIN SELECT RAISE(ABORT, 'unrelated ticket deletion'); END;
            """)
            review = run("s", "invite", "5", "2", "review")
            sql.executescript("DROP TRIGGER unchanged_device; DROP TRIGGER unchanged_invite;")
        print("PASS invitation issuance preserves existing device and ticket rows")
        assert run("c", "join", code=review) == "pending"
        assert run("d", "join", code=review) == "pending"
        assert not (root / "c/settings.json").exists()
        run("s", "approve", ids["c"])
        run("s", "reject", ids["d"])
        run("d", "join", code=review, fail=True)
        run("c", "join", code=review)
        assert relay_allowed(ids["c"])
        run("s", "remove", ids["c"])
        assert not relay_allowed(ids["c"])
        assert ids["c"] not in run("s", "enrolled")
        print("PASS pending, approve, reject, remove, relay admission and revocation")
        expired = run("s", "invite")
        with sqlite3.connect(root / "s/station.sqlite3") as sql:
            for key, value in sql.execute("select digest,details from invites").fetchall():
                t = json.loads(value)
                t["expires"] = 0
                sql.execute("update invites set details=? where digest=?", (json.dumps(t), key))
        run("e", "join", code=expired, fail=True)
        revoked = run("s", "invite")
        run("s", "revoke", run("s", "invites").split()[0])
        run("e", "join", code=revoked, fail=True)
        assert (root / "s/members").read_text() == ids["f"] + " legacy\n"
        print("PASS expired and revoked invitations, legacy members intact")
    finally:
        p.terminate()
        p.wait()
