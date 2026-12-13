# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later

# Compile Blueprint UI definitions to GTK .ui files.
blueprint_compiler = find_program('blueprint-compiler')

blp_sources = [
  'window', 'login', 'roster', 'roster_row', 'invite_row',
  'chat_row', 'chat_row_extras', 'chat_window', 'members', 'member_row', 'room_settings',
  'preferences', 'security', 'verification', 'thread_list', 'thread_list_row',
  'room_directory', 'room_files', 'room_widgets', 'room_tab', 'account_settings', 'space_view',
  'home', 'home_feed_row', 'onboarding_setup', 'onboarding_tour', 'quick_switcher',
  'widget_form', 'profile_identity', 'player_controls',
]

blp_inputs = []
blp_outputs = []
foreach name : blp_sources
  blp_inputs += files(name + '.blp')
  blp_outputs += name + '.ui'
endforeach

blueprints_common = custom_target(
  'blueprints_common',
  input: blp_inputs,
  output: blp_outputs,
  command: [blueprint_compiler, 'batch-compile', '@OUTDIR@', '@CURRENT_SOURCE_DIR@', '@INPUT@'],
)

chat_blp_file = files('chat.blp')
chat_ui = custom_target(
  'chat-ui',
  input: chat_blp_file,
  output: 'chat.ui',
  command: [blueprint_compiler, 'compile', '--output', '@OUTPUT@', '@INPUT@'],
)

# Bundle the compiled UI into a gresource installed alongside the binary.
gnome.compile_resources(
  'breve',
  'breve.gresource.xml',
  gresource_bundle: true,
  install: true,
  install_dir: pkgdatadir,
  dependencies: [blueprints_common, chat_ui],
  # The build dir holds the compiled .ui files, the source dir holds the bundled icons, and help/C
  # holds the manual's pictures.
  source_dir: [
    meson.current_build_dir(),
    meson.current_source_dir(),
    meson.project_source_root() / 'help' / 'C',
  ],
)

# Generate config.rs from the template, then copy it into the source tree so
# `cargo build` (which compiles from the source dir) can see it.
conf = configuration_data()
conf.set_quoted('APP_ID', application_id)
conf.set_quoted('VERSION', meson.project_version())
conf.set_quoted('GETTEXT_PACKAGE', meson.project_name())
conf.set_quoted('LOCALEDIR', localedir)
conf.set_quoted('PKGDATADIR', app_pkgdatadir)
conf.set_quoted('WORDINGDIR', app_wordingdir)
conf.set_quoted('FONTSDIR', app_fontsdir)
conf.set_quoted('GSCHEMA_DIR', dev_schema_dir)
conf.set_quoted('PROFILE', get_option('profile'))
conf.set_quoted('UPDATE_PACKAGE', get_option('update-notice'))
# The commit time, which `just stamp` writes. The update file names the same stamp, so a newer build
# of one version counts as newer.
build_stamp_file = meson.project_source_root() / 'build-stamp'
conf.set_quoted(
  'BUILD_STAMP',
  fs.is_file(build_stamp_file) ? fs.read(build_stamp_file).strip() : '',
)
config_rs = configure_file(
  input: 'config.rs.in',
  output: 'config.rs',
  configuration: conf,
)
# Copy a file only if it changed. A new timestamp on an unchanged file makes cargo recompile Breve
# on every `meson setup`, and again on the next `just check`.
run_command(
  'sh', '-c', 'cmp -s "$1" "$2" || cp "$1" "$2"', 'sh',
  config_rs, meson.current_source_dir() / 'config.rs',
  check: true,
)

output_name = meson.project_name() + (host_machine.system() == 'windows' ? '.exe' : '')

# The cargo features that this build turns on.
cargo_features = []
if dependency('webkitgtk-6.0', required: get_option('web-embed')).found()
  cargo_features += 'web-embed'
endif
# The string editor's hooks use a Unix socket.
if get_option('profile') == 'development' and host_machine.system() != 'windows'
  cargo_features += 'string-pick'
endif
# A cargo feature: a build from the same tree without meson leaves it off.
if get_option('test-keyring')
  cargo_features += 'test-keyring'
endif
install_target_dir = bindir

# Build the Rust binary via the cargo wrapper.
cargo_sh = find_program(meson.project_source_root() / 'build-aux' / 'cargo.sh')
custom_target(
  'breve',
  build_by_default: true,
  build_always_stale: true,
  output: output_name,
  console: true,
  install: true,
  install_dir: install_target_dir,
  # Always set, to 1 or 0, so a variable in the shell cannot bake a key.
  env: {'BREVE_BAKE_GIF_KEYS': get_option('bake-gif-keys') ? '1' : '0'},
  command: [
    cargo_sh,
    meson.project_build_root(),
    meson.project_source_root(),
    '@OUTPUT@',
    cargo_buildtype,
    meson.project_name(),
    host_machine.system(),
    host_machine.cpu_family(),
    ','.join(cargo_features),
  ],
)
