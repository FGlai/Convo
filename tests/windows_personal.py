"""A multi-session ledger on an isolated PC, including an independent backup."""
from __future__ import annotations

import argparse
import csv
from contextlib import closing
from datetime import date, datetime, timedelta
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import time

from windows_connections import provider
from windows_desktop import set_value
from windows_history import Database
from windows_surface import EXE, api, check_binary, launch, wait_for, wc


def command(exe, env, *args, ok=True):
    result = subprocess.run([check_binary(exe), *args], env=env, capture_output=True, timeout=12)
    assert result.returncode == (0 if ok else 2), (args, result.stderr)
    if ok:
        return json.loads(result.stdout)


def enter(app, db, panel, amount, note, previous=False):
    width, height = app.size
    if previous:
        app.click(409, 254)
        app.click(width//2-98, height//2-92)
        app.click(width//2, height//2+26)
        app.press(wc.VK_RETURN)
    set_value(app, 542, 256, amount)
    set_value(app, 557, 333, note)
    before, count = len(app.diagnostics), len(db.records(panel))
    app.click(303, 385)
    app.expect(after=before, confirming=True)
    assert len(db.records(panel)) == count
    app.press(wc.VK_RETURN)
    app.expect(after=before, confirming=False, state="done", busy=False)
    wait_for(lambda: len(db.records(panel)) == count+1)
    row = db.records(panel)[-1][1]
    assert row["/tool/amount"] == float(amount) and row["/tool/note"] == note
    assert not {"/tool/note", "/tool/amount", "/tool/date"}.intersection(db.fields(panel))
    return date.fromisoformat(row["/tool/date"])


def legacy_profile(exe):
    # Scope both default and explicit profiles to this fixture.
    with tempfile.TemporaryDirectory(prefix="Convo 旧版迁移 ") as temp:
        root = Path(temp)
        env = dict(os.environ, LOCALAPPDATA=str(root))
        for key in ("CONVO_DATA_DIR", "SKYVIEW_DATA_DIR"):
            env.pop(key, None)
        old = root / "Skyview"
        new = root / "Convo"
        old.mkdir()
        new.mkdir()

        def create(folder, filename, student, tool):
            nodes = [
                {"id":"tool.form","type":"card","props":{"title":"考试成绩登记"}},
                {"id":"tool.name","type":"field","parentId":"tool.form","props":{"label":"学生","bind":"/tool/name"}},
                {"id":"tool.save","type":"button","parentId":"tool.form",
                 "props":{"actionId":"save_local_form","label":"保存","context":{"姓名":"@path:/tool/name"}}}
            ]
            snapshot = "\n".join(json.dumps(node,ensure_ascii=False) for node in nodes)
            with closing(sqlite3.connect(folder / filename)) as db:
                db.executescript("""
                    CREATE TABLE panels (id TEXT, tool_id TEXT, ndjson TEXT);
                    CREATE TABLE panel_records(id INTEGER PRIMARY KEY, panel_id TEXT, source_id TEXT, fields_json TEXT);
                """)
                db.execute("INSERT INTO panels VALUES('1',?,?)", (tool,snapshot))
                db.execute("INSERT INTO panel_records VALUES(1,'1','tool.save',?)", (json.dumps({"/tool/name":student}),))
                db.commit()

        def export(name, expected):
            target = root / (name+".csv")
            assert command(exe, env, "--export-csv", "convo-exam-grades", target)["rows"] == 1
            with target.open(encoding="utf-8-sig",newline="") as f:
                assert list(csv.reader(f)) == [["姓名"],[expected]]

        create(old, "skyview.sqlite3", "甲同学", "skyview-exam-grades")
        export("default-old", "甲同学")
        assert not (new / "convo.sqlite3").exists()
        create(new, "convo.sqlite3", "乙同学", "convo-exam-grades")
        export("default-current", "乙同学")
        env["SKYVIEW_DATA_DIR"] = str(old)
        export("legacy-env", "甲同学")
        env["CONVO_DATA_DIR"] = str(new)
        export("current-env", "乙同学")
        env["CONVO_DATA_DIR"] = str(old)
        export("legacy-filename", "甲同学")
        create(old, "convo.sqlite3", "丙同学", "convo-exam-grades")
        export("new-filename", "丙同学")
        templates = old / "templates"
        templates.mkdir()
        payload = {"schemaVersion":1,"templates":[{"id":"legacy-form","name":"旧版卡片","nodes":[
            {"id":"demo","type":"card","props":{"title":"旧版卡片"}}
        ]}]}
        (templates / "demo.skyview.json").write_text(json.dumps(payload),"utf8")
        for state in ("current", "old", "default"):
            tools = command(exe, env, "--list-tools")["tools"]
            assert any(tool["id"]=="legacy-form" for tool in tools), state
            env.pop("CONVO_DATA_DIR" if state=="current" else "SKYVIEW_DATA_DIR", None)
        print("PASS old database, exam alias, CSV, template suffix, profile and environment precedence")


def help_topics(app):
    # The blue active tab is at the center of the modal, independent of the
    # size and screen position of the workspace.
    width, height = app.size
    left, top = width / 2 - 323, height / 2 - 289

    def selected(x):
        picture = app.frame()
        r, g, b = picture.getpixel((round((left + x) * app.scale), round((top + 94) * app.scale)))[:3]
        return b > 205 and b - r > 100 and b - g > 60

    app.press(wc.VK_F1)
    wait_for(lambda: selected(32))
    app.shot("convo-help")
    for x in (116, 200, 284):
        app.click(round(left + x + 30), round(top + 104))
        wait_for(lambda: selected(x))
    app.shot("convo-license")
    app.press(wc.VK_ESCAPE)
    wait_for(lambda: not selected(284))
    print("PASS F1, four help topics, license and dismiss")


def exercise(exe):
    with tempfile.TemporaryDirectory(prefix="Convo 个人工具 ") as folder, provider(folder) as service:
        root = Path(folder)
        db = Database(folder)
        tools = command(exe, db.env, "--list-tools", "--templates", folder)
        assert {"reading", "exercise", "focus", "ledger"} <= {tool["id"] for tool in tools["tools"]}
        assert len(tools["tools"]) == len({tool["id"] for tool in tools["tools"]})
        nodes = next(tool["nodeCount"] for tool in tools["tools"] if tool["id"] == "ledger")
        assert nodes >= 15
        restore = root/"restore"
        restore.mkdir()
        snapshot = restore/"convo.sqlite3"
        command(exe, db.env, "--backup", snapshot, ok=False)
        command(exe, db.env, "--export-csv", "ledger", root/"empty.csv", ok=False)
        assert not (root/"empty.csv").exists()
        assert not snapshot.exists() and not (root/"convo.sqlite3").exists()
        # The data directory owns the default personal template directory.
        # Reusing another profile or selecting an explicit one must not
        # silently load these private tools.
        private = root/"templates"
        private.mkdir()
        custom = private/"仪表.convo.json"
        custom.write_text(json.dumps({"schemaVersion":1, "templates":[
            {"id":"private_meter", "name":"本机仪表", "nodes":[
                {"id":"meter", "type":"card", "props":{"title":"本机仪表"}},
                {"id":"reading", "parentId":"meter", "type":"field",
                 "props":{"label":"数值","inputType":"number","bind":"/reading"}}
            ]}
        ]}, ensure_ascii=False), encoding="utf-8")
        assert command(exe, db.env, "--validate-plugin", custom)["templates"] == ["private_meter"]
        catalog = command(exe, db.env, "--list-tools")["tools"]
        assert [t["agentVisible"] for t in catalog if t["id"]=="private_meter"] == [False]
        for env, flags in [(db.env, ("--templates", restore)), (Database(restore).env, ())]:
            assert all(t["id"] != "private_meter" for t in command(exe, env, "--list-tools", *flags)["tools"])
        assert not (root/"convo.sqlite3").exists()
        # Keep the home-screen test identical to a clean first launch.
        custom.rename(root/custom.name)
        with launch(exe, env=db.env) as app:
            app.expect(state="ready", visibleNodes=0)
            width, height = app.size
            app.shot("tool-home")
            help_topics(app)
            assert not db.panels()
            app.click(155, 248)
            app.expect(state="done", visibleNodes=nodes, errors=0)
            panel, title = wait_for(db.panels)[0]
            assert title == "日常支出账本"
            app.click(330, 384)
            assert not db.records(panel) and not app.diagnostics[-1]["confirming"]
            today = enter(app, db, panel, "18.25", "午餐 20%_OFF")
            enter(app, db, panel, "73.50", "购买书籍")
            last = enter(app, db, panel, "42.00", "补登交通", previous=True)
            assert last.replace(day=1) == (today.replace(day=1)-timedelta(days=1)).replace(day=1)
            assert db.rows("SELECT DISTINCT source_id FROM panel_records") == [("tool.save",)]
            set_value(app, 545, 333, "隔夜草稿")
            # Capture the open WAL database, then refuse a second write to it.
            wait_for(lambda: db.fields(panel).get("/tool/note") == "隔夜草稿")
            assert command(exe, db.env, "--backup", snapshot)["verified"]
            csv_file = root/"我的账本.csv"
            assert command(exe, db.env, "--export-csv", "ledger", csv_file)["rows"] == 3
            exported = csv_file.read_bytes()
            assert exported.startswith(b"\xef\xbb\xbf") and "隔夜草稿" not in exported.decode("utf-8-sig")
            with csv_file.open(encoding="utf-8-sig", newline="") as f:
                data = list(csv.reader(f))
            assert data[0] == ["日期","金额（元）","分类","备注"]
            assert [record[-1] for record in data[1:]] == ["午餐 20%_OFF","购买书籍","补登交通"]
            command(exe, db.env, "--export-csv", "ledger", csv_file, ok=False)
            assert csv_file.read_bytes() == exported
            before = snapshot.read_bytes()
            command(exe, db.env, "--backup", snapshot, ok=False)
            assert snapshot.read_bytes() == before
            app.shot("ledger-three")
        with launch(exe, "--model", service.config, "--tool", "ledger", env=db.env) as app:
            app.expect(state="done", source="model", visibleNodes=nodes, errors=0)
            width, height = app.size
            assert db.panels() == [(panel, title)]
            assert db.fields(panel)["/tool/note"] == "隔夜草稿"
            original = db.rows("SELECT id FROM panel_records ORDER BY id")
            # The matching text is in a fourth field outside the preview.
            search_x = round(width - min(590, max(363, width*.348))) + 190
            app.click(search_x, 140)
            app.text("%_off")
            app.press(wc.VK_RETURN)
            app.click(width-48, 216)
            wait_for(lambda: db.fields(panel).get("/tool/amount") == 18.25)
            app.shot("ledger-correction")
            set_value(app, 540, 255, "15.85")
            n = len(app.diagnostics)
            app.click(width-134, 259)
            app.expect(after=n, confirming=True)
            app.press(wc.VK_ESCAPE)
            assert db.records(panel)[0][1]["/tool/amount"] == 18.25
            app.click(width-134, 259)
            app.press(wc.VK_RETURN)
            wait_for(lambda: db.records(panel)[0][1]["/tool/amount"] == 15.85)
            assert db.rows("SELECT id FROM panel_records ORDER BY id") == original
            app.click(width-106, 216)
            app.click(width-39, 258)
            app.press(wc.VK_ESCAPE)
            assert len(db.records(panel)) == 3
            app.click(width-39, 258)
            app.shot("ledger-remove-confirmation")
            app.click(width//2+156, height//2+38)
            wait_for(lambda: len(db.records(panel)) == 2)
            assert db.rows("SELECT id FROM panel_records ORDER BY id") == original[1:]
            app.click(width-48, 176)
            app.press(wc.VK_CONTROL, wc.VK_SHIFT, ord("N"))
            app.expect(state="ready", visibleNodes=0)
            app.text("打开工具 记账")
            app.press(wc.VK_RETURN)
            wait_for(lambda: app.diagnostics[-1].get("visibleNodes") == nodes)
            assert db.panels() == [(panel, title)]
            app.click(304, height-40)
            app.text("使用模板 日常支出账本")
            app.press(wc.VK_RETURN)
            app.expect(state="done", visibleNodes=2*nodes, errors=0)
            assert len(db.records(panel)) == 2 and len(db.panels()) == 1
            assert service.requests.empty(), "local history and plugin operations must never invoke the model"
        with launch(exe, "--tool", "ledger", env=db.env) as app:
            app.expect(state="done", visibleNodes=2*nodes, errors=0)
            assert len(db.panels()) == 1 and len(db.records(panel)) == 2
            # A second form makes implicit selection ambiguous.
            selected = root/"按表导出.csv"
            command(exe, db.env, "--export-csv", "ledger", selected, ok=False)
            assert not selected.exists()
            assert command(exe, db.env, "--export-csv", "ledger", selected, "--source", "tool.save")["rows"] == 2
            assert db.rows("PRAGMA integrity_check") == [("ok",)]
            assert not db.rows("PRAGMA foreign_key_check")
        recovered = Database(restore)
        with launch(exe, "--tool", "ledger", env=recovered.env) as app:
            app.expect(state="done", visibleNodes=nodes, errors=0)
            assert recovered.panels() == [(panel, title)]
            assert [fields["/tool/amount"] for _,fields in recovered.records(panel)] == [18.25,73.50,42]
            assert recovered.fields(panel)["/tool/note"] == "隔夜草稿"
            assert len(db.records(panel)) == 2
            time.sleep(.2)
            app.shot("ledger-restored")
        print("PASS personal ledger, month backfill, local-only search, correction, deletion, scoped CSV, restart and verified backup")


def bar_heights(image, scale, area):
    """Measure contiguous groups of solid blue pixels in the native chart."""
    bars = image.crop(tuple(round(v*scale) for v in area))
    counts = []
    for x in range(bars.width):
        height = sum(1 for y in range(bars.height)
                     if bars.getpixel((x, y))[:3] in {(56,100,246), (32,72,204)})
        if height > 20*scale:
            if counts and counts[-1][0] == x-1:
                counts[-1] = (x,max(height,counts[-1][1]))
            else:
                counts.append((x,height))
    return [height for _,height in counts]


def long_history(exe):
    """Reopen a synthetic eight-month archive and inspect the actual native chart."""
    with tempfile.TemporaryDirectory(prefix="Convo 跨月统计 ") as folder:
        db = Database(folder)
        with launch(exe, "--tool", "ledger", env=db.env) as app:
            app.expect(state="done", errors=0)
            panel, title = wait_for(db.panels)[0]
            assert title == "日常支出账本" and not db.records(panel)
        today = date.today()
        months = [today.replace(day=1)]
        for _ in range(7):
            months.insert(0, (months[0]-timedelta(days=1)).replace(day=1))
        categories = [("交通", "地铁"), ("餐饮", "午餐"), ("学习", "二手书"),
                      ("居家", "日用品"), ("购物", "生活用品"), ("健康", "健身")]
        # Seed only this disposable database while the app is closed. Real
        # entry, confirmation, edits and deletes are covered by exercise().
        path = Path(folder)/"convo.sqlite3"
        with closing(sqlite3.connect(path.as_uri()+"?mode=rw", uri=True)) as con, con:
            assert con.execute("SELECT id FROM panels WHERE tool_id='ledger'").fetchall() == [(panel,)]
            for month, multiplier in zip(months, (7,11,9,12,15,10,14,12)):
                for i in range(18):
                    day = min(month+timedelta(days=i), today)
                    category, note = categories[i%len(categories)]
                    amount = round((1.5+i%6*.47)*multiplier, 2)
                    fields = {"/tool/date":day.isoformat(), "/tool/amount":amount,
                              "/tool/category":category, "/tool/note":note}
                    stamp = int(datetime(day.year, day.month, day.day, 8+i%12, 10+i).timestamp()*1000)
                    con.execute("""INSERT INTO panel_records(panel_id,source_id,label,preview,
                                fields_json,created_at,version) VALUES (?,?,?,?,?,?,lower(hex(randomblob(16))))""",
                                (panel, "tool.save", "记一笔", f"{day} · {amount:.2f} · {category}",
                                 json.dumps(fields,ensure_ascii=False), stamp))
        assert len(db.records(panel)) == 144
        with launch(exe, "--tool", "ledger", env=db.env) as app:
            app.expect(state="done", errors=0)
            app.click(52, 116, move_only=True)
            time.sleep(.55)
            chart = app.shot("ledger-archive")
            # Confirm the complete series, including months which are not
            # represented in the latest 120 details. Avoid relying on text OCR.
            heights = bar_heights(chart, app.scale, (80,602,818,762))
            assert len(heights) == len(months), heights
            assert heights.index(max(heights)) == 4 and heights.index(min(heights)) == 0, heights
            app.click(42, 703, move_only=True)
            api.mouse_event(wc.MOUSEEVENTF_WHEEL, 0, 0, -2880, 0)
            time.sleep(.38)
            chart = app.shot("ledger-categories")
            heights = bar_heights(chart, app.scale, (80,560,818,730))
            assert len(heights) == len(categories) and heights == sorted(heights,reverse=True), heights
            assert db.rows("PRAGMA quick_check") == [("ok",)]
        print("PASS 144 synthetic purchases, eight monthly bars, six ranked categories and persistent history")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=EXE)
    executable = parser.parse_args().exe.resolve()
    legacy_profile(executable)
    exercise(executable)
    long_history(executable)
