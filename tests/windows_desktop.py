"""Desktop regressions. Requires a logged-in Windows session and an unobstructed window."""
from __future__ import annotations

import argparse
import json
import os
import shutil
import tempfile
import time
from pathlib import Path

from windows_surface import EXE, ROOT, api, gui, launch, wait_for, wc


def set_value(app, x, y, text):
    app.click(x, y)
    app.press(wc.VK_CONTROL, ord("A"))
    app.text(text)


def control(app, letter):
    app.press(wc.VK_CONTROL, ord(letter))


def portable(exe):
    # No examples, sidecar DLLs, HTML, SDK, developer tools or project cwd.
    # Windows only searches the EXE folder and the normal system locations.
    with tempfile.TemporaryDirectory(prefix="Convo 独立运行 ") as directory:
        path = Path(directory) / "Convo.exe"
        shutil.copyfile(exe, path)
        env = {key: value for key, value in os.environ.items()
               if key.upper() in {"SYSTEMROOT", "WINDIR", "TEMP", "TMP", "HOMEDRIVE",
                                  "HOMEPATH", "USERPROFILE", "APPDATA", "LOCALAPPDATA"}}
        root = Path(os.environ["SYSTEMROOT"])
        env["PATH"] = os.pathsep.join([str(root / "System32"), str(root)])
        with launch(path, "--scene", "revenue", "--no-pin", "--speed", "instant", env=env, cwd=directory, standalone_copy=True) as app:
            app.expect(visibleNodes=20, state="done", errors=0)
            assert not (app.style & wc.WS_EX_TOPMOST)
            app.shot("bare-exe")
            app.click(app.size[0]-249, 29)
            wait_for(lambda: app.style & wc.WS_EX_TOPMOST)
            control(app, "5")
            app.expect(visibleNodes=13, state="done", errors=0)
            print("PASS standalone EXE, system PATH only, --no-pin, pin and built-in scenes")


def dialog_xy(app, x, y):
    width, height = app.size
    return width // 2 + x - 675, height // 2 + y - 440


def templates(exe):
    with tempfile.TemporaryDirectory() as folder:
        args = ("--scene", "blank", "--templates", folder)
        with launch(exe, *args) as app:
            control(app, "N")
            time.sleep(.22)
            set_value(app, *dialog_xy(app, 630, 334), "测试验收")
            app.click(*dialog_xy(app, 404, 747))
            app.text("验收卡片")
            app.press(wc.VK_RETURN)
            file = Path(folder, "验收卡片.ndjson")
            wait_for(file.is_file)
            assert json.loads(file.read_text("utf-8"))["props"]["title"] == "测试验收"
            app.shot("saved")
            app.press(wc.VK_CONTROL, wc.VK_RETURN)
            app.expect(visibleNodes=1, errors=0)
            app.shot("inserted")
            app.click(130, 190, move_only=True)
            time.sleep(.14)
            app.shot("card-hover")
        with launch(exe, *args) as app:
            control(app, "N")
            time.sleep(.21)
            app.click(*dialog_xy(app, 413, 252))
            app.press(wc.VK_CONTROL, wc.VK_RETURN)
            app.expect(visibleNodes=1, errors=0)
            control(app, "N")
            time.sleep(.21)
            app.click(*dialog_xy(app, 426, 184))
            app.click(*dialog_xy(app, 628, 351))
            app.text('{"id":"live","type":"text","parentId":"custom-1","props":{"text":"第二个组件"}}')
            app.press(wc.VK_CONTROL, wc.VK_RETURN)
            app.expect(visibleNodes=2, errors=0)
            app.shot("reused")
            print("PASS saved single template, relaunched, inserted, pasted into parent")


def check_hotkey(app, key, visible):
    # RegisterHotKey fails if any other process owns it. Never press a global
    # shortcut in that case. The PID and window are checked before sending it.
    event = app.expect(event="hotkeys")
    assert event["toggle"] and event["pass"], "Ctrl+Alt+Space / X unavailable on this desktop"
    assert app.process.poll() is None and gui.IsWindow(app.hwnd)
    if visible:
        assert gui.GetForegroundWindow() == app.hwnd
    keys = (wc.VK_CONTROL, wc.VK_MENU, key)
    for code in keys:
        api.keybd_event(code, 0, 0, 0)
    time.sleep(.024)
    for code in reversed(keys):
        api.keybd_event(code, 0, wc.KEYEVENTF_KEYUP, 0)
    time.sleep(.18)


def bar(exe):
    with launch(exe, "--bar", "--speed", "instant") as app:
        assert 115 < app.size[1] < 165 and app.size[0] < 600, app.size
        time.sleep(.33)
        app.shot("command-bar")
        x, y = app.point(114, 33)
        assert gui.WindowFromPoint((x, y)) == app.hwnd
        origin = gui.GetWindowRect(app.hwnd)
        api.SetCursorPos((x, y))
        time.sleep(.06)
        api.mouse_event(wc.MOUSEEVENTF_LEFTDOWN, 0, 0)
        try:
            for step in range(1, 8):
                api.SetCursorPos((x-step*10, y+step*10))
                time.sleep(.025)
        finally:
            api.mouse_event(wc.MOUSEEVENTF_LEFTUP, 0, 0)
        time.sleep(.19)
        new = gui.GetWindowRect(app.hwnd)
        assert origin[0]-new[0] > 25 and new[1]-origin[1] > 25, (origin, new)
        assert 115 < app.size[1] < 165, app.size
        app.click(231, app.size[1]-31)
        app.text("本周任务")
        after = len(app.diagnostics)
        app.press(wc.VK_RETURN)
        app.expect(after=after, state="done", visibleNodes=9, errors=0)
        assert 490 < app.size[1] < 825 and app.style & wc.WS_EX_TOPMOST
        app.shot("expanded-bar")
        app.press(wc.VK_CONTROL, wc.VK_SHIFT, ord("B"))
        time.sleep(.16)
        assert 115 < app.size[1] < 165
        assert gui.GetWindowRect(app.hwnd) == new, "the command bar lost its dragged position"
        app.click(app.size[0]-96, 30)
        wait_for(lambda: app.size[0] >= 980 and app.size[1] >= 600)
        print("PASS compact command bar, drag, prompt expansion, collapse and restore")


def modes(exe):
    """Use the visible buttons, including while maximized, without opening a menu."""
    with launch(exe, "--speed", "instant") as app:
        app.expect(state="ready", visibleNodes=0)
        hwnd = app.hwnd
        normal = gui.GetWindowRect(hwnd)
        area = api.GetMonitorInfo(api.MonitorFromWindow(hwnd))["Work"]

        def show_bar():
            app.click(244, 30)
            wait_for(lambda: 115 < app.size[1] < 165)
            assert app.style & wc.WS_EX_TOPMOST

        def show_desktop():
            app.click(165, 30)
            wait_for(lambda: gui.GetWindowRect(hwnd) == area)
            wait_for(lambda: gui.WindowFromPoint(app.point(6, 6)) != hwnd)
            assert gui.WindowFromPoint(app.point(app.size[0]//2, app.size[1]-54)) == hwnd

        def back_to_window(previous, *, bar=False, folded=False):
            w, h = app.size
            if bar:
                app.click(w-93, 30)
            elif folded:
                app.click(w//2-13, h-51)
            else:
                app.click(w//2-78, h-161)
            wait_for(lambda: gui.GetWindowRect(hwnd) == previous)
            wait_for(lambda: gui.WindowFromPoint(app.point(20, 25)) == hwnd)
            assert app.style & wc.WS_EX_TOPMOST

        # The same prompt, focus and pending text survive both round trips.
        app.click(321, app.size[1]-40)
        app.text("本周")
        show_bar()
        app.text("任务")
        back_to_window(normal, bar=True)
        show_desktop()
        back_to_window(normal)
        app.press(wc.VK_RETURN)
        app.expect(state="done", visibleNodes=9, errors=0)
        app.click(app.size[0]-66, 30)
        wait_for(lambda: gui.GetWindowPlacement(hwnd)[1] == wc.SW_SHOWMAXIMIZED)
        time.sleep(.36)
        maximized = gui.GetWindowRect(hwnd)
        show_bar()
        back_to_window(maximized, bar=True)
        assert gui.GetWindowPlacement(hwnd)[1] == wc.SW_SHOWMAXIMIZED
        show_desktop()
        back_to_window(maximized)
        assert gui.GetWindowPlacement(hwnd)[1] == wc.SW_SHOWMAXIMIZED
        app.click(app.size[0]-66, 30)
        wait_for(lambda: gui.GetWindowRect(hwnd) == normal)
        time.sleep(.3)
        app.press(wc.VK_CONTROL, wc.VK_SHIFT, ord("D"))
        wait_for(lambda: gui.GetWindowRect(hwnd) == area)
        w, h = app.size
        app.click(w//2+185, h-117)
        wait_for(lambda: gui.WindowFromPoint(app.point(w//2, h-117)) != hwnd)
        back_to_window(normal, folded=True)
        assert app.diagnostics[-1]["visibleNodes"] == 9
        print("PASS direct bar, desktop and window switches, input focus, zoom, folded dock and click-through")


def desktop(exe):
    with launch(exe, "--speed", "instant") as app:
        width, height = app.size
        app.expect(state="ready", visibleNodes=0, errors=0)
        time.sleep(.24)
        app.shot("native")
        app.click(width-249, 29)
        assert not (app.style & wc.WS_EX_TOPMOST)
        app.click(width-249, 29)
        assert app.style & wc.WS_EX_TOPMOST
        control(app, "B")
        app.shot("canvas")
        control(app, "B")
        app.click(width-209, 29)
        wait_for(lambda: app.size[0] < 600)
        app.shot("compact")
        assert app.style & wc.WS_EX_TOPMOST
        check_hotkey(app, ord("X"), True)
        wait_for(lambda: app.style & wc.WS_EX_TRANSPARENT)
        assert gui.WindowFromPoint(app.point(115, 81)) != app.hwnd
        check_hotkey(app, ord("X"), True)
        wait_for(lambda: not (app.style & wc.WS_EX_TRANSPARENT))
        assert gui.WindowFromPoint(app.point(115, 81)) == app.hwnd
        check_hotkey(app, wc.VK_SPACE, True)
        wait_for(lambda: not gui.IsWindowVisible(app.hwnd))
        check_hotkey(app, wc.VK_SPACE, False)
        wait_for(lambda: gui.IsWindowVisible(app.hwnd))
        app.click(app.size[0]-100, 25)
        wait_for(lambda: abs(app.size[0]-width) < 4)
        print("PASS native pin, unpin, inspector, compact, real hit-test pass-through, hide, restore")


def monitor(exe):
    for compact in (False, True):
        flags = ["--compact"] if compact else []
        with launch(exe, "--scene", "monitor", "--speed", "instant", *flags) as app:
            app.expect(visibleNodes=13, errors=0, state="done")
            position = (319, 147) if compact else (680, 161)
            app.click(*position)
            app.expect(state="streaming", lines=16, errors=0, busy=False)
            if not compact:
                set_value(app, 559, 739, "301")
            app.expect(state="streaming", lines=19, errors=0, visibleNodes=13)
            app.shot("watch-small" if compact else "watch")
            if not compact:
                # Sampling continues in the same session while switching layouts.
                normal = gui.GetWindowRect(app.hwnd)
                app.click(244, 30)
                wait_for(lambda: 115 < app.size[1] < 165)
                in_bar = app.expect(after=len(app.diagnostics), state="streaming", errors=0,
                                    visibleNodes=13, partial=False)
                app.click(app.size[0]-93, 30)
                wait_for(lambda: gui.GetWindowRect(app.hwnd) == normal)
                restored = app.expect(after=len(app.diagnostics), state="streaming", errors=0,
                                      visibleNodes=13, partial=False)
                assert restored["lines"] > in_bar["lines"] > 19
            after = len(app.diagnostics)
            app.press(wc.VK_ESCAPE)
            event = app.expect(after=after, state="stopped", errors=0, partial=False)
            time.sleep(.95)
            assert [e for e in app.diagnostics if e["event"]=="render"][-1] == event
            after = len(app.diagnostics)
            app.click(*position)
            app.expect(after=after, state="streaming", lines=event["lines"]+3)
            after = len(app.diagnostics)
            app.click(*position)
            app.expect(after=after, state="stopped", errors=0, partial=False)
            app.click(*position)
            after = len(app.diagnostics)
            control(app, "8")
            app.expect(after=after, state="ready", visibleNodes=0, lines=0, errors=0)
            time.sleep(.94)
            assert [e for e in app.diagnostics if e["event"]=="render"][-1]["lines"] == 0
    print("PASS streaming monitor across bar and window, Esc, resume, stop, scene replacement, compact and full")


def mock(exe):
    with launch(exe, "--scene", "revenue", "--speed", "instant") as app:
        width, height = app.size
        assert width >= 1160 and height >= 780, "Full scene checks use a 1200x830 or larger logical desktop."
        app.click(520, 477, move_only=True)
        time.sleep(.46)
        app.shot("chart-hover")
        scenes = json.loads((ROOT / "assets/scenes.json").read_text("utf-8"))
        assert len(scenes) == 8
        for i, scene in enumerate(scenes, start=1):
            path = ROOT / "assets/scenes" / (scene["id"] + ".ndjson")
            count = 0 if scene["id"] == "blank" else len({
                json.loads(line)["id"] for line in path.read_text("utf-8").splitlines() if line
            })
            after = len(app.diagnostics)
            control(app, str(i))
            app.expect(after=after, visibleNodes=count, errors=0, state="done" if count else "ready")
            app.shot("scene-" + str(i))
        after = len(app.diagnostics)
        app.click(288, height-37)
        app.text("生成订阅表单")
        app.press(wc.VK_RETURN)
        app.expect(after=after, visibleNodes=10, state="done")
        app.click(109, 291, move_only=True)
        time.sleep(.43)
        app.shot("field-tip")
        after = len(app.diagnostics)
        app.click(339, 611)
        app.expect(after=after, confirming=True)
        app.press(wc.VK_ESCAPE)
        after = len(app.diagnostics)
        app.click(339, 611)
        app.press(wc.VK_RETURN)
        app.expect(after=after, busy=True)
        app.shot("busy")
        app.expect(after=after, state="failed", busy=False, errors=0)
        time.sleep(.22)
        app.shot("invalid-email")
        app.click(165, 326)
        app.text("demo@example.com")
        app.click(210, 396)
        app.press(wc.VK_DOWN)
        app.press(wc.VK_RETURN)
        set_value(app, 537, 393, "24")
        app.click(159, 485)
        app.text("验收团队")
        app.click(57, 560)
        after = len(app.diagnostics)
        app.click(337, 613)
        app.expect(after=after, confirming=True)
        time.sleep(.23)
        app.shot("native-confirmation")
        app.press(wc.VK_RETURN)
        app.expect(after=after, state="done", visibleNodes=13, errors=0, busy=False)
        time.sleep(.23)
        app.shot("native-result")
        control(app, "8")
        app.click(width-58, height-27)
        app.expect(visibleNodes=4, errors=3)
        app.shot("native-errors")
        print("PASS all scenes, prompt, tooltip, dropdown, number, toggle, busy, retry and error recovery")

if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("--exe", type=Path, default=EXE)
    cli.add_argument("--case", choices=["desktop", "mock", "templates", "bar", "modes", "monitor", "portable", "all"], default="all")
    opts = cli.parse_args()
    for fn in (templates, mock, desktop, bar, modes, monitor, portable):
        if opts.case in ("all", fn.__name__):
            fn(opts.exe.resolve())
