"""Verify visible streamed text, scroll anchoring, tail follow and resized layout."""
import argparse
import time
from pathlib import Path

from PIL import ImageChops

from windows_surface import EXE, api, gui, launch, wc, wire

ERROR = (51, 36, 52)
CURRENT = (27, 49, 80)


def log_crop(app, shot):
    width, height = app.size
    log = min(590, max(363, .348*width))
    bounds = (width-log+4, 206, width-24, height-56)
    return shot.crop(tuple(round(v*app.scale) for v in bounds)).convert("RGB")


def color_area(image, target):
    return sum(n for n, color in image.getcolors(maxcolors=image.width*image.height)
               if all(abs(a-b) < 4 for a,b in zip(color,target)))


def streaming(exe):
    with launch(exe, "--mcp") as app:
        app.rpc("initialize", protocolVersion="2025-11-25", capabilities={},
                clientInfo={"name":"window-log","version":"1"})
        sid = app.tool("ui_begin", title="实时输出")["streamId"]
        # A new agent page opens with readable summaries. Explicitly choose
        # the raw NDJSON tab before checking syntax colors and scroll anchors.
        width = app.size[0]
        log_width = min(590, max(363, .348*width))
        app.click(round(width-log_width+139), 87)

        def push(text):
            return app.tool("ui_push", streamId=sid, chunk=text)

        def rows(start, end):
            return wire(*[dict(id="id", type="text", props={"text": f"测试行 {i}"+" 内容"*(i%9)})
                          for i in range(start, end)])

        def snapshot(name):
            time.sleep(.27)
            return log_crop(app, app.shot(name))

        status = push(rows(1,623)+'{"id":"bad","type":"invalid","props":{}}\n'
                      '{"id":"id","type":"text","props":{"text":"正在输出')
        assert status["partial"] and status["errors"] == 1 and status["received"] == 623
        tail = snapshot("log-tail")
        assert color_area(tail, ERROR) > 3500 and color_area(tail, CURRENT) > 3500
        app.click(app.size[0]-222, 466, move_only=True)
        for _ in range(5):
            assert gui.WindowFromPoint(api.GetCursorPos()) == app.hwnd
            api.mouse_event(wc.MOUSEEVENTF_WHEEL, 0, 0, 480, 0)
            time.sleep(.05)
        prior = snapshot("log-past")
        assert color_area(prior, ERROR) == 0 and color_area(prior, CURRENT) == 0
        # The ring evicts six older lines and shrinks the partial. The lines
        # under the reader's eyes must neither move nor change content.
        status = push('下一段"}}\n'+rows(623,628))
        assert not status["partial"] and status["received"] == 629
        current = snapshot("log-reading")
        assert ImageChops.difference(prior,current).getbbox() is None
        app.click(app.size[0]-164, app.size[1]-28)
        following = snapshot("log-following")
        assert color_area(following, CURRENT) > 3500 and color_area(following, ERROR) > 3500
        # Resize, roll the complete 600-line history, and grow the next
        # incomplete string across many lines in the *same* visible log item.
        gui.SetWindowPos(app.hwnd,0,0,0,round(1060*app.scale),round(715*app.scale),
                         wc.SWP_NOMOVE|wc.SWP_NOZORDER|wc.SWP_NOACTIVATE)
        time.sleep(.26)
        push(rows(628,1260)+'{"id":"id","type":"text","props":{"text":"')
        a = snapshot("log-resized")
        assert color_area(a, CURRENT) > 3500 and color_area(a, ERROR) == 0
        push("片段 "*93)
        b = snapshot("log-partial")
        assert color_area(b, CURRENT) > color_area(a, CURRENT)*3
        push('完成"}}')
        status = app.tool("ui_end", streamId=sid)
        assert status["errors"] == 1 and status["received"] == 1262
        assert status["nodeCount"] == 2 and not status["partial"]
        assert color_area(snapshot("log-finished"), CURRENT) == 0
        assert app.tool("ui_snapshot", includeNodes=True)["nodes"][0]["props"]["text"].endswith("完成")
        print("PASS 1,262 records, colored partial, error isolation, hold scroll anchor, follow, resize and EOF")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=EXE)
    streaming(parser.parse_args().exe.resolve())
