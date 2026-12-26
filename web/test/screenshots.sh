#!/usr/bin/env bash
# Screenshots the cases of web/static/index_test.html: screenshots.sh OUT_DIR [CASE_ID...]
# Chromium and the fonts it draws with come from nixpkgs, so the shots don't depend on
# the machine's fonts.
set -euo pipefail
chromium=$(nix-build '<nixpkgs>' -A chromium --no-out-link)/bin/chromium
FONTCONFIG_FILE=$(nix-build --no-out-link -E '
  with import <nixpkgs> { };
  writeText "fonts.conf" "<?xml version=\"1.0\"?>
    <!DOCTYPE fontconfig SYSTEM \"fonts.dtd\">
    <fontconfig>
      <include>${makeFontsConf { fontDirectories = [ dejavu_fonts ]; }}</include>
      <alias><family>monospace</family><prefer><family>DejaVu Sans Mono</family></prefer></alias>
      <alias><family>sans-serif</family><prefer><family>DejaVu Sans</family></prefer></alias>
      <alias><family>serif</family><prefer><family>DejaVu Serif</family></prefer></alias>
    </fontconfig>"
')
export FONTCONFIG_FILE
exec node "$(dirname "$0")/screenshots.mjs" "$chromium" "$@"
