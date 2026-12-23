"""Standard library stdio MCP server used by the local Convo demo.

Only stdout contains JSON-RPC frames. This example has no network or storage.
"""
import json
import sys
import time


def send(message):
    sys.stdout.buffer.write((json.dumps(message, ensure_ascii=False) + "\n").encode())
    sys.stdout.buffer.flush()


def reply(request_id, result):
    send({"jsonrpc": "2.0", "id": request_id, "result": result})


def main():
    for raw in sys.stdin.buffer:
        msg = json.loads(raw)
        method = msg.get("method")
        if "id" not in msg:
            continue
        key = msg["id"]
        if method == "initialize":
            reply(key, {"protocolVersion": "2025-11-25", "capabilities": {"tools": {}},
                        "serverInfo": {"name": "convo-demo-tools", "version": "1.0"}})
        elif method == "tools/list":
            reply(key, {"tools": [{"name": "project_status", "description": "Get a simulated project status",
                                   "inputSchema": {"type": "object", "properties": {"project": {"type": "string"}},
                                                   "required": ["project"], "additionalProperties": False}}]})
        elif method == "tools/call":
            params = msg["params"]
            args = params["arguments"]
            project = args.get("project")
            if (params["name"] != "project_status" or not isinstance(project, str)
                    or not project.strip() or set(args) != {"project"}):
                reply(key, {"isError": True, "content": [{"type": "text", "text": "Invalid project"}]})
                continue
            time.sleep(0.35)
            lines = [
                {"id": "tool-card", "parentId": None, "type": "card",
                 "props": {"title": project[:64], "tag": "MCP · 模拟数据"}},
                {"id": "tool-progress", "parentId": "tool-card", "type": "progress",
                 "props": {"label": "交付进度", "value": 75, "tone": "success"}},
                {"id": "tool-update", "parentId": "tool-card", "type": "text",
                 "props": {"text": "已完成 9 / 12 项。请在本周五前完成验收。"}},
            ]
            ndjson = "\n".join(json.dumps(n, ensure_ascii=False, separators=(",", ":")) for n in lines)
            reply(key, {"isError": False, "content": [{"type": "text", "text": "75%"}],
                        "structuredContent": {"ndjson": ndjson}})
        elif method == "ping":
            reply(key, {})
        else:
            send({"jsonrpc": "2.0", "id": key, "error": {"code": -32601, "message": "Method not found"}})


if __name__ == "__main__":
    main()
