# Makes winmm.def and src\exports.rs from the export table of Windows' own winmm.dll
# (C:\Windows\System32\winmm.dll): every export of it, by name and ordinal, passed on.
# Run from the crate folder: powershell -File tools\gen-exports.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
# (The generation was run once on 2026-12-05 from winmm 10.0.26100.1: 181 exports, ordinal 2 without a name; winmm-exports.json holds that list.)

