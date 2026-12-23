"""Exercise panel recovery via real Win32 hit tests and a disposable SQLite database."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import sqlite3
import sys
import tempfile
import time

from shelf import Shelf, popup
from windows_canvas import receiver
from windows_cli import covered
from windows_desktop import control, set_value
from windows_surface import EXE, EXAMPLES, api, gui, launch, wait_for, wc

sys.path.insert(0, str(EXAMPLES))
from mock_model import provider


class Database:
    def __init__(self, folder):
        self.env = dict(os.environ, CONVO_DATA_DIR=str(folder))
        self.uri = (Path(folder) / "convo.sqlite3").as_uri() + "?mode=ro"

    def rows(self, sql, *params):
        with contextlib.closing(sqlite3.connect(self.uri, uri=True)) as db:
            return db.execute(sql, params).fetchall()

    def panels(self):
        return self.rows("SELECT id,title FROM panels ORDER BY updated_at DESC,rowid DESC")

    def fields(self, panel):
        return {key: json.loads(value) for key, value in self.rows(
            "SELECT key,value_json FROM panel_data WHERE panel_id=?", panel)}

    def records(self, panel):
        return [(label, json.loads(data)) for label, data in self.rows(
            "SELECT label,fields_json FROM panel_records WHERE panel_id=? ORDER BY id", panel)]


def scroll_bottom(app):
    # Short forms are aligned with the bottom toolbar on large displays.
    y = next(y for y in range(app.size[1]-265, 24, -16)
             if gui.WindowFromPoint(app.point(28, y)) == app.hwnd)
    app.click(28, y, move_only=True)
    api.mouse_event(wc.MOUSEEVENTF_WHEEL, 0, 0, -wc.WHEEL_DELTA*20)
    time.sleep(.28)


def records_toolbar(app):
    width, height = app.size
    available = width-32
    panel_width = max(356, min(460, available*.32))
    left = width-16-panel_width
    beside = left >= width/2+323+9
    bottom = height-(26 if beside else 231)
    top = max(16, bottom-620)
    app.click(width//2+268, height-161)
    # Tab labels compress into icons as panel width decreases.
    app.click(round(left+(211 if panel_width >= 410 else 157)), top+25)
    return round(left+120), top+78, width-64, top+125


def tasks(exe, db, under):
    with launch(exe, "--speed", "instant", "--scene", "tasks", workspace=False, env=db.env) as app:
        app.expect(visibleNodes=9, state="done", errors=0)
        width, height = app.size
        mid = width//2
        assert width >= 1024 and height >= 760
        task_id, title = wait_for(lambda: db.panels())[0]
        assert title == "本周任务"
        app.click(49, max(16, height-857)+315)
        scroll_bottom(app)
        app.click(115, height-390)
        app.text("核对本周清单")
        # Immediately leave this canvas. A field edit adds no new NDJSON line.
        control(app, "1")
        app.expect(visibleNodes=20, state="done", errors=0)
        wait_for(lambda: len(db.panels()) == 2)
        assert db.fields(task_id)["/newTask"] == "核对本周清单"
        assert db.fields(task_id)["/tasks"][2]["done"] is True
        assert db.panels()[0][1] == "营收概览"
        assert gui.WindowFromPoint(app.point(88, 225)) == app.hwnd
        assert gui.WindowFromPoint(app.point(width-88, 225)) == app.hwnd
        shelf = Shelf(app, 2)
        # The database commit precedes the asynchronous shelf refresh and
        # native region update. Wait until both history cards are on screen.
        gap = app.point(round(shelf.left+shelf.stride-3), shelf.y)
        wait_for(lambda: all(gui.WindowFromPoint(app.point(*shelf.card(i))) == app.hwnd
                             for i in range(2)) and gui.WindowFromPoint(gap) != app.hwnd)
        under(gap)
        app.click(mid-211, height-161)
        under(app.point(88, 225))
        app.click(mid, height-54)
        app.press(wc.VK_CONTROL, wc.VK_SHIFT, ord("F"))
        assert gui.WindowFromPoint(app.point(88, 225)) == app.hwnd
        # Collapse only the current panel. Its thumbnail and input remain live.
        app.click(*shelf.card())
        under(app.point(88, 225))
        app.click(*shelf.card())
        assert gui.WindowFromPoint(app.point(88, 225)) == app.hwnd
        under(app.point(90, shelf.y))
        app.click(mid-275, height-161)
        # The report reclaims the space previously reserved for history.
        assert gui.WindowFromPoint(app.point(90, shelf.y)) == app.hwnd
        app.click(mid, height-54)
        control(app, "H")
        app.click(*shelf.card(1))
        app.expect(visibleNodes=9, state="done", epoch=3)
        assert db.records(task_id) == []
        print("PASS full width, narrow mode, separate clickable cards, gaps and draft rollover")

    with launch(exe, "--speed", "instant", workspace=False, env=db.env) as app:
        app.expect(visibleNodes=0, state="ready")
        under(app.point(100, height-334))
        app.click(*shelf.card(1))
        app.expect(visibleNodes=9, state="done", errors=0)
        sx, sy, rx, ry = records_toolbar(app)
        app.click(sx, sy)
        saved = wait_for(lambda: db.records(task_id))
        assert len(saved) == 1 and saved[0][0] == "手动保存"
        assert saved[0][1]["/tasks"][2]["done"] and saved[0][1]["/newTask"] == "核对本周清单"
        app.click(49, max(16, height-857)+315)
        scroll_bottom(app)
        set_value(app, 122, height-390, "别的草稿")
        wait_for(lambda: db.fields(task_id)["/newTask"] == "别的草稿")
        assert not db.fields(task_id)["/tasks"][2]["done"]
        app.click(rx-61, ry)
        assert db.fields(task_id)["/newTask"] == "别的草稿"
        app.click(rx, ry)
        wait_for(lambda: db.fields(task_id) == saved[0][1])
        assert db.records(task_id) == saved
        scroll_bottom(app)
        app.click(172, height-338)
        wait_for(lambda: len(db.records(task_id)) == 3)
        records = db.records(task_id)
        assert records[1][0].startswith("提交") and records[2][0].startswith("结果")
        assert records[1][1] == saved[0][1]
        assert records[2][1]["/newTask"] == ""
        assert records[2][1]["/tasks"][-1] == {"text": "核对本周清单", "done": False}
        result = db.rows("SELECT result_json FROM panel_records WHERE panel_id=? ORDER BY id DESC LIMIT 1",task_id)
        assert json.loads(result[0][0])["progress"]["value"] == 50
        assert db.fields(task_id) == records[2][1] and len(db.panels()) == 2
        assert not db.records(db.panels()[1][0])
        print("PASS restart, read and refill typed values, explicit submit and derived result")
    return task_id


def subscription(exe, db, under):
    with launch(exe, "--speed", "instant", "--scene", "subscribe", workspace=False, env=db.env) as app:
        app.expect(visibleNodes=10, state="done", errors=0)
        width, height = app.size
        panel = db.panels()[0][0]
        base = max(16, height-850)
        app.click(100, base+219)
        app.text("test@example.org")
        app.click(180, base+296)
        app.press(wc.VK_DOWN)
        app.press(wc.VK_RETURN)
        set_value(app, width//2+84, base+296, "12")
        scroll_bottom(app)
        set_value(app, 106, height-476, "预填的多行备注")
        app.click(52, height-387)
        app.click(90, height-338)
        app.expect(confirming=True)
        assert not db.records(panel)
        app.press(wc.VK_RETURN)
        app.expect(state="done", visibleNodes=13)
        wait_for(lambda: "/invoice" in db.fields(panel))
        before, after = db.records(panel)
        assert before[1] == {"/plan":"企业版", "/seats":12, "/renew":False,
                             "/email":"test@example.org", "/note":"预填的多行备注"}
        assert after[1] == dict(before[1], **{"/invoice":""})
        result = db.rows("SELECT result_json FROM panel_records WHERE panel_id=? ORDER BY id DESC LIMIT 1",panel)
        assert "2028" in json.loads(result[0][0])["result"]["message"]
        scroll_bottom(app)
        app.click(175, height-360)
        # WM_CLOSE follows the characters in the same message queue, well
        # before the normal edit coalescing interval.
        for char in "发票抬头草稿":
            gui.PostMessage(app.hwnd, wc.WM_CHAR, ord(char), 1)
    assert db.fields(panel)["/invoice"] == "发票抬头草稿"

    with launch(exe, "--speed", "instant", workspace=False, env=db.env) as app:
        count = len(db.panels())
        app.click(*Shelf(app, count).card())
        app.expect(visibleNodes=13, state="done", confirming=False, busy=False)
        assert len(db.records(panel)) == 2
        scroll_bottom(app)
        app.click(160, height-283)
        app.expect(visibleNodes=14, state="done", errors=0)
        wait_for(lambda: len(db.records(panel)) == 4)
        stored = db.rows("SELECT ndjson FROM panels WHERE id=?",panel)[0][0]
        assert "已保存开票信息 · 发票抬头草稿" in stored
        print("PASS select, number, toggle, textarea, confirmed secondary form and close-time flush")


def pagination(exe, db, under, task_id):
    with launch(exe, "--speed", "instant", workspace=False, env=db.env) as app:
        width, height = app.size
        limit = Shelf(app, 1).limit
        app.click(width//2, height-54)
        count = len(db.panels())
        # Ensure the last page contains precisely one card, even on smaller monitors.
        for _ in range(limit+1-count):
            control(app, "3")
        wait_for(lambda: len(db.panels()) == limit+1)
        oldest = db.panels()[-1][0]
        assert oldest != task_id
        shelf = Shelf(app, limit+1)
        last = Shelf(app, limit+1, page=1)
        app.click(*shelf.page(True))
        under(app.point(42, last.y))
        under(app.point(*shelf.card()))
        app.click(*last.card())
        app.expect(visibleNodes=20, state="done")
        assert last.page(False) == shelf.page(False)
        app.click(*last.page(False))
        app.click(*shelf.options)
        app.click(*popup(app, shelf.options, 5, 1, shelf=True))
        detailed = Shelf(app, limit+1, details=True)
        delete = detailed.card(offset=-18)
        app.click(*delete)
        assert len(db.panels()) == limit+1
        app.click(*delete)
        wait_for(lambda: len(db.panels()) == limit)
        assert db.rows("PRAGMA foreign_key_check") == []
        assert db.rows("PRAGMA integrity_check") == [("ok",)]
        assert db.rows("PRAGMA journal_mode") == [("wal",)]
        print("PASS history paging, explicit two-click deletion and database integrity")


def provider_history(exe):
    with tempfile.TemporaryDirectory(prefix="Convo 保存模型 ") as folder, \
            tempfile.TemporaryDirectory(prefix="Convo 其他来源 ") as alternate, \
            provider(folder) as service, provider(alternate) as other:
        db = Database(folder)
        assert service.endpoint != other.endpoint
        with launch(exe, "--model", service.config, "--prompt", "初始请求", env=db.env) as app:
            app.expect(source="model", visibleNodes=4, state="done")
            assert service.requests.get(timeout=2)["messages"][-1]["content"] == "初始请求"
            app.click(171, 177)
            app.text("重开项目")
            app.click(171, 312)
            app.text("仅在本机输入")
        assert len(db.panels()) == 1
        panel = db.panels()[0][0]
        assert db.fields(panel) == {"/project":"重开项目", "/note":"仅在本机输入"}
        assert service.endpoint not in str(db.rows("SELECT * FROM panels"))
        for config, match in [(other.config, False), (service.config, True)]:
            with launch(exe, "--model", config, env=db.env) as app:
                app.expect(state="ready", visibleNodes=0)
                control(app, "H")
                app.click(*Shelf(app, 1, workspace=True).card())
                app.expect(visibleNodes=4, state="done", confirming=False)
                control(app, "H")
                app.click(229, 234)
                assert service.requests.empty() and other.requests.empty()
                if not match:
                    assert app.diagnostics[-1].get("confirming") is False
                    assert not db.records(panel)
                    continue
                app.expect(confirming=True)
                app.press(wc.VK_RETURN)
                body = service.requests.get(timeout=4)
                assert len(body["messages"]) == 2
                assert "仅在本机输入" not in json.dumps(body, ensure_ascii=False)
                request = json.loads(body["messages"][-1]["content"])["request"]
                assert request["payload"] == {"project":"重开项目"}
                app.expect(visibleNodes=6, state="done")
        assert len(db.panels()) == 1 and len(db.records(panel)) == 2
        print("PASS API restoration, no automatic replay, endpoint isolation and explicit field scope")


def resize_canvas(exe, under):
    # Resize only this test HWND. Never change the user's display mode.
    with tempfile.TemporaryDirectory(prefix="Convo viewport ") as folder:
        db = Database(folder)
        with launch(exe, "--scene", "tasks", "--speed", "instant",
                    workspace=False, env=db.env) as app:
            app.expect(visibleNodes=9, state="done")
            task_id = db.panels()[0][0]

            def resize(w, h):
                gui.SetWindowPos(app.hwnd, 0, 0, 0, round(w*app.scale), round(h*app.scale),
                                 wc.SWP_NOZORDER | wc.SWP_NOACTIVATE | wc.SWP_NOMOVE)
                wait_for(lambda: app.size == (w,h))
                time.sleep(.25)

            resize(820,720)
            app.click(679,559)
            assert not covered(app, 138, 257)
            under(app.point(138,257))
            app.click(145,212,move_only=True)
            api.mouse_event(wc.MOUSEEVENTF_WHEEL, 0, 0, -wc.WHEEL_DELTA*18)
            time.sleep(.28)
            app.click(140,94)
            app.text("紧凑布局")
            wait_for(lambda: db.fields(task_id)["/newTask"] == "紧凑布局")
            app.click(227,287)
            resize(1024,768)
            assert not covered(app, 647, 298)
            under(app.point(647,298))
            app.click(777,94)
            assert wait_for(lambda: db.records(task_id))[0][1]["/newTask"] == "紧凑布局"
            assert gui.WindowFromPoint(app.point(880,46)) == app.hwnd
            print("PASS stacked inspector, scroll to lower fields, side-by-side resize and clear gaps")


def run(exe):
    with tempfile.TemporaryDirectory(prefix="Convo 历史 验收 ") as folder:
        db = Database(folder)
        with receiver() as (_, under):
            task_id = tasks(exe, db, under)
            subscription(exe, db, under)
            pagination(exe, db, under, task_id)
            provider_history(exe)
        with receiver() as (_, under):
            resize_canvas(exe, under)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=EXE)
    run(parser.parse_args().exe.resolve())
