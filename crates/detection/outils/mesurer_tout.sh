#!/bin/bash
# Lance toutes les configurations de mesure sur un jeu de textes, puis écrit une ligne par configuration.
#
# Usage : bash outils/mesurer_tout.sh PREFIXE
# Variables : les mêmes que outils/mesurer.sh, plus MODELE (dossier du modèle).
# Les résultats vont dans $SORTIES/PREFIXE-<configuration>/.
set -u
ICI="$(cd "$(dirname "$0")" && pwd)"
P="$1"
lancer() {
    local nom="$P-$1"; shift
    echo "=== $nom : $*"
    bash "$ICI/mesurer.sh" "$nom" "$@" | grep -v "\.txt : "
}
lancer cles --mode cles --sans-propagation
lancer regles-sans-propagation --mode regles --sans-propagation
lancer regles --mode regles
lancer regles-par-canal --mode regles --par-canal
lancer fusion-sans-propagation --mode fusion --dossier-modele "$MODELE" --sans-propagation
lancer fusion --mode fusion --dossier-modele "$MODELE"
lancer fusion-par-canal --mode fusion --dossier-modele "$MODELE" --par-canal
