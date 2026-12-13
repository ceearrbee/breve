#!/bin/sh
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# bwrap for the picture loaders of the AppImage. build.sh installs this file as $APPDIR/bin/bwrap.
# AppRun puts $APPDIR/bin first in PATH, and glycin starts each loader with `bwrap` (a PATH search).
# The sandbox itself stays glycin's: its namespaces and seccomp filter go to the host's bubblewrap
# unchanged. This file does two things that glycin cannot do for an AppImage:
#
#  1. It makes the loader start. The configuration names a loader by a bare
#     name, such as glycin-svg. Sharun's launcher cannot run inside glycin's
#     filter (it calls lstat, which the filter does not allow); this file
#     runs the real loader program through the bundled dynamic loader. It
#     binds the AppDir read-only, because the loader and its libraries are in
#     it.
#  2. It keeps glycin working where bubblewrap cannot run. With no bubblewrap on
#     the host, it prints the error that glycin treats as a blocked namespace.
#     Glycin then starts the loaders without a sandbox, as it does when the
#     kernel blocks bubblewrap.
#
# Every other call goes to the host's bubblewrap with its arguments unchanged. A program that a
# child of Breve starts finds this file in PATH too, and sees no difference.
#
# The bubblewrap is always the host's, never one from the AppImage: Ubuntu 24.04 grants user
# namespaces to /usr/bin/bwrap by its path.
self=$(cd "$(dirname "$0")" && pwd -P) || exit 1
appdir=${self%/bin}

host=
if [ -x /usr/bin/bwrap ] && [ ! /usr/bin/bwrap -ef "$0" ]; then
    host=/usr/bin/bwrap
else
    oldifs=$IFS
    IFS=:
    for dir in $PATH; do
        if [ -x "$dir/bwrap" ] && [ ! "$dir/bwrap" -ef "$0" ]; then
            host=$dir/bwrap
            break
        fi
    done
    IFS=$oldifs
fi
if [ -z "$host" ]; then
    echo "bwrap: Creating new namespace failed: bubblewrap is not installed" >&2
    exit 1
fi

ldso=
for file in "$appdir"/lib/ld-linux-*.so.*; do
    if [ -x "$file" ]; then
        ldso=$file
        break
    fi
done

# The AppImage's library path: each line of lib.path is "+" or "+/dir", and "+" stands for
# $APPDIR/lib.
libpath=
if [ -r "$appdir/lib/lib.path" ]; then
    while IFS= read -r line; do
        case $line in
        +*) libpath=$libpath:$appdir/lib${line#+} ;;
        esac
    done < "$appdir/lib/lib.path"
fi
libpath=${libpath#:}
[ -n "$libpath" ] || libpath=$appdir/lib

# glycin puts the loader right after "--seccomp FD". Rewrite that argument when it
# names a loader of the AppDir, and copy every other argument as it is.
count=$#
state=0
while [ "$count" -gt 0 ]; do
    arg=$1
    shift
    count=$((count - 1))
    case $state in
    0)
        set -- "$@" "$arg"
        [ "$arg" = --seccomp ] && state=1
        ;;
    1)
        set -- "$@" "$arg"
        state=2
        ;;
    2)
        state=3
        case $arg in
        glycin-*)
            if [ -n "$ldso" ] && [ -x "$appdir/shared/bin/$arg" ]; then
                set -- "$@" --ro-bind "$appdir" "$appdir" \
                    --setenv LIBHEIF_PLUGIN_PATH "$appdir/lib/libheif" \
                    --setenv GIO_MODULE_DIR "$appdir/lib/gio/modules" \
                    --setenv GCONV_PATH "$appdir/lib/gconv"
                # sharun uses the AppDir's font configuration only if the host has none.
                [ -e /etc/fonts/fonts.conf ] \
                    || set -- "$@" --setenv FONTCONFIG_FILE "$appdir/etc/fonts/fonts.conf"
                set -- "$@" "$ldso" --library-path "$libpath" --argv0 "$arg" "$appdir/shared/bin/$arg"
                continue
            fi
            ;;
        esac
        set -- "$@" "$arg"
        ;;
    *)
        set -- "$@" "$arg"
        ;;
    esac
done
exec "$host" "$@"
