@echo off
rem SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
rem SPDX-License-Identifier: AGPL-3.0-or-later
rem Starts the test build. Breve finds its installed files under APPDIR.
setlocal
set "APPDIR=%~dp0"
set "GSETTINGS_SCHEMA_DIR=%~dp0breve\share\glib-2.0\schemas"
set "GST_PLUGIN_SYSTEM_PATH=%~dp0breve\lib\gstreamer-1.0"
set "GST_REGISTRY_FORK=no"
rem Windows has no Secret Service. The test keyring is plain JSON: its tokens are plain text.
rem LOCALAPPDATA, so a roaming profile never copies it to a server.
if not defined BREVE_KEYRING_FILE set "BREVE_KEYRING_FILE=%LOCALAPPDATA%\Breve\test.keyring"
start "" "%~dp0breve\bin\breve.exe" %*
