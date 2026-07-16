#!/usr/bin/env python3
"""Validate the multilingual project front page without external services."""

from __future__ import annotations

import html
import re
import struct
import sys
from pathlib import Path
from urllib.parse import unquote, urlparse


ROOT = Path(__file__).resolve().parents[1]
READMES = (
    Path("README.md"),
    Path("README.es.md"),
    Path("README.zh-CN.md"),
)
SCREENSHOTS = (
    Path("assets/screenshots/control-deck.png"),
    Path("assets/screenshots/route-catalog.png"),
    Path("assets/screenshots/api-console.png"),
)
LANGUAGE_LINKS = {
    Path("README.md"): ("README.es.md", "README.zh-CN.md"),
    Path("README.es.md"): ("README.md", "README.zh-CN.md"),
    Path("README.zh-CN.md"): ("README.md", "README.es.md"),
}

MARKDOWN_LINK = re.compile(r"!?\[[^\]]*\]\(([^)\s]+)(?:\s+[^)]*)?\)")
HTML_LINK = re.compile(r"(?:href|src)=[\"']([^\"']+)[\"']", re.IGNORECASE)
MOJIBAKE_MARKERS = ("\ufffd", "V茅spero", "鈹", "锛")


def fail(errors: list[str], message: str) -> None:
    errors.append(message)


def local_targets(text: str) -> set[str]:
    return set(MARKDOWN_LINK.findall(text)) | set(HTML_LINK.findall(text))


def check_local_link(readme: Path, raw_target: str, errors: list[str]) -> None:
    target = html.unescape(raw_target).strip()
    parsed = urlparse(target)
    if parsed.scheme or parsed.netloc or target.startswith(("#", "mailto:")):
        return

    path_text = unquote(target.split("#", 1)[0].split("?", 1)[0])
    if not path_text:
        return

    resolved = (ROOT / readme.parent / path_text).resolve()
    try:
        resolved.relative_to(ROOT)
    except ValueError:
        fail(errors, f"{readme}: local link escapes the repository: {target}")
        return
    if not resolved.exists():
        fail(errors, f"{readme}: broken local link: {target}")


def png_dimensions(path: Path) -> tuple[int, int]:
    data = path.read_bytes()
    if not data.startswith(b"\x89PNG\r\n\x1a\n") or len(data) < 24:
        raise ValueError("not a valid PNG")
    return struct.unpack(">II", data[16:24])


def main() -> int:
    errors: list[str] = []

    for relative in READMES:
        path = ROOT / relative
        try:
            text = path.read_text(encoding="utf-8", errors="strict")
        except (OSError, UnicodeError) as exc:
            fail(errors, f"{relative}: cannot read as strict UTF-8: {exc}")
            continue

        if "Véspero" not in text:
            fail(errors, f"{relative}: canonical accented project name is missing")
        for marker in MOJIBAKE_MARKERS:
            if marker in text:
                fail(errors, f"{relative}: possible mojibake marker found: {marker!r}")
        if text.count("```mermaid") != 1:
            fail(errors, f"{relative}: expected exactly one Mermaid architecture block")
        if len(re.findall(r"^## ", text, flags=re.MULTILINE)) < 8:
            fail(errors, f"{relative}: front page is missing expected section depth")

        for language_link in LANGUAGE_LINKS[relative]:
            if f'href="{language_link}"' not in text:
                fail(errors, f"{relative}: missing language link to {language_link}")
        for screenshot in SCREENSHOTS:
            if screenshot.as_posix() not in text:
                fail(errors, f"{relative}: missing screenshot {screenshot.as_posix()}")
        for target in sorted(local_targets(text)):
            check_local_link(relative, target, errors)

    for relative in SCREENSHOTS:
        path = ROOT / relative
        if not path.is_file():
            fail(errors, f"missing screenshot: {relative}")
            continue
        try:
            width, height = png_dimensions(path)
        except ValueError as exc:
            fail(errors, f"{relative}: {exc}")
            continue
        if width < 1200 or height < 700:
            fail(errors, f"{relative}: screenshot is too small ({width}x{height})")

    if errors:
        print("README validation failed:", file=sys.stderr)
        for error in errors:
            print(f"- {error}", file=sys.stderr)
        return 1

    print("README validation passed: 3 languages, 3 screenshots, local links, UTF-8, and Mermaid.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
