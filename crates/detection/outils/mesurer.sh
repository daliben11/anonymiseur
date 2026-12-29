#!/bin/bash
# Mesure une configuration de la détection sur des textes déjà extraits, puis lance le juge.
#
# Usage : outils/mesurer.sh NOM [options de l'exemple `detecter`...]
# Exemple : outils/mesurer.sh regles --mode regles
#
# Variables obligatoires :
#   BIN     binaire de l'exemple (…/release/examples/detecter)
#   TEXTES  dossier des .txt à lire
#   VERITE  fichier verite.json
#   JUGE    chemin de controle_v3.py
#   PYTHON  python du venv du juge
# Variable facultative :
#   SORTIES dossier des résultats (défaut : sorties/detection à la racine du dépôt, ignoré par git)
set -u
ICI="$(cd "$(dirname "$0")/.." && pwd)"
SORTIES="${SORTIES:-$ICI/../../sorties/detection}"
NOM="$1"; shift
OUT="$SORTIES/$NOM"
mkdir -p "$OUT/caviarde" "$OUT/json"
# Retire les fichiers d'une mesure précédente du même nom.
rm -f "$OUT"/caviarde/*.txt "$OUT"/json/*.json "$OUT"/controle.json "$OUT"/controle.txt "$OUT"/execution.txt
# /usr/bin/time -l : temps total et mémoire maximale du processus
/usr/bin/time -l "$BIN" "$@" --sortie-caviardee "$OUT/caviarde" --sortie-json "$OUT/json" "$TEXTES"/*.txt 2> "$OUT/execution.txt"
echo "code detecter : $?"
grep -E " ms|real|maximum resident|erreur" "$OUT/execution.txt"
"$PYTHON" "$JUGE" "$OUT/caviarde" --verite "$VERITE" --sans-ocr --sortie-json "$OUT/controle.json" > "$OUT/controle.txt" 2>&1
echo "code juge : $?"
