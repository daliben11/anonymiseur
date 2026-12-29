#!/bin/bash
# Construit l'appli avec la fonction `autotest`, la lance sur un dossier, puis affiche le résultat.
# Usage : CARGO_TARGET_DIR=<hors dépôt> outils/lancer-autotest.sh <dossier d'entrée> <dossier de sortie neuf>
set -euo pipefail
: "${CARGO_TARGET_DIR:?à fixer hors du dépôt}"
ici="$(cd "$(dirname "$0")/.." && pwd)"; racine="$(cd "$ici/../.." && pwd)"
export TESSERACT_RS_CACHE_DIR="${TESSERACT_RS_CACHE_DIR:-$racine/cache/tessrs-cache}"
mkdir -p "$2"; entree="$(cd "$1" && pwd)"; sortie="$(cd "$2" && pwd)"
cd "$ici"
# SANS_BUILD=1 : reprend le binaire déjà construit.
[ -n "${SANS_BUILD:-}" ] || ./node_modules/.bin/tauri build --no-bundle --features autotest
python3 outils/sonde.py 47613 "$sortie/sonde.log" & sonde=$!
trap 'kill $sonde 2>/dev/null || true' EXIT
sleep 1; curl -s http://127.0.0.1:47613/temoin >/dev/null
ANONYMISEUR_MODELE="$racine/modeles/eu-pii-anonimization-multilang" \
ANONYMISEUR_AUTOTEST_ENTREE="$entree" ANONYMISEUR_AUTOTEST_SORTIE="$sortie" \
ANONYMISEUR_AUTOTEST_SONDE=http://127.0.0.1:47613 \
  perl -e 'alarm 170; exec @ARGV' "$CARGO_TARGET_DIR/release/anonymiseur-appli"
python3 - "$sortie" <<'PY'
import json, sys, pathlib
s = pathlib.Path(sys.argv[1]); r = json.loads((s / "autotest-rapport.json").read_text())
for e in r["etapes"]: print("OK " if e["ok"] else "KO ", e["nom"], "" if e["ok"] and len(str(e.get("detail"))) > 200 else e.get("detail") or "")
for e in r["erreurs"]: print("ERREUR", e)
q = (s / "sonde.log").read_text().split("\n")[:-1]
print("sonde :", q); print("RÉUSSI" if r["reussi"] and q == ["GET /temoin"] else "ÉCHEC")
PY
