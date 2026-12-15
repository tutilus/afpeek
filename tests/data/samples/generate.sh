#!/usr/bin/env bash
# Regenerates sample.afp with Apache FOP, then the derived variants (derive.py).
# Uses the flake's locked nixpkgs. A full JDK is needed: FOP's bundled minimal
# JRE lacks the EBCDIC charsets and the font manager used for SVG.
set -euo pipefail
cd "$(dirname "$0")"

nixpkgs=(--inputs-from ../../..)
ttf="$(nix build "${nixpkgs[@]}" --no-link --print-out-paths nixpkgs#dejavu_fonts)/share/fonts/truetype/DejaVuSans.ttf"
conf="$(mktemp --suffix=.xconf)"
trap 'rm -f "$conf"' EXIT
sed "s|@DEJAVU_TTF@|file://$ttf|" fop.xconf.in > "$conf"

nix shell "${nixpkgs[@]}" nixpkgs#fop nixpkgs#jdk21 nixpkgs#python3 -c sh -c '
  lib="$(dirname "$(dirname "$(command -v fop)")")/lib"
  java -Djava.awt.headless=true -cp "$lib/*" org.apache.fop.cli.Main \
    -q -c "$1" -fo sample.fo -afp sample.afp
  python3 -I derive.py
' sh "$conf"
