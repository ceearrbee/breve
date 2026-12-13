# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# The user help, written in Mallard, which `yelp` reads from `<datadir>/help/<locale>/<docid>/`. The
# application opens it as `help:breve`.
#
# This uses `install_data` instead of `gnome.yelp()`: the latter needs `itstool`, which pays off
# only when there is a locale to merge. `po/LINGUAS` is empty, so every page here is in the C locale
# and nothing needs merging. Switch to `gnome.yelp()` in the commit that adds the first translated
# page.

help_pages = files(
  'C/index.page',
  'C/getting-started.page',
  'C/window-tour.page',
  'C/buddy-list.page',
  'C/home.page',
  'C/conversations.page',
  'C/people.page',
  'C/notifications.page',
  'C/panels.page',
  'C/settings.page',
  'C/room-settings.page',
  'C/moderation.page',
  'C/account.page',
  'C/keyboard.page',
  'C/encryption.page',
  'C/rooms-spaces-threads.page',
  'C/composer.page',
  'C/media.page',
  'C/appearance.page',
  'C/privacy.page',
  'C/troubleshooting.page',
)

install_data(help_pages, install_dir: datadir / 'help' / 'C' / 'breve')
# The pictures, in light and in `dark/`. `just help-figures` draws them.
install_subdir('C/figures', install_dir: datadir / 'help' / 'C' / 'breve')

# Validate each page against the Mallard schema where yelp-tools is installed.
# `src/manual` also parses each page in its tests.
yelp_check = find_program('yelp-check', required: false)
if yelp_check.found()
  test('validate-help', yelp_check,
    args: ['validate'] + help_pages,
    workdir: meson.current_source_dir())
endif
