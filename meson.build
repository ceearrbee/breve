# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later

project(
  'breve',
  'c',
  # Keep this in step with the newest release in the metainfo: it is the version
  # the About dialog shows, and the version the update check compares against.
  version: '0.2.1',
  license: 'AGPL-3.0-or-later',
  meson_version: '>= 1.1.0',
)

# Runtime and build dependencies. These must be present on the host (or in the flatpak GNOME SDK)
# for the build to configure. Cargo.toml builds against adw v1_8, and libadwaita 1.8 needs GTK
# 4.19.4 or later, so GTK 4.20.
dependency('gtk4', version: '>= 4.20')
dependency('libadwaita-1', version: '>= 1.8')
dependency('glib-2.0', version: '>= 2.80')
dependency('gtksourceview-5')
dependency('libspelling-1')
dependency('gstreamer-1.0')
dependency('fontconfig')
if host_machine.system() == 'linux'
  # glycin's loader sandbox.
  dependency('libseccomp')
endif

gnome = import('gnome')
i18n = import('i18n')
fs = import('fs')

# The application id. Meson gives it to src/config.rs and to the data files,
# whose source files carry it in their names.
base_id = 'io.github.ceearrbee.Breve'
application_id = base_id

prefix = get_option('prefix')
bindir = prefix / get_option('bindir')
libdir = prefix / get_option('libdir')
datadir = prefix / get_option('datadir')
localedir = prefix / get_option('localedir')
pkgdatadir = datadir / meson.project_name()

# In the development profile the binary loads its gresource straight from the
# build tree, so `just run` works without `meson install`. Release uses the
# installed data dir.
if get_option('profile') == 'development'
  cargo_buildtype = 'debug'
  app_pkgdatadir = meson.project_build_root() / 'src'
  # The wording catalogs compile into the build tree, under the layout gettext reads.
  app_wordingdir = meson.project_build_root() / 'po' / 'wording'
  # Where the build-tree-compiled GSettings schema lands, so an uninstalled
  # `just run` (or a raw binary launch) can find it and persist preferences.
  dev_schema_dir = meson.project_build_root() / 'data'
  # Bundled fonts load straight from the source tree, so `just run` finds them
  # without `meson install`.
  app_fontsdir = meson.project_source_root() / 'data' / 'fonts'
else
  cargo_buildtype = 'release'
  app_pkgdatadir = pkgdatadir
  app_wordingdir = pkgdatadir / 'wording'
  dev_schema_dir = ''
  app_fontsdir = pkgdatadir / 'fonts'
endif

subdir('data')
subdir('src')
subdir('help')
subdir('po')

gnome.post_install(
  glib_compile_schemas: true,
  gtk_update_icon_cache: true,
  update_desktop_database: true,
)
