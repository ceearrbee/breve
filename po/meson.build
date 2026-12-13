# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later

# The 'glib' preset registers the GLib/`_()` keywords for Blueprint. Add the gettext-rs call forms
# (`gettext`/`pgettext`/`ngettext`) so strings wrapped in the Rust sources are extracted too. `N_`
# is the marker defined in `src/support/i18n.rs`, for a literal in a table that is translated when
# it is displayed.
i18n.gettext(
  meson.project_name(),
  preset: 'glib',
  args: [
    '--keyword=gettext',
    '--keyword=N_',
    '--keyword=pgettext:1c,2',
    '--keyword=ngettext:1,2',
    '--keyword=npgettext:1c,2,3',
  ],
)

subdir('wording')
