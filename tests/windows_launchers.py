"""Boot each double-click entry through cmd.exe, including paths with spaces.

A private job object limits window discovery and teardown to processes started
by this test. No system-wide close messages or keyboard events are used.
"""
from __future__ import annotations

import argparse
import ctypes
import os
import subprocess
import tempfile
import time
from pathlib import Path

import win32job as jobs
import win32process as processes
from PIL import ImageGrab

from windows_surface import ROOT, api, gui, wc, find_window, wait_for, check_binary, check_process_image


def run(directory, script, data):
    selected = directory/"Convo.exe" if (directory/"Convo.exe").exists() else directory/"target/release/convo.exe"
    expected = check_binary(os.environ.get("CONVO_TEST_EXE", selected))
    assert selected.resolve(strict=True) == expected, f"Launcher in {directory} would start {selected} instead of {expected}"
    job = jobs.CreateJobObject(None, "")
    opt = jobs.QueryInformationJobObject(job, jobs.JobObjectExtendedLimitInformation)
    opt["BasicLimitInformation"]["LimitFlags"] |= jobs.JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    jobs.SetInformationJobObject(job, jobs.JobObjectExtendedLimitInformation, opt)
    shell = os.environ["COMSPEC"]
    # Use the working directory separately so cmd metacharacters in its name
    # are not interpolated into a command. The batch files resolve %~dp0.
    cmd = subprocess.list2cmdline([shell, "/d", "/c", script])
    env = {**os.environ, "PYTHONDONTWRITEBYTECODE": "1", "CONVO_DATA_DIR":data}
    proc, thread, _, _ = processes.CreateProcess(
        shell, cmd, None, None, False, wc.CREATE_SUSPENDED | subprocess.CREATE_NO_WINDOW,
        env, str(directory), processes.STARTUPINFO())
    try:
        try:
            jobs.AssignProcessToJobObject(job, proc)
        except Exception:
            processes.TerminateProcess(proc, 1)
            raise
        processes.ResumeThread(thread)
        def active():
            return jobs.QueryInformationJobObject(job, jobs.JobObjectBasicProcessIdList)

        def child_window():
            for pid in active():
                hwnd = find_window(pid)
                if hwnd:
                    return hwnd
            if not active():
                raise AssertionError((script, "launcher exited without opening the window"))
            return None

        hwnd = wait_for(child_window, timeout=12)
        check_process_image(processes.GetWindowThreadProcessId(hwnd)[1], expected, script)
        time.sleep(2.1 if script in ["start-model.cmd", "start-agent.cmd"] else .55)
        assert gui.IsWindowVisible(hwnd) and processes.GetWindowThreadProcessId(hwnd)[1] in active()
        assert gui.GetWindowLong(hwnd, wc.GWL_EXSTYLE) & wc.WS_EX_TOPMOST
        width, height = gui.GetClientRect(hwnd)[2:]
        scale = ctypes.windll.user32.GetDpiForWindow(hwnd) / 96
        grades = script == r"examples\grades\start.cmd"
        desktop = grades or script in ("start.cmd", "start-agent.cmd", "start-model.cmd")
        if script == "start-bar.cmd":
            assert 115 < height / scale < 165
        elif script == "start-compact.cmd":
            assert width / scale < 600 and height / scale >= 490
        elif script in ("start-workspace.cmd", r"examples\review\start.cmd"):
            work = api.GetMonitorInfo(api.MonitorFromWindow(hwnd))["Work"]
            assert gui.GetWindowRect(hwnd) != work
            assert width / scale >= 980 and height / scale >= 600
            if script == r"examples\review\start.cmd":
                from windows_history import Database
                db = Database(data)
                wait_for(lambda: db.panels() and db.panels()[0][1] == "每周复盘")
                form = db.rows("SELECT ndjson FROM panels WHERE tool_id=?", "convo-weekly-review")
                assert len(form) == 1 and len(form[0][0].splitlines()) == 11
        elif desktop:
            work = api.GetMonitorInfo(api.MonitorFromWindow(hwnd))["Work"]
            assert gui.GetWindowRect(hwnd) == work
        # Detect actual foreground paint rather than just a visible handle.
        x, y = gui.ClientToScreen(hwnd, (0, 0))
        if desktop:
            if grades:
                from windows_history import Database
                db = Database(data)
                # The opened form can legitimately occupy the whole canvas.
                wait_for(lambda: db.panels() and db.panels()[0][1] == "考试成绩登记")
                form = db.rows("SELECT ndjson FROM panels WHERE tool_id=?", "convo-exam-grades")
                assert len(form) == 1 and len(form[0][0].splitlines()) == 22
            else:
                assert gui.WindowFromPoint((x+27, y+27)) != hwnd
            x += round((width - min(646*scale, width-32*scale))/2)
            y += height - round(143*scale)
        assert gui.WindowFromPoint((x+round(45*scale), y+round(26*scale))) == hwnd
        logo = ImageGrab.grab((x, y, x+round(65*scale), y+round(50*scale)), all_screens=True)
        assert sum(1 for r, g, b in logo.convert("RGB").get_flattened_data()
                   if b > 210 and b - r > 100 and b - g > 60) >= 100, "logo not painted"
        gui.PostMessage(hwnd, wc.WM_CLOSE, 0, 0)
        wait_for(lambda: not active(), timeout=7)
        assert processes.GetExitCodeProcess(proc) == 0
        print("PASS", script, "painted and exited cleanly", (width, height))
    finally:
        thread.Close()
        proc.Close()
        job.Close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--directory", type=Path, default=ROOT)
    args = parser.parse_args()
    for name in ["start.cmd", "start-workspace.cmd", "start-compact.cmd", "start-bar.cmd",
                 "start-agent.cmd", "start-model.cmd", r"examples\grades\start.cmd", r"examples\review\start.cmd"]:
        with tempfile.TemporaryDirectory(prefix="Convo launcher ") as data:
            run(args.directory.resolve(), name, data)
