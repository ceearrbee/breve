# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later

msgfmt = find_program('msgfmt')
foreach set : wording_sets
  custom_target(
    'wording-' + set,
    input: meson.current_source_dir() / '..' / '..' / set + '.po',
    output: meson.project_name() + '-' + set + '.mo',
    command: [msgfmt, '--check', '--output-file', '@OUTPUT@', '@INPUT@'],
    build_by_default: true,
    install: true,
    install_dir: pkgdatadir / 'wording' / 'en' / 'LC_MESSAGES',
  )
endforeach
