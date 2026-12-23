"""Exercise the default transparent surface over a separate Win32 process."""
import argparse
import contextlib
import queue
import threading
import time
import tempfile
from pathlib import Path

from shelf import Shelf
from windows_desktop import check_hotkey, control
from windows_surface import EXE, api, gui, launch, wait_for, wc


@contextlib.contextmanager
def receiver():
    ready, clicks = queue.Queue(), queue.Queue()
    area = api.GetMonitorInfo(api.MonitorFromPoint((0, 0)))["Work"]

    def dispatch(hwnd, message, param, data):
        if message == wc.WM_LBUTTONUP:
            clicks.put(gui.ClientToScreen(hwnd, (data & 0xffff, data >> 16)))
        if message == wc.WM_DESTROY:
            gui.PostQuitMessage(0)
            return 0
        return gui.DefWindowProc(hwnd, message, param, data)

    def position_background(hwnd):
        # The regular foreground window can change between two real clicks.
        # Bring only our receiver to the front of the non-topmost group.
        flags = wc.SWP_NOMOVE | wc.SWP_NOSIZE | wc.SWP_NOACTIVATE
        gui.SetWindowPos(hwnd, wc.HWND_TOPMOST, 0, 0, 0, 0, flags)
        gui.SetWindowPos(hwnd, wc.HWND_NOTOPMOST, 0, 0, 0, 0, flags)
        assert not (gui.GetWindowLong(hwnd, wc.GWL_EXSTYLE) & wc.WS_EX_TOPMOST)

    def run():
        handle = api.GetModuleHandle(None)
        window = gui.WNDCLASS()
        window.hInstance = handle
        window.lpszClassName = "ConvoInputReceiver"
        brush = gui.CreateSolidBrush(api.RGB(63, 92, 128))
        window.hbrBackground = brush
        window.lpfnWndProc = dispatch
        atom = gui.RegisterClass(window)
        left, top, right, bottom = area
        hwnd = gui.CreateWindowEx(wc.WS_EX_TOOLWINDOW, atom, "Convo test receiver",
                                  wc.WS_POPUP, left, top, right-left, bottom-top,
                                  0, 0, handle, None)
        gui.ShowWindow(hwnd, wc.SW_SHOW)
        position_background(hwnd)
        gui.UpdateWindow(hwnd)
        ready.put(hwnd)
        gui.PumpMessages()
        gui.UnregisterClass(atom, handle)

    thread = threading.Thread(target=run, daemon=True)
    thread.start()
    hwnd = ready.get(timeout=5)

    def click_under(point):
        owner = gui.WindowFromPoint(point)
        if owner and owner != hwnd and not (gui.GetWindowLong(owner, wc.GWL_EXSTYLE) & wc.WS_EX_TOPMOST):
            position_background(hwnd)
            owner = gui.WindowFromPoint(point)
        assert owner == hwnd, ("blocked", point, gui.GetClassName(owner) if owner else None)
        api.SetCursorPos(point)
        time.sleep(.06)
        assert gui.WindowFromPoint(point) == hwnd
        api.mouse_event(wc.MOUSEEVENTF_LEFTDOWN, 0, 0)
        api.mouse_event(wc.MOUSEEVENTF_LEFTUP, 0, 0)
        received = clicks.get(timeout=2)
        assert received == point, ("unexpected click", received, "expected", point)
        wait_for(lambda: gui.GetForegroundWindow() == hwnd)

    try:
        left, top, right, bottom = area
        wait_for(lambda: gui.WindowFromPoint(((left+right)//2, (top+bottom)//2)) == hwnd)
        yield area, click_under
    finally:
        gui.PostMessage(hwnd, wc.WM_CLOSE, 0, 0)
        thread.join(timeout=3)


def default_launch(exe):
    """Equivalent to opening this EXE in Explorer. Use a disposable data directory."""
    from windows_history import Database
    with tempfile.TemporaryDirectory(prefix="Convo default ") as folder, receiver() as (area, _):
        db = Database(folder)
        with launch(exe, cwd=exe.parent, workspace=False, diagnostics=False, env=db.env) as app:
            assert app.process.args == [str(exe)]
            assert gui.GetWindowRect(app.hwnd) == area
            middle, prompt = app.size[0] // 2, app.size[1] - 54
            assert gui.GetClassName(gui.WindowFromPoint(app.point(27, 27))) == "ConvoInputReceiver"
            assert gui.GetClassName(gui.WindowFromPoint(app.point(middle, prompt-240))) == "ConvoInputReceiver"
            assert gui.WindowFromPoint(app.point(middle, prompt)) == app.hwnd
            app.shot("default-launch")
            app.click(middle, prompt)
            app.text("使用模板 费用报销")
            app.press(wc.VK_RETURN)
            panel, title = wait_for(db.panels)[0]
            assert title == "费用报销" and len(db.fields(panel)) == 6
            time.sleep(.25)
            app.shot("default-tool")
            print("PASS default desktop, no flags, plugin inserted", exe, app.size)


def canvas(exe):
    with receiver() as (area, click_under):
        # Wait for an actual foreground owner after the last window closes.
        # Only this verified receiver may get the baseline click.
        click_under((area[0]+42, area[1]+50))
        foreground = gui.GetForegroundWindow()
        with launch(exe, "--speed", "instant", workspace=False) as app:
            app.expect(state="ready", visibleNodes=0)
            assert gui.GetWindowRect(app.hwnd) == area
            assert gui.GetForegroundWindow() == foreground, ("startup focus", foreground, gui.GetForegroundWindow())
            width, height = app.size
            middle = width // 2
            bar, prompt = height-117, height-54
            assert width >= 1024 and height >= 760
            click_under(app.point(4, 50))
            click_under(app.point(middle, height-87))
            app.click(middle, prompt)
            app.text("生成进度条")
            app.press(wc.VK_RETURN)
            app.expect(state="done", visibleNodes=1, errors=0)
            assert gui.WindowFromPoint(app.point(middle, height-261)) == app.hwnd
            app.text("查看本周任务")
            app.press(wc.VK_RETURN)
            app.expect(state="done", visibleNodes=9, errors=0)
            rendered = app.shot("desktop-tasks")
            assert rendered.getpixel((48, height-205))[:3] == (63, 92, 128)
            control(app, "1")
            app.expect(state="done", visibleNodes=20, errors=0)
            app.shot("desktop-revenue")
            click_under(app.point(4, 50))
            # The report sits above the dock. On tall displays its first
            # header starts below the viewport's 16 px top margin.
            header = next(y for y in range(16, height-240)
                          if gui.WindowFromPoint(app.point(92, y)) == app.hwnd)
            metric_y = header + 171
            # Blank space next to history, the row gap and the transparent
            # gutter between the first two metric cards are real pass-throughs.
            shelf = Shelf(app, 3)
            click_under(app.point(148, shelf.y))
            click_under(app.point(round(shelf.left+shelf.stride-3), shelf.y))
            click_under(app.point(middle, height-184))
            click_under(app.point(middle, header+92))
            click_under(app.point(23+(width-60)//3, metric_y))
            app.click(middle+185, bar)
            click_under(app.point(middle, height-200))
            click_under(app.point(middle, bar))
            app.click(middle+34, height-51)
            assert gui.WindowFromPoint(app.point(92, metric_y)) == app.hwnd
            assert gui.WindowFromPoint(app.point(width-92, metric_y)) == app.hwnd
            print("PASS startup focus, prompt, component, scene, cross-process clicks in gaps and folded canvas")

            app.click(middle, prompt)
            control(app, "B")
            if width >= 1416:
                app.click(width-100, height-250)
                assert gui.WindowFromPoint(app.point(92, metric_y)) == app.hwnd
            else:
                app.click(middle, height-290)
            control(app, "B")
            control(app, "8")
            app.expect(state="ready", visibleNodes=0, epoch=3)
            app.click(middle+128, bar)
            time.sleep(.24)
            assert gui.WindowFromPoint(app.point(middle, height//2)) == app.hwnd
            click_under(app.point(4, 58))
            app.click(middle, height//2)
            app.press(wc.VK_ESCAPE)
            click_under(app.point(middle, height//2))
            app.click(middle+256, bar)
            app.click(middle+305, bar-347)
            wait_for(lambda: app.size[1] < height-20)
            app.click(app.size[0]-165, 29)
            app.click(app.size[0]-164, 65)
            wait_for(lambda: gui.GetWindowRect(app.hwnd) == area)
            click_under(app.point(4, 45))
            print("PASS inspector, modal, menu, workspace round trip and restored click-through")

            app.click(middle, prompt)
            check_hotkey(app, ord("X"), True)
            wait_for(lambda: app.style & wc.WS_EX_TRANSPARENT)
            click_under(app.point(middle, prompt))
            check_hotkey(app, ord("X"), False)
            wait_for(lambda: not (app.style & wc.WS_EX_TRANSPARENT))
            app.click(middle, prompt)
            check_hotkey(app, wc.VK_SPACE, True)
            wait_for(lambda: not gui.IsWindowVisible(app.hwnd))
            click_under(app.point(middle, bar))
            check_hotkey(app, wc.VK_SPACE, False)
            wait_for(lambda: gui.IsWindowVisible(app.hwnd))
            app.click(middle-278, bar, move_only=True)
            start = api.GetCursorPos()
            api.mouse_event(wc.MOUSEEVENTF_LEFTDOWN, 0, 0)
            try:
                for step in range(1, 13):
                    api.SetCursorPos((start[0], start[1]-round(step*32*app.scale)))
                    time.sleep(.04)
            finally:
                api.mouse_event(wc.MOUSEEVENTF_LEFTUP, 0, 0)
            time.sleep(.15)
            assert gui.WindowFromPoint(api.GetCursorPos()) == app.hwnd
            click_under(app.point(middle, prompt))
            app.click(middle, prompt-384)
            print("PASS full click-through, hide, restore, drag and release old hit areas")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=EXE)
    exe = parser.parse_args().exe.resolve()
    default_launch(exe)
    canvas(exe)
