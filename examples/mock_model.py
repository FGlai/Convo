"""Run an offline loopback Chat Completions server and the native model client.

The provider splits NDJSON across SSE deltas. No API key or model download.
"""
from __future__ import annotations

import argparse
import contextlib
import http.server
import json
import queue
import subprocess
import tempfile
import threading
import time

from common import executable, write_config, tools_config


def node(key, kind, **props):
    return json.dumps({"id": key, "parentId": None, "type": kind, "props": props},
                      ensure_ascii=False, separators=(",", ":")) + "\n"


def interface(request):
    last = request["messages"][-1]["content"]
    try:
        data = json.loads(last)
    except (ValueError, TypeError):
        data = {}
    if isinstance(data, dict) and data.get("event") == "action":
        draft = data["request"]["payload"].get("project", "")
        yield node("ack", "alert", message=f"模拟模型已收到项目「{draft}」。", tone="success")
        yield node("check", "button", label="调用 MCP 查询项目进度", actionId="mcp:project_status",
                   context={"project": "@path:/project"})
    else:
        yield node("project", "field", label="项目名称", bind="/project", placeholder="输入项目名称")
        yield node("send", "button", label="交给模拟模型", actionId="submit",
                   context={"project": "@path:/project"}, confirm="确认将项目名称交给模型？")
        yield node("private", "field", label="仅在本地保留的备注", bind="/note",
                   placeholder="测试未提交的草稿不会发送给模型")
        yield node("hint", "text", variant="agent", text="本机 SSE 模拟服务已连接。提交后可以继续用 MCP 查询项目进度。")


class Provider(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        if self.path != "/v1/chat/completions":
            self.send_error(404)
            return
        length = int(self.headers.get("Content-Length", "0"))
        if not 0 < length <= 1024*1024:
            self.send_error(400)
            return
        body = json.loads(self.rfile.read(length))
        self.server.auth_headers.put(self.headers.get("Authorization"))
        self.server.requests.put(body)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream; charset=utf-8")
        self.send_header("Connection", "close")
        self.end_headers()
        try:
            for line in interface(body):
                for pos in range(0, len(line), 18):
                    event = {"choices": [{"index": 0, "delta": {"content": line[pos:pos+18]}}]}
                    self.wfile.write(("data: " + json.dumps(event, ensure_ascii=False) + "\n\n").encode())
                    self.wfile.flush()
                    time.sleep(self.server.delay)
            self.wfile.write(b"data: [DONE]\n\n")
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            pass  # The operator interrupted the request.


@contextlib.contextmanager
def provider(directory, handler=Provider):
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        server.requests = queue.Queue()
        server.auth_headers = queue.Queue()
        server.delay = 0.035
        server.endpoint = f"http://127.0.0.1:{server.server_port}/v1/chat/completions"
        server.config = write_config(directory, "model", {
            "endpoint": server.endpoint,
            "model": "convo-local-mock",
            "timeoutSeconds": 20,
        })
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield server
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("--exe")
    cli.add_argument("--compact", action="store_true")
    args = cli.parse_args()
    with tempfile.TemporaryDirectory() as directory, provider(directory) as service:
        cmd = [executable(args.exe), "--model", service.config, "--prompt", "生成项目进度查询表单",
               "--tools", tools_config(directory)]
        if args.compact:
            cmd.append("--compact")
        raise SystemExit(subprocess.run(cmd).returncode)
