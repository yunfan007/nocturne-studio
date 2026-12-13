# -*- coding: utf-8 -*-
"""把语言规范 docx 导出为 Markdown 只读镜像。

用法（在源码根或任意目录）：
    python tools/export-spec-mirror.py
    python tools/export-spec-mirror.py --docx docs/specs/Penumbra-语言规范-v1.0.docx --out docs/规范/规范镜像.md

约定：
- docx 是真源，镜像只读；不要手改镜像。
- Heading 1 -> ##，Heading 2 -> ###；封面标题不再重复。
- Consolas / Cascadia Code / Courier New 的连续段落按代码块导出。
- 表格按 Markdown 管道表导出，单元格内换行写成 <br>。
"""

import argparse
import datetime
import os
import re

import docx
from docx.table import Table
from docx.text.paragraph import Paragraph

CODE_FONTS = {"Consolas", "Cascadia Code", "Cascadia Mono", "Courier New", "Lucida Console"}


def iter_blocks(doc):
    """按文档顺序产出 Paragraph / Table。"""
    body = doc.element.body
    for child in body.iterchildren():
        if child.tag.endswith("}p"):
            yield Paragraph(child, doc)
        elif child.tag.endswith("}tbl"):
            yield Table(child, doc)


def is_code_paragraph(p):
    runs = [r for r in p.runs if r.text.strip()]
    if not runs:
        return False
    fonts = {r.font.name for r in runs if r.font.name}
    return bool(fonts) and fonts.issubset(CODE_FONTS)


def cell_text(cell):
    text = "\n".join(x.strip() for x in cell.text.splitlines() if x.strip())
    return text.replace("|", "\\|").replace("\n", "<br>")


def render_table(t):
    rows = []
    for row in t.rows:
        rows.append([cell_text(c) for c in row.cells])
    if not rows:
        return []
    width = max(len(r) for r in rows)
    rows = [r + [""] * (width - len(r)) for r in rows]
    out = ["| " + " | ".join(rows[0]) + " |", "| " + " | ".join(["---"] * width) + " |"]
    for r in rows[1:]:
        out.append("| " + " | ".join(r) + " |")
    return out


def export(docx_path, out_path):
    doc = docx.Document(docx_path)
    lines = []
    code_buf = []
    headings = 0
    first_title_skipped = False

    def flush_code():
        nonlocal code_buf
        if not code_buf:
            return
        while code_buf and code_buf[-1] == "":
            code_buf.pop()
        if code_buf:
            lines.append("```")
            lines.extend(code_buf)
            lines.append("```")
            lines.append("")
        code_buf = []

    for block in iter_blocks(doc):
        if isinstance(block, Table):
            flush_code()
            table_lines = render_table(block)
            if table_lines:
                lines.extend(table_lines)
                lines.append("")
            continue

        p = block
        style = p.style.name if p.style is not None else ""
        text = p.text.strip()

        if style in ("toc 1", "toc 2", "TOC 1", "TOC 2"):
            continue

        if not text:
            # Word 里代码行之间常夹空段，只为排版；镜像里不保留，避免代码块被拉成双倍行距
            continue

        if text.startswith("@COVER"):
            continue
        if not first_title_skipped and text == "Penumbra 语言规范":
            first_title_skipped = True
            continue

        if style in ("Heading 1", "Heading 2", "Heading 3", "Title", "Subtitle"):
            flush_code()
            if style == "Title":
                if not first_title_skipped:
                    first_title_skipped = True
                    continue
                lines.append("# " + text)
            elif style == "Subtitle":
                lines.append("*" + text + "*")
            elif style == "Heading 1":
                headings += 1
                lines.append("## " + text)
            elif style == "Heading 2":
                lines.append("### " + text)
            else:
                lines.append("#### " + text)
            lines.append("")
            continue

        if is_code_paragraph(p):
            code_buf.append(p.text.rstrip())
            continue

        flush_code()
        if text.startswith("·"):
            lines.append("- " + text.lstrip("· ").strip())
        elif text == "目　录":
            continue
        else:
            lines.append(text)
            lines.append("")

    flush_code()

    stamp = datetime.datetime.now().strftime("%Y-%m-%d %H:%M:%S")
    body = "\n".join(lines).strip() + "\n"
    chars = len(re.sub(r"\s", "", body))
    line_count = body.count("\n") + 1
    rel_docx = os.path.relpath(docx_path, os.path.dirname(out_path)).replace(os.sep, "\\")
    header = (
        "# Penumbra 语言规范 · Markdown 镜像\n\n"
        f"> 真源：`{rel_docx}`（只读镜像，禁止手改；改动请改 docx 后重跑 `tools/export-spec-mirror.py`）\n"
        f"> 导出时间：{stamp}\n"
        f"> 统计：{line_count} 行 / {chars} 字 / 章节 {headings} 个\n\n"
    )
    with open(out_path, "w", encoding="utf-8", newline="\n") as f:
        f.write(header + body)
    return line_count, chars, headings


def main():
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    ap = argparse.ArgumentParser()
    ap.add_argument("--docx", default=os.path.join(root, "docs", "specs", "Penumbra-语言规范-v1.0.docx"))
    ap.add_argument("--out", default=os.path.join(root, "docs", "规范", "规范镜像.md"))
    args = ap.parse_args()

    n, chars, heads = export(args.docx, args.out)
    print(f"导出完成：{args.out}")
    print(f"{n} 行 / {chars} 字 / 章节 {heads} 个")


if __name__ == "__main__":
    main()
