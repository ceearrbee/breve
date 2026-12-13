# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Set or drop the commit of the git source of a Flatpak manifest.

pin.py MANIFEST [COMMIT]: with COMMIT, set it beside the tag; with none, drop
a commit that belongs to an earlier tag. The rest of the file keeps its form.
"""

import re
import sys

TAG = re.compile(r'^(?P<indent>\s*)"tag": "[^"]*"(?P<comma>,?)$')
COMMIT = re.compile(r'^\s*"commit": "[^"]*",?$')


def main() -> int:
    path = sys.argv[1]
    commit = sys.argv[2] if len(sys.argv) > 2 else None
    if commit is not None and not re.fullmatch(r"[0-9a-f]{40}", commit):
        print(f"not a full commit hash: {commit}", file=sys.stderr)
        return 1
    with open(path, encoding="utf-8") as file:
        lines = []
        for line in file.read().split("\n"):
            if COMMIT.match(line):
                # The commit was the last key: the key before it is last now.
                if not line.rstrip().endswith(",") and lines:
                    lines[-1] = lines[-1].rstrip().removesuffix(",")
                continue
            lines.append(line)
    out = []
    for at, line in enumerate(lines):
        found = TAG.match(line)
        if found and commit is not None:
            # The tag was the last key where the next line closes the object.
            last = at + 1 < len(lines) and lines[at + 1].strip().startswith("}")
            out.append(line if found["comma"] else line + ",")
            out.append(f'{found["indent"]}"commit": "{commit}"' + ("" if last else ","))
            continue
        out.append(line)
    with open(path, "w", encoding="utf-8") as file:
        file.write("\n".join(out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
