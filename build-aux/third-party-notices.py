#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later

"""Generate THIRD-PARTY-NOTICES from cargo metadata and LICENSES/."""

import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def rust_packages() -> list[dict]:
    out = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1"],
        cwd=ROOT,
        text=True,
    )
    meta = json.loads(out)
    workspace_ids = set(meta.get("workspace_members", []))
    packages = []
    for pkg in meta.get("packages", []):
        if pkg["id"] in workspace_ids:
            continue
        if pkg.get("source") is None:
            continue
        packages.append(pkg)
    packages.sort(key=lambda p: (p["name"].lower(), p["version"]))
    return packages


def main() -> int:
    packages = rust_packages()
    lines = [
        "Third-Party Software Notices for Breve",
        "======================================",
        "",
        "Breve is licensed under the GNU Affero General Public License v3.0 or later",
        "(AGPL-3.0-or-later). See LICENSES/AGPL-3.0-or-later.txt for the full text.",
        "",
        "Credits",
        "-------",
        "Breve is the work of its contributors:",
        "https://github.com/ceearrbee/Breve/graphs/contributors",
        "",
        "It builds on these projects and doesn't implement the Matrix protocol itself:",
        "- matrix-rust-sdk (Apache-2.0): sync, encryption and cross-signing.",
        "- vodozemac (Apache-2.0): Olm and Megolm cryptography.",
        "- GTK 4 and libadwaita (LGPL-2.1-or-later): widgets and GNOME patterns.",
        "- GStreamer (LGPL-2.1-or-later): sound, video and voice messages.",
        "- GtkSourceView and libspelling (LGPL-2.1-or-later): the composer and its",
        "  spellcheck.",
        "- WebKitGTK (LGPL-2.1-or-later): video players from other sites, and widgets.",
        "",
        "It learned from Fractal (GPL-3.0-or-later), the GNOME Matrix client, for its",
        "use of the SDK, encryption and Flatpak, and from Element X for trust marks and",
        "shared settings. GIF search uses KLIPY or GIPHY, whichever you select.",
        "",
        "Non-Rust Assets and Fonts",
        "-------------------------",
        "- Adwaita icons by the GNOME Project: CC-BY-SA-3.0 (LICENSES/CC-BY-SA-3.0.txt);",
        "  custom breve-*-symbolic.svg icons are AGPL-3.0-or-later.",
        "- Atkinson Hyperlegible by the Braille Institute and Selawik by Microsoft:",
        "  SIL Open Font License 1.1 (LICENSES/OFL-1.1.txt).",
        "- GIPHY attribution marks: LicenseRef-GIPHY-Attribution",
        "  (LICENSES/LicenseRef-GIPHY-Attribution.txt).",
        "- Binary bundles (Flatpak, AppImage, macOS, Windows) also ship system or",
        "  runtime libraries (GTK4, libadwaita, GLib, GStreamer, WebKitGTK, OpenH264,",
        "  SQLite, OpenSSL/rustls) under their respective upstream licenses.",
        "",
        f"Rust Dependencies ({len(packages)} crates from Cargo.lock)",
        "--------------------------------------------------",
    ]
    for pkg in packages:
        name = pkg["name"]
        version = pkg["version"]
        lic = pkg.get("license") or "See crate manifest"
        repo = pkg.get("repository") or pkg.get("homepage") or ""
        if repo:
            lines.append(f"- {name} {version} ({lic}) - {repo}")
        else:
            lines.append(f"- {name} {version} ({lic})")
    sys.stdout.write("\n".join(lines) + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
