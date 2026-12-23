"""Minimal Python 3.10+ agent controlling Convo through MCP stdio.

Run python examples/agent.py with an interactive desktop. Use --check for a
short non-interactive validation. Only Python's standard library is required.
"""
import argparse
import json
import subprocess
import time
from contextlib import contextmanager

from common import executable


def node(key, kind, parent=None, **props):
    return json.dumps({"id": key, "parentId": parent, "type": kind, "props": props},
                      ensure_ascii=False, separators=(",", ":")) + "\n"


class Agent:
    def __init__(self, proc):
        self.proc = proc
        self.sequence = 0
        self.cursor = 0
        self.rpc("initialize", protocolVersion="2025-11-25", capabilities={},
                 clientInfo={"name": "convo-example", "version": "1.0"})
        self.write({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def write(self, frame):
        self.proc.stdin.write((json.dumps(frame, ensure_ascii=False) + "\n").encode())
        self.proc.stdin.flush()

    def rpc(self, method, **params):
        self.sequence += 1
        self.write({"jsonrpc": "2.0", "id": self.sequence, "method": method, "params": params})
        raw = self.proc.stdout.readline()
        if not raw:
            raise EOFError
        reply = json.loads(raw)
        if reply["id"] != self.sequence or "error" in reply:
            raise RuntimeError(reply)
        return reply["result"]

    def tool(self, name, **args):
        reply = self.rpc("tools/call", name=name, arguments=args)
        if reply["isError"]:
            raise RuntimeError(reply["content"][0]["text"])
        return reply["structuredContent"]

    def stream(self, text, request_id=None, *, prompt=None, ok=True, message="", delay=.015):
        """Ordered delivery, with one active prompt or action at a time."""
        current = self.tool("ui_snapshot")
        if request_id is not None and request_id != current["requestId"]:
            return None
        if prompt and prompt["seq"] != current["promptSeq"]:
            return None
        options = {"mode": "append" if request_id or prompt else "replace",
                   "ordered": True, "ifEpoch": current["epoch"]}
        if request_id:
            options["requestId"] = request_id
        if prompt:
            options.update(promptSeq=prompt["seq"], ifEpoch=prompt["epoch"])
        try:
            started = self.tool("ui_begin", title="个人学习计划", **options)
        except RuntimeError:
            # Do not retry a delayed response that lost the race to a later turn.
            live = self.tool("ui_snapshot")
            if any(live[k] != current[k] for k in ("epoch", "promptSeq", "requestId", "awaitingConfirmation")):
                return None
            raise
        sid, seq = started["streamId"], 0
        try:
            for seq, offset in enumerate(range(0, len(text), 48), 1):
                state = self.tool("ui_push", streamId=sid, seq=seq, chunk=text[offset:offset+48])
                if state["nextSeq"] != seq + 1:
                    raise RuntimeError("Unexpected fragment acknowledgement")
                if delay:
                    time.sleep(delay)
            return self.tool("ui_end", streamId=sid, lastSeq=seq, ok=ok, message=message)
        except RuntimeError:
            if self.tool("ui_snapshot")["streamId"] != sid:
                return None  # The human interrupted or replaced our stream.
            self.tool("ui_cancel", streamId=sid)
            raise

    def form(self, prompt=None):
        lines = [
            node("title", "text", text="本周自学计划", variant="h1", subtitle="MCP 本机示例 · 按进度调整清单"),
            node("details", "card", title="安排学习", subtitle=prompt["text"][:120] if prompt else "填写主题和节奏，生成可勾选的清单。"),
            node("name", "field", "details", label="学习主题", bind="/name", inputType="input",
                 placeholder="例如 旅行摄影", tooltip="确认后只发送主题和节奏。"),
            node("pace", "field", "details", label="每天投入", bind="/pace", inputType="select",
                 options=["15 分钟", "45 分钟"]),
            node("notes", "field", "details", label="私人笔记（不发送）", bind="/notes", inputType="textarea"),
            node("start", "button", "details", label="生成学习清单", actionId="review",
                 context={"name": "@path:/name", "pace": "@path:/pace"}, confirm="把主题和节奏交给 Agent？"),
        ]
        return self.stream("".join(lines), prompt=prompt)
    def handle(self, request):
        rid = request["requestId"]
        payload = request["payload"]
        if request["actionId"] == "review":
            name = (payload.get("name") or "").strip()
            if not name:
                return self.stream(node("result", "alert", message="请先填写学习主题。", tone="danger"),
                                   rid, ok=False, message="学习主题为空")
            text = f'{name} · 每天 {payload["pace"]}'
            minutes = (5, 8, 2) if payload["pace"] == "15 分钟" else (10, 25, 10)
            checklist = [f"{step} · {n} 分钟" for step, n in zip(
                ["复习上次的笔记", "练习一个新知识点", "记录问题和下一步"], minutes)]
            lines = [
                node("result", "alert", message=text, tone="success"),
                node("items", "list", bind="/items", items=checklist),
                node("submit", "button", label="汇总进度", actionId="report",
                     confirm="将清单状态交给 Agent？", context={"items": "@path:/items"}),
            ]
            return self.stream("".join(lines), rid, message="已返回可勾选的清单")
        if request["actionId"] == "report":
            items = payload["items"]
            done = sum(bool(item["done"]) for item in items)
            progress = node("summary", "progress", label=f"已完成 {done} / {len(items)}",
                            value=round(100*done/max(len(items), 1)), tone="success")
            save = node("save", "button", label="保存本次学习记录", actionId="save_local_form",
                        required=["主题"], clearAfterSave=["笔记", "进度"],
                        context={"主题":"@path:/name", "投入":"@path:/pace",
                                 "笔记":"@path:/notes", "进度":"@path:/items"})
            return self.stream(progress + save, rid, message="已更新进度，可在本机保存")
        return self.stream(node("unknown", "alert", message="示例暂不处理这个动作", tone="warn"),
                           rid, ok=False, message="未识别的动作")

    def run(self):
        self.form()
        while self.proc.poll() is None:
            batch = self.tool("ui_events", after=self.cursor)
            if batch["reset"]:
                batch = self.tool("ui_events", after=0)
            self.cursor = batch["cursor"]
            if batch["missed"]:
                # Never replay a stale request. With a gap, the latest prompt
                # or action still present in the ring is the only candidate.
                state = self.tool("ui_snapshot")
                batch["events"] = [e for e in batch["events"] if
                                   (e["event"] == "prompt" and e["seq"] == state["promptSeq"])
                                   or (e["event"] == "action" and
                                       e["request"]["requestId"] == state["requestId"])]
            for event in batch["events"]:
                if event["event"] == "prompt":
                    self.form(event)
                if event["event"] == "action":
                    req = event["request"]
                    if self.tool("ui_snapshot")["requestId"] == req["requestId"]:
                        try:
                            self.handle(req)
                        except RuntimeError:
                            if self.tool("ui_snapshot")["requestId"] == req["requestId"]:
                                raise
            time.sleep(.16)


@contextmanager
def launch(path, *flags):
    proc = subprocess.Popen([path, "--mcp", *flags], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    try:
        yield Agent(proc)
    finally:
        try:
            proc.stdin.close()
        except BrokenPipeError:
            pass
        try:
            proc.wait(4)
        except subprocess.TimeoutExpired:
            proc.terminate()
            proc.wait()
        proc.stdout.close()


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("--exe")
    cli.add_argument("--compact", action="store_true")
    cli.add_argument("--check", action="store_true")
    args = cli.parse_args()
    flags = ["--headless"] if args.check else (["--compact"] if args.compact else [])
    try:
        with launch(executable(args.exe), *flags) as client:
            if args.check:
                assert client.tool("ui_catalog")["count"] >= 20
                result = client.form()
                assert result["nodeCount"] == 6 and result["errors"] == 0
                print("PASS sample agent -> MCP -> six valid nodes")
            else:
                client.run()
    except (EOFError, BrokenPipeError, KeyboardInterrupt):
        pass
