#!/bin/bash
# Mesure de bout en bout (étapes 3 et 4 du plan) : lance la cli, puis le juge controle_v3.py.
#
# Usage : bash outils/mesurer_chaine.sh <binaire anonymiseur> <dossier anonymiseur-lab> <python du juge> <dossier des sorties (neuf)>
# Variable facultative : MODELE=<dossier du modèle> (défaut : modeles/eu-pii-anonimization-multilang du dépôt).
# Le juge appelle le binaire `tesseract` : il doit être dans le PATH.
set -u
BIN="$1"; LAB="$2"; PY="$3"; OUT="$4"
ICI="$(cd "$(dirname "$0")/.." && pwd)"
MODELE="${MODELE:-$ICI/modeles/eu-pii-anonimization-multilang}"
if [ -e "$OUT" ]; then echo "Le dossier $OUT existe déjà : donnez un dossier neuf." >&2; exit 2; fi
mkdir -p "$OUT"
empreintes() { (cd "$LAB" && find corpus corpus-pieges/originaux -type f \( -name '*.pdf' -o -name '*.docx' \) -exec shasum -a 256 {} + | sort -k2); }
empreintes > "$OUT/originaux-avant.sha256"

lancer() { # nom, verite, entree, options...
  local nom="$1" verite="$2" entree="$3"; shift 3
  "$BIN" "$entree" --sortie "$OUT/$nom" "$@" > "$OUT/$nom.cli.txt" 2> "$OUT/$nom.cli.err"
  echo "$?" > "$OUT/$nom.cli.code"
  "$PY" "$LAB/controle_v3.py" "$OUT/$nom" --verite "$verite" --sortie-json "$OUT/$nom.juge.json" > "$OUT/$nom.juge.txt" 2>&1
  echo "$?" > "$OUT/$nom.juge.code"
  echo "== $nom : cli code $(cat "$OUT/$nom.cli.code"), juge code $(cat "$OUT/$nom.juge.code")"
  grep -E "^Résumé" "$OUT/$nom.cli.txt"
  grep -E "TOUTES CATÉGORIES|CORPUS ENTIER|Leurres : .* au total|V3 VERDICT" "$OUT/$nom.juge.txt" | tail -4
}

VC="$LAB/corpus/verite.json"; VP="$LAB/corpus-pieges/verite.json"
lancer corpus-fusion  "$VC" "$LAB/corpus" --modele "$MODELE"
lancer corpus-regles  "$VC" "$LAB/corpus" --regles-seules
lancer corpus-valeurs "$VC" "$LAB/corpus" --valeurs "$VC"
lancer pieges-fusion  "$VP" "$LAB/corpus-pieges/originaux" --modele "$MODELE"
lancer pieges-regles  "$VP" "$LAB/corpus-pieges/originaux" --regles-seules
lancer pieges-fusion-zones-retirees "$VP" "$LAB/corpus-pieges/originaux" --modele "$MODELE" \
  --retirer-zone word/afchunk.htm --retirer-zone word/embeddings/Classeur1.xlsx

# Second passage dans le même dossier : aucune sortie ne doit être écrasée.
(cd "$OUT/corpus-fusion" && find . -type f -exec shasum -a 256 {} + | sort -k2) > "$OUT/corpus-fusion-avant-2e-passage.sha256"
"$BIN" "$LAB/corpus" --sortie "$OUT/corpus-fusion" --modele "$MODELE" > "$OUT/corpus-fusion-2.cli.txt" 2>&1
echo "== second passage : cli code $?"
(cd "$OUT/corpus-fusion" && shasum -a 256 -c "$OUT/corpus-fusion-avant-2e-passage.sha256" 2>&1 | grep -vc ': OK$' | sed 's/^/   sorties du 1er passage changées ou absentes : /')
ls "$OUT/corpus-fusion" | grep -c -- '-2\.' | sed 's/^/   fichiers avec le suffixe -2 : /'

empreintes > "$OUT/originaux-apres.sha256"
if cmp -s "$OUT/originaux-avant.sha256" "$OUT/originaux-apres.sha256"; then echo "== originaux : inchangés"; else echo "== originaux : CHANGÉS"; fi
