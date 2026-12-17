#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
"""List each control of a running Breve that a screen reader cannot name.

Start Breve with `just run`, open the part to check, then run `just a11y-walk`.
The walk reads the accessibility tree of each Breve window that shows and prints
each control with no name: a screen reader says only its role there. The exit
status is 1 when it finds one.
"""

import sys

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402

# The roles that a user operates, so a screen reader must name them.
OPERATED = {
    Atspi.Role.PUSH_BUTTON,
    Atspi.Role.TOGGLE_BUTTON,
    Atspi.Role.CHECK_BOX,
    Atspi.Role.RADIO_BUTTON,
    Atspi.Role.MENU_ITEM,
    Atspi.Role.CHECK_MENU_ITEM,
    Atspi.Role.RADIO_MENU_ITEM,
    Atspi.Role.ENTRY,
    Atspi.Role.PASSWORD_TEXT,
    Atspi.Role.SLIDER,
    Atspi.Role.SPIN_BUTTON,
    Atspi.Role.LINK,
    Atspi.Role.COMBO_BOX,
    Atspi.Role.SWITCH,
}
# GTK names the AT-SPI application from the program name: the desktop ID of the profile.
NAMES = ("breve",)
PREFIX = "io.github.ceearrbee.breve"
DEEPEST = 80


def label(node):
    """The role and the name of `node`, for a path."""
    try:
        name = node.get_name() or ""
        return f"{node.get_role_name()}{f' {name!r}' if name else ''}"
    except GLib.Error:
        return "?"


def walk(node, path, found, depth=0):
    """Add to `found` each operated control under `node` that shows and has no name."""
    if depth > DEEPEST:
        return
    try:
        role = node.get_role()
        name = (node.get_name() or "").strip()
        description = (node.get_description() or "").strip()
        showing = node.get_state_set().contains(Atspi.StateType.SHOWING)
        children = node.get_child_count()
    except GLib.Error:
        return
    # The application node of GTK has no state: only the nodes under it show.
    if depth > 0 and not showing:
        return
    here = path + [label(node)]
    if role in OPERATED and not name and not description:
        found.append(" > ".join(here[-4:]))
    for index in range(children):
        try:
            child = node.get_child_at_index(index)
        except GLib.Error:
            continue
        if child is not None:
            walk(child, here, found, depth + 1)


def main():
    desktop = Atspi.get_desktop(0)
    apps = []
    for index in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(index)
        name = (app.get_name() or "").lower() if app is not None else ""
        if name in NAMES or name.startswith(PREFIX):
            apps.append(app)
    if not apps:
        print("Breve is not running. Start it with `just run`.", file=sys.stderr)
        return 2
    found = []
    for app in apps:
        walk(app, [], found)
    for line in found:
        print(line)
    print(f"{len(found)} controls with no name", file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
