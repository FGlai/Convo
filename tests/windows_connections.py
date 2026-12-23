"""Real HWND -> loopback model SSE -> action -> allowlisted MCP -> native controls."""
import argparse
import json
import sys
import tempfile
import threading
import time
from pathlib import Path

from windows_history import Database
from windows_canvas import receiver
from windows_desktop import set_value
from windows_surface import EXE, EXAMPLES, launch, wait_for, wc, wire

sys.path.insert(0, str(EXAMPLES))
from common import tools_config
from mock_model import provider, Provider


def configure_api(app, endpoint, token):
    cx, cy = app.size[0]//2, app.size[1]//2
    app.click(cx+115, cy-162)
    app.shot("model-api")
    app.click(cx+146, cy-216)
    set_value(app, cx-92, cy-92, endpoint)
    app.click(cx-91, cy+29)
    app.text(token)
    app.shot("model-api-filled")
    app.click(cx+180, cy+209)


def default_dialog(exe):
    """Open the distributed program with no flags, then switch providers in its UI."""
    with tempfile.TemporaryDirectory() as directory, provider(directory) as service, receiver():
        db = Database(directory)
        with launch(exe, cwd=exe.parent, workspace=False, diagnostics=False, env=db.env) as app:
            assert app.process.args == [str(exe)]
            mid, prompt = app.size[0]//2, app.size[1]-54
            app.click(mid-250, prompt)
            configure_api(app, service.endpoint, "convo-fake-test-token")
            assert service.requests.empty()
            for turn, text in enumerate(["生成进度工具", "再完善一下这个工具"]):
                app.click(mid, prompt)
                app.text(text)
                app.press(wc.VK_RETURN)
                body = service.requests.get(timeout=4)
                assert body["model"] == "deepseek-flash"
                assert body["messages"][-1]["content"] == text
                assert len(body["messages"]) == 2 + 2 * turn
                if not turn:
                    panel = wait_for(db.panels)[0][0]
                    assert "/project" in db.fields(panel)
                    updated = db.rows("SELECT updated_at FROM panels")[0][0]
                else:
                    wait_for(lambda: db.rows("SELECT updated_at FROM panels")[0][0] > updated)
                    assert [p for p, _ in db.panels()] == [panel]
            app.shot("default-model-page")
            app.press(wc.VK_CONTROL, wc.VK_SHIFT, ord("N"))
            app.text("开启下一页")
            app.press(wc.VK_RETURN)
            fresh = service.requests.get(timeout=4)
            assert len(fresh["messages"]) == 2
            wait_for(lambda: len(db.panels()) == 2)
            print("PASS no arguments -> model UI -> same page -> new page", exe)


def external_plugin(exe):
    """Exercise the same manifest and short agent reply with any user-defined tool."""
    class PluginModel(Provider):
        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            self.server.requests.put(body)
            prompt = body["messages"][-1]["content"]
            if prompt == "为这个工具追加最大值":
                reply = wire(dict(id="peak", parentId="reading", type="metric", props=dict(
                    label="最大值", sourceId="reading.save", column="读数", aggregate="max")))
            elif prompt == "添加提示":
                reply = wire(dict(id="tip", type="text", props=dict(text="已补充提示")))
            else:
                reply = wire(dict(id="reading", type="card", props=dict(templateId="readings")))
            data = json.dumps({"choices": [{"message": {"content": reply}}]}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    with tempfile.TemporaryDirectory() as directory, provider(directory, PluginModel) as service:
        db = Database(directory)
        def child(key, kind, **props):
            return dict(id=key, type=kind, parentId="root", props=props)
        nodes = [
            dict(id="root", type="card", props=dict(title="本机测量记录")),
            child("time", "field", label="记录时间", inputType="datetime", bind="/time"),
            child("value", "field", label="读数", inputType="number", bind="/value", min=0),
            child("save", "button", label="保存读数", actionId="save_local_form",
                  context={"时间": "@path:/time", "读数": "@path:/value"}, required=["时间", "读数"]),
            child("mean", "metric", label="平均读数", aggregate="average", sourceId="save", column="读数"),
            child("trend", "chart", sourceId="save", x="时间", y="读数", legend="测量值"),
            child("recent", "table", sourceId="save", columns=["时间", "读数"]),
        ]
        pack = {"schemaVersion": 1, "templates": [
            dict(id="readings", name="测量记录", agentVisible=True, nodes=nodes),
            dict(id="private_test_plugin", name="私有模板", nodes=nodes),
        ]}
        plugin = Path(directory, "lab.convo.json")
        plugin.write_text(json.dumps(pack, ensure_ascii=False), "utf-8")
        with launch(exe, "--model", service.config, "--templates", directory,
                    "--prompt", "生成一个测量记录工具", env=db.env) as app:
            app.expect(source="model", state="done", visibleNodes=len(nodes), errors=0)
            request = service.requests.get(timeout=2)
            instructions = request["messages"][0]["content"]
            assert "readings" in instructions and "private_test_plugin" not in instructions
            panel = wait_for(db.panels)[0][0]
            assert db.fields(panel) == {"/reading/time": "", "/reading/value": ""}
            app.shot("plugin-generated")
            app.click(140, 225)
            app.shot("plugin-calendar")
            app.press(wc.VK_RETURN)
            wait_for(lambda: len(db.fields(panel)["/reading/time"]) == 16)
            for count, value in enumerate(["14", "26"], 1):
                set_value(app, 145, 306, value)
                before = len(app.diagnostics)
                app.click(210, 354)
                app.expect(after=before, confirming=True)
                app.press(wc.VK_RETURN)
                wait_for(lambda: len(db.records(panel)) == count)
                app.expect(after=before, confirming=False, state="done", busy=False)
            time.sleep(.2)
            app.shot("plugin-analysis")
            assert service.requests.empty()
            assert [row[1]["/reading/value"] for row in db.records(panel)] == [14,26]
            assert db.rows("SELECT DISTINCT source_id FROM panel_records") == [("reading.save",)]
            app.click(330, app.size[1]-40)
            app.text("保留这个工具")
            app.press(wc.VK_RETURN)
            request = service.requests.get(timeout=2)
            assert db.fields(panel)["/reading/time"] not in json.dumps(request)
            assert "reading/value" not in json.dumps(request)
            assert '"id":"reading","templateId":"readings"' in request["messages"][0]["content"]
            app.expect(state="done", visibleNodes=len(nodes), lines=len(nodes)+1, errors=0)
            assert len(db.panels()) == 1 and db.fields(panel)["/reading/value"] == 26
            app.click(330, app.size[1]-40)
            app.text("为这个工具追加最大值")
            app.press(wc.VK_RETURN)
            request = service.requests.get(timeout=2)
            assert '"id":"reading","templateId":"readings"' in request["messages"][0]["content"]
            assert db.fields(panel)["/reading/time"] not in json.dumps(request)
            expanded = len(nodes)+1
            app.expect(state="done", visibleNodes=expanded, errors=0)
            assert len(db.panels()) == 1 and len(db.records(panel)) == 2
            assert db.fields(panel)["/reading/value"] == 26
            app.shot("plugin-extended")
            app.press(wc.VK_CONTROL, wc.VK_SHIFT, ord("S"))
            app.text("我的测量工具")
            app.shot("plugin-save")
            app.press(wc.VK_RETURN)
            saved = Path(directory, "我的测量工具.convo.json")
            wait_for(lambda: saved.is_file() and saved.stat().st_size > 0)
            spec = json.loads(saved.read_text("utf-8"))["templates"][0]
            assert not spec["agentVisible"] and len(spec["nodes"]) == expanded
            button = next(n for n in spec["nodes"] if n["type"] == "button")
            peak = next(n for n in spec["nodes"] if n["props"].get("aggregate") == "max")
            assert peak["props"]["sourceId"] == button["id"]
            assert not any("value" in n["props"] for n in spec["nodes"] if n["type"] == "field")
            assert db.fields(panel)["/reading/time"] not in saved.read_text("utf-8")
            plugin.unlink()
            before = len(app.diagnostics)
            app.press(wc.VK_CONTROL, wc.VK_SHIFT, ord("N"))
            app.expect(after=before, state="ready", visibleNodes=0)
            app.text("使用模板 我的测量工具")
            app.press(wc.VK_RETURN)
            app.expect(after=before, state="done", visibleNodes=expanded, errors=0)
            wait_for(lambda: len(db.panels()) == 2)
            other = db.panels()[0][0]
            assert other != panel and list(db.fields(other).values()) == ["", ""]
            assert not db.records(other) and len(db.records(panel)) == 2
            assert service.requests.empty()
            app.click(330, app.size[1]-40)
            app.text("添加提示")
            app.press(wc.VK_RETURN)
            messages = service.requests.get(timeout=3)["messages"]
            assert len(messages) == 2
            assert spec["id"] not in messages[0]["content"] and spec["name"] not in messages[0]["content"]
            assert "Public tools already on this page" not in messages[0]["content"]
            app.expect(after=before, state="done", visibleNodes=expanded+1, errors=0)
            assert len(db.panels()) == 2 and len(db.records(panel)) == 2
            print("PASS agent -> calendar -> analysis -> retry -> extend -> reuse private plugin without disclosure")


def retry(exe):
    entered, release = threading.Event(), threading.Event()

    class Interrupted(Provider):
        def do_POST(self):
            if self.server.fail:
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                self.server.requests.put(body)
                entered.set()
                release.wait(5)
                self.send_error(503)
            else:
                super().do_POST()

    with tempfile.TemporaryDirectory() as folder, provider(folder, Interrupted) as service:
        service.fail = True
        release.set()
        with launch(exe, "--model", service.config, "--prompt", "初始请求") as app:
            height = app.size[1]
            assert service.requests.get(timeout=3)["messages"][-1]["content"] == "初始请求"
            app.expect(state="failed", errors=0, busy=False)
            time.sleep(.3)
            assert service.requests.empty()
            app.shot("model-retry")
            service.fail = False
            app.click(338, height-39)
            app.press(wc.VK_END)
            app.text("修订")
            app.press(wc.VK_RETURN)
            assert service.requests.get(timeout=3)["messages"][-1]["content"] == "初始请求修订"
            app.expect(state="done", visibleNodes=4, errors=0)
            entered.clear()
            release.clear()
            service.fail = True
            after = len(app.diagnostics)
            app.click(338, height-39)
            app.text("模拟故障")
            app.press(wc.VK_RETURN)
            assert entered.wait(3)
            assert service.requests.get(timeout=1)["messages"][-1]["content"] == "模拟故障"
            app.text("预先填写的新指令")
            release.set()
            app.expect(after=after, state="failed", busy=False)
            time.sleep(.2)
            assert service.requests.empty()
            service.fail = False
            app.press(wc.VK_RETURN)
            assert service.requests.get(timeout=3)["messages"][-1]["content"] == "预先填写的新指令"
            app.expect(after=after, state="done", visibleNodes=4)
            print("PASS HTTP 503, manual correction and retry, draft typed during failure")



def dialog(exe, configure_in_window):
    with tempfile.TemporaryDirectory() as directory, provider(directory) as service:
        args = ["--tools", str(tools_config(directory))]
        prompt = "生成项目进度表单"
        db = Database(directory)
        env = db.env
        token = "convo-fake-sensitive-test-token"
        if not configure_in_window:
            cfg = json.loads(service.config.read_text("utf-8"))
            cfg["apiKeyEnv"] = "CONVO_TEST_TOKEN"
            env["CONVO_TEST_TOKEN"] = token
            service.config.write_text(json.dumps(cfg), "utf-8")
            args += ["--model", str(service.config), "--prompt", prompt]
        with launch(exe, *args, env=env) as app:
            width, height = app.size
            assert width >= 1120 and height >= 650, "Run the dialog suite on a desktop at least 1200 x 720 logical pixels."
            if configure_in_window:
                app.click(76, height-39)
                time.sleep(.2)
                app.shot("model-settings")
                configure_api(app, service.endpoint, token)
                app.expect(source="model", state="ready")
                assert service.requests.empty(), "changing the endpoint alone sent a request"
                app.click(331, height-40)
                app.text(prompt)
                assert service.requests.empty()
                app.press(wc.VK_RETURN)
            request = service.requests.get(timeout=4)
            assert service.auth_headers.get(timeout=1) == "Bearer " + token
            assert token not in json.dumps(request)
            assert request["model"] == ("deepseek-flash" if configure_in_window else "convo-local-mock")
            assert request["messages"][-1]["content"] == prompt
            assert request["stream"] and "project_status" in request["messages"][0]["content"]
            app.expect(source="model", state="streaming", visibleNodes=1)
            app.shot("model-live")
            app.expect(source="model", state="done", visibleNodes=4, errors=0)
            current = wait_for(lambda: next((panel for panel, _ in db.panels()
                                             if "/project" in db.fields(panel)), None))
            app.click(184, 177)
            app.text("测试团队")
            app.click(170, 312)
            app.text("仅本地保留的中文草稿")
            app.shot("model-drafts")
            app.click(229, 234)
            app.expect(confirming=True)
            assert service.requests.empty()
            app.press(wc.VK_RETURN)
            request = service.requests.get(timeout=4)
            assert "仅本地保留的中文草稿" not in json.dumps(request, ensure_ascii=False)
            assert request["messages"][1]["content"] == prompt
            assert request["messages"][2]["role"] == "assistant"
            assert json.loads(request["messages"][-1]["content"]) == {
                "event": "action", "request": {"requestId": 1, "nodeId": "send", "actionId": "submit",
                                              "payload": {"project": "测试团队"}}}
            app.expect(source="model", state="done", visibleNodes=6, errors=0)
            time.sleep(.12)
            app.shot("model-action")
            before = len(app.diagnostics)
            app.click(245, 487)
            app.expect(after=before, confirming=True)
            app.shot("model-tool-confirm")
            app.press(wc.VK_RETURN)
            app.expect(after=before, busy=True)
            app.expect(after=before, visibleNodes=9, state="done", busy=False, errors=0)
            assert service.requests.empty(), "tool result unexpectedly forwarded to the model"
            time.sleep(.23)
            shot = app.shot("model-tool-result")
            # A real green progress segment must appear in the third, tool-supplied response.
            rgb = shot.convert("RGB")
            def is_green(x, y):
                r, g, b = rgb.getpixel((round(x*app.scale), round(y*app.scale)))
                return g > 120 and g-r > 80 and g > b
            assert any(is_green(152, y) for y in range(520, min(height-79, 690)))
            # An ordinary prompt continues the page and may update nodes by ID.
            before = len(app.diagnostics)
            app.click(360, height-39)
            app.text("继续补充这个表单")
            app.press(wc.VK_RETURN)
            request = service.requests.get(timeout=4)
            assert [m["role"] for m in request["messages"]] == [
                "system", "user", "assistant", "user", "assistant", "user"]
            assert request["messages"][1]["content"] == prompt
            assert request["messages"][-1]["content"] == "继续补充这个表单"
            assert "仅本地保留的中文草稿" not in json.dumps(request, ensure_ascii=False)
            app.expect(after=before, state="done", visibleNodes=9, lines=13, errors=0)
            assert db.panels()[0][0] == current
            assert db.fields(current)["/project"] == "测试团队"
            assert db.fields(current)["/note"] == "仅本地保留的中文草稿"
            count = len(db.panels())
            # A new page explicitly clears conversation context and shows no old fields.
            before = len(app.diagnostics)
            app.press(wc.VK_CONTROL, wc.VK_SHIFT, ord("N"))
            app.expect(after=before, state="ready", visibleNodes=0, lines=0)
            assert len(db.panels()) == count
            service.delay = .065
            before = len(app.diagnostics)
            app.click(360, height-39)
            app.text("重新开始")
            app.press(wc.VK_RETURN)
            request = service.requests.get(timeout=4)
            assert len(request["messages"]) == 2
            assert request["messages"][-1]["content"] == "重新开始"
            assert "测试团队" not in json.dumps(request, ensure_ascii=False)
            app.expect(after=before, source="model", state="streaming", visibleNodes=1)
            app.press(wc.VK_ESCAPE)
            stopped = app.expect(after=before, state="stopped", partial=False)
            wait_for(lambda: len(db.panels()) == count+1)
            assert db.panels()[0][0] != current
            assert db.fields(current)["/note"] == "仅本地保留的中文草稿"
            time.sleep(.65)
            assert app.diagnostics[-1] == stopped
            assert token not in json.dumps(app.diagnostics)
            print("PASS", "settings" if configure_in_window else "CLI",
                  "SSE -> submit -> MCP -> same-page follow-up and drafts -> new page -> cancel")


def market_tabs(exe):
    from unittest.mock import patch
    from windows_cli import market_edits

    def market(body):
        return market_edits(body["messages"][0]["content"] + "\n" + body["messages"][-1]["content"])

    with tempfile.TemporaryDirectory(prefix="Convo tabs ") as folder, \
            patch("mock_model.interface", market), provider(folder) as service:
        service.delay = .004
        db = Database(folder)
        with launch(exe, "--model", service.config, "--prompt", "做个大盘监控的页面", env=db.env) as app:
            app.expect(state="done", errors=0, visibleNodes=6)
            service.requests.get(timeout=3)
            _, height = app.size

            def shortcut(count, *keys):
                begin = len(app.diagnostics)
                app.press(wc.VK_CONTROL, *keys)
                app.expect(after=begin, state="done" if count else "ready", visibleNodes=count, errors=0)

            def request(prompt, count):
                begin = len(app.diagnostics)
                app.click(355, height-39)
                app.text(prompt)
                app.press(wc.VK_RETURN)
                body = service.requests.get(timeout=3)
                assert body["messages"][-1]["content"] == prompt
                app.expect(after=begin, state="done", errors=0, visibleNodes=count)
                return json.dumps(body, ensure_ascii=False)

            request("数据会定时刷新么？", 6)
            shortcut(0, wc.VK_SHIFT, ord("N"))
            assert "sectorSource" not in request("建立学习计划", 2)
            shortcut(6, wc.VK_TAB)
            shortcut(2, wc.VK_SHIFT, wc.VK_TAB)
            shortcut(6, ord("1"))
            assert "学习计划" not in request("这些多的文字去掉", 5)
            shortcut(2, ord("W"))
            shortcut(5, wc.VK_SHIFT, ord("T"))
            request("重构预警区并删掉板块", 4)
            shortcut(2, ord("9"))
            shortcut(4, wc.VK_PRIOR)
            shortcut(2, wc.VK_NEXT)
            assert len(db.panels()) == 2 and service.requests.empty()
    print("PASS API market edits, per-tab context and keyboard switching, close and reopen")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", default=EXE, type=Path)
    opts = parser.parse_args()
    default_dialog(opts.exe.resolve())
    external_plugin(opts.exe.resolve())
    for settings in (False, True):
        dialog(opts.exe.resolve(), settings)
    retry(opts.exe.resolve())
    market_tabs(opts.exe.resolve())
