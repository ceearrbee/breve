#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Write manual/search.json from the manual's pages, for the search field of site.js.

One entry for each page and each section: its address, its title, the page title and its text.

    python3 build-aux/manual-search.py _site/manual
"""

import json
import sys
from html.parser import HTMLParser
from pathlib import Path


class Page(HTMLParser):
    """The sections of one page of yelp-build output, in reading order."""

    def __init__(self):
        super().__init__()
        self.entries = [{"id": "", "title": "", "text": []}]
        self.depth = 0
        self.skip = 0
        self.in_title = False
        self.in_article = False

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if tag == "article":
            self.in_article = True
        if not self.in_article:
            return
        if tag in ("script", "style", "aside", "nav"):
            self.skip += 1
        if tag == "section" and attrs.get("id"):
            self.entries.append({"id": attrs["id"], "title": "", "text": []})
        if tag in ("h1", "h2", "h3"):
            self.in_title = True

    def handle_endtag(self, tag):
        if tag == "article":
            self.in_article = False
        if tag in ("script", "style", "aside", "nav") and self.skip:
            self.skip -= 1
        if tag in ("h1", "h2", "h3"):
            self.in_title = False

    def handle_data(self, data):
        if not self.in_article or self.skip:
            return
        entry = self.entries[-1]
        if self.in_title and not entry["title"]:
            entry["title"] = data.strip()
        else:
            entry["text"].append(data)


def entries(path):
    """The search entries of one page.

    >>> p = Page(); p.feed('<article><h1>Home</h1><p>One page.</p><section id="a"><h2>A</h2><p>x</p></section></article>')
    >>> [(e["id"], e["title"], " ".join("".join(e["text"]).split())) for e in p.entries]
    [('', 'Home', 'One page.'), ('a', 'A', 'x')]
    """
    page = Page()
    page.feed(path.read_text(encoding="utf-8"))
    title = page.entries[0]["title"]
    for entry in page.entries:
        text = " ".join("".join(entry["text"]).split())
        if not text and not entry["title"]:
            continue
        url = path.name + ("#" + entry["id"] if entry["id"] else "")
        yield {"url": url, "page": title, "title": entry["title"] or title, "text": text}


def main():
    folder = Path(sys.argv[1])
    index = [e for page in sorted(folder.glob("*.html")) for e in entries(page)]
    (folder / "search.json").write_text(json.dumps(index, ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    main()
