#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Serve the web site on 127.0.0.1 while you edit it.

Pages come from site/ as they are on disk, with the edits that the string
editor holds laid over them (_site/.live-edits.json, written on each change
to a phrase of the site, saved or not). The stylesheet, the script and the
pictures come from site/ too; the pictures that other renderers draw come
from _site/, which build-aux/site.sh assembles at the start. A page reloads
itself when a file of site/ or the edits change. Only this server adds the
reload; the published site has none.

    python3 build-aux/site-live.py [port]
"""

import html
import http.server
import json
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SITE = ROOT / "site"
BUILT = ROOT / "_site"
LIVE = BUILT / ".live-edits.json"

RELOAD = """<script>
(function () {
  var seen = null;
  setInterval(function () {
    fetch('/__version', { cache: 'no-store' }).then(function (r) { return r.text(); })
      .then(function (v) { if (seen === null) seen = v; else if (v !== seen) location.reload(); })
      .catch(function (e) { console.debug('Breve live: no answer from the server', e); });
  }, 700);
})();
</script>
"""


def text_escape(text):
    """The text of an element as the pages write it.

    >>> text_escape('Tabs & <windows>')
    'Tabs &amp; &lt;windows&gt;'
    """
    return html.escape(text, quote=False)


def attribute_escape(text):
    """An attribute value in double quotes.

    >>> attribute_escape('Say "hi" & go')
    'Say &quot;hi&quot; &amp; go'
    """
    return text_escape(text).replace('"', "&quot;")


def overlay(page, edits):
    """The page with each edit in place of the text it replaces: the text of an
    element, over lines or not, and an attribute value.

    >>> page = '<h1 data-s="">Get\\n  Breve</h1><img alt="Get Breve" />'
    >>> overlay(page, [["Get Breve", "Download & Go"]])
    '<h1 data-s="">Download &amp; Go</h1><img alt="Download &amp; Go" />'
    >>> overlay('<p>Plain</p>', [])
    '<p>Plain</p>'
    """
    for old, new in edits:
        words = text_escape(old).split()
        if not words:
            continue
        element = re.compile(r"(>\s*)" + r"\s+".join(map(re.escape, words)) + r"(\s*<)")
        page = element.sub(lambda m: m.group(1) + text_escape(new) + m.group(2), page)
        page = page.replace(
            '="' + attribute_escape(old) + '"', '="' + attribute_escape(new) + '"'
        )
    return page


def read_edits():
    try:
        edits = json.loads(LIVE.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return []
    return [pair for pair in edits if isinstance(pair, list) and len(pair) == 2]


def version():
    """A token that changes when a file of site/ or the edits change."""
    stamps = []
    for folder in (SITE,):
        for path in folder.rglob("*"):
            if path.is_file():
                stamps.append(f"{path}:{path.stat().st_mtime_ns}")
    if LIVE.exists():
        stamps.append(f"{LIVE}:{LIVE.stat().st_mtime_ns}")
    return str(hash("|".join(sorted(stamps))))


def inside(base, relative):
    """The file `relative` under `base`, or None when it leaves `base`.

    >>> inside(Path('/a/site'), 'x/../../etc/passwd') is None
    True
    >>> inside(Path('/a/site'), 'pictures/tour.png')
    PosixPath('/a/site/pictures/tour.png')
    """
    path = (base / relative).resolve()
    return path if path == base.resolve() or base.resolve() in path.parents else None


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        route = self.path.split("?", 1)[0].split("#", 1)[0]
        if route == "/__version":
            return self.send(200, "text/plain", version().encode())
        relative = route.lstrip("/") or "index.html"
        if relative.endswith("/"):
            relative += "index.html"
        for base in (SITE, BUILT):
            path = inside(base, relative)
            if path is not None and path.is_file():
                break
        else:
            return self.send(404, "text/plain", b"Not found")
        if path.suffix == ".html":
            page = overlay(path.read_text(encoding="utf-8"), read_edits())
            page = page.replace("</body>", RELOAD + "</body>", 1)
            return self.send(200, "text/html; charset=utf-8", page.encode())
        kinds = {".css": "text/css", ".js": "text/javascript", ".svg": "image/svg+xml",
                 ".png": "image/png", ".xml": "application/rss+xml", ".jpg": "image/jpeg"}
        self.send(200, kinds.get(path.suffix, "application/octet-stream"), path.read_bytes())

    def send(self, status, kind, body):
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


def main():
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8000
    subprocess.run(["sh", str(ROOT / "build-aux" / "site.sh"), str(BUILT)], check=True,
                   stdout=subprocess.DEVNULL, env={**os.environ, "BREVE_SITE_DRAFTS": "1"})
    server = http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler)
    print(f"Breve web site, live: http://127.0.0.1:{port}/  (Ctrl+C stops it)")
    print("Edit a phrase of the site in `just strings-edit`; the page follows as you type.")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        # Ctrl+C is how the server stops: close the socket and end with success.
        server.server_close()
        return 0
    return 0


if __name__ == "__main__":
    os.chdir(ROOT)
    sys.exit(main())
