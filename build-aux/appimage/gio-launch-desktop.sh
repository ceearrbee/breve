#!/bin/sh
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# gio-launch-desktop for the AppImage. build.sh installs this file as
# $APPDIR/bin/gio-launch-desktop, and sharun gives GIO its path in GIO_LAUNCH_DESKTOP. GIO starts
# each program that Breve opens from a desktop entry through it ("Open in another app", a link, a
# folder), as
#
#   gio-launch-desktop <program> [argument...]
#
# The program is an application of the host machine, not part of the AppImage. It must not see the
# AppImage: its PATH and XDG_DATA_DIRS would name the AppDir first (a host picture viewer would then
# read the AppDir's glycin configuration), it would start in the AppDir, and it would read sharun's
# variables. The AppRun hook 40-breve-launch.hook saves the host's values before sharun changes
# them, and this file restores them. The libraries are not a concern: sharun gives the AppImage no
# LD_LIBRARY_PATH and no LD_PRELOAD, and sharun's preload library removes each variable that names a
# plugin folder in the AppDir.
#
# Like GLib's gio-launch-desktop, this file sets GIO_LAUNCHED_DESKTOP_FILE_PID to its own process ID
# and then runs the program in the same process.
[ "$#" -gt 0 ] || { echo "gio-launch-desktop: no program to start" >&2; exit 1; }

if [ -n "${BREVE_HOST_ENV:-}" ]; then
    PATH=$BREVE_HOST_PATH
    if [ -n "${BREVE_HOST_XDG_DATA_DIRS+set}" ]; then
        XDG_DATA_DIRS=$BREVE_HOST_XDG_DATA_DIRS
    else
        unset XDG_DATA_DIRS
    fi
    # A desktop entry with a Path key starts the program in its own folder. The AppDir folder is
    # sharun's working folder, not a choice.
    if [ "$PWD" = "${APPDIR:-}" ] && [ -d "$BREVE_HOST_PWD" ]; then
        cd "$BREVE_HOST_PWD" && unset OLDPWD
    fi
    for name in _ CROSS_LIBC_DLOPEN_ROOT FONTCONFIG_FILE GIO_LAUNCH_DESKTOP GLYCIN_DATA_DIR \
        LIBTHAI_DICTDIR SHARUN_DIR XLOCALEDIR; do
        eval "value=\${$name:-}"
        case $value in
        "${APPDIR:-/nonexistent}" | "${APPDIR:-/nonexistent}"/*) unset "$name" ;;
        esac
    done
    unset APPDIR ARG0 BREVE_GLY_CONFS BREVE_HOST_ENV BREVE_HOST_PATH BREVE_HOST_PWD \
        BREVE_HOST_XDG_DATA_DIRS GST_REGISTRY_1_0
fi
GIO_LAUNCHED_DESKTOP_FILE_PID=$$
export GIO_LAUNCHED_DESKTOP_FILE_PID PATH
exec "$@"
