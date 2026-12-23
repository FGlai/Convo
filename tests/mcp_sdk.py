"""Protocol interoperability with the official Python client. No remote services."""
import argparse
import asyncio
import json
import subprocess
import sys
import tempfile
from contextlib import asynccontextmanager
from pathlib import Path

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from build_identity import check_binary

EXE = ROOT / "target/release/convo.exe"


def validate_page(path):
    """CLI and the agent must diagnose the same broken reference."""
    with tempfile.TemporaryDirectory(prefix="Convo 字段校验 ") as directory:
        page = Path(directory)/"meter.ndjson"
        button = {"id":"save", "type":"button", "props":{"label":"保存","actionId":"save_local_form",
                  "context":{"读数":"@path:/reading"}}}
        page.write_text(json.dumps(button, ensure_ascii=False), encoding="utf-8")
        result = subprocess.run([check_binary(path), "--file", page, "--validate"],
                                capture_output=True, timeout=8)
        assert result.returncode == 1, result.stderr
        snapshot = json.loads(result.stdout)
        assert snapshot["state"] == "failed" and snapshot["errors"] == 0
        assert [(i["nodeId"], i["code"]) for i in snapshot["issues"]] == [("save", "missing_field")]
        with page.open("a", encoding="utf-8") as out:
            out.write('\n{"id":"reading","type":"field","props":{"label":"读数","bind":"/reading"}}')
        valid = json.loads(subprocess.check_output([path, "--file", page, "--validate"], timeout=8))
        assert valid["state"] == "done" and valid["issues"] == []


@asynccontextmanager
async def connect(path, *flags):
    path = check_binary(path)
    generated = json.loads(subprocess.check_output([path, "--mcp-config"], timeout=6))
    client = generated["mcpServers"]["convo"]
    assert Path(client["command"]).resolve(strict=True) == path
    assert client["args"] == ["--mcp"]
    # The official SDK forwards a restricted environment by default.
    with tempfile.TemporaryDirectory(prefix="Convo MCP history ") as data:
        params = StdioServerParameters(command=client["command"], args=[*client["args"], *flags],
                                       env={"CONVO_DATA_DIR":data})
        async with stdio_client(params) as (reader, writer):
            async with ClientSession(reader, writer) as session:
                handshake = await session.initialize()
                print("Connected", handshake.serverInfo.name, handshake.protocolVersion)
                assert handshake.capabilities.tools is not None
                yield session
        if "--headless" not in flags:
            assert (Path(data) / "convo.sqlite3").is_file()


async def tool(client, name, **args):
    result = await client.call_tool(name, args)
    assert not result.isError, result.content
    assert result.structuredContent == json.loads(result.content[0].text)
    return result.structuredContent


async def smoke(path, desktop):
    async with connect(path, *([] if desktop else ["--headless"])) as client:
        tools = await client.list_tools()
        assert {t.name for t in tools.tools} == {
            "ui_begin", "ui_push", "ui_end", "ui_cancel", "ui_events",
            "ui_catalog", "ui_snapshot", "ui_present",
        }
        catalog = await tool(client, "ui_catalog")
        assert len(catalog["templates"]) >= 26
        assert catalog["protocol"]["version"] == 2
        assert {"ledger", "reading", "exercise", "focus"} <= {t["id"] for t in catalog["plugins"]}
        instance = json.dumps({"id": "review", "type": "card", "props": {"templateId": "ledger"}})
        plugin = await tool(client, "ui_present", ndjson=instance)
        assert plugin["errors"] == 0 and plugin["nodeCount"] > 10
        nodes = (await tool(client, "ui_snapshot", includeNodes=True))["nodes"]
        assert any(n["props"].get("sourceId") == "review.save" and
                   n["props"].get("scope") == "thisMonth" for n in nodes)
        again = await tool(client, "ui_present", mode="append", ndjson=instance)
        assert again["nodeCount"] == plugin["nodeCount"] and again["errors"] == 0
        start = await tool(client, "ui_begin", title="月末开支回顾", ifEpoch=again["epoch"], ordered=True)
        sid = start["streamId"]
        assert start["nextSeq"] == 1
        # Build a real local monthly review. Views arrive before the save
        # button, and UTF-8 characters cross JSON fragment boundaries.
        source = "\n".join(json.dumps({"id":key, "parentId": parent, "type":kind, "props":props},
                                     ensure_ascii=False, separators=(",", ":")) for key, parent, kind, props in [
            ("review", None, "card", {"title":"月末开支回顾"}),
            ("overview", "review", "row", {"cols":2}),
            ("count", "overview", "metric", {"sourceId":"save", "label":"累计笔数", "aggregate":"count", "scope":"all"}),
            ("total", "overview", "metric", {"sourceId":"save", "label":"本月金额", "aggregate":"sum",
                                             "column":"金额", "scope":"thisMonth", "dateColumn":"日期"}),
            ("date", "review", "field", {"label":"日期", "inputType":"date", "autoFill":"today", "bind":"/day"}),
            ("cost", "review", "field", {"label":"金额", "inputType":"number", "min":0.01, "bind":"/cost"}),
            ("note", "review", "field", {"label":"备注", "bind":"/note"}),
            ("save", "review", "button", {"label":"记一笔", "actionId":"save_local_form", "required":["金额"],
                                         "context":{"日期":"@path:/day","金额":"@path:/cost","备注":"@path:/note"}}),
            ("trend", "review", "chart", {"sourceId":"save", "scope":"all", "bucket":"month",
                                          "aggregate":"sum","x":"日期","y":"金额","limit":12}),
            ("rows", "review", "table", {"sourceId":"save","columns":["日期","金额","备注"],"limit":8}),
        ])
        observed = []
        for seq, i in enumerate(range(0, len(source), 41), 1):
            args = dict(streamId=sid, seq=seq, chunk=source[i:i+41])
            state = await tool(client, "ui_push", **args)
            if seq == 2:
                assert await tool(client, "ui_push", **args) == state
                for name, invalid in [
                    ("ui_push", {**args, "seq": 4}),
                    ("ui_push", {**args, "chunk": "different"}),
                    ("ui_end", {"streamId": sid, "lastSeq": 3}),
                ]:
                    assert (await client.call_tool(name, invalid)).isError
                assert await tool(client, "ui_snapshot") == state
            assert state["nextSeq"] == seq + 1
            observed.append((state["partial"], state["nodeCount"]))
        assert (True, 0) in observed and any(partial and 0 < count < 10 for partial, count in observed)
        end = await tool(client, "ui_end", streamId=sid, lastSeq=len(observed))
        assert end["nodeCount"] == 10 and end["errors"] == 0 and end["characters"] == len(source), end
        assert (await tool(client, "ui_snapshot", includeNodes=True))["issues"] == []
        # A missing binding can be repaired in place. Do not change page
        # revision or expose history to the agent during diagnostics.
        broken = json.dumps({"id":"count", "parentId":"overview", "type":"metric",
                             "props":{"label":"累计笔数","sourceId":"missing","aggregate":"count"}})
        await tool(client, "ui_present", mode="append", ndjson=broken)
        snapshot = await tool(client, "ui_snapshot", includeNodes=True)
        assert snapshot["nodeCount"] == 10 and snapshot["revision"] == end["revision"]
        assert [(i["nodeId"], i["code"]) for i in snapshot["issues"]] == [("count","missing_source")]
        repair = await tool(client, "ui_begin", mode="append", ifEpoch=snapshot["epoch"])
        await tool(client, "ui_push", streamId=repair["streamId"], chunk=source.splitlines()[2])
        assert "issues" not in await tool(client, "ui_snapshot", includeNodes=True)
        await tool(client, "ui_end", streamId=repair["streamId"])
        snapshot = await tool(client, "ui_snapshot", includeNodes=True)
        assert snapshot["issues"] == [] and snapshot["revision"] == end["revision"]
        assert (await tool(client, "ui_events", after=0))["events"] == []
        update = await tool(client, "ui_present", mode="append", ndjson=(
            '{"id":"oops","type":"script","props":{}}\n'
            '{"id":"valid","type":"text","props":{"text":"正常"}}'
        ))
        assert update["errors"] == 1 and update["nodeCount"] == 12
        snapshot = await tool(client, "ui_snapshot", includeNodes=True)
        assert snapshot["nodes"][-1]["props"]["text"] == "正常"
        lease = await tool(client, "ui_begin", mode="append")
        await tool(client, "ui_push", streamId=lease["streamId"], chunk='{"id":')
        stopped = await tool(client, "ui_cancel", streamId=lease["streamId"])
        assert not stopped["partial"] and stopped["state"] == "stopped"
        stale = await client.call_tool("ui_push", {"streamId": lease["streamId"], "chunk": "7}"})
        assert stale.isError
        assert (await tool(client, "ui_events"))["events"][-1]["event"] == "cancel"
        assert (await tool(client, "ui_events", after=100))["reset"]
        assert (await client.call_tool("ui_present", {"ifEpoch": lease["epoch"], "ndjson": instance})).isError
        assert (await tool(client, "ui_snapshot"))["nodeCount"] == 12
        print("PASS", "desktop" if desktop else "headless", len(tools.tools), "tools")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--desktop", action="store_true")
    parser.add_argument("--exe", type=Path, default=EXE)
    options = parser.parse_args()
    if not options.desktop:
        validate_page(options.exe.resolve())
    asyncio.run(asyncio.wait_for(smoke(options.exe.resolve(), options.desktop), 35))
