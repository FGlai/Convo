"""Materialize the single-file offline preview with embedded UMD libraries."""
import argparse
import json
from pathlib import Path
import tomllib

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "index.html"
START = "<!-- embedded-libs:begin -->"
END = "<!-- embedded-libs:end -->"


def dependencies(modules):
    if not modules and TARGET.exists():
        old = TARGET.read_text("utf-8")
        return START + old.split(START, 1)[1].split(END, 1)[0] + END
    base = modules or ROOT / "node_modules"
    libs = [
        ("react", "18.3.1", "umd/react.production.min.js"),
        ("react-dom", "18.3.1", "umd/react-dom.production.min.js"),
        ("htm", "3.1.1", "dist/htm.umd.js"),
        ("zod", "3.23.8", "lib/index.umd.js"),
    ]
    result = [START]
    for name, version, file in libs:
        lib = base / name
        assert json.loads((lib / "package.json").read_text("utf-8"))["version"] == version, name
        license_text = (lib / "LICENSE").read_text("utf-8").replace("*/", "* /")
        src = (lib / file).read_text("utf-8").replace("</script", r"<\/script")
        result.append(f"<script>/* {name} {version}\n{license_text}\n*/\n{src}\n</script>")
    result.append(END)
    return "\n".join(result)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--modules", type=Path, help="optional npm dependency folder to refresh pinned UMD libraries")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    src = ROOT / "web"
    assets = ROOT / "assets"
    scenes = json.loads((assets / "scenes.json").read_text("utf-8"))
    for s in scenes:
        s["raw"] = "" if s["id"] == "blank" else (assets / "scenes" / (s["id"]+".ndjson")).read_text("utf-8")
    package = tomllib.loads((ROOT / "Cargo.toml").read_text("utf-8"))["package"]
    data = {"scenes": scenes, "catalog": json.loads((assets / "components.json").read_text("utf-8")),
            "convoInfo": {"version": package["version"], "license": package["license"],
                          "terms": (ROOT / "LICENSE").read_text("utf-8")}}
    embedded = json.dumps(data, ensure_ascii=False, separators=(",", ":")).replace("<", r"\u003c")
    html = ((src / "template.html").read_text("utf-8")
            .replace("/* STYLES */", (src / "style.css").read_text("utf-8"))
            .replace(">ASSETS</script>", ">" + embedded + "</script>")
            .replace("/* RUNTIME */", (src / "runtime.js").read_text("utf-8"))
            .replace("/* VIEWS */", (src / "views.js").read_text("utf-8"))
            .replace("<!-- DEPENDENCIES -->", dependencies(args.modules)))
    if args.check:
        if html != TARGET.read_text("utf-8"):
            raise SystemExit("index.html needs to be refreshed with scripts/pack_web.py")
    else:
        TARGET.write_text(html, "utf-8", newline="\n")
    print("Offline HTML", len(html.encode("utf-8")), "bytes")


if __name__ == "__main__":
    main()
