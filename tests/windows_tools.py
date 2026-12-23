"""Exercise the shipping GUI as a client of a standalone official MCP SDK server."""
from __future__ import annotations

import argparse
import json
import os
import sys
import tempfile
import time
from pathlib import Path

import win32process

from windows_surface import EXE, EXAMPLES, launch, wait_for, wc

SERVER = Path(__file__).with_name("sdk_server.py").resolve()


def scenario(exe, mode):
    with tempfile.TemporaryDirectory(prefix="Convo 测试 ") as td:
        folder = Path(td)
        file = folder / "可信工具.json"
        file.write_text(json.dumps({
            "command": str(Path(sys.executable).resolve()),
            "args": ["-I", str(SERVER), td, mode],
            "allowedTools": ["project_status"], "passEnv": ["CONVO_APPROVED"],
            "timeoutSeconds": 1 if mode == "hang" else 18,
        }), "utf-8")
        env = {**os.environ, "CONVO_APPROVED": "allow", "CONVO_OMITTED": "do-not-inherit"}
        form = EXAMPLES / "tool-form.ndjson"
        pidfile, call = folder / "pid", folder / "call.json"
        with launch(exe, "--tools", file, "--file", form, "--speed", "instant", env=env) as app:
            app.expect(state="done", visibleNodes=3)
            app.click(172, 177)
            app.press(wc.VK_CONTROL, ord("A"))
            app.text("核对服务")
            app.click(152, 239)
            app.expect(confirming=True)
            assert not pidfile.exists(), "tool started before confirmation"
            if mode == "normal":
                app.press(wc.VK_ESCAPE)
                time.sleep(.25)
                assert not pidfile.exists()
                app.click(152, 239)
            after = len(app.diagnostics)
            app.press(wc.VK_RETURN)
            app.expect(after=after, busy=True)
            wait_for(lambda: pidfile.exists() and pidfile.stat().st_size)
            pid = int(pidfile.read_text("ascii"))
            if mode != "hang":
                if mode == "slow":
                    wait_for(lambda: call.exists() and call.stat().st_size, timeout=13)
                    app.press(wc.VK_ESCAPE)
                    app.expect(after=after, state="stopped", busy=False, visibleNodes=3)
                elif mode == "fail":
                    app.expect(after=after, timeout=17, state="failed", busy=False, visibleNodes=3)
                elif mode == "malformed":
                    app.expect(after=after, timeout=17, state="failed", busy=False, visibleNodes=5, errors=1)
                else:
                    app.expect(after=after, timeout=17, state="done", busy=False, visibleNodes=4, errors=0)
                    time.sleep(.25)
                    app.shot("sdk-tool")
                record = json.loads(call.read_text("utf-8"))
                assert record["project"] == "核对服务"
                assert record["approved"] == "allow" and record["omitted"] is None
                assert os.path.samefile(record["cwd"], folder)
            else:
                app.expect(after=after, state="failed", busy=False, visibleNodes=3)
                assert not call.exists()
            wait_for(lambda: pid not in win32process.EnumProcesses(), timeout=3)
            assert "核对服务" not in json.dumps(app.diagnostics, ensure_ascii=False)
            assert "do-not-inherit" not in json.dumps(app.diagnostics)
            print("PASS official MCP server", mode, "confirmed only, scoped environment and child exit")


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("--exe", type=Path, default=EXE)
    opts = cli.parse_args()
    for case in ["normal", "slow", "fail", "malformed", "hang"]:
        scenario(opts.exe.resolve(), case)
