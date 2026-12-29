#!/bin/sh
# Copie dans ui/vendor/ les bibliothèques de l'interface, depuis node_modules/.
# À lancer après « npm ci --ignore-scripts ». L'appli ne charge rien d'autre : aucun CDN.
set -eu
ICI="$(cd "$(dirname "$0")/.." && pwd)"
NM="$ICI/node_modules"
V="$ICI/ui/vendor"
[ -d "$NM/pdfjs-dist" ] || { echo "node_modules absent : lancez « npm ci --ignore-scripts » dans $ICI" >&2; exit 1; }
mkdir -p "$V/pdfjs" "$V/docx" "$V/tauri/external/tslib"

# pdf.js (Apache-2.0)
cp "$NM/pdfjs-dist/build/pdf.min.mjs" "$NM/pdfjs-dist/build/pdf.worker.min.mjs" "$NM/pdfjs-dist/LICENSE" "$V/pdfjs/"
for d in cmaps standard_fonts iccs; do
  mkdir -p "$V/pdfjs/$d"
  cp "$NM/pdfjs-dist/$d/"* "$V/pdfjs/$d/"
done
# Décodeurs d'images seulement. Le bac à sable de scripts PDF (quickjs) n'est pas copié.
mkdir -p "$V/pdfjs/wasm"
for f in "$NM/pdfjs-dist/wasm/"*; do
  case "$(basename "$f")" in
    *quickjs*|*QUICKJS*) ;;
    *) cp "$f" "$V/pdfjs/wasm/" ;;
  esac
done

# docx-preview (Apache-2.0) et JSZip (MIT OR GPL-3.0 : le projet prend MIT)
cp "$NM/docx-preview/dist/docx-preview.min.js" "$V/docx/"
cp "$NM/docx-preview/LICENSE" "$V/docx/LICENSE-docx-preview"
cp "$NM/jszip/dist/jszip.min.js" "$V/docx/"
cp "$NM/jszip/LICENSE.markdown" "$V/docx/LICENSE-jszip.md"

# API JavaScript de Tauri (Apache-2.0 OR MIT) : modules ES, sans objet global.
cp "$NM/@tauri-apps/api/core.js" "$NM/@tauri-apps/api/event.js" "$V/tauri/"
cp "$NM/@tauri-apps/api/external/tslib/tslib.es6.js" "$V/tauri/external/tslib/"
cp "$NM/@tauri-apps/api/LICENSE-MIT" "$NM/@tauri-apps/api/LICENSE-APACHE-2.0" "$V/tauri/"

echo "vendor copié dans $V :"
du -sh "$V"
