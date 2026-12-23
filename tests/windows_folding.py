"""Check bottom shelf, switching, folding and click regions on our own HWND."""
import argparse
import json
from pathlib import Path
import tempfile
import time

from shelf import Shelf, popup
from windows_cli import click, covered, submit
from windows_history import Database
from windows_organizer import board, button, drag, resize, text, window
from windows_surface import EXE, api, gui, wait_for, wc


def prefs(db):
    rows = db.rows("SELECT value FROM preferences WHERE key='history_shelf'")
    return json.loads(rows[0][0]) if rows else {}


def layout(db):
    return json.loads(db.rows("SELECT layout_json FROM panels")[0][0])


def choose(app, anchor, count, row, shelf=False):
    click(app, *anchor)
    point = popup(app, anchor, count, row, shelf=shelf)
    assert covered(app, *point), (anchor, point)
    click(app, *point)


def appearance(app, db, mode, anchor):
    index = ["Tabs", "Details", "Stack"].index(mode)
    choose(app, anchor, 5, index, shelf=True)
    wait_for(lambda: prefs(db).get("mode") == mode and not prefs(db)["hidden"])


def shelf_modes(exe, db):
    with window(exe, db, "--scene", "tasks") as app:
        app.expect(visibleNodes=9, state="done")
        wait_for(db.panels)
        row = Shelf(app, 1)
        assert covered(app, *row.card()) and covered(app, *row.options)
        assert not covered(app, 1330, 48) and not covered(app, 100, row.y)
        assert not covered(app, 720, 777) and not covered(app, 775, row.y)
        assert not covered(app, 610, row.y-21)
        click(app, *row.card())
        assert not covered(app, 110, 570)
        appearance(app, db, "Details", row.options)
        detailed = Shelf(app, 1, details=True)
        assert covered(app, 610, row.y-21)
        assert not covered(app, 110, 570) and covered(app, 720, 906)
        appearance(app, db, "Stack", detailed.options)
        assert not covered(app, *detailed.card(offset=20))
        assert not covered(app, 110, 570)
        click(app, 514, 799)  # "展开当前" survives a change of mode
        assert covered(app, 110, 570)
        submit(app, "营收概览")
        app.expect(visibleNodes=20, state="done")
        wait_for(lambda: len(db.panels()) == 2)
        choose(app, (660, 756), 3, 1, shelf=True)
        app.expect(visibleNodes=9, state="done", epoch=3)
        click(app, 810, 756)  # hide the stack
        wait_for(lambda: prefs(db)["hidden"])
        # The full-width report reclaims the space right above the toolbar.
        assert covered(app, 110, 756) and covered(app, 720, 906)
    with window(exe, db) as app:
        assert prefs(db) == dict(mode="Stack", hidden=True, workspace_open=False)
        assert not covered(app, 660, 756)
        click(app, 444, 799)
        wait_for(lambda: not prefs(db)["hidden"])
        assert covered(app, 660, 756) and not covered(app, 500, 756)
        appearance(app, db, "Tabs", (760, 756))
        row = Shelf(app, 2)
        assert all(covered(app, *row.card(i)) for i in range(2))
        # A context menu remains available after minimizing the shelf.
        click(app, *row.hide)
        wait_for(lambda: prefs(db)["hidden"])
        point = api.MAKELONG(round(444*app.scale), round(799*app.scale))
        gui.PostMessage(app.hwnd, wc.WM_RBUTTONDOWN, wc.MK_RBUTTON, point)
        gui.PostMessage(app.hwnd, wc.WM_RBUTTONUP, 0, point)
        time.sleep(.18)
        click(app, *popup(app, (444, 799), 5, 1, shelf=True))
        wait_for(lambda: prefs(db)["mode"] == "Details")
        assert not prefs(db)["hidden"]
    with window(exe, db) as app:
        row = Shelf(app, 2, details=True)
        assert covered(app, 430, row.y) and covered(app, *row.options)
        resize(app, 436, 530)
        row = Shelf(app, 2, details=True)
        assert row.limit == 1 and covered(app, *row.page(True))
        click(app, *row.page(True))
        click(app, *row.card())
        app.expect(visibleNodes=9, state="done")
        appearance(app, db, "Tabs", row.options)
        resize(app, 1440, 960)
        row = Shelf(app, 2)
        assert all(covered(app, *row.card(i)) for i in range(2))
        click(app, *row.card(0))
        app.expect(visibleNodes=20, state="done")
    print("PASS bottom tabs, current panel, details, stack, hide, context menu, persistent modes and resize")


def batch(app, mode):
    board(app, 2)
    choose(app, (955, 327), 3, mode)


def card_modes(exe, db):
    def folds():
        return layout(db).get("folded", {})

    with window(exe, db, "--scene", "tasks") as app:
        key = wait_for(db.panels)[0][0]
        click(app, 49, 418)
        click(app, 115, 570)
        text(app, "已有的草稿")
        wait_for(lambda: db.fields(key)["/newTask"] == "已有的草稿")
        fields = db.fields(key)
        snapshot = db.rows("SELECT updated_at,ndjson FROM panels")
        click(app, 1344, 657)  # bottom chevron
        wait_for(lambda: folds() == {"tasks": "Title"})
        assert covered(app, 690, 656) and not covered(app, 528, 656)
        assert not covered(app, 115, 420)
        choose(app, (849, 656), 9, 1)
        wait_for(lambda: folds() == {"tasks": "Summary"})
        assert covered(app, 528, 648) and not covered(app, 115, 420)
        assert fields == db.fields(key) and db.records(key) == []
        assert db.rows("SELECT updated_at,ndjson FROM panels") == snapshot
    with window(exe, db) as app:
        click(app, *Shelf(app, 1).card())
        app.expect(visibleNodes=9, state="done")
        assert folds() == {"tasks": "Summary"} and covered(app, 530, 648)
        board(app, 2)
        button(app, 212, -24)
        wait_for(lambda: layout(db)["hidden"] == ["tasks"])
        button(app, 212, -24)
        wait_for(lambda: not layout(db)["hidden"])
        button(app, 280, -254)
        assert folds() == {"tasks": "Summary"} and covered(app, 530, 648)
        click(app, 630, 646)
        wait_for(lambda: not folds())
        assert covered(app, 115, 420) and db.fields(key) == fields
        batch(app, 0)
        wait_for(lambda: len(folds()) == 3 and set(folds().values()) == {"Title"})
        assert not covered(app, 110, 660)
        batch(app, 1)
        wait_for(lambda: len(folds()) == 3 and set(folds().values()) == {"Summary"})
        batch(app, 2)
        wait_for(lambda: not folds())
        assert covered(app, 115, 420) and db.fields(key) == fields
        assert db.rows("SELECT updated_at,ndjson FROM panels") == snapshot
    print("PASS title and summary, hit regions, batch controls, hide/show, restart and unchanged drafts")


def floating(exe, db):
    with window(exe, db) as app:
        click(app, *Shelf(app, 1).card())
        app.expect(visibleNodes=9, state="done")
        drag(app, 1369, 657, 450, 130)
        wait_for(lambda: layout(db)["floating"])
        click(app, 625, 587)
        wait_for(lambda: layout(db).get("folded") == {"tasks": "Title"})
        assert covered(app, 250, 130)
        assert not covered(app, 250, 187) and not covered(app, 500, 130)
        drag(app, 231, 130, 1170, 167)
        pos, = layout(db)["floating"]
        assert abs(pos["x"]-1104) <= 2 and abs(pos["y"]-150) <= 2
        assert not covered(app, 250, 130) and covered(app, 1170, 167)
        choose(app, (1377, 168), 7, 1)
        wait_for(lambda: layout(db)["folded"] == {"tasks": "Summary"})
        assert covered(app, 1200, 206)
    with window(exe, db) as app:
        click(app, *Shelf(app, 1).card())
        app.expect(visibleNodes=9, state="done")
        assert covered(app, 1200, 206) and not covered(app, 1200, 320)
        click(app, 1200, 206)
        wait_for(lambda: "folded" not in layout(db))
        assert covered(app, 1200, 320) and len(layout(db)["floating"]) == 1
        assert db.rows("PRAGMA integrity_check") == [("ok",)]
        assert not db.rows("PRAGMA foreign_key_check")
    print("PASS floating title drag, summary, geometry after restart, expand and SQLite consistency")


def run(exe):
    with tempfile.TemporaryDirectory(prefix="Convo 历史栏 ") as folder:
        shelf_modes(exe, Database(folder))
    with tempfile.TemporaryDirectory(prefix="Convo 折叠 ") as folder:
        db = Database(folder)
        card_modes(exe, db)
        floating(exe, db)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=EXE)
    run(parser.parse_args().exe.resolve())
