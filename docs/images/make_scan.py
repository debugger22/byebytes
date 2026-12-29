"""Turn scan.txt, which the tests keep up to date, into the picture in the README."""
from html import escape
from pathlib import Path
import re

HERE = Path(__file__).parent
COLOURS = {"Rebuild:": "#FF9F4B", "Download:": "#FF6FB5", "Look first:": "#5CD9F5", "Finished worktrees:": "#5CD9F5", "Worktrees that": "#5CD9F5"}
lines = (HERE / "scan.txt").read_text().rstrip("\n").split("\n")
left, top, row, width = 34, 92, 21, 900
height = top + row * len(lines) + 14
out = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}" role="img" aria-label="Example output of byebytes scan">',
       '<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop stop-color="#120F48"/><stop offset=".55" stop-color="#250C46"/><stop offset="1" stop-color="#520A44"/></linearGradient></defs>',
       f'<rect width="{width}" height="{height}" rx="14" fill="url(#g)"/>',
       *(f'<rect x="{24 + i * 20}" y="20" width="12" height="12" rx="3.5" fill="{c}"/>' for i, c in enumerate(("#FF9F4B", "#FF2391", "#7B6DFF"))),
       '<g font-family="ui-monospace,SFMono-Regular,Menlo,Consolas,\'Liberation Mono\',monospace" font-size="14" fill="#F6F3FF">',
       f'<text x="{left}" y="66"><tspan fill="#FF6FB5">$</tspan> byebytes scan</text>']
for i, line in enumerate(lines):
    if not line:
        continue
    y = top + row * i + 10
    colour = next((c for start, c in COLOURS.items() if start in line), None)
    if colour:
        body = f'<tspan fill="{colour}" font-weight="700">{escape(line)}</tspan>'
    elif line.startswith("   ") and not re.match(r"\s*[\d.]+ [KMGT]?B", line):
        body = f'<tspan fill="#A79BC9">{escape(line)}</tspan>'
    else:
        path = re.match(r"(.*~\S+)(  .*)$", line)
        body = f'{escape(path[1])}<tspan fill="#A79BC9">{escape(path[2])}</tspan>' if path else escape(line)
    out.append(f'<text x="{left}" y="{y}">{body}</text>')
# Browsers squeeze ordinary spaces together, which would break the columns.
text = "\n".join([*out, "</g>", "</svg>", ""])
text = re.sub(r"(?<=>)[^<>\n]+(?=<)", lambda m: m[0].replace(" ", "\u00a0"), text)
(HERE / "scan.svg").write_text(text)
