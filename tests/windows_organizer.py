"""Exercise the native workbench against a private, disposable SQLite database.

Use messages to our own HWND only. This suite checks the actual Win32 region
and the background's window styles. windows_canvas separately checks real
cross-process mouse delivery and global hotkeys on an interactive desktop.
"""
import argparse
import contextlib
import json
from pathlib import Path
import sqlite3
import tempfile
import time

from PIL import Image
import win32process

from shelf import Shelf, popup
from windows_cli import app_window, click, covered, submit
from windows_history import Database, provider
from windows_surface import EXE, api, gui, wait_for, wc


def resize(app, w, h):
    gui.SetWindowPos(app.hwnd, 0, 0, 0, round(w*app.scale), round(h*app.scale),
                     wc.SWP_NOMOVE | wc.SWP_NOACTIVATE | wc.SWP_NOZORDER)
    wait_for(lambda: app.size == (w, h))
    time.sleep(.4)


@contextlib.contextmanager
def window(exe, db, *args):
    with app_window(exe, db.env, "--speed", "instant", *args) as app:
        resize(app, 1440, 960)
        wait_for(lambda: covered(app, 720, 906))
        yield app


def text(app, value):
    for char in value:
        gui.PostMessage(app.hwnd, wc.WM_CHAR, ord(char), 1)
    time.sleep(.25)


def drag(app, x, y, tx, ty):
    def post(x, y, event, flags):
        point = api.MAKELONG(round(x*app.scale), round(y*app.scale))
        gui.PostMessage(app.hwnd, event, flags, point)

    assert covered(app, x, y)
    post(x, y, wc.WM_MOUSEMOVE, 0)
    time.sleep(.06)
    # Keep the synthetic drag in one queue burst. Repainting the native region
    # can generate a move from the real pointer with no button held, ending a
    # simulated drag early if the queue is allowed to drain between steps.
    post(x, y, wc.WM_LBUTTONDOWN, wc.MK_LBUTTON)
    for step in range(1, 13):
        post(x+(tx-x)*step/12, y+(ty-y)*step/12, wc.WM_MOUSEMOVE, wc.MK_LBUTTON)
    post(tx, ty, wc.WM_LBUTTONUP, 0)
    time.sleep(.3)


def button(app, left, top):
    width, height = app.size
    click(app, width//2+left, height//2+top)


def board(app, tab):
    width, height = app.size
    click(app, width//2-224, height-117)
    button(app, (tab-1)*196, -201)


def append_menu(app, current=False, tabs=False):
    anchor = Shelf(app, 1).card(offset=-18)
    if tabs:
        width, height = app.size
        click(app, width // 2 - 275, height - 161)
        anchor = (anchor[0], anchor[1] - 43)
        wait_for(lambda: covered(app, *anchor))
    click(app, *anchor)
    click(app, *popup(app, anchor, 7 if current else 6, 0, shelf=True))


def layers(app):
    found = []

    def visit(hwnd, _):
        if (win32process.GetWindowThreadProcessId(hwnd)[1] == app.process.pid
                and gui.GetClassName(hwnd).lower() == "static" and gui.IsWindowVisible(hwnd)):
            style = gui.GetWindowLong(hwnd, wc.GWL_EXSTYLE)
            assert style & wc.WS_EX_TRANSPARENT and style & wc.WS_EX_LAYERED
            assert style & wc.WS_EX_TOOLWINDOW and style & 0x08000000  # WS_EX_NOACTIVATE
            assert bool(style & wc.WS_EX_TOPMOST) == bool(app.style & wc.WS_EX_TOPMOST)
            found.append(hwnd)

    gui.EnumWindows(visit, None)
    return found


def check_backdrop(app):
    def aligned():
        windows = layers(app)
        return (len(windows) == 1 and
                gui.GetWindowRect(windows[0]) == gui.GetWindowRect(app.hwnd))

    wait_for(aligned)
    assert not covered(app, 10, 190)


def cards(exe, folder):
    db = Database(folder)

    def layout():
        return json.loads(db.rows("SELECT layout_json FROM panels")[0][0])

    def floats(x, y):
        pos, = layout()["floating"]
        assert pos["id"] == "tasks" and abs(pos["x"]-x) <= 2 and abs(pos["y"]-y) <= 2, pos

    with window(exe, db, "--scene", "tasks") as app:
        app.expect(state="done", visibleNodes=9)
        key, title = wait_for(db.panels)[0]
        assert title == "本周任务"
        drag(app, 1369, 657, 450, 130)
        floats(165, 113)
        assert covered(app, 450, 130)
        drag(app, 450, 130, 1000, 217)
        floats(715, 200)
        assert not covered(app, 450, 130)
        click(app, 1235, 674)
        wait_for(lambda: layout()["hidden"] == ["tasks"])
        assert not covered(app, 1000, 217)
        click(app, 575, 798)
        click(app, 645, 657)  # Mist preset
        check_backdrop(app)
        assert db.rows("SELECT value FROM preferences WHERE key='background'") == [('"Mist"',)]
        click(app, 905, 843)
        wait_for(lambda: not layers(app))
        assert not covered(app, 575, 798)
        click(app, 754, 909)
        check_backdrop(app)

    with window(exe, db) as app:
        app.expect(state="ready", visibleNodes=0)
        check_backdrop(app)
        click(app, *Shelf(app, 1).card())
        app.expect(state="done", visibleNodes=9)
        assert not covered(app, 1000, 217) and layout()["hidden"] == ["tasks"]
        board(app, 2)
        button(app, 212, -24)  # show one hidden card
        wait_for(lambda: not layout()["hidden"])
        button(app, 280, -254)
        floats(715, 200)
        assert covered(app, 1000, 217)
        click(app, 1200, 674)  # dock the floating card
        wait_for(lambda: not layout()["floating"])
        assert db.fields(key)["/tasks"][0]["done"] is True
        click(app, 575, 798)
        click(app, 645, 620)  # remove background
        wait_for(lambda: not layers(app))
        assert db.rows("SELECT value FROM preferences WHERE key='background'") == [('"Clear"',)]
        board(app, 2)
        button(app, 121, -92)  # move the heading below the task card
        nodes = db.rows("SELECT ndjson FROM panels")[0][0].splitlines()
        assert json.loads(nodes[0])["id"] == "tasks"
        button(app, 81, -24)  # move the heading back
        wait_for(lambda: json.loads(db.rows("SELECT ndjson FROM panels")[0][0].splitlines()[0])["id"] != "tasks")
    print("PASS card drag, z-order, visibility, restart, docking, reordering and preset background")


def organize(exe, folder):
    db = Database(folder)
    with window(exe, db) as app:
        assert not layers(app)
        key = db.panels()[0][0]

        def group():
            return db.rows("SELECT group_name FROM panels WHERE id=?", key)[0][0]

        def pinned():
            return db.rows("SELECT panel_id FROM workbench ORDER BY position")

        click(app, *Shelf(app, 1).card())
        app.expect(state="done", visibleNodes=9)
        board(app, 1)
        button(app, 56, -90)
        text(app, "项目清单")
        button(app, 151, 60)
        wait_for(lambda: db.panels() == [(key, "项目清单")])
        button(app, 158, -90)
        button(app, 200, -54)
        text(app, "产品")
        button(app, 151, 60)
        wait_for(lambda: group() == "产品")
        button(app, 224, -90)
        wait_for(lambda: pinned() == [(key,)])
        button(app, -253, -152)
        button(app, -218, -80)  # select the group
        button(app, -253, -152)
        button(app, -218, -116)
        text(app, "产品交付")
        button(app, 150, 60)
        wait_for(lambda: group() == "产品交付")
        button(app, -253, -152)
        button(app, -218, -80)
        assert group() == "产品交付"
        button(app, 150, 50)
        wait_for(lambda: group() == "未分组")
        assert pinned() == [(key,)] and db.fields(key)["/tasks"]

        button(app, 104, -90)
        text(app, "仅本地的会议备注")
        button(app, 151, 115)
        app.expect(state="done", visibleNodes=10, errors=0)
        assert db.panels() == [(key, "项目清单")]
        assert "仅本地" in db.rows("SELECT preview FROM panels")[0][0]
        board(app, 2)
        button(app, 262, 112)
        assert "仅本地" in db.rows("SELECT ndjson FROM panels")[0][0]
        before = len(app.diagnostics)
        button(app, 153, 47)
        app.expect(after=before, state="done", visibleNodes=9)
        assert "仅本地" not in str(db.rows("SELECT preview,ndjson FROM panels"))
        button(app, 280, -254)

        submit(app, "营收概览")
        app.expect(state="done", visibleNodes=20)
        assert len(db.panels()) == 2
        before = len(app.diagnostics)
        click(app, 547, 843)  # quick menu
        click(app, 595, 666)
        app.expect(after=before, state="done", visibleNodes=9)
        assert not covered(app, 10, 90)
    print("PASS names, group create/filter/rename/dissolve, live shortcut, append note and confirmed card deletion")

    with window(exe, db) as app:
        board(app, 0)
        button(app, -172, -58)
        app.expect(state="done", visibleNodes=9)
        board(app, 1)
        button(app, 26, -152)
        text(app, "清单")
        # A filtered list must not replace either history card in the desktop strip.
        shelf = Shelf(app, 2)
        assert covered(app, *shelf.card()) and covered(app, *shelf.card(1))
        button(app, 263, -90)
        assert len(db.panels()) == 2 and pinned() == [(key,)]
        button(app, 149, 46)
        wait_for(lambda: len(db.panels()) == 1)
        assert db.panels()[0][1] == "营收概览"
        assert not pinned() and not db.fields(key)
        assert db.rows("PRAGMA integrity_check") == [("ok",)]
        assert not db.rows("PRAGMA foreign_key_check")
    print("PASS shortcut after restart, independent search, confirmed history deletion and cascade")


def images(exe, folder):
    db = Database(folder)
    wallpaper = Path(folder) / "图片 测试.png"
    # This is a deterministic local fixture. Exercise the same decoder used
    # after the user chooses an image, without driving a system file dialog.
    Image.new("RGBA", (300, 120), (17, 60, 90, 221)).save(wallpaper)
    style = json.dumps({"Image": str(wallpaper)}, ensure_ascii=False)
    with contextlib.closing(sqlite3.connect(Path(folder) / "convo.sqlite3")) as conn, conn:
        conn.execute("UPDATE preferences SET value=? WHERE key='background'", (style,))
    with window(exe, db) as app:
        check_backdrop(app)
        resize(app, 820, 720)
        check_backdrop(app)
        resize(app, 436, 530)
        check_backdrop(app)
        click(app, 107, 413)
        wait_for(lambda: covered(app, 218, 260))
        click(app, 215, 101)
        click(app, 333, 216)  # compact bookmark control
        wait_for(lambda: db.rows("SELECT COUNT(*) FROM workbench") == [(1,)])
        click(app, 390, 52)
        wait_for(lambda: not covered(app, 218, 260))
    wallpaper.unlink()
    with window(exe, db) as app:
        wait_for(lambda: db.rows("SELECT value FROM preferences WHERE key='background'") == [('"Clear"',)])
        assert not layers(app)
        assert db.rows("SELECT COUNT(*) FROM workbench") == [(1,)]
    print("PASS local image, resize, narrow toolbar, missing image fallback and transparent region")


def model_append(exe, folder):
    db = Database(folder)
    with provider(folder) as service:
        service.delay = .005
        with window(exe, db, "--model", service.config, "--prompt", "生成表单") as app:
            app.expect(source="model", state="done", visibleNodes=4)
            assert service.requests.get(timeout=2)["messages"][-1]["content"] == "生成表单"
            panel = wait_for(db.panels)[0][0]
            anchor = (app.size[0] // 2 - 80, app.size[1] - 205)
            position = api.MAKELONG(round(anchor[0] * app.scale), round(anchor[1] * app.scale))
            gui.PostMessage(app.hwnd, wc.WM_RBUTTONDOWN, wc.MK_RBUTTON, position)
            gui.PostMessage(app.hwnd, wc.WM_RBUTTONUP, 0, position)
            time.sleep(.2)
            click(app, *popup(app, anchor, 7, 0, shelf=True))
            text(app, "本地记录不要发送")
            button(app, 151, 115)
            app.expect(state="done", visibleNodes=5)
            assert service.requests.empty()
        with window(exe, db, "--model", service.config) as app:
            app.expect(state="ready")
            append_menu(app, tabs=True)
            app.expect(state="done", visibleNodes=5)
            assert service.requests.empty()
            text(app, "另一张表单")
            button(app, 40, 119)
            payload = service.requests.get(timeout=4)
            assert payload["messages"][-1]["content"] == "另一张表单"
            assert "本地记录不要发送" not in json.dumps(payload, ensure_ascii=False)
            app.expect(source="model", state="done", visibleNodes=9, errors=0)
            assert len(db.panels()) == 1 and db.panels()[0][0] == panel
            saved = db.rows("SELECT ndjson FROM panels WHERE id=?", panel)[0][0]
            nodes = [json.loads(line) for line in saved.splitlines()]
            assert len(set(n["id"] for n in nodes)) == len(nodes) == 9
            assert nodes[0]["props"]["bind"] == "/project"
            bind = nodes[5]["props"]["bind"]
            assert bind != "/project" and nodes[6]["props"]["context"]["project"] == "@path:"+bind
            assert len(db.fields(panel)) == 4
    print("PASS model restore, local-only note, explicit generated append and duplicate form bindings")


def data_records(exe, folder):
    db = Database(folder)
    with window(exe, db, "--scene", "tasks") as app:
        app.expect(state="done", visibleNodes=9)
        key = wait_for(db.panels)[0][0]
        click(app, 49, 418)
        click(app, 115, 570)
        text(app, "核对本周清单")
        wait_for(lambda: db.fields(key)["/newTask"] == "核对本周清单")
    with window(exe, db) as app:
        click(app, *Shelf(app, 1).card())
        app.expect(state="done", visibleNodes=9)
        click(app, 988, 799)  # open the inspector and data tab
        click(app, 1184, 134)
        click(app, 1093, 187)
        saved = wait_for(lambda: db.records(key))
        assert saved[0][0] == "手动保存"
        assert saved[0][1]["/tasks"][2]["done"] and saved[0][1]["/newTask"] == "核对本周清单"
        click(app, 49, 418)
        click(app, 120, 570)
        text(app, "临时文字")
        wait_for(lambda: "临时文字" in db.fields(key)["/newTask"])
        assert not db.fields(key)["/tasks"][2]["done"]
        click(app, 1376, 234)
        wait_for(lambda: db.fields(key) == saved[0][1])
        assert db.records(key) == saved
        click(app, 172, 622)
        wait_for(lambda: len(db.records(key)) == 3)
        records = db.records(key)
        assert records[1][1] == saved[0][1]
        assert records[2][1]["/tasks"][-1] == {"text": "核对本周清单", "done": False}
        result = db.rows("SELECT result_json FROM panel_records ORDER BY id DESC LIMIT 1")[0][0]
        assert json.loads(result)["progress"]["value"] == 50
        board(app, 2)
        button(app, 262, -24)  # remove the card containing the local form
        button(app, 150, 50)
        wait_for(lambda: not db.fields(key))
        assert db.records(key) == records
        button(app, 0, -201)
        button(app, 263, -90)
        button(app, 150, 50)
        wait_for(lambda: not db.panels())
        assert not db.records(key) and not db.rows("PRAGMA foreign_key_check")
    print("PASS draft restart, save/refill, derived result, card and full history deletion boundaries")


def nested_cards(exe, folder):
    db = Database(folder)
    source = Path(folder)/"nested.ndjson"
    nodes = [
        dict(id="outer", parentId=None, type="card", props={"title":"父卡片"}),
        dict(id="inner", parentId="outer", type="card", props={"title":"子卡片"}),
        dict(id="entry", parentId="inner", type="field", props={"label":"城市","bind":"/name"}),
    ]
    source.write_text("\n".join(json.dumps(node) for node in nodes), "utf-8")

    def hidden():
        return json.loads(db.rows("SELECT layout_json FROM panels")[0][0])["hidden"]

    with window(exe, db, "--file", source) as app:
        app.expect(state="done", visibleNodes=3)
        key = wait_for(db.panels)[0][0]
        board(app, 2)
        button(app, 212, -92)
        wait_for(lambda: hidden() == ["outer"])
        button(app, 212, -24)
        wait_for(lambda: not hidden())
        button(app, 262, -92)
        button(app, 150, 50)
        app.expect(state="done", visibleNodes=0)
        wait_for(lambda: db.rows("SELECT ndjson FROM panels") == [("",)])
        assert not db.fields(key)
    with window(exe, db) as app:
        append_menu(app)
        text(app, "在空面板上继续")
        button(app, 151, 115)
        app.expect(state="done", visibleNodes=1)
        assert db.panels()[0][0] == key
        assert "在空面板上继续" in db.rows("SELECT ndjson FROM panels")[0][0]
    print("PASS nested reveal, deleting the final tree, restore and append on an empty panel")


def large_history(exe, folder):
    db = Database(folder)
    with window(exe, db, "--scene", "tasks") as app:
        app.expect(state="done", visibleNodes=9)
        wait_for(db.panels)
    with contextlib.closing(sqlite3.connect(Path(folder)/"convo.sqlite3")) as conn, conn:
        timestamp, long_form = conn.execute("SELECT updated_at,ndjson FROM panels").fetchone()
        short = json.dumps(dict(id="tiny", type="text", props=dict(text="单行面板")))
        conn.executemany(
            "INSERT INTO panels (id,title,preview,ndjson,created_at,updated_at,source) "
            "VALUES (?,?,?,?,?,?,'demo')",
            ((str(i), f"报告_{i:04}%", "测试", long_form if i == 998 else short,
              timestamp+i, timestamp+i) for i in range(1, 1000)))
    with window(exe, db) as app:
        app.expect(state="ready")
        assert len(db.panels()) == 1000
        board(app, 1)
        button(app, 280, -152)  # next ten
        button(app, 224, -90)
        wait_for(lambda: db.rows("SELECT panel_id FROM workbench") == [("989",)])
        button(app, 25, -152)
        text(app, "_0017%")
        button(app, 224, -90)
        wait_for(lambda: db.rows("SELECT panel_id FROM workbench ORDER BY position") == [("989",), ("17",)])
        button(app, 280, -254)
        # The unfiltered strip remains available on the desktop. Observe the
        # native region switching between the first two panels, without using
        # the user's mouse. The interactive benchmark measures physical release.
        durations = []
        for index in range(22):
            long_form = index % 2 == 0
            x, y = Shelf(app, 1000).card(int(long_form))
            pos = api.MAKELONG(round(x*app.scale), round(y*app.scale))
            assert covered(app, x, y)
            gui.PostMessage(app.hwnd, wc.WM_MOUSEMOVE, 0, pos)
            time.sleep(.025)
            gui.PostMessage(app.hwnd, wc.WM_LBUTTONDOWN, 1, pos)
            time.sleep(.025)
            started = time.perf_counter()
            gui.PostMessage(app.hwnd, wc.WM_LBUTTONUP, 0, pos)
            while covered(app, 100, 622) != long_form:
                assert time.perf_counter() - started < 3, app.diagnostics[-3:]
                time.sleep(.002)
            duration = (time.perf_counter()-started)*1000
            app.expect(epoch=index+1, state="done", visibleNodes=9 if long_form else 1, errors=0)
            if index >= 2:
                durations.append(duration)
        durations.sort()
        median = (durations[9]+durations[10])/2
        print(f"PASS 1000 panels, independent paging and literal search, 20 WM_LBUTTONUP to region "
              f"updates, median {median:.1f} ms, p95 {durations[18]:.1f} ms")


def run(exe):
    with tempfile.TemporaryDirectory(prefix="Convo 工作台 ") as folder:
        cards(exe, folder)
        organize(exe, folder)
        images(exe, folder)
    with tempfile.TemporaryDirectory(prefix="Convo 追加 ") as folder:
        model_append(exe, folder)
    with tempfile.TemporaryDirectory(prefix="Convo 数据 ") as folder:
        data_records(exe, folder)
    with tempfile.TemporaryDirectory(prefix="Convo 嵌套 ") as folder:
        nested_cards(exe, folder)
    with tempfile.TemporaryDirectory(prefix="Convo 千条历史 ") as folder:
        large_history(exe, folder)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=EXE)
    run(parser.parse_args().exe.resolve())
