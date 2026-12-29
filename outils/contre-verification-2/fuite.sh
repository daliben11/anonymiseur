V=$1; cd $2
for g in rien "Rivoire Peinture" "Rivoire" "Paul" "Odile" "rue"; do o=(--garder "$g"); [ "$g" = rien ] && o=()
dist/anonymiseur $V/fuite/in --sortie "$V/fuite/s-$g" "${o[@]}" >/dev/null 2>&1; echo "[$g] code $?"; unzip -p "$V/fuite/s-$g/r.anonymise.docx" word/document.xml | sed 's/<\/w:p>/ \/ /g;s/<[^>]*>//g'; echo; done
