"""Release measurements, on real windows. Timings include local machine load.
All time series and the device name stay in the local results directory.
"""
import argparse
import contextlib
import json
import math
import os
import sqlite3
import statistics
import tempfile
import time
from pathlib import Path

from shelf import Shelf
from windows_canvas import receiver
from windows_surface import EXE, ROOT, api, gui, launch, wc, wire


def distribution(samples):
    ordered = sorted(samples)
    return {"n": len(samples), "median": round(statistics.median(ordered), 2),
            "p95": round(ordered[math.ceil(.95*len(ordered))-1], 2),
            "min": round(min(samples), 2), "max": round(max(samples), 2)}


def pixel_latency(app, retain):
    """Time ui_push through an observable change on the composed desktop.

    Alternate one progress bar's color, sampling a pixel owned by our HWND.
    Report the full interval including the cost of Windows display DC reads.
    """
    count = 1000 if retain else 1
    sid = app.tool("ui_begin", mode="append" if retain else "replace")["streamId"]
    def record(green):
        return wire({"id": "row0", "type": "progress",
                     "props": {"label": "状态", "value": 90, "tone": "success" if green else "danger"}})
    lines = {True: record(True), False: record(False)}
    point = app.point(172, 163)
    dc = gui.GetDC(0)
    delays = []
    try:
        for i in range(25):
            green = i % 2 == 0
            assert gui.WindowFromPoint(point) == app.hwnd
            before = time.perf_counter()
            status = app.tool("ui_push", streamId=sid, chunk=lines[green])
            assert status["nodeCount"] == count and status["errors"] == 0
            while True:
                color = gui.GetPixel(dc, *point)
                red, g = color & 255, (color >> 8) & 255
                if (g-red if green else red-g) > 90:
                    break
                assert time.perf_counter()-before < 3, (color, status)
                time.sleep(.001)
            elapsed = (time.perf_counter()-before)*1000
            if i:
                delays.append(elapsed)
            time.sleep(.004)
    finally:
        gui.ReleaseDC(0, dc)
    status = app.tool("ui_end", streamId=sid)
    assert status["nodeCount"] == count and status["errors"] == 0
    return distribution(delays)


def history_latency(exe):
    """Mouse release through the restored native region with 1,000 local panels."""
    with tempfile.TemporaryDirectory(prefix="Convo history benchmark ") as directory:
        env = dict(os.environ, CONVO_DATA_DIR=directory)
        with receiver(), launch(exe, "--scene", "tasks", "--speed", "instant",
                                workspace=False, env=env) as app:
            app.expect(state="done", visibleNodes=9)
        db_file = Path(directory) / "convo.sqlite3"
        with contextlib.closing(sqlite3.connect(db_file)) as db, db:
            source, title, preview, timestamp, ndjson = db.execute(
                "SELECT id,title,preview,updated_at,ndjson FROM panels").fetchone()
            short = wire({"id":"short", "type":"text", "props":{"text":"测试面板"}})
            db.executemany(
                "INSERT INTO panels (id,title,preview,ndjson,created_at,updated_at,source) "
                "VALUES(?,?,?,?,?,?,'demo')",
                ((str(i),title,preview,short if i == 999 else ndjson,timestamp+i,timestamp+i)
                 for i in range(1,1000)))
            db.execute("INSERT INTO panel_data(panel_id,key,value_json,updated_at) "
                       "SELECT p.id, d.key, d.value_json,p.updated_at FROM panels p "
                       "JOIN panel_data d ON d.panel_id=? WHERE p.id != ?",(source,source))
        with receiver(), launch(exe, "--speed", "instant", workspace=False, env=env) as app:
            width,height = app.size
            shelf = Shelf(app, 1000)
            assert shelf.limit >= 2
            target = app.point(100, height-338)
            restore = []
            for index in range(22):
                long_form = index % 2 == 0
                ordinal = 1 if long_form else 0
                x, y = shelf.card(ordinal)
                app.click(x,y,move_only=True)
                pos = app.point(x,y)
                assert gui.WindowFromPoint(pos) == app.hwnd
                api.mouse_event(wc.MOUSEEVENTF_LEFTDOWN,0,0)
                time.sleep(.025)
                assert gui.WindowFromPoint(pos) == app.hwnd
                before = time.perf_counter()
                api.mouse_event(wc.MOUSEEVENTF_LEFTUP,0,0)
                while (gui.WindowFromPoint(target) == app.hwnd) != long_form:
                    assert time.perf_counter()-before < 3, app.diagnostics[-2:]
                    time.sleep(.001)
                elapsed = (time.perf_counter()-before)*1000
                app.expect(epoch=index+1,state="done",visibleNodes=9 if long_form else 1, errors=0)
                if index >= 2:
                    restore.append(elapsed)
            return {"panels":1000,"releaseToRestoredRegionMs":distribution(restore)}


def main(exe, runs):
    results = {}
    visible, first, total, ui = [], [], [], []
    for i in range(runs):
        with launch(exe, "--scene", "revenue") as app:
            first_render = app.expect(event="render", state="streaming", partial=True)
            assert first_render["visibleNodes"] >= 1 and first_render["firstNodeMs"] == 0
            gpu = app.expect(event="surface")
            results["device"] = gpu["adapter"]
            results["renderer"] = gpu["renderer"]
            results["software"] = gpu["software"]
            finish = app.expect(state="done", visibleNodes=20, errors=0, partial=False)
            assert finish["characters"] == 2779 and finish["renderPasses"] > 1
            visible.append(app.open_ms)
            first.append(gpu["firstFrameMs"])
            total.append(finish["generationMs"])
            ui.append(finish["renderPasses"])
            if i == 0:
                app.shot("perf-normal")
    results["processToVisibleHwndMs"] = distribution(visible)
    results["gpuiFirstFrameMs"] = distribution(first)
    results["normalGenerationMs"] = distribution(total)
    results["normalRenderPasses"] = distribution(ui)
    for speed in ("fast", "instant"):
        with launch(exe, "--scene", "revenue", "--speed", speed) as app:
            finish = app.expect(state="done", visibleNodes=20, errors=0)
            results[speed] = {k: finish[k] for k in ("sinceLaunchMs", "renderPasses", "generationMs")}
    with launch(exe, "--mcp") as app:
        app.rpc("initialize", protocolVersion="2025-11-25", capabilities={},
                clientInfo={"name": "convo-load-test", "version": "1"})
        sid = app.tool("ui_begin", title="MCP load test")["streamId"]
        stream = wire(*[{"id": "row"+str(i), "type": "text",
                         "props": {"text": f"{i} · 交付状态 / OK · " + "sample "*9}}
                        for i in range(1000)])
        request_times = []
        started = time.perf_counter()
        for i in range(0, len(stream), 2048):
            before = time.perf_counter()
            status = app.tool("ui_push", streamId=sid, chunk=stream[i:i+2048])
            request_times.append((time.perf_counter()-before)*1000)
            assert not status["errors"]
        status = app.tool("ui_end", streamId=sid)
        assert status["nodeCount"] == 1000 and status["characters"] == len(stream)
        app.expect(visibleNodes=1000, state="done", errors=0)
        results["mcp1000"] = {"throughFinalRenderStartMs": round((time.perf_counter()-started)*1000, 2),
                              "characters": len(stream), "nodes": status["nodeCount"],
                              "chunkRoundTripMs": distribution(request_times)}
        time.sleep(.18)
        app.shot("perf-large")
        results["mcp1000"]["updateToObservedPixelMs"] = pixel_latency(app, retain=True)
        results["mcpSingleUpdateToObservedPixelMs"] = pixel_latency(app, retain=False)
    results["history"] = history_latency(exe)
    return results


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("--exe", type=Path, default=EXE)
    cli.add_argument("--runs", type=int, default=5)
    cli.add_argument("--out", type=Path, default=ROOT/"target/performance.json")
    opts = cli.parse_args()
    assert opts.runs > 0
    data = main(opts.exe.resolve(), opts.runs)
    text = json.dumps(data, ensure_ascii=False, indent=2)
    opts.out.write_text(text+"\n", "utf-8")
    print(text)
