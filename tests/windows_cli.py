"""Exercise local model processes without loading any installed provider account."""
import argparse
import contextlib
import ctypes
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from shelf import Shelf
from windows_surface import EXE, Surface, check_binary, find_window, gui, wait_for, wc

NAMES = ("codex", "qwen", "claude", "gemini", "ollama")
PROMPT = "帮我生成中文进度条 & 100% <Convo>"


def fixture(name, marker):
    Path(marker).with_suffix(".launched").touch()
    def emit(event):
        print(json.dumps(event, ensure_ascii=False), flush=True)

    if (name == "codex" and "app-server" in sys.argv) or (
            name == "qwen" and "--input-format" in sys.argv):
        if os.environ.get("CONVO_TEST_LEGACY"):
            return
        arguments = sys.argv[4:]
        for line in sys.stdin.buffer:
            frame = json.loads(line)
            if name == "codex":
                method = frame["method"]
                if method == "initialized":
                    continue
                if method == "initialize":
                    emit({"id": frame["id"], "result": {}})
                    continue
                if method == "thread/start":
                    params = frame["params"]
                    assert params["sandbox"] == "read-only" and params["ephemeral"]
                    assert "NDJSON" in params["baseInstructions"]
                    assert "Keep each field's bind" in params["baseInstructions"]
                    arguments = [*arguments, params.get("model", "")]
                    emit({"id": frame["id"], "result": {"thread": {"id": "local-thread"}}})
                    continue
                assert method == "turn/start" and frame["params"]["threadId"] == "local-thread"
                message = frame["params"]["input"][0]["text"]
                emit({"id": frame["id"], "result": {"turn": {"id": "turn"}}})
                emit({"method": "turn/started", "params": {"threadId": "local-thread"}})
            else:
                assert frame["type"] == "user"
                message = frame["message"]["content"][0]["text"].split("User request:\n", 1)[-1]
                emit({"type": "system", "subtype": "init"})
            answer(name, marker, arguments, message, emit)
        return
    body = sys.stdin.buffer.read().decode("utf-8")
    messages = json.loads(body.split("The conversation follows as JSON.\n", 1)[1])
    if os.environ.get("CONVO_TEST_LEGACY") and messages[-1]["content"] == "1+1":
        assert messages[0]["content"] == PROMPT and messages[1]["role"] == "assistant"
    answer(name, marker, sys.argv[4:], messages[-1]["content"], emit)


EXPAND_EXAM = "考试名称和科目要提供一些默认选项，还差学校和班级。也差学生信息。"
REDESIGN_EXAM = "先清空这个报表重新设计"


def exam_edits(message):
    def component(key, kind, **props):
        return json.dumps(dict(id=key, type=kind, parentId="exam" if key != "exam" else None,
                               props=props), ensure_ascii=False) + "\n"

    def field(key, label, editor="input", **props):
        return component(key, "field", label=label, bind="/" + key, inputType=editor, **props)

    if "The conversation follows as JSON.\n" in message:
        prompt = json.loads(message.split("The conversation follows as JSON.\n", 1)[1])[-1]["content"]
    else:
        prompt = message.splitlines()[-1]
    if prompt == "创建成绩表":
        return [
            component("exam", "card", title="成绩录入"),
            field("exam_name", "考试名称"),
            field("subject", "科目"),
            component("save", "button", label="保存成绩", actionId="save_local_form",
                      context={"考试名称": "@path:/exam_name", "科目": "@path:/subject"}),
        ]
    if prompt == "固定考试和科目":
        return [
            field("exam_name", "考试名称", "select", options=["月考", "期末"]),
            field("subject", "科目", "select", options=["语文", "数学"], value="数学"),
        ]
    if prompt == "再加手填":
        return [component("subject_picker", "field", label="手填科目", inputType="input", bind="/subject")]
    if prompt == "改回手填":
        return [field("exam_name", "考试名称", "textarea")]
    fields = {
        "school": "学校", "grade": "年级", "class": "班级", "student": "姓名",
        "number": "学号", "semester": "学期", "date": "考试日期", "exam_name": "考试名称",
        "subject": "科目", "total": "满分", "score": "得分", "rank": "排名", "note": "备注",
    }
    columns = list(fields.values())
    source = "save"
    if prompt == REDESIGN_EXAM:
        assert "FULL PAGE REDESIGN" in message and "blank replacement canvas" in message
        if os.environ.get("CONVO_TEST_REDESIGN_RETRY"):
            # The first candidate references an absent button. Its field must
            # never become part of the live form or the next provider hint.
            if "pending_save" not in message:
                return [
                    component("exam", "card", title="有错误的设计"),
                    field("never_committed", "临时输入"),
                    component("records_table", "table", columns=columns, sourceId="pending_save"),
                ]
            assert "/never_committed" not in message and "last replacement was rejected" in message
        source = "new_save"
    if prompt in (EXPAND_EXAM, REDESIGN_EXAM):
        result = []
        if prompt == REDESIGN_EXAM:
            result.append(component("exam", "card", title="学生档案"))
        for key, label in fields.items():
            if key in ("exam_name", "subject"):
                options = ["月考", "期中", "期末"] if key == "exam_name" else ["语文", "数学", "英语"]
                result.append(field(key, label, "select", options=options))
            else:
                result.append(field(key, label))
        result.append(component(source, "button", actionId="save_local_form", label="保存成绩",
                                context={v: "@path:/" + k for k, v in fields.items()}))
        if prompt == EXPAND_EXAM:
            # A malformed static row must be reported precisely, so the next
            # request can repair it without exposing the private student data.
            result.append(component("records_table", "table", columns=columns, rows=[[""]*12]))
        else:
            result.append(component("records_table", "table", columns=columns,
                                    sourceId=source, rows=[]))
        return result
    if "修复" in prompt:
        assert EXPAND_EXAM in message and "records_table" in message
        assert "第 1 行有 12 个单元格" in message and "13 列" in message
        return [component("records_table", "table", columns=columns, sourceId=source)]
    if prompt == "修改班级标签":
        assert "new_save" in message and "subject_picker" not in message
        return [field("class", "所在班级")]
    raise AssertionError("Unexpected form prompt")


def market_edits(message):
    def component(key, kind, parent="market", **props):
        return json.dumps(dict(id=key, type=kind, parentId=parent, props=props),
                          ensure_ascii=False) + "\n"

    if "The conversation follows as JSON.\n" in message:
        prompt = json.loads(message.split("The conversation follows as JSON.\n", 1)[1])[-1]["content"]
    else:
        prompt = message.splitlines()[-1]
    if prompt == "做个大盘监控的页面":
        return [
            component("market", "card", None, title="A股大盘监控", subtitle="公开行情快照"),
            component("trend", "table", columns=["指数", "点位"], rows=[["上证指数", "3582.30"]]),
            component("sectors", "card", title="板块风向标"),
            component("sectorSource", "text", "sectors", text="来源：公开行情，示例数据"),
            component("alert", "field", "sectors", label="预警阈值", bind="/level"),
            component("save", "button", label="添加预警", actionId="save_local_form",
                      context={"阈值": "@path:/level"}),
        ]
    if prompt == "数据会定时刷新么？":
        return ["目前不会自动刷新。", "需要手动刷新。"]
    if prompt == "这些多的文字去掉":
        assert '"type":"remove"' in message and "sectorSource" in message
        return [
            component("market", "card", None, title="A股大盘监控"),
            component("sectorSource", "text", "sectors", text=""),
        ]
    if prompt == "重构预警区并删掉板块":
        assert '"type":"move"' in message and "sectors" in message
        return [
            component("sectors", "remove"),
            component("alert", "move", beforeId="trend"),
        ]
    if prompt == "建立学习计划":
        return [component("study", "card", None, title="学习计划"),
                component("tasks", "text", "study", text="学习计划独立内容")]
    if prompt == "删除来源":
        return [component("sectorSource", "remove")]
    if prompt == "继续这个预警":
        return [component("alert", "field", label="关注点位", bind="/level")]
    raise AssertionError(f"Unexpected market prompt {prompt!r}")


def answer(name, marker, arguments, message, emit):
    assert message not in sys.argv
    Path(marker).write_text(json.dumps([name, message, os.getpid(), arguments]), "utf-8")
    if message == "cancel":
        time.sleep(20)
        return
    if message == "fail":
        print("private diagnostic must not appear", file=sys.stderr)
        sys.exit(17)

    def node(identifier, value):
        return json.dumps({"id": identifier, "parentId": None, "type": "text",
                           "props": {"text": value}}, ensure_ascii=False)

    first = node("first", "中文流")
    last = node("last", "最终内容")
    if os.environ.get("CONVO_TEST_MARKET"):
        parts = market_edits(message)
    elif os.environ.get("CONVO_TEST_EDITS"):
        parts = ["```ndjson\n", *exam_edits(message), "```"]
    elif message == "1+1":
        parts = ["一加一", "等于二。"]
    else:
        parts = ["```ndjson\n", first[:18], first[18:] + "\n", last, "\n```"]
    content = "".join(parts)
    if name == "codex" and "app-server" in arguments:
        for part in parts:
            emit({"method": "item/agentMessage/delta", "params": {
                "threadId": "local-thread", "itemId": "answer", "delta": part}})
            time.sleep(.08)
        emit({"method": "item/completed", "params": {"threadId": "local-thread",
              "item": {"type": "agentMessage", "id": "answer", "text": content}}})
        emit({"method": "turn/completed", "params": {"threadId": "local-thread",
              "turn": {"status": "completed"}}})
    elif name == "codex":
        emit({"type": "thread.started", "thread_id": "ignored"})
        emit({"type": "item.completed", "item": {"type": "reasoning", "text": "ignored"}})
        emit({"type": "item.completed", "item": {"type": "agent_message", "text": content}})
    elif name in ("claude", "qwen"):
        for part in parts:
            emit({"type": "stream_event", "event": {"type": "content_block_delta",
                  "delta": {"type": "text_delta", "text": part}}})
            time.sleep(.08)
        emit({"type": "assistant", "message": {"content": [{"type": "text", "text": content}]}})
        emit({"type": "result", "is_error": False, "result": content})
    elif name == "gemini":
        emit({"type": "message", "role": "user", "content": "ignored"})
        for part in [first, "\n", last]:
            emit({"type": "message", "role": "assistant", "delta": True, "content": part})
    else:
        for piece in [first[:53].encode(), first[53:].encode()[:2], first[53:].encode()[2:], b"\n", last.encode()]:
            sys.stdout.buffer.write(piece)
            sys.stdout.buffer.flush()
            time.sleep(.1)


@contextlib.contextmanager
def app_window(exe, env, *args):
    app = Surface(exe, args, env=env)
    try:
        app.hwnd = wait_for(lambda: find_window(app.process.pid), 8)
        app.scale = ctypes.windll.user32.GetDpiForWindow(app.hwnd) / 96
        app.expect(event="surface")
        yield app
    finally:
        if app.hwnd and gui.IsWindow(app.hwnd):
            gui.PostMessage(app.hwnd, wc.WM_CLOSE, 0, 0)
        try:
            assert app.process.wait(5) == 0
        finally:
            if app.process.poll() is None:
                app.process.kill()
                app.process.wait()
        app.logger.join(timeout=1)
        assert b"private diagnostic" not in b"".join(app.stderr)


def click(app, left, top):
    position = round(left * app.scale) | (round(top * app.scale) << 16)
    for message, button in [(wc.WM_MOUSEMOVE, 0), (wc.WM_LBUTTONDOWN, wc.MK_LBUTTON),
                            (wc.WM_LBUTTONUP, 0)]:
        gui.PostMessage(app.hwnd, message, button, position)
        time.sleep(.06)
    time.sleep(.12)


def covered(app, left, top):
    gdi = ctypes.windll.gdi32
    gdi.CreateRectRgn.restype = ctypes.c_void_p
    region = ctypes.c_void_p(gdi.CreateRectRgn(0, 0, 0, 0))
    try:
        assert region.value
        # GetWindowRgn can race the UI thread replacing the HRGN. Require a
        # successful read of a real region even when expecting an empty gap.
        for attempt in range(3):
            ctypes.windll.kernel32.SetLastError(0)
            if ctypes.windll.user32.GetWindowRgn(app.hwnd, region) > 0:
                return bool(gdi.PtInRegion(region, round(left * app.scale), round(top * app.scale)))
            error = ctypes.windll.kernel32.GetLastError()
            if error != 6 or attempt == 2 or not gui.IsWindow(app.hwnd):
                raise AssertionError(("GetWindowRgn failed", error, app.hwnd))
            time.sleep(.002)
    finally:
        gdi.DeleteObject(region)


def submit(app, message):
    width, height = app.size
    click(app, width // 2, height - 54)
    for character in message:
        gui.PostMessage(app.hwnd, wc.WM_CHAR, ord(character), 1)
    time.sleep(.1)
    click(app, width // 2 + 294, height - 54)


def revise_market(exe, env, root, marker):
    from windows_history import Database
    db = Database(root / "market")
    env = dict(env, CONVO_DATA_DIR=db.env["CONVO_DATA_DIR"], CONVO_TEST_MARKET="1")

    def nodes():
        raw = db.rows("SELECT ndjson FROM panels WHERE id=?", panel)[0][0]
        return {node["id"]: node for node in map(json.loads, raw.splitlines())}

    def follow(prompt, count):
        start = len(app.diagnostics)
        submit(app, prompt)
        app.expect(after=start, state="done", visibleNodes=count, errors=0)
        return json.loads(marker.read_text("utf-8"))[1]

    def activate(left, top, count):
        start = len(app.diagnostics)
        click(app, left, top)
        app.expect(after=start, state="done" if count else "ready", visibleNodes=count, errors=0)

    with app_window(exe, env, "--cli", "codex", "--prompt", "做个大盘监控的页面") as app:
        app.expect(state="done", visibleNodes=6, errors=0)
        panel = wait_for(lambda: db.panels())[0][0]
        width, height = app.size
        center, strip = width // 2, height - 205
        time.sleep(.25)
        assert not covered(app, center - 262, strip)
        assert covered(app, center + 94, strip)
        follow("数据会定时刷新么？", 6)
        assert "自动刷新" not in str(nodes())
        follow("这些多的文字去掉", 5)
        wait_for(lambda: "sectorSource" not in nodes())
        assert "subtitle" not in nodes()["market"]["props"]
        assert "trend" in nodes() and "alert" in nodes()
        activate(center + 94, strip, 0)
        message = follow("建立学习计划", 2)
        assert "market" not in message and "sectorSource" not in message
        wait_for(lambda: len(db.panels()) == 2)
        activate(center - 170, strip, 5)
        if width >= 1616:
            activate(width - 395, height - 41, 6)
            wait_for(lambda: "sectorSource" in nodes())
        click(app, center, height - 54)
        for character in "重构预警区并删掉板块":
            gui.PostMessage(app.hwnd, wc.WM_CHAR, ord(character), 1)
        time.sleep(.15)
        activate(center - 54, strip, 2)
        assert len(db.panels()) == 2
        click(app, center + 127, strip)
        activate(center + 190, strip - 69, 6 if width >= 1616 else 5)
        activate(center + 294, height - 54, 4)
        message = json.loads(marker.read_text("utf-8"))[1]
        assert "学习计划" not in message and "重构预警区并删掉板块" in message
        wait_for(lambda: "sectors" not in nodes())
        assert list(nodes()) == ["market", "alert", "trend", "save"]
        assert nodes()["alert"]["parentId"] == "market"
        message = follow("继续这个预警", 4)
        assert "学习计划" not in message and '"id":"alert"' in message
        wait_for(lambda: nodes()["alert"]["props"]["label"] == "关注点位")
        assert len(db.panels()) == 2
    print("PASS market follow-ups, pruning, tab switching, drafts, close/reopen, undo and reparenting")


def revise_exam(exe, env, root, marker):
    from windows_history import Database
    db = Database(root / "exam-edits")
    env = dict(env, CONVO_DATA_DIR=db.env["CONVO_DATA_DIR"], CONVO_TEST_EDITS="1",
               CONVO_TEST_REDESIGN_RETRY="1")

    def follow(app, prompt, count):
        start = len(app.diagnostics)
        submit(app, prompt)
        app.expect(after=start, state="done", visibleNodes=count, errors=0)
        message = json.loads(marker.read_text("utf-8"))[1]
        assert message.endswith(prompt) and "冬季联考" not in message
        assert db.panels() == [(panel, "成绩录入")]
        return message

    with app_window(exe, env, "--cli", "codex", "--prompt", "创建成绩表") as app:
        app.expect(state="done", visibleNodes=4, errors=0)
        panel = wait_for(lambda: db.panels())[0][0]
        w, h = app.size
        time.sleep(.25)
        if w >= 1616:
            assert covered(app, w-80, h-54)  # opens automatically with the first request
            click(app, w//2+272, h-161)
            assert not covered(app, w-80, h-54)
        click(app, 145, h-414)
        for ch in "冬季联考":
            gui.PostMessage(app.hwnd, wc.WM_CHAR, ord(ch), 1)
        wait_for(lambda: db.fields(panel).get("/exam_name") == "冬季联考")
        hint = follow(app, "固定考试和科目", 4)
        if w >= 1616:
            assert not covered(app, w-80, h-54)  # respect a deliberate collapse
            click(app, w//2+272, h-161)
            assert covered(app, w-80, h-54)
        assert '"id":"exam_name"' in hint and '"bind":"/subject"' in hint
        expected = {"/exam_name": "冬季联考", "/subject": "数学"}
        wait_for(lambda: db.fields(panel) == expected)
        # The retained custom value is the first menu entry. Selecting it
        # must not replace the value with the first preset.
        click(app, 145, h-414)
        click(app, 186, h-380)
        click(app, 190, h-284)
        app.expect(confirming=True)
        click(app, w//2+130, h//2+96)
        wait_for(lambda: db.records(panel) == [("保存成绩", expected)])
        follow(app, "再加手填", 5)
        assert db.fields(panel) == expected

    marker.unlink()
    with app_window(exe, env) as app:
        app.expect(state="ready")
        first = Shelf(app, 1).card(0)
        wait_for(lambda: covered(app, *first))
        click(app, *first)
        app.expect(visibleNodes=5, state="done", errors=0)
        w, h = app.size
        # Choose the original model after opening the ordinary (non-plugin)
        # history page. Reconnecting must not reset the canvas or send a prompt.
        click(app, w//2-251, h-54)
        wait_for(lambda: covered(app, w//2-215, h//2))
        before = len(app.diagnostics)
        click(app, w//2+192, h//2+210)
        app.expect(after=before, source="model", visibleNodes=5, state="done", errors=0)
        assert not marker.exists()
        click(app, w//2+212, h-54)  # attach restored form structure explicitly
        hint = follow(app, "改回手填", 5)
        assert '"id":"subject_picker"' in hint and '"actionId":"save_local_form"' in hint
        assert "月考" not in hint and "数学" not in hint
        assert db.fields(panel) == expected and db.records(panel) == [("保存成绩", expected)]

        def invoked():
            message = json.loads(marker.read_text("utf-8"))[1]
            assert "冬季联考" not in message
            return message

        start = len(app.diagnostics)
        submit(app, EXPAND_EXAM)
        app.expect(after=start, state="done", visibleNodes=17, errors=1)
        assert EXPAND_EXAM in invoked()
        assert db.panels() == [(panel, "成绩录入")]
        assert db.fields(panel)["/exam_name"] == "冬季联考"
        start = len(app.diagnostics)
        if w >= 1616:
            wait_for(lambda: covered(app, w-402, h-53))
            click(app, w-402, h-53)  # 修复本轮
        else:
            submit(app, "继续修复")
        app.expect(after=start, state="done", visibleNodes=17, errors=1)
        assert "第 1 行有 12 个单元格" in invoked()
        wait_for(lambda: '"records_table"' in db.rows(
            "SELECT ndjson FROM panels WHERE id=?", panel)[0][0])
        assert db.records(panel) == [("保存成绩", expected)]
        start = len(app.diagnostics)
        submit(app, REDESIGN_EXAM)
        app.expect(after=start, state="failed", visibleNodes=17, lines=3)
        assert "FULL PAGE REDESIGN" in invoked()
        assert db.panels() == [(panel, "成绩录入")] and db.fields(panel)["/exam_name"] == "冬季联考"
        assert db.records(panel) == [("保存成绩", expected)]
        # The prompt is restored on failure. Resubmit it to fix the bad source.
        start = len(app.diagnostics)
        click(app, w//2+294, h-54)
        app.expect(after=start, state="streaming", visibleNodes=17, lines=2)
        assert db.panels() == [(panel, "成绩录入")]
        app.expect(after=start, state="done", visibleNodes=16, errors=0, lines=16)
        assert "FULL PAGE REDESIGN" in invoked() and "pending_save" in invoked()
        wait_for(lambda: len(db.panels()) == 2)
        (new, title), old = db.panels()
        assert title == "学生档案" and new != panel and old == (panel, "成绩录入")
        assert db.records(new) == [] and db.fields(new)["/exam_name"] == "月考"
        assert db.fields(new)["/subject"] == "语文"
        assert db.records(panel) == [("保存成绩", expected)]
        assert db.fields(panel)["/exam_name"] == "冬季联考"
        ndjson = db.rows("SELECT ndjson FROM panels WHERE id=?", new)[0][0]
        assert "subject_picker" not in ndjson and "new_save" in ndjson
        assert len(json.loads(ndjson.splitlines()[-1])["props"]["columns"]) == 13
        start = len(app.diagnostics)
        submit(app, "修改班级标签")
        app.expect(after=start, state="done", visibleNodes=16, errors=0, lines=17)
        assert "new_save" in invoked()
        wait_for(lambda: "所在班级" in db.rows(
            "SELECT ndjson FROM panels WHERE id=?", new)[0][0])
        before_clear = marker.read_bytes()
        start = len(app.diagnostics)
        submit(app, "清空这个报表")
        app.expect(after=start, state="ready", visibleNodes=0, lines=0)
        assert marker.read_bytes() == before_clear
        assert len(db.panels()) == 2

    marker.unlink()
    with app_window(exe, env) as app:
        app.expect(state="ready")
        old_card = Shelf(app, 2).card(1)
        wait_for(lambda: covered(app, *old_card))
        click(app, *old_card)
        app.expect(visibleNodes=17, state="done", errors=0)
        assert db.fields(panel)["/exam_name"] == "冬季联考"
        assert db.records(panel) == [("保存成绩", expected)] and not marker.exists()
    print("PASS Codex form revisions, repair feedback, 13-column report, redesign and preserved history")


def run(exe):
    exe = check_binary(exe)
    with tempfile.TemporaryDirectory(prefix="Convo CLI ") as folder:
        root = Path(folder)
        marker = root / "invoked.json"
        env = dict(os.environ, PATH=folder + os.pathsep + os.environ["PATH"], PYTHONUTF8="1")
        for name in NAMES:
            (root / (name + ".cmd")).write_text(
                f'@echo off\n"{sys.executable}" "{Path(__file__).resolve()}" --fixture {name} "{marker}" %*\n',
                encoding="mbcs")
        programs = json.loads(subprocess.check_output([exe, "--list-clis"], env=env))
        assert len(programs) == len(NAMES)
        assert all(Path(program["path"]).parent == root for program in programs)
        assert not marker.exists()
        bad = subprocess.run([exe, "--cli", "codex", "--cli-model", "--bad & invalid"],
                             env=env, capture_output=True, timeout=5)
        assert bad.returncode == 2 and not marker.exists()
        for name in NAMES:
            history_env = dict(env, CONVO_DATA_DIR=str(root / ("history-" + name)))
            with app_window(exe, history_env, "--cli", name, "--cli-model", "local:v1", "--prompt", PROMPT) as app:
                if name in ("codex", "qwen", "claude", "ollama"):
                    app.expect(state="streaming", partial=True, visibleNodes=0)
                    app.expect(state="streaming", visibleNodes=1)
                app.expect(source="model", state="done", visibleNodes=2, lines=2, errors=0)
                selected, prompt, pid, arguments = json.loads(marker.read_text("utf-8"))
                assert (selected, prompt) == (name, PROMPT)
                assert "local:v1" in arguments
                if name in ("codex", "qwen"):
                    before = len(app.diagnostics)
                    submit(app, "1+1")
                    app.expect(after=before, state="streaming", partial=True, visibleNodes=2)
                    app.expect(after=before, state="done", visibleNodes=3, lines=3, errors=0)
                    assert json.loads(marker.read_text("utf-8"))[:3] == [name, "1+1", pid]
                    width, height = app.size
                    before = len(app.diagnostics)
                    click(app, width // 2 + 18, height - 117)
                    app.expect(after=before, state="ready", visibleNodes=0, lines=0)
                    submit(app, "1+1")
                    app.expect(after=before, state="done", visibleNodes=1, lines=1, errors=0)
                    assert json.loads(marker.read_text("utf-8"))[2] != pid
            marker.unlink()
            if name == "codex":
                launched = marker.with_suffix(".launched")
                launched.unlink()
                with app_window(exe, history_env) as app:
                    app.expect(visibleNodes=0, state="ready")
                    first = Shelf(app, 2).card(1)
                    wait_for(lambda: covered(app, *first))
                    click(app, *first)
                    app.expect(visibleNodes=3, state="done", errors=0)
                    assert not marker.exists() and not launched.exists()
                print("PASS restore CLI panel across restart without invoking the CLI")
        print("PASS discovery, stdin, JSON deltas, deduplication, plain answers, CLI reuse and reset")
        revise_exam(exe, env, root, marker)
        revise_market(exe, env, root, marker)
        with app_window(exe, dict(env, CONVO_TEST_LEGACY="1"), "--cli", "codex", "--prompt", PROMPT) as app:
            app.expect(state="done", visibleNodes=2, errors=0)
            before = len(app.diagnostics)
            submit(app, "1+1")
            app.expect(after=before, state="done", visibleNodes=3, errors=0)
        print("PASS Codex legacy session fallback preserves conversation")
        marker.unlink()
        with app_window(exe, env, "--cli", "codex", "--prompt", "fail") as app:
            app.expect(state="failed", visibleNodes=0)
        marker.unlink()
        with app_window(exe, env, "--cli", "qwen", "--prompt", "cancel") as app:
            wait_for(lambda: marker.exists() and marker.stat().st_size > 0)
            process_id = json.loads(marker.read_text("utf-8"))[2]
            import win32api
            import win32event
            child = win32api.OpenProcess(wc.SYNCHRONIZE, False, process_id)
            width, height = app.size
            click(app, width//2+294, height-54)
            app.expect(state="stopped")
            assert win32event.WaitForSingleObject(child, 2000) == wc.WAIT_OBJECT_0
            child.Close()
            before = len(app.diagnostics)
            submit(app, "1+1")
            app.expect(after=before, state="done", visibleNodes=1, lines=1, errors=0)
            assert json.loads(marker.read_text("utf-8"))[2] != process_id
        marker.unlink()
        with app_window(exe, env, "--speed", "instant") as app:
            width, height = app.size
            middle = width // 2
            assert covered(app, middle, height-161)
            click(app, middle+272, height-161)
            # Only the inspector can occupy this point alongside the dock.
            # A full-width output also occupies the area above the dock.
            detached = width >= 1616
            panel = (width-80, height-54) if detached else (width-80, height-264)
            assert covered(app, *panel)
            submit(app, "本周任务")
            app.expect(state="done", visibleNodes=9)
            assert covered(app, *panel) and covered(app, middle, height-252)
            click(app, middle+272, height-161)
            if detached:
                assert not covered(app, *panel)
            click(app, middle-251, height-54)
            assert covered(app, middle-220, height//2)
            click(app, middle-116, height//2)
            assert not marker.exists()
            click(app, middle+192, height//2+210)
            app.expect(source="model", state="ready", visibleNodes=0)
            assert not marker.exists()
            submit(app, PROMPT)
            app.expect(source="model", state="done", visibleNodes=2, errors=0)
            selected, prompt, _, _ = json.loads(marker.read_text("utf-8"))
            assert (selected, prompt) == ("qwen", PROMPT), (selected, prompt)
            print("PASS stop, child cleanup, expand, live canvas, collapse, provider selection and submit")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--fixture"]:
        fixture(sys.argv[2], sys.argv[3])
    else:
        parser = argparse.ArgumentParser()
        parser.add_argument("--exe", type=Path, default=EXE)
        run(parser.parse_args().exe.resolve())
