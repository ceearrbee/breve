# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later

# Desktop entry (translated via po/, then validated).
desktop_file = i18n.merge_file(
  input: '@0@.desktop.in'.format(application_id),
  output: '@0@.desktop'.format(application_id),
  type: 'desktop',
  po_dir: meson.project_source_root() / 'po',
  install: true,
  install_dir: datadir / 'applications',
)
desktop_file_validate = find_program('desktop-file-validate', required: false)
if desktop_file_validate.found()
  test('validate-desktop', desktop_file_validate, args: [desktop_file])
endif

# The launcher runs `breve` itself, so a start opens the default profile. Login
# entries written by 0.2.0 still start Breve over D-Bus and need this file.
configure_file(
  input: '@0@.service.in'.format(application_id),
  output: '@0@.service'.format(application_id),
  configuration: {'app_id': application_id, 'bindir': bindir},
  install: true,
  install_dir: datadir / 'dbus-1' / 'services',
)

# AppStream metainfo (translated, then validated strictly).
metainfo_file = i18n.merge_file(
  input: '@0@.metainfo.xml.in'.format(application_id),
  output: '@0@.metainfo.xml'.format(application_id),
  po_dir: meson.project_source_root() / 'po',
  install: true,
  install_dir: datadir / 'metainfo',
)
appstreamcli = find_program('appstreamcli', required: false)
if appstreamcli.found()
  test('validate-metainfo', appstreamcli,
    args: ['validate', '--no-net', '--strict', '--explain', metainfo_file])
endif

# Scalable application icon, installed under the hicolor theme by app-id.
install_data(
  'icons' / 'hicolor' / 'scalable' / 'apps' / '@0@.svg'.format(application_id),
  install_dir: datadir / 'icons' / 'hicolor' / 'scalable' / 'apps',
  install_tag: 'runtime',
)

# Symbolic application icon, for the shell's notifications and the tray.
install_data(
  'icons' / 'hicolor' / 'symbolic' / 'apps' / '@0@-symbolic.svg'.format(application_id),
  install_dir: datadir / 'icons' / 'hicolor' / 'symbolic' / 'apps',
  install_tag: 'runtime',
)

# Bundled fonts (OFL-1.1), registered with fontconfig at startup so they resolve installed and
# uninstalled: Atkinson Hyperlegible, an option of the font setting, and Selawik, the typeface of
# the Aero skin.
install_data(
  [
    'fonts' / 'AtkinsonHyperlegible-Regular.ttf',
    'fonts' / 'AtkinsonHyperlegible-Bold.ttf',
    'fonts' / 'Selawik-Regular.ttf',
    'fonts' / 'Selawik-Bold.ttf',
  ],
  install_dir: pkgdatadir / 'fonts',
  install_tag: 'runtime',
)

# License texts, which binary packages must carry.
install_data(
  [
    '..' / 'LICENSES' / 'AGPL-3.0-or-later.txt',
    '..' / 'LICENSES' / 'CC-BY-SA-3.0.txt',
    '..' / 'LICENSES' / 'CC0-1.0.txt',
    '..' / 'LICENSES' / 'LicenseRef-GIPHY-Attribution.txt',
    '..' / 'LICENSES' / 'OFL-1.1.txt',
  ],
  install_dir: datadir / 'licenses' / application_id,
  install_tag: 'runtime',
)
install_data(
  '../THIRD-PARTY-NOTICES',
  install_dir: datadir / 'licenses' / application_id,
  install_tag: 'runtime',
)

# GSettings schema (installed, then validated for correctness).
install_data(
  '@0@.gschema.xml'.format(application_id),
  install_dir: datadir / 'glib-2.0' / 'schemas',
  install_tag: 'runtime',
)
compile_schemas = find_program('glib-compile-schemas', required: false)
if compile_schemas.found()
  test('validate-gschema', compile_schemas,
    args: ['--strict', '--dry-run', meson.current_source_dir()])

  # Compile the schema into the build tree so an uninstalled run can find it
  # (the binary points GSETTINGS_SCHEMA_DIR here in the development profile).
  custom_target(
    'gschemas-compiled',
    input: '@0@.gschema.xml'.format(application_id),
    output: 'gschemas.compiled',
    command: [compile_schemas, '--targetdir', '@OUTDIR@', meson.current_source_dir()],
    build_by_default: true,
  )
endif
