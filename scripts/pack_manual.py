"""Compile the curated Markdown guides into a searchable, self-contained manual."""
import argparse
import base64
from html import escape
from pathlib import Path
import re
import tomllib
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "使用手册.html"
CHAPTERS = {
    "docs/MANUAL.md": ("guide", "使用手册"),
    "docs/HELP.md": ("help", "常见问题"),
    "PRIVACY.md": ("privacy", "数据、隐私与恢复"),
    "docs/LICENSING.md": ("license", "许可与源码"),
}
INLINE = re.compile(r"`([^`]+)`|\*\*(.+?)\*\*|\[([^\]]+)\]\(([^)]+)\)")


def local_path(directory, ref):
    target = (directory / ref).resolve(strict=True)
    if not target.is_relative_to(ROOT) or not target.is_file():
        raise ValueError(f"Unexpected manual reference {ref}")
    return target


def inline(directory, value):
    output = []
    start = 0
    for match in INLINE.finditer(value):
        output.append(escape(value[start:match.start()]))
        code, bold, label, ref = match.groups()
        if code:
            output.append(f"<code>{escape(code)}</code>")
        elif bold:
            output.append(f"<strong>{escape(bold)}</strong>")
        else:
            url = urlsplit(ref)
            if not url.scheme:
                name = local_path(directory, url.path).relative_to(ROOT).as_posix()
                ref = f"#{CHAPTERS[name][0]}-1" if name in CHAPTERS else name
            elif url.scheme != "https":
                raise ValueError(f"Unexpected URL scheme in {ref}")
            output.append(f'<a href="{escape(ref)}">{escape(label)}</a>')
        start = match.end()
    output.append(escape(value[start:]))
    return "".join(output)


def figure(directory, label, ref):
    picture = local_path(directory, ref)
    if picture.suffix.lower() != ".png" or picture.parent != ROOT / "docs":
        raise ValueError(f"Expected a local guide screenshot, got {ref}")
    data = base64.b64encode(picture.read_bytes()).decode("ascii")
    caption = escape(label)
    return (f'<figure><img src="data:image/png;base64,{data}" alt="{caption}">'
            f'<figcaption>{caption}</figcaption></figure>')


def render_blocks(directory, lines):
    result = []
    cursor = 0
    while cursor < len(lines):
        line = lines[cursor].strip()
        cursor += 1
        if not line:
            continue
        if line.startswith("```"):
            end = lines.index("```", cursor)
            code = escape("\n".join(lines[cursor:end]))
            result.append(f"<pre><code>{code}</code></pre>")
            cursor = end + 1
        elif picture := re.fullmatch(r"!\[([^\]]+)\]\(([^)]+)\)", line):
            result.append(figure(directory, *picture.groups()))
        elif line.startswith("|"):
            table = [line]
            while cursor < len(lines) and lines[cursor].startswith("|"):
                table.append(lines[cursor])
                cursor += 1
            if len(table) < 3 or not re.fullmatch(r"[ |:-]+", table[1]):
                raise ValueError(f"Table needs a heading and rows near {line}")
            result.append('<div class="table"><table>')
            for row_index, row in enumerate([table[0], *table[2:]]):
                tag = "th" if row_index == 0 else "td"
                cells = row.strip().strip("|").split("|")
                if len(cells) != len(table[0].strip("|").split("|")):
                    raise ValueError(f"Unequal table columns in {row}")
                content = "".join(f"<{tag}>{inline(directory, cell.strip())}</{tag}>" for cell in cells)
                result.append(f"<tr>{content}</tr>")
            result.append("</table></div>")
        elif re.match(r"^(-|\d+\.) ", line):
            tag, pattern = ("ul", r"^- ") if line.startswith("- ") else ("ol", r"^\d+\. ")
            result.append(f"<{tag}>")
            cursor -= 1
            while cursor < len(lines) and re.match(pattern, lines[cursor]):
                content = re.sub(pattern, "", lines[cursor])
                result.append(f"<li>{inline(directory, content)}</li>")
                cursor += 1
            result.append(f"</{tag}>")
        else:
            tag, content = ("h3", line[4:]) if line.startswith("### ") else (
                ("blockquote", line[2:]) if line.startswith("> ") else ("p", line))
            result.append(f"<{tag}>{inline(directory, content)}</{tag}>")
    return "\n".join(result)


def render():
    toc, body = [], []
    for name, (group, label) in CHAPTERS.items():
        source = ROOT / name
        contents = source.read_text("utf-8")
        intro, *sections = re.split(r"(?m)^## ", contents)
        if not sections:
            raise ValueError(f"Missing sections in {name}")
        toc.append(f'<strong data-group="{group}">{label}</strong>')
        body.append(f'<div class="chapter" data-group="{group}">{label}</div>')
        for index, block in enumerate(sections, 1):
            heading, *lines = block.splitlines()
            anchor = f"{group}-{index}"
            title = escape(heading)
            toc.append(f'<a href="#{anchor}">{title}</a>')
            body.append(f'<section id="{anchor}"><h2>{title}</h2>')
            if index == 1 and group in ("help", "privacy"):
                body.append(render_blocks(source.parent, intro.splitlines()[1:]))
            body.append(render_blocks(source.parent, lines))
            body.append("</section>")
    version = tomllib.loads((ROOT / "Cargo.toml").read_text("utf-8"))["package"]["version"]
    return ((ROOT / "web/manual.html").read_text("utf-8")
            .replace("@@LOGO@@", (ROOT / "assets/mark.svg").read_text("utf-8").strip())
            .replace("@@VERSION@@", escape(version))
            .replace("@@TOC@@", "\n".join(toc))
            .replace("@@DOCUMENT@@", "\n".join(body)))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    content = render()
    if args.check:
        if not TARGET.is_file() or TARGET.read_text("utf-8") != content:
            raise SystemExit("Refresh the offline manual with python scripts/pack_manual.py")
    else:
        TARGET.write_text(content, "utf-8", newline="\n")
    print("Convo manual", len(content.encode("utf-8")), "bytes")


if __name__ == "__main__":
    main()
