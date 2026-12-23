"""Independent SDK fixture. Never opens a network socket or performs a real action."""
import json
import os
import sys
import time
from pathlib import Path

folder = Path(sys.argv[1])
(folder / "pid").write_text(str(os.getpid()), "ascii")
if sys.argv[2] == "hang":
    time.sleep(45)
    raise SystemExit("Convo did not clean up the timed-out server")

from mcp.server.fastmcp import FastMCP

server = FastMCP("convo-sdk-test")


@server.tool()
def project_status(project: str) -> dict[str, str]:
    """Return a safe view for the submitted project."""
    (folder / "call.json").write_text(json.dumps({
        "project": project, "approved": os.getenv("CONVO_APPROVED"),
        "omitted": os.getenv("CONVO_OMITTED"), "cwd": os.getcwd(),
    }), "utf-8")
    if sys.argv[2] == "slow":
        time.sleep(45)
    elif sys.argv[2] == "fail":
        raise ValueError("Expected example failure")
    text = json.dumps({"id": "sdk-reply", "parentId": None, "type": "alert",
                       "props": {"message": "已交付 " + project, "tone": "success"}}, ensure_ascii=False)
    if sys.argv[2] == "malformed":
        text = '{"id":\n' + text
    return {"ndjson": text + "\n"}


server.run(transport="stdio")
