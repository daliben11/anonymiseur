#!/bin/bash
# Lance la cli sur chaque fichier d'essai, un par un. Usage : lancer_blocage.sh <mode> [options de la cli...]
BIN="${BIN:?BIN = binaire anonymiseur}"
E="${ENTREE:?ENTREE = dossier des fichiers d'essai}"
S="${SORTIE:?SORTIE = dossier de travail}"
MODE="$1"; shift
O=$S/sortie-$MODE
if [ -e "$O" ]; then echo "Le dossier $O existe : donnez un autre nom de mode." >&2; exit 2; fi
mkdir -p "$O"
for f in "$E"/*; do
  n=$(basename "$f")
  perl -e 'alarm 180; exec @ARGV' "$BIN" "$f" --sortie "$O/$n.d" "$@" > "$O/$n.out" 2> "$O/$n.err"
  code=$?
  etat=$(grep -oE "^(FAIT|BLOQUÉ|ERREUR|IGNORÉ)" "$O/$n.out" | head -1)
  pan=$(grep -c "panicked" "$O/$n.err")
  ecrit=$(find "$O/$n.d" -type f ! -path '*/rapports/*' 2>/dev/null | wc -l | tr -d ' ')
  echo "$n|code=$code|${etat:-—}|panique=$pan|fichiers_ecrits=$ecrit"
done
