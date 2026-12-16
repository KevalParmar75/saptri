"""Isolated Scrapling crawl & search worker for Saptri.

Communicates over newline-delimited JSON on stdin/stdout so the Rust
orchestrator stays strictly decoupled from Python and can swap this
worker for another implementation (e.g. Crawlee or Obscura) without core changes.
"""

from __future__ import annotations

import json
import sys
from typing import Any
from urllib.parse import parse_qs, quote_plus, unquote, urljoin, urlparse

MAX_BODY_BYTES = 2 * 1024 * 1024  # 2 MB cap to guard against oversized pages

INTERACTIVE_CAPTCHA_MARKERS = (
    "select all squares",
    "verify you are human",
    "complete the following challenge",
    "cf-turnstile",
    "g-recaptcha",
    "hcaptcha",
)

SOFT_CHALLENGE_MARKERS = (
    "bots use duckduckgo too",
    "enable javascript and cookies to continue",
    "cf-browser-verification",
    "just a moment...",
)


def _configure_utf8_stdio() -> None:
    """Prevent Windows cp1252 stdio encoding crashes or corrupted UTF-8 bytes."""
    for stream in (sys.stdin, sys.stdout, sys.stderr):
        reconfigure = getattr(stream, "reconfigure", None)
        if callable(reconfigure):
            try:
                reconfigure(encoding="utf-8", errors="replace")
            except Exception:
                pass


def _sanitize_str(value: Any) -> str:
    if not isinstance(value, str):
        value = str(value)
    return value.encode("utf-8", errors="replace").decode("utf-8", errors="replace")


def _sanitize_obj(obj: Any) -> Any:
    if isinstance(obj, str):
        return _sanitize_str(obj)
    if isinstance(obj, list):
        return [_sanitize_obj(item) for item in obj]
    if isinstance(obj, dict):
        return {_sanitize_str(k): _sanitize_obj(v) for k, v in obj.items()}
    return obj


def _import_scrapling():
    import scrapling
    from scrapling.fetchers import Fetcher

    try:
        from scrapling.fetchers import StealthyFetcher
    except Exception:
        StealthyFetcher = None

    return scrapling, Fetcher, StealthyFetcher


def _clean_ddg_url(href: str) -> str:
    if href.startswith("//"):
        href = "https:" + href
    parsed = urlparse(href)
    if "duckduckgo.com" in parsed.netloc and parsed.path.startswith("/l/"):
        qs = parse_qs(parsed.query)
        if "uddg" in qs and qs["uddg"]:
            return unquote(qs["uddg"][0])
    return href


def _has_interactive_captcha(text_lower: str) -> bool:
    return any(marker in text_lower for marker in INTERACTIVE_CAPTCHA_MARKERS)


def _detect_challenge(status: int, text_lower: str) -> str | None:
    if status == 429:
        return "rate_limited"
    if status in (401, 403):
        return "auth_failed"
    if status == 202 or _has_interactive_captcha(text_lower) or any(
        marker in text_lower for marker in SOFT_CHALLENGE_MARKERS
    ):
        return "rate_limited"
    return None


def _is_spa_shell(raw_html_lower: str, extracted_text: str) -> bool:
    if len(extracted_text.strip()) >= 140:
        return False
    return (
        'id="root"' in raw_html_lower
        or 'id="__next"' in raw_html_lower
        or 'id="app"' in raw_html_lower
        or "enable javascript" in raw_html_lower
    )


def _extract_attr(page: Any, selector: str, attr: str) -> str | None:
    try:
        for el in page.css(selector):
            val = el.attrib.get(attr, "")
            if isinstance(val, str) and val.strip():
                return _sanitize_str(val.strip())
    except Exception:
        pass
    return None


def _extract_page_text(page: Any, selector: str | None) -> tuple[str, bool, list[str]]:
    partial = False
    warnings: list[str] = []
    target_node = None
    if selector:
        matches = page.css(str(selector))
        if matches:
            target_node = matches[0]
        else:
            partial = True
            warnings.append(f"selector '{selector}' matched no nodes; using fallback container")
    if target_node is None:
        for candidate in ("main", "article", "body"):
            matches = page.css(candidate)
            if matches:
                target_node = matches[0]
                break
    if target_node is None:
        target_node = page

    text = _sanitize_str(
        target_node.get_all_text(
            separator="\n",
            strip=True,
            ignore_tags=("script", "style", "noscript", "svg"),
        )
    )
    return text, partial, warnings


def handle_health() -> dict[str, Any]:
    scrapling, _, stealth = _import_scrapling()
    return {
        "ok": True,
        "worker": "scrapling",
        "version": getattr(scrapling, "__version__", "unknown"),
        "stealth_available": stealth is not None,
    }


def handle_fetch(req: dict[str, Any]) -> dict[str, Any]:
    url = str(req.get("url", "")).strip()
    if not url:
        return {"ok": False, "error_kind": "invalid_url", "error": "missing 'url'"}

    parsed = urlparse(url)
    if parsed.scheme not in ("http", "https") or not parsed.netloc:
        return {
            "ok": False,
            "error_kind": "invalid_url",
            "error": f"invalid HTTP/HTTPS URL '{url}'",
        }

    mode = str(req.get("mode", "fast")).strip().lower()
    selector = req.get("selector")
    timeout = int(req.get("timeout", 25))

    _, Fetcher, StealthyFetcher = _import_scrapling()

    if mode == "stealth" and StealthyFetcher is not None:
        page = StealthyFetcher.fetch(url, headless=True, network_idle=True)
    else:
        page = Fetcher.get(url, timeout=timeout, stealthy_headers=True)

    status = int(getattr(page, "status", 200) or 200)
    final_url = _sanitize_str(getattr(page, "url", url) or url)

    raw_body = getattr(page, "body", b"")
    raw_html_str = (
        raw_body.decode("utf-8", errors="replace")
        if isinstance(raw_body, (bytes, bytearray))
        else _sanitize_str(raw_body)
    )

    partial = False
    warnings: list[str] = []
    if isinstance(raw_body, (bytes, bytearray)) and len(raw_body) > MAX_BODY_BYTES:
        partial = True
        warnings.append(f"response body truncated at {MAX_BODY_BYTES} bytes")

    # Auto-escalate thin JS SPA shells to StealthyFetcher when available
    if mode == "fast" and StealthyFetcher is not None and status < 400:
        try:
            fast_text, _, _ = _extract_page_text(page, selector)
        except Exception:
            fast_text = ""
        if _is_spa_shell(raw_html_str.lower(), fast_text):
            try:
                stealth_page = StealthyFetcher.fetch(final_url, headless=True, network_idle=True)
                if int(getattr(stealth_page, "status", 200) or 200) < 400:
                    page = stealth_page
                    status = int(getattr(page, "status", 200) or 200)
                    final_url = _sanitize_str(getattr(page, "url", final_url) or final_url)
                    warnings.append("auto-escalated to StealthyFetcher for JS-rendered page")
            except Exception as exc:
                warnings.append(f"stealth escalation skipped: {exc}")

    title = ""
    try:
        title_nodes = page.css("title::text").getall()
        if title_nodes:
            title = " ".join(_sanitize_str(t).strip() for t in title_nodes if t and str(t).strip()).strip()
    except Exception:
        pass
    if not title:
        title = final_url

    description = (
        _extract_attr(page, 'meta[name="description"]', "content")
        or _extract_attr(page, 'meta[property="og:description"]', "content")
    )
    raw_canonical = _extract_attr(page, 'link[rel="canonical"]', "href")
    canonical_url = urljoin(final_url, raw_canonical) if raw_canonical else None

    if status >= 400:
        kind = (
            "rate_limited"
            if status == 429
            else ("auth_failed" if status in (401, 403) else "http_error")
        )
        return {
            "ok": False,
            "error_kind": kind,
            "status": status,
            "requested_url": url,
            "url": final_url,
            "canonical_url": canonical_url,
            "title": title,
            "error": f"HTTP {status} fetching {final_url}",
        }

    headings: list[str] = []
    try:
        for h in page.css("h1, h2, h3"):
            ht = _sanitize_str(h.get_all_text(separator=" ", strip=True))
            if ht and ht not in headings:
                headings.append(ht[:160])
            if len(headings) >= 20:
                break
    except Exception:
        partial = True
        warnings.append("partial failure extracting headings")

    text = ""
    try:
        text, p2, w2 = _extract_page_text(page, selector)
        if p2:
            partial = True
        warnings.extend(w2)
    except Exception as exc:
        partial = True
        warnings.append(f"partial text extraction fallback: {exc}")
        text = _sanitize_str(raw_html_str[:16000])

    challenge = _detect_challenge(status, text.lower())
    if challenge is not None:
        return {
            "ok": False,
            "error_kind": challenge,
            "status": status,
            "requested_url": url,
            "url": final_url,
            "canonical_url": canonical_url,
            "error": f"Blocked by anti-bot or challenge page (HTTP {status})",
        }

    links: list[dict[str, str]] = []
    seen_urls: set[str] = set()
    try:
        for a in page.css("a[href]"):
            href = _sanitize_str(a.attrib.get("href", "")).strip()
            if not href or href.startswith("#") or href.startswith("javascript:"):
                continue
            abs_url = urljoin(final_url, href)
            if not abs_url.startswith(("http://", "https://")) or abs_url in seen_urls:
                continue
            seen_urls.add(abs_url)
            label = _sanitize_str(a.get_all_text(separator=" ", strip=True))
            links.append({"url": abs_url, "text": label[:120]})
            if len(links) >= 25:
                break
    except Exception:
        partial = True
        warnings.append("partial failure extracting links")

    return {
        "ok": True,
        "requested_url": url,
        "url": final_url,
        "canonical_url": canonical_url,
        "title": title,
        "description": description,
        "headings": headings,
        "text": text[:20000],
        "status": status,
        "links": links,
        "partial": partial,
        "warning": "; ".join(warnings) if warnings else None,
    }


def _parse_ddg_nodes(page: Any, max_results: int) -> list[dict[str, str]]:
    results: list[dict[str, str]] = []
    # HTML endpoint: .result / a.result__a
    for node in page.css(".result"):
        a = node.css("a.result__a")
        if not a:
            continue
        link_el = a[0]
        href = _clean_ddg_url(str(link_el.attrib.get("href", "")).strip())
        title = _sanitize_str(link_el.get_all_text(separator=" ", strip=True))
        snip_els = node.css(".result__snippet")
        snippet = _sanitize_str(snip_els[0].get_all_text(separator=" ", strip=True)) if snip_els else ""
        if href.startswith(("http://", "https://")) and title:
            results.append({"title": title, "url": href, "snippet": snippet[:400]})
        if len(results) >= max_results:
            return results
    # Lite / main fallback anchors
    for a in page.css("a.result-link, [data-testid='result-title-a']"):
        href = _clean_ddg_url(str(a.attrib.get("href", "")).strip())
        title = _sanitize_str(a.get_all_text(separator=" ", strip=True))
        if href.startswith(("http://", "https://")) and title and not any(r["url"] == href for r in results):
            results.append({"title": title, "url": href, "snippet": ""})
        if len(results) >= max_results:
            break
    return results


def _search_duckduckgo(Fetcher: Any, StealthyFetcher: Any, query: str, max_results: int) -> dict[str, Any]:
    last_status = 200
    last_err = ""

    # 1. Try POST /html/ (often avoids GET anti-bot blocks)
    try:
        page = Fetcher.post(
            "https://html.duckduckgo.com/html/",
            data={"q": query},
            timeout=20,
            stealthy_headers=True,
        )
        status = int(getattr(page, "status", 200) or 200)
        raw_text = _sanitize_str(page.get_all_text(separator=" ", strip=True)).lower()
        if status < 400 and status != 202 and not _detect_challenge(status, raw_text):
            hits = _parse_ddg_nodes(page, max_results)
            if hits:
                return {"ok": True, "engine": "duckduckgo", "status": status, "results": hits}
        else:
            last_status = status
            last_err = f"DuckDuckGo POST HTML returned HTTP {status} challenge"
    except Exception as exc:
        last_err = str(exc)

    # 2. Try Lite endpoint
    try:
        lite = Fetcher.get(
            "https://lite.duckduckgo.com/lite/",
            params={"q": query},
            timeout=20,
            stealthy_headers=True,
        )
        status = int(getattr(lite, "status", 200) or 200)
        raw_text = _sanitize_str(lite.get_all_text(separator=" ", strip=True)).lower()
        if status < 400 and status != 202 and not _detect_challenge(status, raw_text):
            hits = _parse_ddg_nodes(lite, max_results)
            if hits:
                return {"ok": True, "engine": "duckduckgo", "status": status, "results": hits}
        else:
            last_status = status
            last_err = f"DuckDuckGo Lite returned HTTP {status} challenge"
    except Exception as exc:
        last_err = str(exc)

    # 3. Single headless StealthyFetcher pass if no interactive CAPTCHA appeared
    if StealthyFetcher is not None and not _has_interactive_captcha(last_err.lower()):
        try:
            spage = StealthyFetcher.fetch(
                f"https://duckduckgo.com/?q={quote_plus(query)}&ia=web",
                headless=True,
                network_idle=True,
            )
            status = int(getattr(spage, "status", 200) or 200)
            raw_text = _sanitize_str(spage.get_all_text(separator=" ", strip=True)).lower()
            if _has_interactive_captcha(raw_text):
                return {
                    "ok": False,
                    "error_kind": "rate_limited",
                    "status": status,
                    "error": "DuckDuckGo presented an interactive CAPTCHA challenge",
                }
            if status < 400 and status != 202:
                hits = _parse_ddg_nodes(spage, max_results)
                if hits:
                    return {"ok": True, "engine": "duckduckgo", "status": status, "results": hits}
        except Exception as exc:
            last_err = f"{last_err}; stealth fallback error: {exc}"

    if last_err:
        return {
            "ok": False,
            "error_kind": "rate_limited",
            "status": last_status,
            "error": last_err,
        }
    return {"ok": True, "engine": "duckduckgo", "status": 200, "results": []}


def _parse_mojeek_nodes(page: Any, max_results: int) -> list[dict[str, str]]:
    results: list[dict[str, str]] = []
    for li in page.css("ul.results-standard li, .results li"):
        anchors = li.css("a.title, a.ob, h2 a")
        if not anchors:
            continue
        link_el = anchors[0]
        href = str(link_el.attrib.get("href", "")).strip()
        title = _sanitize_str(link_el.get_all_text(separator=" ", strip=True))
        snip_els = li.css("p.s")
        snippet = _sanitize_str(snip_els[0].get_all_text(separator=" ", strip=True)) if snip_els else ""
        if href.startswith(("http://", "https://")) and title and not any(r["url"] == href for r in results):
            results.append({"title": title, "url": href, "snippet": snippet[:400]})
        if len(results) >= max_results:
            break
    return results


def _search_mojeek(Fetcher: Any, query: str, max_results: int) -> dict[str, Any]:
    page = Fetcher.get(
        "https://www.mojeek.com/search",
        params={"q": query},
        timeout=20,
        stealthy_headers=True,
    )
    status = int(getattr(page, "status", 200) or 200)
    raw_text = _sanitize_str(page.get_all_text(separator=" ", strip=True)).lower()
    challenge = _detect_challenge(status, raw_text)
    if challenge is not None:
        return {
            "ok": False,
            "error_kind": challenge,
            "status": status,
            "error": f"Mojeek returned HTTP {status} challenge/rate limit",
        }
    if status >= 400:
        return {
            "ok": False,
            "error_kind": "provider_error",
            "status": status,
            "error": f"Mojeek returned HTTP {status}",
        }
    hits = _parse_mojeek_nodes(page, max_results)
    return {"ok": True, "engine": "mojeek", "status": status, "results": hits}


def _search_wikipedia(Fetcher: Any, query: str, max_results: int) -> dict[str, Any]:
    import urllib.request

    api_url = (
        "https://en.wikipedia.org/w/api.php?action=query&list=search&format=json"
        f"&srlimit={max_results}&srsearch={unquote(query).replace(' ', '%20')}"
    )
    try:
        req = urllib.request.Request(api_url, headers={"User-Agent": "ResearchOS-Worker/0.2"})
        with urllib.request.urlopen(req, timeout=15) as resp:
            status = resp.status
            data = json.loads(resp.read().decode("utf-8", errors="replace"))
    except Exception as exc:
        msg = str(exc)
        kind = "timeout" if "timed out" in msg.lower() else "provider_error"
        return {"ok": False, "error_kind": kind, "error": f"Wikipedia request failed: {msg}"}

    if status >= 400:
        return {"ok": False, "error_kind": "provider_error", "status": status, "error": f"HTTP {status}"}

    items = data.get("query", {}).get("search", [])
    results: list[dict[str, str]] = []
    for item in items[:max_results]:
        title = _sanitize_str(item.get("title", "")).strip()
        if not title:
            continue
        slug = title.replace(" ", "_")
        snippet = _sanitize_str(item.get("snippet", "")).replace('<span class="searchmatch">', "").replace("</span>", "")
        results.append(
            {
                "title": f"{title} — Wikipedia",
                "url": f"https://en.wikipedia.org/wiki/{slug}",
                "snippet": snippet[:400],
            }
        )
    return {"ok": True, "engine": "wikipedia", "status": status, "results": results}


def handle_search(req: dict[str, Any]) -> dict[str, Any]:
    query = str(req.get("query", "")).strip()
    if not query:
        return {"ok": False, "error_kind": "invalid_response", "error": "missing 'query'"}
    max_results = max(1, min(15, int(req.get("max_results", 5))))
    engine = str(req.get("engine", "duckduckgo")).strip().lower()

    _, Fetcher, StealthyFetcher = _import_scrapling()
    if engine == "wikipedia":
        return _search_wikipedia(Fetcher, query, max_results)
    if engine == "duckduckgo":
        return _search_duckduckgo(Fetcher, StealthyFetcher, query, max_results)
    if engine == "mojeek":
        return _search_mojeek(Fetcher, query, max_results)
    return {
        "ok": False,
        "error_kind": "provider_error",
        "error": f"unsupported search engine '{engine}'",
    }


def main() -> int:
    _configure_utf8_stdio()
    raw = sys.stdin.readline()
    if not raw or not raw.strip():
        print(json.dumps({"ok": False, "error_kind": "invalid_response", "error": "empty request"}))
        return 1

    try:
        req = json.loads(raw)
    except Exception as exc:
        print(json.dumps({"ok": False, "error_kind": "parse_error", "error": f"invalid JSON: {exc}"}))
        return 1

    action = str(req.get("action", "")).strip().lower()
    try:
        if action == "health":
            resp = handle_health()
        elif action == "fetch":
            resp = handle_fetch(req)
        elif action == "search":
            resp = handle_search(req)
        else:
            resp = {"ok": False, "error_kind": "provider_error", "error": f"unsupported action '{action}'"}
    except TimeoutError as exc:
        resp = {"ok": False, "error_kind": "timeout", "error": str(exc)}
    except Exception as exc:
        msg = _sanitize_str(exc)
        kind = "timeout" if "timeout" in msg.lower() else "provider_error"
        resp = {"ok": False, "error_kind": kind, "error": msg}

    safe_resp = _sanitize_obj(resp)
    print(json.dumps(safe_resp, ensure_ascii=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
