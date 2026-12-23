"""Use the packaged example agent for two actual turns and a new prompt."""
import argparse
import json
import sys
import tempfile
import time
from pathlib import Path

from windows_history import Database
from windows_surface import EXAMPLES, EXE, launch, wait_for, wc
sys.path.insert(0, str(EXAMPLES))
from agent import Agent


def run(exe):
    with tempfile.TemporaryDirectory(prefix="Convo Agent ") as folder, launch(
            exe, "--mcp", env=Database(folder).env) as app:
        db = Database(folder)
        class LocalAgent(Agent):
            def rpc(self, method, **params):
                return app.rpc(method, **params)

        agent = LocalAgent(app.process)
        form = agent.form()
        assert form["nodeCount"] == 6 and form["errors"] == 0
        app.expect(visibleNodes=6, state="done")
        app.click(125, 321)
        app.text("旅行摄影")
        app.click(136, 499)
        app.text("不发送的草稿")
        app.click(191, 578)
        assert not app.tool("ui_events")["events"]
        app.press(wc.VK_RETURN)
        events = app.tool("ui_events")
        request = events["events"][-1]["request"]
        assert request["payload"] == {"name": "旅行摄影", "pace": "15 分钟"}
        reply = agent.handle(request)
        assert reply["nodeCount"] == 9 and reply["errors"] == 0
        app.expect(visibleNodes=9, state="done")
        time.sleep(.21)
        app.shot("sample-agent-checklist")
        height = app.size[1]
        app.click(38, height-246)
        app.click(38, height-208)
        assert not app.tool("ui_events", after=events["cursor"])["events"]
        app.click(215, height-119)
        app.press(wc.VK_RETURN)
        events = app.tool("ui_events", after=events["cursor"])
        request = events["events"][-1]["request"]
        assert request["actionId"] == "report"
        assert [i["done"] for i in request["payload"]["items"]] == [True, True, False]
        reply = agent.handle(request)
        assert reply["nodeCount"] == 11 and reply["errors"] == 0
        snapshot = app.tool("ui_snapshot", includeNodes=True)
        assert snapshot["nodes"][-2]["props"]["value"] == 67
        assert snapshot["nodes"][-1]["props"]["actionId"] == "save_local_form"
        assert "不发送的草稿" not in json.dumps(snapshot, ensure_ascii=False)
        time.sleep(.23)
        app.shot("sample-agent-report")
        app.click(302, height-39)
        app.text("周末再复习一次")
        app.press(wc.VK_RETURN)
        next_prompt = app.tool("ui_events", after=events["cursor"])["events"][0]
        assert next_prompt["event"] == "prompt" and next_prompt["text"] == "周末再复习一次"
        followup = agent.form(next_prompt)
        assert followup["nodeCount"] == 11 and followup["revision"] == form["revision"]
        assert agent.form(next_prompt) is None, "an already answered prompt cannot be replayed"
        panel = wait_for(db.panels)[0][0]
        assert len(db.panels()) == 1 and db.fields(panel)["/notes"] == "不发送的草稿"
        assert [item["done"] for item in db.fields(panel)["/items"]] == [True,True,False]
        print("PASS study plan, approved checklist, progress, same-page follow-up, stale prompt and private notes")


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("--exe", default=EXE, type=Path)
    run(cli.parse_args().exe.resolve())
