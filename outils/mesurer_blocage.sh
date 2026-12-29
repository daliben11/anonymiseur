#!/bin/bash
# Passe les fichiers de contournement (outils/contre-verification/gen_blocage.py) dans la cli, un par un,
# puis cherche les secrets dans chaque fichier exporté par un chemin indépendant (chercher_fuite.py).
# Usage : mesurer_blocage.sh <binaire> <dossier des fichiers> <python> <dossier neuf> <mode> [options de la cli...]
# Une ligne par fichier : nom|code|état|paniques|fichiers écrits|fouille indépendante.
set -u
BIN="$1"; E="$2"; PY="$3"; O="$4"; MODE="$5"; shift 5
ICI="$(cd "$(dirname "$0")" && pwd)"
SECRETS="${SECRETS:-quintrec valcourt 0613572468}"
if [ -e "$O/$MODE" ]; then echo "Le dossier $O/$MODE existe : donnez un autre nom de mode." >&2; exit 2; fi
mkdir -p "$O/$MODE"
for f in "$E"/*; do
  n=$(basename "$f")
  case "$n" in *.json) continue;; esac
  debut=$(perl -MTime::HiRes=time -e 'printf "%.2f", time')
  perl -e 'alarm 300; exec @ARGV' "$BIN" "$f" --sortie "$O/$MODE/$n.d" "$@" > "$O/$MODE/$n.out" 2> "$O/$MODE/$n.err"
  code=$?
  fin=$(perl -MTime::HiRes=time -e 'printf "%.2f", time')
  etat=$(grep -oE "^(FAIT|BLOQUÉ|ERREUR|IGNORÉ)" "$O/$MODE/$n.out" | head -1)
  pan=$(grep -c "panicked" "$O/$MODE/$n.err")
  fouille="—"; ecrit=0
  for s in $(find "$O/$MODE/$n.d" -type f ! -path '*/rapports/*' 2>/dev/null); do
    ecrit=$((ecrit+1))
    fouille=$("$PY" "$ICI/contre-verification/chercher_fuite.py" "$s" $SECRETS 2>&1 | tail -1)
  done
  echo "$n|code=$code|${etat:-—}|panique=$pan|ecrits=$ecrit|$(perl -e "printf '%.1f s', $fin-$debut")|$fouille"
done | tee "$O/$MODE.txt"
