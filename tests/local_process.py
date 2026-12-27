"""Wait for the local test process to report its actual bound identity."""

import selectors
import subprocess


def startup_line(proc):
    with selectors.DefaultSelector() as sel:
        sel.register(proc.stdout, selectors.EVENT_READ)
        if not sel.select(15):
            raise TimeoutError("process startup timeout")
        return proc.stdout.readline().split()


def start_station(binary, env):
    proc = subprocess.Popen([binary, "station"], env=env, stdout=subprocess.PIPE, text=True)
    try:
        if startup_line(proc) != ["station", env["SG_JOIN_ID"]]:
            raise RuntimeError("local test station did not report the expected identity")
    except BaseException:
        proc.terminate()
        proc.wait()
        raise
    return proc
