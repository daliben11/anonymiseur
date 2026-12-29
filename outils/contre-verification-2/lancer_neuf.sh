#!/bin/bash
# lancer_neuf.sh <mode> <motif> [options]
V=$(cd "$(dirname "$0")"; pwd); P="${RACINE:?RACINE = racine du dépôt}"; M=$1; shift; G=$1; shift; cd $P
E=${ENTREE:-$V/neuf/in}
for f in $E/$G; do n=$(basename $f); O=$V/neuf/$M/$n.d; mkdir -p $O
 dist/anonymiseur $f --sortie $O "$@" >$O.out 2>$O.err; c=$?
 e=$(grep -oE "^(FAIT|BLOQUÉ|ERREUR|IGNORÉ)" $O.out|head -1); pan=$(grep -c panicked $O.err); r="—"; v="—"
 for s in $O/*.anonymise.*; do [ -e $s ] || continue
  r=$($V/venv/bin/python -W ignore $P/outils/contre-verification/chercher_fuite.py $s ${MOTS:-quintrec barnabe 0613572468} 2>&1 | cut -c1-230|tr '\n' ' ')
  case $s in *.pdf) v=$($V/venv/bin/python -W ignore $V/revele.py $P/outils/contre-verification $s ${MOTS:-quintrec barnabe 0613572468} 2>&1|tail -1);; esac
 done
 echo "$n|$c|$e|pan=$pan|$r|REVELE $v"; done
