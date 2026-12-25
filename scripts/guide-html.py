#!/usr/bin/env python3
"""Build docs/guide/how-to.html from how-to.md. `--check` fails if the page is out of date.

Handles only the Markdown that guide uses. The page's own head and style are kept.
"""
import html
import re
import sys
from pathlib import Path

GUIDE = Path(__file__).resolve().parent.parent / "docs/guide"


def inline(text):
    spans = []

    def code(m):
        spans.append(f"<code>{html.escape(m[1])}</code>")
        return f"\0{len(spans) - 1}\0"

    text = html.escape(re.sub(r"`([^`]+)`", code, text), quote=False)
    text = re.sub(r"\[([^\]]+)\]\(([^)\s]+)\)", r'<a href="\2">\1</a>', text)
    text = re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", text)
    return re.sub(r"\0(\d+)\0", lambda m: spans[int(m[1])], text)


def body(md):
    out, lines, i = [], md.splitlines(), 0
    while i < len(lines):
        line = lines[i]
        if not line.strip():
            i += 1
        elif line.startswith("```"):
            end = lines.index("```", i + 1)
            out.append(f"<pre><code>{html.escape(chr(10).join(lines[i + 1:end]))}</code></pre>")
            i = end + 1
        elif m := re.match(r"(#{1,3}) (.+)", line):
            out.append(f"<h{len(m[1])}>{inline(m[2])}</h{len(m[1])}>")
            i += 1
        elif re.match(r"\d+\. ", line):
            items = []
            while i < len(lines) and re.match(r"\d+\. ", lines[i]):
                items.append(f"<li>{inline(lines[i].split('. ', 1)[1])}</li>")
                i += 1
            out.append("<ol>" + "".join(items) + "</ol>")
        elif line.startswith("|"):
            rows = []
            while i < len(lines) and lines[i].startswith("|"):
                rows.append([inline(c.strip()) for c in lines[i].strip("|").split("|")])
                i += 1
            head = "".join(f"<th>{c}</th>" for c in rows[0])
            out.append(f"<table>\n<thead><tr>{head}</tr></thead>\n<tbody>")
            for first, *rest in rows[2:]:
                cells = "".join(f"<td>{c}</td>" for c in rest)
                out.append(f'<tr><th scope="row">{first}</th>{cells}</tr>')
            out.append("</tbody></table>")
        else:
            text = []
            while i < len(lines) and lines[i].strip() and not re.match(r"```|#|\||\d+\. ", lines[i]):
                text.append(lines[i])
                i += 1
            out.append(f"<p>{inline(' '.join(text))}</p>")
    return "\n".join(out)


page = GUIDE / "how-to.html"
old = page.read_text(encoding="utf-8")
top = old[: old.index("</header>") + len("</header>")]
new = f"{top}\n{body((GUIDE / 'how-to.md').read_text(encoding='utf-8'))}\n</main>\n</body>\n</html>\n"
if "--check" in sys.argv:
    sys.exit(0 if new == old else "docs/guide/how-to.html is out of date: run scripts/guide-html.py")
page.write_text(new, encoding="utf-8")
