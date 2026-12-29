#!/bin/bash
# Mesure la détection sur un fichier de phrases dont la vérité donne des positions en octets.
# La note vient de `note_phrases.py` (outil de la contre-vérification).
#
# Usage : bash outils/mesurer_phrases.sh NOM PHRASES.txt VERITE.json
# Variables : BIN (exemple `detecter`), MODELE (dossier du modèle), NOTE (chemin de note_phrases.py),
#             SORTIES (facultatif, défaut : sorties/detection à la racine du dépôt).
set -u
ICI="$(cd "$(dirname "$0")/.." && pwd)"
SORTIES="${SORTIES:-$ICI/../../sorties/detection}"
NOM="$1"; TEXTE="$2"; VERITE="$3"
mesurer() {
    local cfg="$1"; shift
    local out="$SORTIES/$NOM-$cfg/json"
    mkdir -p "$out"
    rm -f "$out"/*.json
    "$BIN" "$@" --sortie-json "$out" "$TEXTE" 2> "$SORTIES/$NOM-$cfg/execution.txt" || cat "$SORTIES/$NOM-$cfg/execution.txt"
    echo "-- $cfg"
    python3 -I "$NOTE" "$VERITE" "$out"/*.json | tail -n +2
}
mesurer cles --mode cles --sans-propagation
mesurer regles-sans-propagation --mode regles --sans-propagation
mesurer regles --mode regles
mesurer fusion-sans-propagation --mode fusion --dossier-modele "$MODELE" --sans-propagation
mesurer fusion --mode fusion --dossier-modele "$MODELE"
