<!--
SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# The testing AppImage

`build.sh` makes one file that a person can download and run. It is for a quick
test, and it is not the supported release. The Flatpak is the supported release,
because it is sandboxed and it updates.

Run `just appimage`. It builds in the Fedora 43 container of `Containerfile`, and
it needs podman and network access. Run `just appimage-smoke` to start the
finished file in Ubuntu 24.04 and Ubuntu 22.04.

To run the file, use FUSE, or start it with `--appimage-extract-and-run`.

## The AppImage carries its glibc

Breve needs GTK 4.20, libadwaita 1.8 and WebKitGTK 6. No old distribution has
them, thus each library travels in the AppImage. A library of Fedora 43 also
asks for glibc 2.42 (and for the symbol tag `GLIBC_ABI_GNU2_TLS`), and a machine
with glibc 2.39 (Ubuntu 24.04, Linux Mint 22) stops it at the loader. Thus
**glibc and the dynamic loader travel too**.

[`sharun`](https://github.com/pkgforge-dev/Anylinux-sharun) starts each program
of the AppImage. It is a small static program. It finds the bundled loader,
and it starts the program through that loader with the library path of the
AppImage. The loader of the machine is never used, and the glibc of the machine
does not matter. The files of the AppImage are:

| Path | Content |
|---|---|
| `AppRun`, `sharun` | The launcher. `AppRun` runs `AppRun.sh`, which sources the hooks of `bin/*.hook`. |
| `bin/` | One hard link of `sharun` for each program. A link starts `shared/bin/<name>` through the bundled loader. `bin/bwrap` is a script (see Pictures). |
| `shared/bin/` | The real programs: `breve`, the GStreamer scanner, the helpers of WebKit and the loaders of glycin. |
| `lib/` | Every library, the glibc (`libc.so.6`, `ld-linux-x86-64.so.2`) and the plugin folders. `lib/lib.path` lists the folders for the loader. |
| `libexec/webkitgtk-6.0/` | The WebKit helpers, as launchers of `sharun`. |
| `share/` | The data of Breve (`share/breve`, the fonts, the GSettings schema) and the data of the libraries. |
| `usr` | A link to `.`, because Breve looks for its data under `$APPDIR/usr`. |
| `lib64` | A link to `lib`. |

The deployment is `quick-sharun`, a script of the
[Anylinux-AppImages](https://github.com/pkgforge-dev/Anylinux-AppImages)
project. `build.sh` downloads one commit of it. quick-sharun collects the
libraries of each program with `ldd`, runs Breve for some seconds under `xvfb`
to find the libraries that it loads at run time, and makes the AppDir. The build
then fixes what quick-sharun does not know about Fedora (see below).

Every download is pinned in `build.sh`: a commit or a version, and the SHA-256 of
the file. A file that changed stops the build. quick-sharun pins and checks what
it downloads itself: `sharun`, its helper libraries and `cross-libc-dlopen`. No
URL in `build.sh` holds `latest`, `master` or `continuous`. The AppImage
runtime is the pinned `type2-runtime` that appimagetool embeds.

## The glibc gate

`glibc-floor.sh <AppDir> [max]` runs at the end of the build. It reads each ELF
file of the AppDir with `readelf -V`, and it fails where:

- a file needs a `GLIBC_` version above the limit. The limit is the version of
  the glibc in the AppDir (2.42), or `max`. `APPIMAGE_GLIBC_MAX` gives `max` to
  the build.
- a file needs a `GLIBC_` tag that the bundled glibc does not define, such as
  `GLIBC_ABI_GNU2_TLS`.
- a program does not run through the bundled loader: it has no launcher of
  `sharun`, the bundled loader cannot find one of its libraries, or it takes
  `libc.so.6` from outside the AppDir.

It prints the highest version that a file needs, and the files that need it.
The floor of the AppImage is the glibc in it. It is not a floor on the machine.

## The smoke test

`smoke.sh` (`just appimage-smoke`) tests the AppImage in podman containers of
Ubuntu 24.04 and of Ubuntu 22.04, with `--appimage-extract-and-run` (no FUSE).
Each release gets two containers.

The first container has three parts:

1. The start, under `xvfb`. A start passes when the log holds `no saved session`
   (the app logs it at the level info when it finds no session) and shows no
   loader error and no crash. The script ends the app some seconds after that
   line.
2. The pictures. A probe decodes one picture of each format that glycin reads.
   With no bubblewrap on the machine, the loaders run with no sandbox, and glycin
   says so. After `apt install bubblewrap`, each loader must run in its own user
   namespace and pid namespace, with a seccomp filter and no new privileges. The
   probe reads these values from `/proc`, thus the test does not trust a log line.
3. The desktop features: spell check with `hunspell-en-us`, a color emoji font,
   the sound of a cue and the recorder chain, GSettings through dconf, and the
   environment of a program that Breve starts.

The second container has bubblewrap and a seccomp profile that refuses a user
namespace, as a kernel does that does not allow one. The loaders must run with no
sandbox, and each picture must decode.

The probe is not part of the AppImage. `build.sh` compiles it into
`_appimage/probes`, and the smoke test puts it in a copy of the AppDir. Thus it
runs through the bundled libraries, as Breve does. `probes/README.md` tells how
to run one part by hand.

A container holds only what a test needs: `xvfb` (which brings the software Mesa
of Ubuntu), a session bus and `gnome-keyring`, because the app reads its saved
session from the keyring. The libraries of the AppImage are not installed. A
library that is neither in the AppImage nor in a plain Ubuntu stops the start.
The test has no GPU, thus it does not test a hardware driver. The kernel is that
of the host that runs podman, thus the AppArmor rule of Ubuntu 24.04 for user
namespaces is not tested.

## Media

GTK plays a video or a voice message through GStreamer. `build.sh` bundles a
list of plugins and the plugin scanner, and `sharun` points GStreamer at them. An
AppRun hook (`bin/20-breve-gstreamer.hook`) gives GStreamer a registry of its
own in `~/.cache/breve-appimage/`, and not the registry that the other
GStreamer apps of the user share. The build checks that the bundle holds
`playbin3`, and stops if it does not.

There is no FFmpeg (`gst-libav`). It pulled in samba (`libsmbclient`), tesseract
and shaderc, which a Matrix client does not use. These formats play: Opus, Vorbis,
Ogg, FLAC, MP3 (where the build host has the plugin), VP8 and VP9 (`vpx`), AV1
(`dav1d`) and H.264 (`openh264`). openh264 needs `h264parse` of `videoparsersbad`
for an MP4 file, and the build stops where `videoparsersbad` is missing. The
build also stops where a library of FFmpeg, samba, tesseract or shaderc is in the
bundle, and it names the file that needs it. The Flatpak gets its codecs from the
runtime's `codecs-extra` extension instead.

## The video player

The player of a YouTube or Vimeo video (`src/chat/row/embed.rs`) is WebKitGTK.
WebKit starts a helper process for each page, from a folder that is compiled into
`libwebkitgtk`, and it loads its injected bundle from another folder. The build
points both folders at the AppDir: it changes `/usr/libexec/webkitgtk-6.0` and
`/usr/lib64/webkitgtk-6.0/injected-bundle` to paths that are relative to the
working folder (`././/libexec/...`, a string of the same length). `sharun` starts
each program in the AppDir (`SHARUN_WORKING_DIR` in `.env`), and each helper is a
launcher of `sharun`, thus it runs through the bundled loader, also inside the
sandbox of WebKit.

The sandbox of WebKit stays on. It is the bubblewrap of the machine
(`/usr/bin/bwrap`) and the D-Bus proxy of the machine (`/usr/bin/xdg-dbus-proxy`).
The AppImage holds neither. A bubblewrap of the bundle may not make the user
namespace that Ubuntu 24.04 grants only to profiled programs such as
`/usr/bin/bwrap`. Where the machine has
no bubblewrap, the player does not start, and the app opens the video in the
browser, with a toast. The other folders of WebKit (`/usr/lib`, `/usr/share`) are
as WebKit has them, thus the sandbox sees the libraries and the drivers of the
machine.

TLS needs two fixes, because the GnuTLS of Fedora reads two things from places
that other distributions lack. The hook `bin/10-breve-tls.hook` sets
`G_TLS_GNUTLS_PRIORITY` where `/etc/crypto-policies/back-ends/gnutls.config` is
missing. The build changes the trust folders in the p11-kit trust module
(`/etc/pki/ca-trust/source:/usr/share/pki/ca-trust-source`) to
`~/.config/breve-appimage/ca-bundle.pem`, and the same hook links that file to the
CA bundle of the machine.

## Pictures

GTK, gdk-pixbuf and libadwaita decode each picture through glycin, which starts
one loader program for each format: `glycin-image-rs` (JPEG, PNG, GIF, WebP, TIFF
and more), `glycin-heif` (AVIF, HEIF), `glycin-jxl` (JPEG XL) and `glycin-svg`
(SVG). The loaders travel in `shared/bin`. **Glycin runs each loader in the
sandbox of bubblewrap**: its own user namespace and pid namespace, a seccomp
filter, and no new privileges. The sandbox is on in the AppImage.

quick-sharun turns the sandbox off (`glycin-fix.so`). The build removes that
library, and it stops if the library is back. Two facts stop glycin in an
AppImage, and the build solves both:

- Glycin names a loader by a bare name (`glycin-svg`), and it starts the loader
  with `bwrap`, which it finds in PATH. A sharun launcher cannot run inside the
  filter of glycin: it calls `lstat`, which the filter does not allow, and the
  kernel ends it with SIGSYS. `bin/bwrap` (the file `glycin-bwrap.sh`) comes first
  in PATH. It runs the bubblewrap **of the machine** (`/usr/bin/bwrap`, then PATH)
  with the arguments of glycin, thus with the namespaces and the filter of
  glycin. When the argument after `--seccomp` names a loader of the AppDir, it
  binds the AppDir read-only and starts the real loader program through the
  bundled dynamic loader. Every other call goes to the bubblewrap of the machine
  unchanged. WebKit uses `/usr/bin/bwrap` by its full path, so it never meets the
  file.
- The configuration of the loaders (`share/glycin-loaders` in a normal install)
  names bare loaders that only the AppImage can start. `$APPDIR/share` is the
  first entry of XDG_DATA_DIRS, and a program that Breve starts keeps it: a
  picture viewer of the machine then read this configuration and loaded no
  picture. The configuration is in `libexec/glycin`, and the build changes the
  name of the variable that the bundled `libglycin` reads, `GLYCIN_DATA_DIR`, to
  `BREVE_GLY_CONFS` (the same length). The hook `bin/30-breve-glycin.hook` sets it.
  Breve's own glycin crate holds the name in machine code, where no rename can
  reach it, so Breve copies `BREVE_GLY_CONFS` to `GLYCIN_DATA_DIR` at start.
  `bin/gio-launch-desktop` removes both before it starts a program of the
  machine.

Where the sandbox cannot run, glycin falls back to no sandbox and prints
"WARNING: Glycin running without sandbox." There are two cases. Where the machine
has no bubblewrap, `bin/bwrap` prints the error that glycin takes for a blocked
namespace. Where bubblewrap cannot make a namespace (the kernel forbids it, as a
container with a strict seccomp profile does), bubblewrap prints that error
itself. In both cases the loaders start from their sharun launchers, and every
format decodes.

## Spell check

The composer checks spelling through libspelling, enchant and the Hunspell
provider of enchant. libenchant loads its providers from a folder that is
compiled into it (`/usr/lib64/enchant-2`), which a machine that is not Fedora does
not have. The provider (`enchant_hunspell.so`, and `libhunspell`) travels in
`lib/enchant-2`, and the build changes the compiled folder to a path that is
relative to the working folder, which sharun sets to the AppDir (`././/lib64/enchant`,
the same length, as for the WebKit helpers). The dictionaries stay those of the
machine: the provider reads `<XDG_DATA_DIRS>/hunspell`, thus `/usr/share/hunspell`
(Debian, Ubuntu, Fedora, Arch, openSUSE). `/usr/share/myspell` is not read, as
in a native build. A machine with no dictionary has no spell check, as before.

## Programs that Breve starts

"Open in another app", a link and a folder start a program of the machine
through GIO. GIO starts each one through the program that `GIO_LAUNCH_DESKTOP`
names, and sharun sets that variable. With the launcher of sharun, the program
saw the AppImage: its `PATH` and its `XDG_DATA_DIRS` named the AppDir first, it
started in the AppDir, and it got the variables of sharun.

`bin/gio-launch-desktop` is the file `gio-launch-desktop.sh`, not a launcher of
sharun, and the build stops if it is one. The hook `bin/40-breve-launch.hook`
saves `PATH`, `XDG_DATA_DIRS` and the working folder before sharun changes them.
The launcher puts these values back, removes each variable that names the AppDir,
and runs the program in the same process, as the launcher of GLib does. The
libraries need no change: sharun sets no `LD_LIBRARY_PATH` and no `LD_PRELOAD`,
and its preload library removes each variable that names a plugin folder of the
AppDir.

## Graphics

No graphics driver travels (`USE_HOST_DRIVERS_EXPERIMENTAL=1`), but the OpenGL
front end of GLVND does, as one set: `libEGL`, `libGLX`, `libGLdispatch`, `libGL`,
`libGLESv2` and `libOpenGL`. GTK and WebKit link some of them, and libepoxy loads
the others at run time. If only some came from the build and the others from the
machine, two versions of the front end met in one process. GTK then stopped in
the first frame on Ubuntu 22.04 (glvnd 1.4 against glvnd 1.7), and the web process
of WebKit found no `glViewport`. The vendor libraries of the machine
(`libEGL_mesa`, `libGLX_mesa`, the DRI drivers, the NVIDIA libraries) load behind
the front end of the AppImage. Where there is none, GTK draws with Cairo. The
build deletes the forwarding libraries of quick-sharun (`egl-fwd.so`,
`gl-fwd.so`, `gles-fwd.so`), which would hide the front end that travels.

## What quick-sharun does and the build changes

quick-sharun points each `/usr/...` path that it finds in a library at a random
folder in `/tmp`, and it adds an AppRun hook that links that folder to the AppDir.
`build.sh` does not keep this scheme. A folder in the shared `/tmp` that another
user made first holds that user's files, and the scheme does not fit the layout
of Fedora (`libexec`, `lib64`). The build changes each of these strings back:

- in `breve` and `libwebkitgtk`, to the original `/usr/...` string. Breve finds its
  data under `$APPDIR/usr` (the `usr` link), and WebKit gets the two folders above.
- in every other file, to a path relative to the working folder, such as
  `././/share/p11-kit`. `sharun` starts the program in the AppDir, thus the path
  finds the file there.

Other changes after the deployment: the GSettings schema of Breve joins the
schemas of the AppDir and `glib-compile-schemas` runs again; the bundled
`bwrap` and `xdg-dbus-proxy` go; the three text libraries (`libharfbuzz`,
`libfreetype`, `libfontconfig`) must be in the bundle, or Pango measures a glyph
with one version and cairo draws it with another, and GTK clips the top of each
letter; no hook may set `GTK_THEME` or `GDK_BACKEND`, because libadwaita manages
its own styling and GDK picks Wayland where it is there.

`AppRun.lib` of quick-sharun sets `XDG_CACHE_HOME` to `~/.cache/AppImage-Cache`
when the AppImage runs. The cache of Breve is therefore not the cache of a native
build. The build no longer drops `libsqlite3`: it dropped it to lower the glibc
floor, and the floor is now the glibc in the AppImage.

## Open points

- A hardware GPU, a Wayland session and the NVIDIA driver are not tested here. The
  smoke test and the player ran under `xvfb` with the software Mesa of Ubuntu.
- The sandbox of glycin needs bubblewrap on the machine, with user namespaces
  allowed. Without it the loaders run with no sandbox (see Pictures). Ubuntu 24.04
  limits user namespaces with AppArmor and allows them to `/usr/bin/bwrap`. This
  was not tested here, because the test containers have no AppArmor. HEIC with
  HEVC was not tested: the build host has no HEVC encoder.
- The player needs `bubblewrap` and `xdg-dbus-proxy` on the machine. In a
  container where bubblewrap cannot run, WebKit starts its pages with no sandbox.
- Spell check needs a Hunspell dictionary of the machine in `/usr/share/hunspell`.
- The GLVND front end is the one of Fedora 43 (1.7). A machine with a much newer
  GLVND and a Mesa that needs it can need a newer front end. This is not tested.

## patchelf

The build needs a system `patchelf` of 0.18 or later, which knows the
`.relr.dyn` section of a modern distribution. The Containerfile installs it, and
the script tests the version.
