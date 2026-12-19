#!/usr/bin/env python3
"""
Saptri Report Worker — renders structured JSON report specs into
publication-quality PDF (Playwright Chromium), DOCX (python-docx),
and Markdown (.md) with high-DPI matplotlib charts & diagrams.

Protocol: reads a single JSON object from stdin, writes a single JSON
response to stdout.
"""

from __future__ import annotations

import base64
import html
import io
import json
import os
import re
import sys
from pathlib import Path
from typing import Any

PALETTE = [
    "#3B5BDB",  # indigo
    "#0CA678",  # teal
    "#F59F00",  # amber
    "#E03131",  # coral red
    "#7048E8",  # violet
    "#1098AD",  # cyan
    "#495057",  # slate
]

TEXT_DARK = "#1A202C"
TEXT_MUTED = "#4A5568"
BORDER_LIGHT = "#CBD5E0"
BG_SOFT = "#F7FAFC"
BG_ALT = "#F1F5F9"
ACCENT = "#3B5BDB"


def sanitize_stem(name: str) -> str:
    base = Path(name).name
    stem = Path(base).stem if Path(base).suffix.lower() in {".pdf", ".docx", ".md"} else base
    stem = re.sub(r"[^A-Za-z0-9._-]+", "-", stem).strip("-._")
    return stem or "saptri-report"


def render_inline_md_to_html(text: str) -> str:
    """Escape HTML and render minimal inline markdown (**bold**, *italic*, `code`, [label](url))."""
    s = html.escape(str(text))
    s = re.sub(
        r"\[([^\]]+)\]\((https?://[^\s)]+)\)",
        r'<a href="\2" target="_blank">\1</a>',
        s,
    )
    s = re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", s)
    s = re.sub(r"(?<!\*)\*([^*]+)\*(?!\*)", r"<em>\1</em>", s)
    s = re.sub(r"`([^`]+)`", r"<code>\1</code>", s)
    return s


def render_figure_png(spec: dict[str, Any], fig_num: int) -> tuple[bytes, str]:
    """Render a chart or diagram spec to high-DPI PNG bytes. Returns (png_bytes, title)."""
    try:
        import matplotlib

        matplotlib.use("Agg")
        import matplotlib.patches as mpatches
        import matplotlib.pyplot as plt
        import numpy as np
    except ImportError as exc:
        raise RuntimeError(
            "matplotlib is not installed. Run: pip install -r workers/report/requirements.txt"
        ) from exc

    chart_type = str(spec.get("chart_type") or spec.get("type_chart") or "bar").lower()
    title = str(spec.get("title") or f"Figure {fig_num}")
    unit = str(spec.get("unit") or "").strip()
    labels = [str(x) for x in (spec.get("labels") or [])]
    series = spec.get("series") or []

    plt.rcParams.update(
        {
            "font.family": "DejaVu Sans",
            "font.size": 9.5,
            "axes.titlesize": 11.5,
            "axes.titleweight": "bold",
            "axes.edgecolor": BORDER_LIGHT,
            "axes.linewidth": 0.8,
            "axes.facecolor": "white",
            "figure.facecolor": "white",
            "grid.color": "#E2E8F0",
            "grid.linestyle": "--",
            "grid.linewidth": 0.6,
        }
    )

    if chart_type == "diagram":
        fig, ax = plt.subplots(figsize=(7.6, 3.0), dpi=200)
        ax.axis("off")
        steps = spec.get("steps") or []
        nodes = spec.get("nodes") or []
        edges = spec.get("edges") or []

        if not nodes and steps:
            nodes = [{"id": str(i), "label": str(st)} for i, st in enumerate(steps)]
            edges = [
                {"from": str(i), "to": str(i + 1)} for i in range(max(0, len(steps) - 1))
            ]
        n = max(len(nodes), 1)
        ax.set_xlim(0, 10)
        ax.set_ylim(0, 4)

        margin = 0.5
        total_w = 10 - 2 * margin
        gap = 0.45 if n > 1 else 0
        box_w = min(2.4, (total_w - gap * (n - 1)) / n)
        used_w = box_w * n + gap * (n - 1)
        x_start = (10 - used_w) / 2.0
        box_h = 1.6
        y_mid = 2.0

        positions: dict[str, tuple[float, float]] = {}
        for i, node in enumerate(nodes):
            nid = str(node.get("id", i))
            label = str(node.get("label", ""))
            sub = str(node.get("subtitle", ""))
            x = x_start + i * (box_w + gap)
            color = PALETTE[i % len(PALETTE)]
            rect = mpatches.FancyBboxPatch(
                (x, y_mid - box_h / 2),
                box_w,
                box_h,
                boxstyle="round,pad=0.06,rounding_size=0.14",
                facecolor=BG_SOFT,
                edgecolor=color,
                linewidth=1.8,
            )
            ax.add_patch(rect)
            if sub:
                ax.text(
                    x + box_w / 2,
                    y_mid + 0.22,
                    label,
                    ha="center",
                    va="center",
                    fontsize=9.2,
                    fontweight="bold",
                    color=TEXT_DARK,
                    wrap=True,
                )
                ax.text(
                    x + box_w / 2,
                    y_mid - 0.30,
                    sub,
                    ha="center",
                    va="center",
                    fontsize=7.6,
                    color=TEXT_MUTED,
                    wrap=True,
                )
            else:
                ax.text(
                    x + box_w / 2,
                    y_mid,
                    label,
                    ha="center",
                    va="center",
                    fontsize=9.0,
                    fontweight="bold",
                    color=TEXT_DARK,
                    wrap=True,
                )
            positions[nid] = (x, box_w)

        for edge in edges:
            src = str(edge.get("from", ""))
            dst = str(edge.get("to", ""))
            elabel = str(edge.get("label", ""))
            if src in positions and dst in positions:
                sx, sw = positions[src]
                dx, _ = positions[dst]
                ax.annotate(
                    "",
                    xy=(dx - 0.04, y_mid),
                    xytext=(sx + sw + 0.04, y_mid),
                    arrowprops=dict(arrowstyle="-|>,head_width=0.25,head_length=0.4", color=TEXT_MUTED, lw=1.4),
                )
                if elabel:
                    ax.text(
                        (sx + sw + dx) / 2,
                        y_mid + 0.28,
                        elabel,
                        ha="center",
                        va="bottom",
                        fontsize=7.2,
                        color=TEXT_MUTED,
                    )

        ax.set_title(title, pad=12, color=TEXT_DARK)
    elif chart_type == "pie":
        fig, ax = plt.subplots(figsize=(6.4, 3.8), dpi=200)
        vals = []
        if series and isinstance(series[0], dict):
            vals = [float(v) for v in (series[0].get("values") or [])]
        elif spec.get("values"):
            vals = [float(v) for v in spec["values"]]
        if not labels:
            labels = [f"Item {i + 1}" for i in range(len(vals))]
        colors = [PALETTE[i % len(PALETTE)] for i in range(len(vals))]
        wedges, _, autotexts = ax.pie(
            vals,
            labels=None,
            autopct=lambda p: f"{p:.1f}%" if p >= 4 else "",
            startangle=135,
            colors=colors,
            wedgeprops={"edgecolor": "white", "linewidth": 1.6},
            pctdistance=0.72,
        )
        for t in autotexts:
            t.set_color("white")
            t.set_fontsize(8.5)
            t.set_fontweight("bold")
        ax.legend(
            wedges,
            labels,
            loc="center left",
            bbox_to_anchor=(1.02, 0.5),
            frameon=False,
            fontsize=8.5,
        )
        ax.set_title(title, pad=12, color=TEXT_DARK)
    else:
        fig, ax = plt.subplots(figsize=(7.2, 3.8), dpi=200)
        if not series and spec.get("values"):
            series = [{"name": unit or "Value", "values": spec["values"]}]

        num_series = max(len(series), 1)
        x = np.arange(len(labels) if labels else max((len(s.get("values", [])) for s in series), default=0))

        if chart_type == "horizontal_bar":
            width = 0.72 / num_series
            for idx, s in enumerate(series):
                vals = [float(v) for v in (s.get("values") or [])]
                offset = (idx - (num_series - 1) / 2.0) * width
                bars = ax.barh(
                    x[: len(vals)] + offset,
                    vals,
                    height=width * 0.9,
                    color=PALETTE[idx % len(PALETTE)],
                    label=str(s.get("name", f"Series {idx + 1}")),
                    zorder=3,
                )
                for b in bars:
                    w = b.get_width()
                    ax.text(
                        w,
                        b.get_y() + b.get_height() / 2,
                        f" {w:g}",
                        va="center",
                        ha="left",
                        fontsize=8,
                        color=TEXT_MUTED,
                    )
            ax.set_yticks(x)
            ax.set_yticklabels(labels)
            ax.invert_yaxis()
            ax.grid(axis="x", zorder=0)
            if unit:
                ax.set_xlabel(unit, color=TEXT_MUTED)
        elif chart_type == "line":
            for idx, s in enumerate(series):
                vals = [float(v) for v in (s.get("values") or [])]
                ax.plot(
                    x[: len(vals)],
                    vals,
                    marker="o",
                    linewidth=2.2,
                    markersize=5.5,
                    color=PALETTE[idx % len(PALETTE)],
                    label=str(s.get("name", f"Series {idx + 1}")),
                    zorder=3,
                )
            ax.set_xticks(x)
            ax.set_xticklabels(labels, rotation=15 if len(labels) > 5 else 0, ha="right" if len(labels) > 5 else "center")
            ax.grid(axis="y", zorder=0)
            if unit:
                ax.set_ylabel(unit, color=TEXT_MUTED)
        elif chart_type == "scatter":
            for idx, s in enumerate(series):
                vals = s.get("values") or []
                if vals and isinstance(vals[0], (list, tuple)) and len(vals[0]) >= 2:
                    xs = [float(p[0]) for p in vals]
                    ys = [float(p[1]) for p in vals]
                else:
                    xs = list(range(len(vals)))
                    ys = [float(v) for v in vals]
                ax.scatter(
                    xs,
                    ys,
                    s=64,
                    color=PALETTE[idx % len(PALETTE)],
                    alpha=0.88,
                    edgecolors="white",
                    linewidth=0.8,
                    label=str(s.get("name", f"Series {idx + 1}")),
                    zorder=3,
                )
            ax.grid(True, zorder=0)
            if unit:
                ax.set_ylabel(unit, color=TEXT_MUTED)
        else:  # bar / grouped_bar
            width = 0.72 / num_series
            for idx, s in enumerate(series):
                vals = [float(v) for v in (s.get("values") or [])]
                offset = (idx - (num_series - 1) / 2.0) * width
                bars = ax.bar(
                    x[: len(vals)] + offset,
                    vals,
                    width=width * 0.9,
                    color=PALETTE[idx % len(PALETTE)],
                    label=str(s.get("name", f"Series {idx + 1}")),
                    zorder=3,
                )
                for b in bars:
                    h = b.get_height()
                    ax.text(
                        b.get_x() + b.get_width() / 2,
                        h,
                        f"{h:g}",
                        ha="center",
                        va="bottom",
                        fontsize=8,
                        color=TEXT_MUTED,
                    )
            ax.set_xticks(x)
            ax.set_xticklabels(labels, rotation=15 if len(labels) > 5 else 0, ha="right" if len(labels) > 5 else "center")
            ax.grid(axis="y", zorder=0)
            if unit:
                ax.set_ylabel(unit, color=TEXT_MUTED)

        ax.spines["top"].set_visible(False)
        ax.spines["right"].set_visible(False)
        ax.set_title(title, pad=14, color=TEXT_DARK)
        if len(series) > 1 or (series and series[0].get("name")):
            ax.legend(frameon=False, loc="upper center", bbox_to_anchor=(0.5, -0.18), ncol=min(4, len(series)), fontsize=8.5)

    plt.tight_layout()
    buf = io.BytesIO()
    fig.savefig(buf, format="png", dpi=200, bbox_inches="tight", facecolor="white")
    plt.close(fig)
    return buf.getvalue(), title


def build_html(spec: dict[str, Any], rendered_figs: dict[int, tuple[bytes, str]]) -> str:
    title = html.escape(str(spec.get("title") or "Research Report"))
    subtitle = html.escape(str(spec.get("subtitle") or ""))
    author = html.escape(str(spec.get("author") or "Saptri Research"))
    date = html.escape(str(spec.get("date") or ""))
    exec_summary = str(spec.get("executive_summary") or "").strip()

    parts: list[str] = []
    parts.append(
        f"""
        <header class="cover">
          <div class="eyebrow">{author}{(" &middot; " + date) if date else ""}</div>
          <h1>{title}</h1>
          {f'<p class="subtitle">{subtitle}</p>' if subtitle else ''}
          <div class="rule"></div>
        </header>
        """
    )

    if exec_summary:
        parts.append(
            f"""
            <section class="summary-card">
              <div class="summary-label">Executive Summary</div>
              <p>{render_inline_md_to_html(exec_summary)}</p>
            </section>
            """
        )

    fig_counter = 0
    for idx, block in enumerate(spec.get("sections") or []):
        btype = str(block.get("type") or "").lower()
        if btype == "heading":
            lvl = max(1, min(3, int(block.get("level") or 2)))
            parts.append(f"<h{lvl}>{render_inline_md_to_html(block.get('text', ''))}</h{lvl}>")
        elif btype == "paragraph":
            parts.append(f"<p>{render_inline_md_to_html(block.get('text', ''))}</p>")
        elif btype == "bullets":
            items = "".join(f"<li>{render_inline_md_to_html(i)}</li>" for i in (block.get("items") or []))
            parts.append(f"<ul>{items}</ul>")
        elif btype == "numbered_list":
            items = "".join(f"<li>{render_inline_md_to_html(i)}</li>" for i in (block.get("items") or []))
            parts.append(f"<ol>{items}</ol>")
        elif btype == "quote":
            attr = str(block.get("attribution") or "").strip()
            parts.append(
                f"<blockquote><p>{render_inline_md_to_html(block.get('text', ''))}</p>"
                f"{f'<cite>&mdash; {html.escape(attr)}</cite>' if attr else ''}</blockquote>"
            )
        elif btype == "callout":
            kind = str(block.get("kind") or "info").lower()
            if kind not in {"info", "warning", "takeaway"}:
                kind = "info"
            ctitle = html.escape(str(block.get("title") or kind.title()))
            body = render_inline_md_to_html(block.get("body") or block.get("text") or "")
            parts.append(
                f'<div class="callout callout-{kind}"><div class="callout-title">{ctitle}</div><p>{body}</p></div>'
            )
        elif btype == "table":
            headers = block.get("headers") or []
            rows = block.get("rows") or []
            aligns = block.get("alignments") or []
            caption = str(block.get("caption") or "").strip()

            def align_for(c: int) -> str:
                if c < len(aligns) and str(aligns[c]).lower() in {"left", "center", "right"}:
                    return str(aligns[c]).lower()
                return "left"

            thead = "".join(
                f'<th style="text-align:{align_for(c)}">{render_inline_md_to_html(h)}</th>'
                for c, h in enumerate(headers)
            )
            tbody_rows = []
            for r in rows:
                tds = "".join(
                    f'<td style="text-align:{align_for(c)}">{render_inline_md_to_html(val)}</td>'
                    for c, val in enumerate(r)
                )
                tbody_rows.append(f"<tr>{tds}</tr>")
            cap_html = f'<div class="table-caption">{html.escape(caption)}</div>' if caption else ""
            parts.append(
                f'<div class="table-wrap">{cap_html}<table><thead><tr>{thead}</tr></thead><tbody>{"".join(tbody_rows)}</tbody></table></div>'
            )
        elif btype in {"figure", "chart"}:
            fig_counter += 1
            if idx in rendered_figs:
                png_bytes, ftitle = rendered_figs[idx]
                b64 = base64.b64encode(png_bytes).decode("ascii")
                caption = str(block.get("caption") or ftitle).strip()
                parts.append(
                    f'<figure><img src="data:image/png;base64,{b64}" alt="{html.escape(ftitle)}" />'
                    f"<figcaption><strong>Figure {fig_counter}:</strong> {html.escape(caption)}</figcaption></figure>"
                )
        elif btype == "page_break":
            parts.append('<div class="page-break"></div>')

    sources = spec.get("sources") or []
    if sources:
        rows_html = []
        for i, src in enumerate(sources, 1):
            tag = html.escape(str(src.get("id") or f"S{i}"))
            stitle = html.escape(html.unescape(str(src.get("title") or src.get("url") or "Source")))
            surl = html.escape(str(src.get("url") or ""))
            link = f'<a href="{surl}">{surl}</a>' if surl else ""
            rows_html.append(f'<tr><td class="src-tag">[{tag}]</td><td><strong>{stitle}</strong><br/><span class="src-url">{link}</span></td></tr>')
        parts.append(
            f'<section class="sources"><h2>Sources &amp; References</h2><table class="src-table"><tbody>{"".join(rows_html)}</tbody></table></section>'
        )

    body_html = "\n".join(parts)
    return f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>{title}</title>
<style>
  @page {{
    size: A4;
    margin: 18mm 16mm 18mm 16mm;
  }}
  * {{ box-sizing: border-box; }}
  body {{
    font-family: "Segoe UI", -apple-system, BlinkMacSystemFont, "Helvetica Neue", Arial, sans-serif;
    color: {TEXT_DARK};
    font-size: 9.6pt;
    line-height: 1.55;
    margin: 0;
  }}
  header.cover {{ margin-bottom: 18px; }}
  .eyebrow {{
    font-size: 8pt;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: {ACCENT};
    font-weight: 700;
    margin-bottom: 6px;
  }}
  h1 {{
    font-size: 20pt;
    line-height: 1.2;
    margin: 0 0 6px 0;
    color: {TEXT_DARK};
    break-after: avoid;
  }}
  .subtitle {{ font-size: 11pt; color: {TEXT_MUTED}; margin: 0 0 12px 0; }}
  .rule {{ height: 3px; width: 64px; background: {ACCENT}; border-radius: 2px; }}
  h2 {{
    font-size: 13pt;
    color: {TEXT_DARK};
    margin: 20px 0 8px 0;
    padding-bottom: 4px;
    border-bottom: 1.5px solid #E2E8F0;
    break-after: avoid;
  }}
  h3 {{ font-size: 10.6pt; color: {ACCENT}; margin: 14px 0 6px 0; break-after: avoid; }}
  p {{ margin: 0 0 8px 0; }}
  ul, ol {{ margin: 4px 0 10px 0; padding-left: 20px; }}
  li {{ margin-bottom: 4px; }}
  code {{
    background: {BG_ALT};
    padding: 1px 4px;
    border-radius: 3px;
    font-family: Consolas, "Courier New", monospace;
    font-size: 8.6pt;
  }}
  a {{ color: {ACCENT}; text-decoration: none; }}
  .summary-card {{
    background: #EEF2FF;
    border-left: 4px solid {ACCENT};
    border-radius: 4px;
    padding: 12px 14px;
    margin: 12px 0 18px 0;
    break-inside: avoid;
  }}
  .summary-label {{
    font-size: 8pt;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: {ACCENT};
    margin-bottom: 4px;
  }}
  .summary-card p {{ margin: 0; }}
  .table-wrap {{ margin: 12px 0 16px 0; }}
  .table-caption {{ font-size: 8.6pt; font-weight: 600; color: {TEXT_MUTED}; margin-bottom: 4px; }}
  table {{ width: 100%; border-collapse: collapse; font-size: 8.8pt; }}
  thead {{ display: table-header-group; }}
  tr {{ break-inside: avoid; }}
  th {{
    background: #1E293B;
    color: white;
    font-weight: 600;
    padding: 7px 9px;
    border: 1px solid #1E293B;
  }}
  td {{ padding: 6px 9px; border: 1px solid #E2E8F0; vertical-align: top; }}
  tbody tr:nth-child(even) td {{ background: {BG_SOFT}; }}
  .callout {{
    padding: 10px 13px;
    border-radius: 4px;
    margin: 12px 0;
    break-inside: avoid;
  }}
  .callout-title {{ font-weight: 700; font-size: 8.6pt; margin-bottom: 3px; text-transform: uppercase; letter-spacing: 0.04em; }}
  .callout p {{ margin: 0; font-size: 9pt; }}
  .callout-info {{ background: #EFF6FF; border-left: 4px solid #3B82F6; }}
  .callout-info .callout-title {{ color: #1D4ED8; }}
  .callout-warning {{ background: #FFFBEB; border-left: 4px solid #F59E0B; }}
  .callout-warning .callout-title {{ color: #B45309; }}
  .callout-takeaway {{ background: #ECFDF5; border-left: 4px solid #10B981; }}
  .callout-takeaway .callout-title {{ color: #047857; }}
  blockquote {{
    margin: 12px 0;
    padding: 8px 14px;
    border-left: 3px solid {BORDER_LIGHT};
    color: {TEXT_MUTED};
    font-style: italic;
    background: {BG_SOFT};
    break-inside: avoid;
  }}
  blockquote p {{ margin: 0; }}
  cite {{ display: block; margin-top: 4px; font-style: normal; font-size: 8.3pt; color: #64748B; }}
  figure {{
    margin: 14px 0 18px 0;
    padding: 10px;
    border: 1px solid #E2E8F0;
    border-radius: 6px;
    background: white;
    text-align: center;
    break-inside: avoid;
  }}
  figure img {{ max-width: 100%; height: auto; display: block; margin: 0 auto; }}
  figcaption {{ font-size: 8.4pt; color: {TEXT_MUTED}; margin-top: 8px; text-align: left; }}
  .page-break {{ page-break-before: always; }}
  .sources {{ margin-top: 22px; }}
  .src-table td {{ border: none; border-bottom: 1px solid #E2E8F0; padding: 5px 6px; background: white !important; }}
  .src-tag {{ width: 46px; font-weight: 700; color: {ACCENT}; }}
  .src-url {{ font-size: 8pt; color: {TEXT_MUTED}; word-break: break-all; }}
</style>
</head>
<body>
{body_html}
</body>
</html>
"""


def write_pdf(spec: dict[str, Any], rendered_figs: dict[int, tuple[bytes, str]], out_path: Path) -> None:
    try:
        from playwright.sync_api import sync_playwright
    except ImportError as exc:
        raise RuntimeError(
            "playwright is not installed. Run: pip install -r workers/report/requirements.txt && playwright install chromium"
        ) from exc

    doc_html = build_html(spec, rendered_figs)
    title_text = html.escape(str(spec.get("title") or "Saptri Report"))
    date_text = html.escape(str(spec.get("date") or ""))

    header_tpl = f'<div style="font-size:7.5pt;color:#64748B;width:100%;padding:0 16mm;display:flex;justify-content:space-between;font-family:Segoe UI,Arial,sans-serif;"><span>{title_text}</span><span>Saptri Research</span></div>'
    footer_tpl = f'<div style="font-size:7.5pt;color:#64748B;width:100%;padding:0 16mm;display:flex;justify-content:space-between;font-family:Segoe UI,Arial,sans-serif;"><span>{date_text}</span><span>Page <span class="pageNumber"></span> of <span class="totalPages"></span></span></div>'

    with sync_playwright() as p:
        browser = None
        last_err: Exception | None = None
        for kwargs in ({}, {"channel": "msedge"}, {"channel": "chrome"}):
            try:
                browser = p.chromium.launch(**kwargs)
                break
            except Exception as exc:
                last_err = exc
        if browser is None:
            raise RuntimeError(
                f"No Chromium browser available for PDF rendering ({last_err}). "
                "Run: playwright install chromium"
            )
        try:
            page = browser.new_page()
            page.set_content(doc_html, wait_until="load")
            page.pdf(
                path=str(out_path),
                format="A4",
                print_background=True,
                display_header_footer=True,
                header_template=header_tpl,
                footer_template=footer_tpl,
                margin={"top": "18mm", "bottom": "18mm", "left": "16mm", "right": "16mm"},
            )
        finally:
            browser.close()


def _set_cell_shading(cell: Any, fill_hex: str) -> None:
    from docx.oxml import parse_xml
    from docx.oxml.ns import nsdecls

    tcPr = cell._tc.get_or_add_tcPr()
    tcPr.append(parse_xml(f'<w:shd {nsdecls("w")} w:fill="{fill_hex}"/>'))


def _add_page_number_field(paragraph: Any, field_name: str) -> None:
    from docx.oxml import OxmlElement
    from docx.oxml.ns import qn

    run = paragraph.add_run()
    fld_begin = OxmlElement("w:fldChar")
    fld_begin.set(qn("w:fldCharType"), "begin")
    instr = OxmlElement("w:instrText")
    instr.set(qn("xml:space"), "preserve")
    instr.text = f" {field_name} "
    fld_end = OxmlElement("w:fldChar")
    fld_end.set(qn("w:fldCharType"), "end")
    run._r.append(fld_begin)
    run._r.append(instr)
    run._r.append(fld_end)


def write_docx(spec: dict[str, Any], rendered_figs: dict[int, tuple[bytes, str]], out_path: Path) -> None:
    try:
        from docx import Document
        from docx.enum.table import WD_TABLE_ALIGNMENT
        from docx.enum.text import WD_ALIGN_PARAGRAPH
        from docx.oxml import parse_xml
        from docx.oxml.ns import nsdecls
        from docx.shared import Inches, Pt, RGBColor
    except ImportError as exc:
        raise RuntimeError(
            "python-docx is not installed. Run: pip install -r workers/report/requirements.txt"
        ) from exc

    doc = Document()
    for sec in doc.sections:
        sec.top_margin = Inches(0.75)
        sec.bottom_margin = Inches(0.75)
        sec.left_margin = Inches(0.75)
        sec.right_margin = Inches(0.75)

        hdr = sec.header.paragraphs[0]
        hdr.text = f"{spec.get('title', 'Saptri Report')}  |  Saptri Research"
        hdr.alignment = WD_ALIGN_PARAGRAPH.RIGHT
        for r in hdr.runs:
            r.font.size = Pt(8)
            r.font.color.rgb = RGBColor(0x64, 0x74, 0x8B)

        ftr = sec.footer.paragraphs[0]
        ftr.alignment = WD_ALIGN_PARAGRAPH.RIGHT
        date_str = str(spec.get("date") or "")
        if date_str:
            r0 = ftr.add_run(f"{date_str}  ·  Page ")
            r0.font.size = Pt(8)
            r0.font.color.rgb = RGBColor(0x64, 0x74, 0x8B)
        else:
            r0 = ftr.add_run("Page ")
            r0.font.size = Pt(8)
            r0.font.color.rgb = RGBColor(0x64, 0x74, 0x8B)
        _add_page_number_field(ftr, "PAGE")
        r_mid = ftr.add_run(" of ")
        r_mid.font.size = Pt(8)
        r_mid.font.color.rgb = RGBColor(0x64, 0x74, 0x8B)
        _add_page_number_field(ftr, "NUMPAGES")

    normal = doc.styles["Normal"]
    normal.font.name = "Calibri"
    normal.font.size = Pt(10)
    normal.font.color.rgb = RGBColor(0x1A, 0x20, 0x2C)

    # Cover / Header
    eyebrow = doc.add_paragraph()
    er = eyebrow.add_run(f"{spec.get('author', 'Saptri Research')}  ·  {spec.get('date', '')}".upper())
    er.font.size = Pt(8.5)
    er.font.bold = True
    er.font.color.rgb = RGBColor(0x3B, 0x5B, 0xDB)
    eyebrow.paragraph_format.space_after = Pt(2)

    title_p = doc.add_heading(str(spec.get("title") or "Research Report"), level=0)
    for r in title_p.runs:
        r.font.color.rgb = RGBColor(0x1A, 0x20, 0x2C)
        r.font.size = Pt(22)

    subtitle = str(spec.get("subtitle") or "").strip()
    if subtitle:
        sp = doc.add_paragraph(subtitle)
        for r in sp.runs:
            r.font.size = Pt(11.5)
            r.font.color.rgb = RGBColor(0x4A, 0x55, 0x68)

    def add_callout(title_txt: str, body_txt: str, fill: str, border_hex: str) -> None:
        t = doc.add_table(rows=1, cols=1)
        t.alignment = WD_TABLE_ALIGNMENT.CENTER
        cell = t.cell(0, 0)
        _set_cell_shading(cell, fill)
        tcPr = cell._tc.get_or_add_tcPr()
        tcPr.append(
            parse_xml(
                f'<w:tcBorders {nsdecls("w")}>'
                f'<w:left w:val="single" w:sz="24" w:color="{border_hex}"/>'
                f'<w:top w:val="none"/><w:right w:val="none"/><w:bottom w:val="none"/>'
                f"</w:tcBorders>"
            )
        )
        p = cell.paragraphs[0]
        p.paragraph_format.space_before = Pt(4)
        p.paragraph_format.space_after = Pt(4)
        rt = p.add_run(title_txt.upper() + "\n")
        rt.font.size = Pt(8.5)
        rt.font.bold = True
        rt.font.color.rgb = RGBColor.from_string(border_hex)
        rb = p.add_run(body_txt)
        rb.font.size = Pt(9.5)
        spacer = doc.add_paragraph()
        spacer.paragraph_format.space_after = Pt(4)

    exec_summary = str(spec.get("executive_summary") or "").strip()
    if exec_summary:
        add_callout("Executive Summary", exec_summary, "EEF2FF", "3B5BDB")

    fig_counter = 0
    for idx, block in enumerate(spec.get("sections") or []):
        btype = str(block.get("type") or "").lower()
        if btype == "heading":
            lvl = max(1, min(3, int(block.get("level") or 2)))
            h = doc.add_heading(str(block.get("text") or ""), level=lvl)
            h.paragraph_format.keep_with_next = True
            for r in h.runs:
                r.font.color.rgb = RGBColor(0x3B, 0x5B, 0xDB) if lvl == 3 else RGBColor(0x1A, 0x20, 0x2C)
        elif btype == "paragraph":
            p = doc.add_paragraph(str(block.get("text") or ""))
            p.paragraph_format.space_after = Pt(6)
        elif btype == "bullets":
            for item in block.get("items") or []:
                doc.add_paragraph(str(item), style="List Bullet")
        elif btype == "numbered_list":
            for item in block.get("items") or []:
                doc.add_paragraph(str(item), style="List Number")
        elif btype == "quote":
            p = doc.add_paragraph()
            p.paragraph_format.left_indent = Inches(0.35)
            r = p.add_run(str(block.get("text") or ""))
            r.italic = True
            r.font.color.rgb = RGBColor(0x4A, 0x55, 0x68)
            attr = str(block.get("attribution") or "").strip()
            if attr:
                ra = p.add_run(f"\n— {attr}")
                ra.font.size = Pt(8.5)
                ra.font.color.rgb = RGBColor(0x64, 0x74, 0x8B)
        elif btype == "callout":
            kind = str(block.get("kind") or "info").lower()
            palette = {
                "info": ("EFF6FF", "2563EB"),
                "warning": ("FFFBEB", "D97706"),
                "takeaway": ("ECFDF5", "059669"),
            }
            fill, border = palette.get(kind, palette["info"])
            add_callout(
                str(block.get("title") or kind.title()),
                str(block.get("body") or block.get("text") or ""),
                fill,
                border,
            )
        elif btype == "table":
            headers = block.get("headers") or []
            rows = block.get("rows") or []
            aligns = block.get("alignments") or []
            caption = str(block.get("caption") or "").strip()
            if caption:
                cp = doc.add_paragraph()
                cp.paragraph_format.keep_with_next = True
                cr = cp.add_run(caption)
                cr.font.bold = True
                cr.font.size = Pt(9)
                cr.font.color.rgb = RGBColor(0x4A, 0x55, 0x68)
            if headers:
                tbl = doc.add_table(rows=1 + len(rows), cols=len(headers))
                tbl.alignment = WD_TABLE_ALIGNMENT.CENTER
                tbl.style = "Table Grid"
                align_map = {
                    "left": WD_ALIGN_PARAGRAPH.LEFT,
                    "center": WD_ALIGN_PARAGRAPH.CENTER,
                    "right": WD_ALIGN_PARAGRAPH.RIGHT,
                }
                for c, htext in enumerate(headers):
                    cell = tbl.cell(0, c)
                    _set_cell_shading(cell, "1E293B")
                    p = cell.paragraphs[0]
                    if c < len(aligns):
                        p.alignment = align_map.get(str(aligns[c]).lower(), WD_ALIGN_PARAGRAPH.LEFT)
                    r = p.add_run(str(htext))
                    r.font.bold = True
                    r.font.size = Pt(9)
                    r.font.color.rgb = RGBColor(0xFF, 0xFF, 0xFF)
                for r_idx, row in enumerate(rows):
                    for c in range(len(headers)):
                        val = row[c] if c < len(row) else ""
                        cell = tbl.cell(r_idx + 1, c)
                        if r_idx % 2 == 1:
                            _set_cell_shading(cell, "F7FAFC")
                        p = cell.paragraphs[0]
                        if c < len(aligns):
                            p.alignment = align_map.get(str(aligns[c]).lower(), WD_ALIGN_PARAGRAPH.LEFT)
                        rr = p.add_run(str(val))
                        rr.font.size = Pt(9)
                sp = doc.add_paragraph()
                sp.paragraph_format.space_after = Pt(4)
        elif btype in {"figure", "chart"}:
            fig_counter += 1
            if idx in rendered_figs:
                png_bytes, ftitle = rendered_figs[idx]
                p_img = doc.add_paragraph()
                p_img.alignment = WD_ALIGN_PARAGRAPH.CENTER
                p_img.paragraph_format.keep_with_next = True
                p_img.add_run().add_picture(io.BytesIO(png_bytes), width=Inches(6.2))
                cap = doc.add_paragraph()
                cap.alignment = WD_ALIGN_PARAGRAPH.CENTER
                cap.paragraph_format.space_after = Pt(8)
                rc1 = cap.add_run(f"Figure {fig_counter}: ")
                rc1.font.bold = True
                rc1.font.size = Pt(8.5)
                rc1.font.color.rgb = RGBColor(0x4A, 0x55, 0x68)
                rc2 = cap.add_run(str(block.get("caption") or ftitle))
                rc2.font.size = Pt(8.5)
                rc2.font.color.rgb = RGBColor(0x4A, 0x55, 0x68)
        elif btype == "page_break":
            doc.add_page_break()

    sources = spec.get("sources") or []
    if sources:
        doc.add_heading("Sources & References", level=2)
        for i, src in enumerate(sources, 1):
            tag = str(src.get("id") or f"S{i}")
            stitle = html.unescape(str(src.get("title") or src.get("url") or "Source"))
            surl = str(src.get("url") or "")
            p = doc.add_paragraph()
            p.paragraph_format.space_after = Pt(3)
            rt = p.add_run(f"[{tag}] ")
            rt.font.bold = True
            rt.font.color.rgb = RGBColor(0x3B, 0x5B, 0xDB)
            rs = p.add_run(stitle)
            rs.font.bold = True
            if surl:
                ru = p.add_run(f" — {surl}")
                ru.font.size = Pt(8.5)
                ru.font.color.rgb = RGBColor(0x64, 0x74, 0x8B)

    doc.save(str(out_path))


def write_markdown(
    spec: dict[str, Any],
    saved_fig_relpaths: dict[int, tuple[str, str]],
    out_path: Path,
) -> None:
    lines: list[str] = []
    lines.append(f"# {spec.get('title') or 'Research Report'}")
    subtitle = str(spec.get("subtitle") or "").strip()
    if subtitle:
        lines.append(f"*{subtitle}*")
    meta = [str(spec.get("author") or "Saptri Research")]
    if spec.get("date"):
        meta.append(str(spec["date"]))
    lines.append(f"\n**{' · '.join(meta)}**\n")

    exec_summary = str(spec.get("executive_summary") or "").strip()
    if exec_summary:
        lines.append("> **Executive Summary**\n> " + exec_summary.replace("\n", "\n> ") + "\n")

    fig_counter = 0
    for idx, block in enumerate(spec.get("sections") or []):
        btype = str(block.get("type") or "").lower()
        if btype == "heading":
            lvl = max(1, min(3, int(block.get("level") or 2)))
            lines.append(f"\n{'#' * lvl} {block.get('text', '')}\n")
        elif btype == "paragraph":
            lines.append(f"{block.get('text', '')}\n")
        elif btype == "bullets":
            for item in block.get("items") or []:
                lines.append(f"- {item}")
            lines.append("")
        elif btype == "numbered_list":
            for i, item in enumerate(block.get("items") or [], 1):
                lines.append(f"{i}. {item}")
            lines.append("")
        elif btype == "quote":
            lines.append(f"> {block.get('text', '')}")
            if block.get("attribution"):
                lines.append(f"> — *{block['attribution']}*")
            lines.append("")
        elif btype == "callout":
            ctitle = block.get("title") or str(block.get("kind") or "Note").title()
            body = block.get("body") or block.get("text") or ""
            lines.append(f"> **{ctitle}:** {body}\n")
        elif btype == "table":
            headers = block.get("headers") or []
            rows = block.get("rows") or []
            aligns = block.get("alignments") or []
            if block.get("caption"):
                lines.append(f"**{block['caption']}**\n")
            if headers:
                lines.append("| " + " | ".join(str(h) for h in headers) + " |")
                sep = []
                for c in range(len(headers)):
                    a = str(aligns[c]).lower() if c < len(aligns) else "left"
                    sep.append(":---:" if a == "center" else ("---:" if a == "right" else "---"))
                lines.append("| " + " | ".join(sep) + " |")
                for row in rows:
                    vals = [str(row[c]) if c < len(row) else "" for c in range(len(headers))]
                    lines.append("| " + " | ".join(vals) + " |")
                lines.append("")
        elif btype in {"figure", "chart"}:
            fig_counter += 1
            if idx in saved_fig_relpaths:
                rel, ftitle = saved_fig_relpaths[idx]
                cap = str(block.get("caption") or ftitle)
                lines.append(f"![Figure {fig_counter}: {ftitle}]({rel})")
                lines.append(f"*Figure {fig_counter}: {cap}*\n")
        elif btype == "page_break":
            lines.append("\n---\n")

    sources = spec.get("sources") or []
    if sources:
        lines.append("\n## Sources & References\n")
        for i, src in enumerate(sources, 1):
            tag = str(src.get("id") or f"S{i}")
            stitle = html.unescape(str(src.get("title") or src.get("url") or "Source"))
            surl = str(src.get("url") or "")
            lines.append(f"- **[{tag}]** {stitle}" + (f" — {surl}" if surl else ""))
        lines.append("")

    out_path.write_text("\n".join(lines), encoding="utf-8")


def main() -> int:
    try:
        raw = sys.stdin.read()
        spec = json.loads(raw)
    except Exception as exc:
        print(json.dumps({"ok": False, "error": f"Invalid JSON input: {exc}"}))
        return 1

    output_dir = Path(spec.get("output_dir") or "reports").resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    stem = sanitize_stem(str(spec.get("filename") or spec.get("title") or "saptri-report"))

    raw_formats = spec.get("formats") or []
    if isinstance(raw_formats, str):
        raw_formats = [raw_formats]
    formats = [str(f).lower().lstrip(".") for f in raw_formats if str(f).strip()]
    if not formats:
        ext = Path(str(spec.get("filename") or "")).suffix.lower().lstrip(".")
        formats = [ext] if ext in {"pdf", "docx", "md"} else ["pdf"]

    # Render figures once and reuse across all formats
    rendered_figs: dict[int, tuple[bytes, str]] = {}
    saved_fig_relpaths: dict[int, tuple[str, str]] = {}
    saved_figures_meta: list[dict[str, Any]] = []
    fig_counter = 0
    for idx, block in enumerate(spec.get("sections") or []):
        btype = str(block.get("type") or "").lower()
        if btype in {"figure", "chart"}:
            fig_counter += 1
            try:
                png_bytes, ftitle = render_figure_png(block, fig_counter)
            except Exception as exc:
                print(json.dumps({"ok": False, "error": f"Figure {fig_counter} failed: {exc}"}))
                return 1
            rendered_figs[idx] = (png_bytes, ftitle)
            if "md" in formats:
                fig_dir = output_dir / "figures"
                fig_dir.mkdir(parents=True, exist_ok=True)
                fig_name = f"{stem}_fig{fig_counter}.png"
                fig_path = fig_dir / fig_name
                fig_path.write_bytes(png_bytes)
                rel = f"figures/{fig_name}"
                saved_fig_relpaths[idx] = (rel, ftitle)
                saved_figures_meta.append({"path": str(fig_path), "bytes": len(png_bytes)})

    files_out: list[dict[str, Any]] = []
    errors: list[str] = []
    for fmt in formats:
        out_path = output_dir / f"{stem}.{fmt}"
        try:
            if fmt == "pdf":
                write_pdf(spec, rendered_figs, out_path)
            elif fmt == "docx":
                write_docx(spec, rendered_figs, out_path)
            elif fmt == "md":
                write_markdown(spec, saved_fig_relpaths, out_path)
            else:
                errors.append(f"Unsupported format: {fmt}")
                continue
            files_out.append(
                {
                    "format": fmt,
                    "path": str(out_path),
                    "bytes": out_path.stat().st_size,
                }
            )
        except Exception as exc:
            errors.append(f"{fmt}: {exc}")

    ok = len(files_out) > 0 and not errors
    print(
        json.dumps(
            {
                "ok": ok,
                "files": files_out,
                "figures": saved_figures_meta,
                "errors": errors,
            }
        )
    )
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
