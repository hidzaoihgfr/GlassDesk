#!/bin/bash
# Met en ligne sortie/GlassDesk.exe, avec ses nouveautés et l'annonce que les GlassDesk installés iront chercher.
set -euo pipefail
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
awk -v v="$v" '/^## /{on=index($0,"## " v " | ")==1; next} on && /^- /' NOUVEAUTES.md > points.md
h=$(sha256sum sortie/GlassDesk.exe | cut -d' ' -f1)
printf '{"version":"%s","url":"https://github.com/hidzaoihgfr/GlassDesk/releases/download/v%s/GlassDesk.exe","sha256":"%s"}' "$v" "$v" "$h" > sortie/version.json
gh release delete essai --cleanup-tag --yes 2>/dev/null || true
gh release create "v$v" sortie/GlassDesk.exe sortie/version.json --target "$GITHUB_SHA" --title "GlassDesk $v" --notes-file points.md
