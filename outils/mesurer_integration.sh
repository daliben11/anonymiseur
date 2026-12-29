#!/bin/bash
# Mesure de bout en bout après l'intégration (profils, contrôle par rendu, sorties en .anonymise.).
# Usage : mesurer_integration.sh <binaire anonymiseur> <dossier anonymiseur-lab> <python du juge> <dossier neuf>
# La liste de verite.json n'est JAMAIS donnée à l'outil : elle ne sert qu'au juge.
# Le juge cherche chaque sortie sous le nom de l'original : le script copie donc
# « x.anonymise.pdf » vers « <passage>.juge/x.pdf » avant de lancer le juge.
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
  mkdir -p "$OUT/$nom.juge"
  for f in "$OUT/$nom"/*.anonymise.*; do
    [ -e "$f" ] || continue
    b="$(basename "$f")"; cp "$f" "$OUT/$nom.juge/${b/.anonymise/}"
  done
  "$PY" "$LAB/controle_v3.py" "$OUT/$nom.juge" --verite "$verite" --sortie-json "$OUT/$nom.juge.json" > "$OUT/$nom.juge.txt" 2>&1
  echo "$?" > "$OUT/$nom.juge.code"
  echo "== $nom : cli code $(cat "$OUT/$nom.cli.code"), juge code $(cat "$OUT/$nom.juge.code")"
  grep -E "^Résumé|^ATTENTION|^À VÉRIFIER" "$OUT/$nom.cli.txt"
  grep -c "panicked" "$OUT/$nom.cli.err" | sed 's/^/   paniques : /'
  grep -E "TOUTES CATÉGORIES|CORPUS ENTIER|Leurres : .* au total|V3 VERDICT" "$OUT/$nom.juge.txt" | tail -4
}

VC="$LAB/corpus/verite.json"; VP="$LAB/corpus-pieges/verite.json"
lancer corpus-masquage-fusion "$VC" "$LAB/corpus" --modele "$MODELE"
lancer corpus-masquage-regles "$VC" "$LAB/corpus" --regles-seules
lancer corpus-strict-fusion   "$VC" "$LAB/corpus" --modele "$MODELE" --profil strict
lancer corpus-strict-regles   "$VC" "$LAB/corpus" --regles-seules --profil strict
lancer corpus-sans-ref-fusion "$VC" "$LAB/corpus" --modele "$MODELE" --sans-categorie REF
lancer pieges-fusion  "$VP" "$LAB/corpus-pieges/originaux" --modele "$MODELE"
lancer pieges-regles  "$VP" "$LAB/corpus-pieges/originaux" --regles-seules
lancer pieges-fusion-zones-retirees "$VP" "$LAB/corpus-pieges/originaux" --modele "$MODELE" \
  --retirer-zone word/afchunk.htm --retirer-zone word/embeddings/Classeur1.xlsx

# Second passage dans le même dossier de sortie : rien n'est écrasé, suffixe -2.
(cd "$OUT/corpus-masquage-fusion" && find . -type f -exec shasum -a 256 {} + | sort -k2) > "$OUT/avant-2e-passage.sha256"
"$BIN" "$LAB/corpus" --sortie "$OUT/corpus-masquage-fusion" --modele "$MODELE" > "$OUT/corpus-masquage-fusion-2.cli.txt" 2>&1
echo "== second passage : cli code $?"
(cd "$OUT/corpus-masquage-fusion" && shasum -a 256 -c "$OUT/avant-2e-passage.sha256" 2>&1 | grep -vc ': OK$' | sed 's/^/   sorties du 1er passage changées ou absentes : /')
ls "$OUT/corpus-masquage-fusion" | grep -c -- '\.anonymise-2\.' | sed 's/^/   fichiers avec le suffixe -2 : /'

# M7 : dossier de sortie égal au dossier d'entrée, 2 passages. Aucune sortie n'est reprise en entrée.
mkdir -p "$OUT/m7"; cp "$LAB/corpus/facture.pdf" "$LAB/corpus/contrat-travail.docx" "$OUT/m7/"
"$BIN" "$OUT/m7" --sortie "$OUT/m7" --regles-seules > "$OUT/m7-1.cli.txt" 2>&1; echo "== M7 passage 1 : cli code $?"; grep -E "^Résumé" "$OUT/m7-1.cli.txt"
"$BIN" "$OUT/m7" --sortie "$OUT/m7" --regles-seules > "$OUT/m7-2.cli.txt" 2>&1; echo "== M7 passage 2 : cli code $?"; grep -E "^Résumé|^IGNORÉ" "$OUT/m7-2.cli.txt"
"$BIN" "$OUT/m7/facture.pdf" --sortie "$OUT/m7" --regles-seules > "$OUT/m7-3.cli.txt" 2>&1; echo "== M7 fichier seul, sortie = son dossier : cli code $?"; grep -E "^FAIT|^Résumé" "$OUT/m7-3.cli.txt" | sed "s#$OUT/##g"
"$BIN" "$OUT/m7/facture.anonymise.pdf" --sortie "$OUT/m7b" --regles-seules > "$OUT/m7-4.cli.txt" 2>&1; echo "== M7 une sortie donnée en entrée : cli code $?"; grep -E "^IGNORÉ|^Aucun" "$OUT/m7-4.cli.txt" | sed "s#$OUT/##g"
ls "$OUT/m7" | tr '\n' ' '; echo

empreintes > "$OUT/originaux-apres.sha256"
if cmp -s "$OUT/originaux-avant.sha256" "$OUT/originaux-apres.sha256"; then echo "== originaux : inchangés"; else echo "== originaux : CHANGÉS"; fi
