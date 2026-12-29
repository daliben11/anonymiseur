# Contre-vérification 2 : profils, termes, contrôle par rendu, appli

Date : 2026-12-29. Machine : macOS arm64. Rôle : mesurer. Aucun code du produit n'est modifié. Aucun commit.
Binaire mesuré : `dist/anonymiseur`, 31 605 904 octets, sha256 `72591f22c4fe74c8…`.
`MESURES.md` décrit un autre binaire (31 589 392 octets, `48080367a4b79942…`).

Mots employés :
- **exécuté** : j'ai lancé l'essai. **lu** : j'ai seulement lu le code.
- **connue** : la valeur est aussi en clair dans le corps du document, et l'outil l'y a trouvée et retirée.
- **jamais détectée** : la valeur n'est qu'à l'endroit caché.

## Mise à jour après ce rapport (même jour, écrite par l'auteur des corrections)

Le reste du document décrit l'état AVANT ces corrections.

| N° | Correction | Preuve |
|---|---|---|
| GN3 | Un SVG avec des tracés est une zone non lue : il bloque le DOCX | `e09` rejoué : BLOQUÉ, code 3, aucun fichier écrit. Test unitaire |
| GN6 | Le choix « à vérifier » survit à une nouvelle détection | Test `crates/appli/tests/coeur.rs`, en règles seules |
| MN1 | Un réglage annule les exports en attente, avec un message | Test `crates/appli/tests/coeur.rs`, en règles seules |
| MN2 | Phrase du README corrigée. Le nom de fichier n'est toujours pas traité | — |

Non-régression : corpus 104/104 (masquage et strict, fusion), pièges 43/45 et 2 bloqués. Tests : 330 réussis, 1 ignoré.
Le contre-vérificateur n'a pas relu ces corrections. GN1, GN2, GN4, GN5 et NV1 restent ouverts.
Nouvelle CLI : sha256 `71e973edf83655dc…`. Scripts gardés dans `outils/contre-verification-2/`.

## Résultat court

1. Les chiffres du corpus annoncés sont exacts : 104/104 en fusion, 91/104 en règles seules.
2. G1 à G4 sont fermés **sur leurs fichiers d'origine**. G1 et G2 se rouvrent avec des variantes.
3. **13 nouveaux fichiers sur 51 sont exportés avec le code 0 alors qu'une valeur retirée ailleurs reste récupérable.** 0 panique.
4. Hors corpus (document neuf) : 23 données sur 25 retirées en entier (92 %), 9 références sur 10, 0 leurre retiré sur 10.
5. Appli : 2 défauts reproduits dans `coeur.rs`. Un export peut partir avec d'anciens choix. Un choix de l'utilisateur est effacé sans message.

## 1. Annoncé, mesuré, verdict (exécuté)

| Point | Annoncé | Mesuré | Verdict |
|---|---|---|---|
| Corpus, masquage, fusion | 104/104, leurres 0/14, références 5/5 | 104/104, 0/14, 5/5, juge code 0 | vérifié |
| Corpus, masquage, règles seules | 91/104, 13 fuites (9 sociétés, 4 noms) | 91/104, 13 fuites (9 sociétés, 4 noms) | vérifié |
| Corpus, strict, fusion | 104/104, 0/14, 5/5 | identique | vérifié |
| Corpus, strict, règles seules | 91/104 | 91/104 | vérifié |
| Corpus, `--sans-categorie REF` | 104/104, références 0/5 | identique | vérifié |
| Pièges, fusion | 43/45, 2 fuites, 2 bloqués | identique | vérifié |
| Pièges, règles seules | 30/45, 7 fuites, 8 « non contrôlé » | identique | vérifié |
| Pièges, zones retirées | 60/62, 2 fuites | identique | vérifié |
| 51 fichiers de contournement, 2 modes | 29 faits, 8 bloqués, 13 erreurs, 1 ignoré, 0 panique | identique dans les 2 modes | vérifié |
| Exports lisibles : `--valeurs` / fusion | 0 / 1 (d14) | 0 / 1 (d14, jamais détectée) | vérifié |
| Document « sinistre », fusion | 36/40 | 18/20 par fichier, par lecture du texte de sortie (juge non relancé) | vérifié |
| Second passage | 6 fichiers `-2`, 0 sortie changée | identique | vérifié |
| Originaux | inchangés | sha256 égaux | vérifié |
| « Une valeur retrouvée ou une partie non lue bloque » | oui | 13 contre-exemples | **contesté** |

## 2. Anciens défauts (exécuté)

| N° | État | Preuve |
|---|---|---|
| G1 texte en tracés | fermé sur `p08` ; **rouvert** en variante | GN1, GN3, NV1 |
| G2 scan en bandes | fermé sur `p09`, `p09b` ; **rouvert** en variante | GN1 |
| G3 texte dans le masque | fermé en PDF (`p13`) ; **équivalent ouvert en DOCX** | GN4 |
| G4 nom de partie | fermé | `d16`, 2 modes |
| M1 leurres hors corpus | en partie : le NIR à clé fausse reste ; « Saunier Duval » est encore retirée ; `--garder` la garde | sinistre, `termes/` |
| M2 NIR à clé fausse | fermé : non retiré, signalé « À vérifier » | sinistre |
| M3 retrait partiel | fermé sur les 2 exemples. Un retrait partiel sans alerte existe encore : « BP 40127, … Cedex 1 » | section 3 |
| M4 base64 | fermé : bloqué, code 3 | `d18` |
| M5 image tournée de 90° ou 270° | **ouvert** : un gros pavé couvre les lignes voisines. Sur le piège `scan-tourne90`, « Boulangerie Les Trois Épis SARL » reste lisible | images regardées |
| M6 PDF abîmé | fermé : avertissement sur `p05` et `p05c` | sorties de la cli |
| M7 sortie = dossier d'entrée | fermé : noms `.anonymise.`, jamais repris en entrée | mesure M7 |

Sur le scan du corpus, la société est maintenant couverte en entier (image regardée). L'ancienne réserve tombe.

## 3. Chiffre hors corpus (exécuté)

Document neuf de 3 pages : facture, courrier d'assurance, convocation. Vérité écrite avant le premier passage.
Même texte en PDF et en DOCX. « En entier » : aucun mot de la valeur ne reste.

| Mode | Données en entier | En partie | Intactes | Références | Leurres retirés |
|---|---|---|---|---|---|
| Masquage, fusion | **23/25** | 2 | 0 | **9/10** | **0/10** |
| Masquage, règles seules | 13/25 | 2 | 10 (7 noms, 3 sociétés) | 9/10 | 0/10 |
| Strict, fusion | 23/25 | 2 | 0 | 9/10 | 2/10 (le montant et la date, par conception) |

Le PDF et le DOCX donnent les mêmes nombres.

- En partie : « BP 40127, 38009 Grenoble Cedex 1 ». Il reste « BP 40127, » et « Cedex 1 ».
- En partie selon mon script : « 3, place du Champ-de-Mars, 73000 Chambéry ». C'est une fausse alerte : « Chambéry » vient du leurre « Tribunal judiciaire de Chambéry ». Le chiffre corrigé est donc **24/25**. Je garde 23/25 comme chiffre brut.
- Référence manquée : `EXP_26_3391` après « rapport n° ».
- Limite : un seul document, écrit par une seule personne. C'est un ordre de grandeur.

## 4. Défauts graves

Règle : export, code 0, valeur connue encore récupérable dans la sortie. Tout est exécuté, en fusion.

| N° | Cas | Fichiers | Cause probable (lue) |
|---|---|---|---|
| GN1 | PDF : tracés ou petites images que le rendu ne montre pas. Calque masqué, blanc sur blanc, hors page, sous un cache blanc | `q03b`, `q03d`, `q07`, `q07b`, `q17`, `q18` | `crates/pdf/src/relecture.rs:198` ne juge que l'image visible. `document.rs:352` compte les petites images, mais avec OCR ce compte ne sert pas (`relecture.rs:168`). `controle/src/pdf.rs:561` a le même angle mort |
| GN2 | PDF : image non dessinée qui reste dans le fichier. Image des ressources, `/Alternates`, `/Thumb` | `q19`, `q21`, `q22` | Le contrôle saute les images (`controle/src/pdf.rs:217` et `:278`) et compte sur le rendu. Rien ne les liste |
| GN3 | DOCX : image SVG dont le texte est en tracés. **Le texte est visible.** | `e09` | `docx/src/partie.rs:622` : le SVG est lu comme du XML. Il n'est jamais rendu. Aucun avertissement |
| GN4 | DOCX : PNG avec transparence. Texte blanc sur fond transparent, ou texte sous des pixels transparents | `e07b`, `e07c` | `ocr/src/redressement.rs:55` pose l'image sur du blanc. `docx/src/images.rs:238` réécrit les pixels cachés |
| GN5 | DOCX : texte écrit caractère par caractère avec `w:sym` | `e13` | Ni la crate `docx` ni le contrôle ne lisent `w:sym` |
| GN6 | Appli : numéro « à vérifier » coché, puis réglage changé. Le choix est effacé et le numéro est exporté | essai S4 | `appli/src/coeur.rs:990` |

Portée :
- GN3 est le plus probable : logos et schémas SVG.
- GN1 demande d'afficher un calque, ou d'ouvrir le fichier dans un éditeur.
- GN2 demande un outil d'extraction d'images.
- GN5 est rare : Word écrit `w:sym` surtout pour des symboles.

### Reproduction

`V` = un dossier de travail qui contient les scripts de `outils/contre-verification-2/` et un venv Python.

```bash
export PATH=/opt/homebrew/bin:$PATH; cd $V
P=<racine du dépôt>
# fabriquer les 51 fichiers (neuf/in doit exister et être vide)
venv/bin/python gen_neuf.py neuf/in $P/../anonymiseur-lab $P/outils/contre-verification/gen_blocage.py
# un cas : export, fouille, puis révélation de ce qui est caché
bash lancer_neuf.sh essai 'q03b*'                    # GN1 ; changez le motif pour les autres PDF
bash lancer_neuf.sh essai 'e09*'                     # GN3 ; aussi e07b, e07c, e13
venv/bin/python voir_docx.py $P/outils/contre-verification $V   # rend le SVG, sépare l'alpha, décode w:sym (lit neuf/fusion)
venv/bin/python suite.py $P/outils/contre-verification          # retire le cache blanc de la sortie q17
```

La commande du produit seule : `cd $P && dist/anonymiseur $V/neuf/in/e09-svg-traces.docx --sortie <dossier neuf>` : `FAIT`, code 0.

## 5. Valeurs jamais détectées (exécuté, compté à part)

| N° | Cas | Résultat |
|---|---|---|
| NV1 | PDF : texte **visible** en tracés, posé sur une image de fond de page (`n1`) | FAIT, code 0. Nom, téléphone et e-mail lisibles à l'œil |
| NV2 | Tracés blancs (`n2`), tracés dans un calque masqué (`n4`) | FAIT, récupérables |
| NV3 | PNG à pixels transparents (`n5`), SVG en tracés (`n6`) | FAIT, récupérables |
| NV4 | URL d'un lien externe (`d14`) | FAIT, déjà connu |
| — | Texte blanc sur blanc (`n3`) | trouvé et retiré |

NV1 est important. `relecture.rs:152` écarte tout mot posé sur une image « lue à part ». Avec un fond de page, tous les mots sont écartés.
Avec une valeur connue, le même cas est bloqué (`q09`). Avec une valeur inconnue, rien ne prévient.

## 6. Défauts moyens

| N° | Défaut | Statut |
|---|---|---|
| MN1 | Appli : export avec d'anciens choix (détail en section 8) | exécuté, 3 fois sur 3 |
| MN2 | Le nom du fichier n'est jamais traité. `Dossier_Cyprien_Esnault-Lebrun.docx` donne `Dossier_Cyprien_Esnault-Lebrun.anonymise.docx`, sans avertissement. Le nom retiré du texte reste dans le nom de la sortie et dans le rapport JSON. Le README dit que le rapport « ne contient aucune donnée personnelle » | exécuté |
| MN3 | Blocage sans issue : nom encodé en `%C3%A9…` dans un champ `HYPERLINK "mailto:…?subject="`. Le document est bloqué, et aucune zone n'est proposée. Même effet pour un commentaire XML | exécuté : `b3`, `e15` |
| MN4 | Graphique DOCX : téléphone gardé comme nombre (`613572468`, sans le zéro) dans `c:v` | exécuté : `e03b` |
| MN5 | M5 reste ouvert | exécuté |
| MN6 | « BP … Cedex » : retrait partiel sans alerte | exécuté |

## 7. Ce qui tient, et les termes (exécuté)

Contournements qui échouent : texte blanc, texte hors page, texte hors CropBox, texte ou image dans un calque masqué, police Type3 (visible, blanche, avec ou sans table), XObject imbriqué (texte et tracés), pièce jointe, annotation avec fichier, annotation cachée, motif, masque d'ExtGState, signets, étiquettes de page, JavaScript, `ActualText`, nom de police, texte blanc ou invisible sans ToUnicode, `w:vanish`, SmartArt, graphique (texte), zone VML, en-tête de première page (partie seule, sans `titlePg`), glossaire, TIFF de 2 pages, GIF de 2 images, métadonnée PNG compressée, coupures entre balises, signet, liste déroulante, texte de remplacement.
Bloqués, donc sûrs : tracés de 3 points, tracés connus sur image de fond, image DOCX en bandes, XML en UTF-16, EMZ.

Bilan des 62 fichiers neufs : 54 faits, 8 bloqués, 0 panique. Les 51 de `neuf/in` portent des valeurs connues. Les 11 de `neuf2/in` : 6 valeurs jamais détectées, 5 essais de blocage.

Termes, sur un DOCX (corps, en-tête, commentaire, titre et auteur, image), un PDF et un scan :

| Essai | Résultat |
|---|---|
| `--ajouter "Projet Atlas"` | retiré partout, 5 endroits du DOCX, PDF, scan ; aussi `projet_atlas`, `PROJET-ATLAS`, `ProjetAtlas` |
| `--garder "Saunier Duval"` | gardé dans le corps, l'image et le scan. « Paul Duval » et « Claire Saunier » restent retirés |
| `--garder "Duval"`, `"Claire"`, `"Odile"` | seul le mot gardé reste ; le reste du nom est retiré |
| `--garder "38000"` | sans effet, sans message : la règle d'adresse gagne |
| `--garder "Rivoire Peinture"`, avec un « M. Rivoire » | sans effet sur « Rivoire », sans message. Sens sûr |
| `--garder "a"` et `"."` | aucune fuite |
| Même terme dans les 2 listes | « caviarder » gagne |

Fuite d'une AUTRE donnée à cause d'un terme gardé : 0 trouvée sur ces essais.

## 8. Appli

### Reproduit par exécution

J'ai compilé `coeur.rs` tel quel dans un programme d'essai (`$V/course`), en règles seules. L'appli n'a pas été lancée.

```bash
cd $V/course && CARGO_TARGET_DIR=<dossier de compilation> TESSERACT_RS_CACHE_DIR=$P/cache/tessrs-cache \
  cargo run --offline -- $PWD/<dossier neuf> in/scan.pdf in/texte.pdf in/nir.pdf
../venv/bin/python lire.py <dossier neuf>
```

**MN1, course réglage / export** (essai S2) :
1. Un autre document occupe le moteur. L'utilisateur clique « Exporter » : la tâche attend.
2. Il passe en profil strict. L'interface se met à jour.
3. Il clique encore « Exporter ». L'appli répond « 1 document posé ».
4. Le fichier écrit porte encore les dates et les montants. L'état revient à « à relire », sans dire qu'un fichier est sur le disque.

Cause : `poser` ignore la tâche en double (`coeur.rs:294`). La première tâche passe donc avant la nouvelle détection.
`exporter` (`coeur.rs:1063`) voit un aperçu périmé et appelle `produire` avec l'ancienne analyse, puis il exporte.
Un clic après le changement, sans export déjà en attente, donne le bon résultat (témoin S3).
Un terme ajouté pendant l'attente est bien retiré (essai S1) : `produire` relit la liste des termes.

**GN6, choix effacé** (essai S4, 3 fois sur 3) : l'utilisateur coche un NIR à clé fausse dans le document 1. Il ajoute un terme sans rapport depuis le document 2. « Tout exporter » écrit le NIR en clair. Aucun message.

### Lu seulement

| Question | Réponse |
|---|---|
| Chemin libre donné par l'interface | Non. Chaque commande prend un identifiant. Les dialogues s'ouvrent côté Rust |
| `innerHTML` avec du texte de document | Non dans `app.js`. `docx-preview` ne l'emploie que pour vider ou poser une espace |
| Permissions | 20 commandes, plus `listen` et `unlisten`. Rien en trop vu. Aucun fs, shell, http |
| CSP | `default-src 'none'`, aucun hôte externe. Seul `style-src 'unsafe-inline'` est large ; il sert à `docx-preview` |
| Document bloqué sur disque ou exportable | Non. L'aperçu vient de la mémoire. L'export est refusé 2 fois (`coeur.rs`, puis `moteur::exporter`) |
| Autotest dans l'appli livrée | Non : 0 chaîne « autotest » dans le binaire du bundle (`strings`, exécuté) |

Mineurs, lus :
- Si la nouvelle détection échoue (`echec`, `coeur.rs:998`), l'ancienne analyse reste. Un export en attente peut alors partir avec elle.
- « Retirer » ou « Vider » pendant un export en cours : le fichier est quand même écrit.
- Les aperçus d'un arrêt brutal ne sont effacés au lancement suivant que sous Unix (`main.rs:190`).

## 9. Non vérifié

- L'appli en marche : fenêtre, clics, aperçus, bundle signé.
- Les tests du dépôt (322 annoncés), `clippy`, la recompilation du produit, `cargo tree`, le passage réseau coupé.
- MN1 et GN6 avec le modèle : essais en règles seules.
- Vrais documents. Ouverture des sorties dans Word, LibreOffice ou Acrobat. Windows et Linux.
- Les 62 fichiers neufs en règles seules et en profil strict.
- Revue à l'œil : 4 scans seulement. Le reste passe par le texte et l'OCR.
- Police incorporée dans un DOCX, JBIG2, CCITT, CMap CJK, PDF signé, formulaire XFA.
