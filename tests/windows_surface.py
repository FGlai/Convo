"""Black-box tests for the shipping .exe on an interactive Windows desktop.

Only the process started here receives input. Coordinates use 96-DPI logical
pixels. We move the cursor over a target only after verifying its owner.
"""
from __future__ import annotations

import argparse
import contextlib
import ctypes
import json
import os
import queue
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

import win32api as api
import win32con as wc
import win32gui as gui
import win32process
from PIL import ImageGrab, ImageStat

ctypes.windll.user32.SetProcessDpiAwarenessContext(-4)
ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from build_identity import check_binary

EXE = ROOT / "target/release/convo.exe"
EXAMPLES = Path(os.environ.get("CONVO_TEST_EXAMPLES", ROOT / "examples")).resolve()
ARTIFACTS = ROOT / "target/screens"
ARTIFACTS.mkdir(parents=True, exist_ok=True)


def check_process_image(pid, expected, entry):
    # Check the actual Windows image, including processes started by a .cmd.
    handle = api.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
    try:
        image = ctypes.create_unicode_buffer(32768)
        length = ctypes.c_uint(len(image))
        if not ctypes.windll.kernel32.QueryFullProcessImageNameW(
                ctypes.c_void_p(int(handle)), 0, image, ctypes.byref(length)):
            raise ctypes.WinError()
        if Path(image.value).resolve(strict=True) != Path(expected).resolve(strict=True):
            raise ValueError(f"Wrong process path: {image.value}, expected {expected}")
        if log := os.environ.get("CONVO_TEST_IMAGES"):
            with Path(log).open("a", encoding="utf-8") as record:
                record.write(json.dumps({"path": image.value, "entry": entry}, ensure_ascii=False) + "\n")
    finally:
        handle.Close()


def wait_for(fn, timeout=5):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        if result := fn():
            return result
        time.sleep(0.012)
    raise TimeoutError(f"condition was not met in {timeout}s: {fn}")


def find_window(pid):
    found = []

    def consider(hwnd, _):
        if (win32process.GetWindowThreadProcessId(hwnd)[1] == pid and gui.IsWindowVisible(hwnd)
                and "Convo" in gui.GetWindowText(hwnd)):
            found.append(hwnd)

    gui.EnumWindows(consider, None)
    return found[0] if found else None


class Surface:
    def __init__(self, exe, args, env=None, cwd=None, standalone_copy=False, diagnostics=True):
        self.exe = check_binary(exe, standalone_copy=standalone_copy)
        self.cursor = api.GetCursorPos()
        self.interactive = "--mcp" not in args and any(
            mode in args for mode in ("--workspace", "--compact", "--bar"))
        self.pinned = "--no-pin" not in args
        self.start = time.perf_counter()
        self.data = tempfile.TemporaryDirectory(prefix="Convo surface ")
        env = dict(os.environ if env is None else env)
        env.setdefault("CONVO_DATA_DIR", self.data.name)
        flags = ("--diagnostics",) if diagnostics else ()
        self.process = subprocess.Popen([str(self.exe), *flags, *args], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.PIPE, cwd=cwd, creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            # Record layout only. Other arguments may contain user content.
            entry = next((arg for arg in ("--bar", "--compact", "--workspace", "--desktop") if arg in args),
                         "desktop" if flags or args else "no arguments")
            check_process_image(self.process.pid, self.exe, entry)
        except Exception:
            self.process.terminate()
            self.process.wait(timeout=5)
            raise
        self.hwnd = None
        self.sequence = 0
        self.replies = queue.Queue()
        self.diagnostics = []
        self.stderr = []
        self.logger = threading.Thread(target=self._diagnostics, daemon=True)
        self.logger.start()
        threading.Thread(target=self._responses, daemon=True).start()

    def _responses(self):
        for line in self.process.stdout:
            self.replies.put(line)

    def _diagnostics(self):
        for line in self.process.stderr:
            try:
                event = json.loads(line)
                if isinstance(event, dict) and event.get("event") in ("render", "surface", "hotkeys"):
                    self.diagnostics.append(event)
                    continue
            except (ValueError, TypeError):
                pass
            self.stderr.append(line)

    def expect(self, after=0, timeout=5, **fields):
        def lookup():
            return next((event for event in self.diagnostics[after:]
                         if all(event.get(k) == value for k, value in fields.items())), None)
        try:
            return wait_for(lookup, timeout)
        except TimeoutError as exc:
            raise AssertionError((fields, self.diagnostics[-4:])) from exc

    def open(self):
        self.hwnd = wait_for(lambda: find_window(self.process.pid), 10)
        self.open_ms = round((time.perf_counter() - self.start) * 1000, 1)
        self.scale = ctypes.windll.user32.GetDpiForWindow(self.hwnd) / 96
        print("Visible in", self.open_ms, "ms", self.size, "DPI scale", self.scale)
        assert bool(self.style & wc.WS_EX_TOPMOST) == self.pinned
        # Wait for the Windows open animation. A visible HWND can still show
        # a cross-fade with the window underneath for the first few frames.
        time.sleep(0.38)
        if self.interactive and gui.GetForegroundWindow() != self.hwnd:
            # Windows may deny focus to a process launched by a background
            # test runner. Activate only the verified, non-interactive logo.
            self.click(27, 27)
            wait_for(lambda: gui.GetForegroundWindow() == self.hwnd)

    @property
    def style(self):
        return gui.GetWindowLong(self.hwnd, wc.GWL_EXSTYLE)

    @property
    def size(self):
        return tuple(round(x / self.scale) for x in gui.GetClientRect(self.hwnd)[2:])

    def frame(self):
        assert gui.IsWindowVisible(self.hwnd) and not gui.IsIconic(self.hwnd)
        x, y = gui.ClientToScreen(self.hwnd, (0, 0))
        w, h = gui.GetClientRect(self.hwnd)[2:]
        return ImageGrab.grab((x, y, x+w, y+h), all_screens=True)

    def shot(self, filename):
        image = self.frame()
        # A blank window, including an all-black or all-white client, must fail.
        assert max(ImageStat.Stat(image).stddev) > 12, "blank client image"
        image.save(ARTIFACTS / f"{filename}.png")
        return image

    def point(self, x, y):
        assert self.process.poll() is None and gui.IsWindow(self.hwnd)
        assert 0 <= x < self.size[0] and 0 <= y < self.size[1], (x, y, self.size)
        return gui.ClientToScreen(self.hwnd, (round(x*self.scale), round(y*self.scale)))

    def click(self, x, y, move_only=False):
        pos = self.point(x, y)
        assert gui.WindowFromPoint(pos) == self.hwnd, "another window is covering the test surface"
        api.SetCursorPos(pos)
        time.sleep(0.045)
        if not move_only:
            assert gui.WindowFromPoint(pos) == self.hwnd
            api.mouse_event(wc.MOUSEEVENTF_LEFTDOWN, 0, 0)
            time.sleep(0.04)
            api.mouse_event(wc.MOUSEEVENTF_LEFTUP, 0, 0)
        time.sleep(0.105)

    def text(self, value):
        # Deliver Unicode straight to our HWND so a user's active IME never sees
        # simulated roman key presses. No clipboard access or keyboard hook.
        assert gui.GetForegroundWindow() == self.hwnd
        for char in value:
            gui.PostMessage(self.hwnd, wc.WM_CHAR, ord(char), 1)
        time.sleep(0.13)

    def press(self, *keys):
        assert gui.GetForegroundWindow() == self.hwnd
        for key in keys:
            api.keybd_event(key, 0, 0, 0)
        time.sleep(0.025)
        for key in reversed(keys):
            api.keybd_event(key, 0, wc.KEYEVENTF_KEYUP, 0)
        time.sleep(0.12)

    def rpc(self, method, **params):
        self.sequence += 1
        msg = {"jsonrpc": "2.0", "method": method, "params": params, "id": self.sequence}
        self.process.stdin.write((json.dumps(msg, ensure_ascii=False)+"\n").encode())
        self.process.stdin.flush()
        result = json.loads(self.replies.get(timeout=5))
        assert result["id"] == self.sequence and "error" not in result, result
        return result["result"]

    def tool(self, name, **arguments):
        result = self.rpc("tools/call", name=name, arguments=arguments)
        assert not result["isError"], result["content"]
        return result["structuredContent"]

    def close(self, assert_success):
        if self.process.poll() is None:
            if self.hwnd and gui.IsWindow(self.hwnd):
                gui.PostMessage(self.hwnd, wc.WM_CLOSE, 0, 0)
            try:
                self.process.wait(4)
            except subprocess.TimeoutExpired:
                self.process.terminate()
                self.process.wait(2)
        api.SetCursorPos(self.cursor)
        self.logger.join(timeout=1)
        self.data.cleanup()
        if err := b"".join(self.stderr):
            print(err.decode("utf-8", errors="replace")[-3000:])
        if assert_success:
            assert self.process.returncode == 0


@contextlib.contextmanager
def launch(exe, *args, env=None, cwd=None, workspace=True, standalone_copy=False, diagnostics=True):
    modes = ("--workspace",) if workspace else ()
    surface = Surface(exe, (*modes, *args), env=env, cwd=cwd, standalone_copy=standalone_copy, diagnostics=diagnostics)
    ok = False
    try:
        surface.open()
        yield surface
        ok = True
    finally:
        surface.close(ok)


def wire(*nodes):
    return "".join(json.dumps({"parentId": None, **node}, ensure_ascii=False, separators=(",", ":"))+"\n" for node in nodes)


def input_form():
    return wire(
        dict(id="entry", type="field", props=dict(label="项目代号", bind="/project", inputType="input")),
        dict(id="save", type="button", props=dict(label="交给 Agent", actionId="submit",
             context=dict(project="@path:/project"), confirm="要将项目代号交给 Agent 吗？")),
    )


def mcp_dialog(exe):
    with launch(exe, "--mcp") as app:
        version = app.rpc("initialize", protocolVersion="2025-11-25", capabilities={}, clientInfo={"name": "tester", "version": "1"})
        assert version["serverInfo"]["name"] == "convo"
        lease = app.tool("ui_begin", title="Agent 往返")
        source = input_form()
        for piece in [source[:31], source[31:125], source[125:]]:
            app.tool("ui_push", streamId=lease["streamId"], chunk=piece)
        end = app.tool("ui_end", streamId=lease["streamId"])
        assert end["nodeCount"] == 2
        time.sleep(0.18)
        app.shot("mcp-form")
        app.click(115, 177)
        app.text("Convo 测试")
        assert app.tool("ui_events")["events"] == []
        assert "Convo 测试" not in json.dumps(app.tool("ui_snapshot", includeNodes=True), ensure_ascii=False)
        app.click(142, 236)
        time.sleep(0.22)
        app.shot("mcp-confirm")
        assert app.tool("ui_events")["events"] == []
        app.press(wc.VK_RETURN)
        events = app.tool("ui_events")
        assert len(events["events"]) == 1, events
        request = events["events"][0]["request"]
        assert request["payload"] == {"project": "Convo 测试"}, request
        assert request["nodeId"] == "save" and request["actionId"] == "submit"
        app.click(142, 236)
        assert app.tool("ui_events", after=events["cursor"])["events"] == [], "duplicate submission"
        ack = app.tool("ui_begin", mode="append", requestId=request["requestId"])
        reply = wire(dict(id="reply", type="alert", props=dict(tone="success", message="已接收项目代号")),
                     dict(id="next", type="field", props=dict(label="下一步", bind="/next")))
        for i in range(0, len(reply), 18):
            app.tool("ui_push", streamId=ack["streamId"], chunk=reply[i:i+18])
        done = app.tool("ui_end", streamId=ack["streamId"], message="Agent 已处理")
        assert done["nodeCount"] == 4 and done["requestId"] is None
        time.sleep(0.3)
        app.shot("mcp-response")
        app.click(142, 236)
        app.press(wc.VK_RETURN)
        request = app.tool("ui_events", after=events["cursor"])["events"][0]["request"]
        assert request["payload"]["project"] == "Convo 测试"
        app.press(wc.VK_ESCAPE)
        late = app.rpc("tools/call", name="ui_begin", arguments={"requestId":request["requestId"]})
        assert late["isError"]
        assert app.tool("ui_snapshot")["state"] == "stopped"
        print("PASS MCP -> field -> confirm -> scoped action -> streamed response -> cancel")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=EXE)
    options = parser.parse_args()
    mcp_dialog(options.exe.resolve())
