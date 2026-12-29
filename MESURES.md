# Mesures — intégration (profils, termes, contrôle par rendu, API en deux temps)

Date : 29 décembre 2026. Machine : Mac (darwin, arm64). Aucun réseau.
Binaire mesuré : `dist/anonymiseur`, 31 589 392 octets, sha256 `48080367a4b79942…`.
Les données sont fictives. Le juge est `anonymiseur-lab/controle_v3.py`.
Le produit ne lit jamais `verite.json`. Seul le juge le lit.

## Comment refaire les mesures

```sh
export CARGO_TARGET_DIR=<dossier hors dépôt>
export TESSERACT_RS_CACHE_DIR=$PWD/cache/tessrs-cache
cargo build --workspace --offline
cargo test --workspace --offline
cargo build --release -p cli --offline
bash outils/mesurer_integration.sh <binaire> <anonymiseur-lab> <python du lab> <dossier neuf>
python3 outils/resumer_mesure.py <dossier neuf>
bash outils/mesurer_blocage.sh <binaire> <dossier des fichiers de contournement> <dossier neuf>
```

`mesurer_integration.sh` copie chaque `x.anonymise.pdf` sous le nom d'origine avant le juge.
Le juge cherche les fichiers par leur nom d'origine.

## Compilation et tests

| Commande | Résultat |
|---|---|
| `cargo build --workspace --offline` | réussi |
| `cargo build --release -p cli --offline` | réussi |
| `cargo test --workspace --offline` | code 0 ; 322 réussis, 0 échec, 1 ignoré |
| `cargo clippy -p moteur -p cli --all-targets --offline` | 0 erreur ; avertissements de style non corrigés |
| `cargo tree -p cli -e normal --offline` | 421 lignes, 0 crate réseau |
| `nm -u dist/anonymiseur` | 0 symbole de socket |
| `sandbox-exec` (réseau interdit) sur le corpus | code 0, 6 exports ; 3 sorties comparées, identiques octet pour octet |

## Corpus (6 documents, 104 données, 19 leurres)

Les 19 leurres : 5 NUMERO (références de dossier, de facture, de contrat), 10 INSTITUTION, 4 VILLE.
Le profil Masquage retire les références par décision. Elles sont comptées à part.

| Passage | Rappel | Fuites | Leurres retirés hors références | Références retirées | Bloqués |
|---|---|---|---|---|---|
| Masquage, fusion (règles + modèle) | 104/104 | 0 | 0/14 | 5/5 | 0 |
| Masquage, règles seules | 91/104 | 13 (9 sociétés, 4 noms) | 0/14 | 5/5 | 0 |
| Strict, fusion | 104/104 | 0 | 0/14 | 5/5 | 0 |
| Strict, règles seules | 91/104 | 13 | 0/14 | 5/5 | 0 |
| Masquage, fusion, `--sans-categorie REF` | 104/104 | 0 | 0/14 | 0/5 | 0 |

Le profil strict ajoute 22 détections DATE et 28 détections MONTANT sur le corpus.
Le critère "aucun leurre retiré" est atteint hors références. Avec les références, il ne l'est pas (5/19), par décision.

### Temps par document, fusion, contrôle par rendu compris

| Document | Total (s) | Dont contrôle (s) |
|---|---|---|
| bulletin (scan, 1 page) | 2,28 | 0,77 |
| contrat (DOCX) | 0,42 | 0,05 |
| courrier (DOCX) | 0,58 | 0,21 |
| dossier médical (PDF) | 1,21 | 0,79 |
| facture (PDF) | 1,23 | 0,84 |
| jugement (PDF, 2 pages) | 3,21 | 2,19 |

Scans du corpus pièges : 2,3 à 3,9 s par document.

## Corpus pièges (7 fichiers, 62 données)

| Passage | Exportés | Rappel sur les exportés | Fuites | Leurres hors références | Références |
|---|---|---|---|---|---|
| Fusion | 5 (2 DOCX bloqués, code 3) | 43/45 | 2 (matricule sur fond gris, téléphone en tableau) | 0 | 4/4 |
| Règles seules | 5 | 30/45 | 7 ; 8 "non contrôlé" | voir note | 4/4 |
| Fusion, zones non lues retirées | 7 | 60/62 | 2 | 0 | 4/4 |

Note : en règles seules, le juge compte 1 leurre INSTITUTION retiré sur `scan-incline5`.
J'ai regardé l'image de sortie : le texte est encore visible. C'est une erreur de lecture du juge.
Les 2 fuites du passage fusion sont des données que la détection n'a pas vues sur un scan. Le contrôle ne cherche que les valeurs retirées. Il ne les voit donc pas.

## Fichiers de contournement du vérificateur (51 fichiers, dont G1 à G4)

Recherche indépendante des valeurs dans les sorties (`chercher_fuite.py`), hors produit.

| Mode | Fait | Bloqué | Erreur | Ignoré | Panique | Exports avec donnée lisible |
|---|---|---|---|---|---|---|
| `--valeurs` (valeurs données) | 29 | 8 | 13 | 1 | 0 | 0 |
| `--regles-seules --ajouter` (4 termes) | 29 | 8 | 13 | 1 | 0 | 0 |
| Fusion, sans terme | 29 | 8 | 13 | 1 | 0 | 1 (d14) |
| Règles seules, sans terme | 29 | 8 | 13 | 1 | 0 | 2 (d14, d15) |

- G1 (p08), G2 (p09, p09b), G3 (p13), G4 (d16) : aucune donnée lisible en sortie.
- d14 : le nom est seulement dans l'URL d'un lien externe. La détection ne le voit pas.
- d15 : le nom est dans `customXml`, sans civilité. Les règles seules ne le voient pas.
- d14 et d15 sont des manques de détection. Le contrôle ne cherche que les valeurs retirées.
- Le critère "aucun export avec donnée lisible" est atteint quand la valeur est connue de l'outil. Il n'est pas atteint en détection automatique (1 et 2 fichiers).

## Hors corpus (dossier "sinistre", PDF et DOCX, 20 données et 8 leurres par fichier)

| Passage | Rappel | Remarques |
|---|---|---|
| Fusion | 36/40 | manques : nom en minuscules, adresse sans numéro |
| Règles seules | 26/40 | |
| Fusion, `--garder "Saunier Duval"` | 36/40 | la marque reste |

Leurres en fusion : la marque "Saunier Duval" est retirée (2/2) ; le numéro de contrat est retiré (référence).
Un NIR à clé fausse reste en place et sort dans la liste "À vérifier".
En profil strict, la date leurre est retirée aussi, par conception.

## Noms de sortie, M6, M7, modèle absent

| Point | Résultat mesuré |
|---|---|
| Nom de sortie | `<nom>.anonymise.<ext>` ; second passage : 6 fichiers `.anonymise-2.`, 0 sortie modifiée |
| M7, sortie = dossier d'entrée | 2 passages : les sorties sont ignorées en entrée ("déjà une sortie de l'outil") |
| M7, fichier `.anonymise` donné seul | IGNORÉ, "Aucun document à traiter", code 1 |
| Originaux | sha256 inchangés |
| M6, PDF abîmé puis réparé | avertissement dans le résumé et le rapport sur p05 et p05c ; aucun sur PDF sain, flux d'objets, PDF incrémental |
| Modèle absent | message qui propose `--modele` ou `--regles-seules`, code 1 |

## Non exécuté

- Windows et Linux.
- Ouverture des sorties dans Word et Acrobat.
- Documents réels.
- Revue visuelle des sorties (1 seule image regardée).

## Limites, telles que mesurées

1. Le contrôle cherche les valeurs retirées. Une donnée jamais détectée passe (d14, d15, 2 fuites des pièges).
2. Un terme ajouté est cherché tel quel, avec ses variantes `.`, `_`, `-`. Le nom de famille seul doit être ajouté à part.
3. Règles seules : 91/104 sur le corpus. Les sociétés et les noms sans civilité demandent le modèle.
4. Le signe "flux zlib non strict" peut avertir sur un PDF réel mal écrit mais lisible. Non mesuré sur des PDF réels.
5. Le contrôle ne met pas en page les DOCX. Il lit les parties XML et les images.

---

# Ancien relevé (étapes 2 à 4, avant l'intégration)

Les chiffres ci-dessous datent du binaire précédent. Le script `outils/mesurer_chaine.sh` cité ne suit plus les noms de sortie actuels.

## Mesures — étapes 2, 3 et 4 du plan

Date : 2026-12-29. Machine : macOS arm64, cargo 1.101.
Référence : `anonymiseur-lab/ARCHITECTURE.md`, section 6.

**Réserve générale.** Tous les fichiers mesurés sont synthétiques (reportlab, python-docx, PyMuPDF).
Aucun vrai document de Word, de LibreOffice ou de scanner n'a été essayé.
L'auteur des règles de détection a lu le corpus : les chiffres du corpus sont optimistes.

### Comment refaire les mesures

```bash
export CARGO_TARGET_DIR=<dossier hors du dépôt>
export TESSERACT_RS_CACHE_DIR=<cache de tesseract-rs>
export PATH=/opt/homebrew/bin:$PATH        # le juge appelle le binaire tesseract
cargo build --workspace --offline
cargo test --workspace --offline
cargo build --release -p cli --offline
bash outils/mesurer_chaine.sh $CARGO_TARGET_DIR/release/anonymiseur <anonymiseur-lab> <python du juge> <dossier neuf>
```

- Juge : `anonymiseur-lab/controle_v3.py`. Vérités : `corpus/verite.json` (104 données, 19 leurres) et `corpus-pieges/verite.json`.
- Le script écrit, pour chaque passage, la sortie de la cli, son code, la sortie du juge et son code.
- Détection : la liste de `verite.json` n'entre PAS dans les passages « fusion » et « règles seules ».
- Modèle : `bardsai/eu-pii-anonimization-multilang` (ONNX quantifié). OCR : Tesseract 5.5.5 lié en statique, français.

### Tableau des critères

| Étape | Critère du plan | Valeur mesurée | Atteint | Passage du script |
|---|---|---|---|---|
| 2 | Avec la liste de `verite.json` : 57/57 (PDF) et 47/47 (DOCX) | 104/104 supprimées, 6 fichiers PROPRE, juge code 0 | oui | `corpus-valeurs` (cli `--valeurs corpus/verite.json`) |
| 2 | 0 fuite par zone | 0 fuite dans les 15 emplacements | oui | `corpus-valeurs` |
| 2 | 0 leurre supprimé sur 19 | 0/19 | oui | `corpus-valeurs` |
| 2 | Compilation `--offline` | `cargo build --workspace --offline` réussit, avec Tesseract et ONNX Runtime pris dans les caches locaux | oui | commande ci-dessus |
| 3 | Rappel de bout en bout au moins égal à la fusion sur texte extrait (bardsai : 103/104) | 104/104 selon le juge. Revue visuelle : 1 société reste lisible en partie sur le scan (voir « Écarts ») | oui selon le juge ; réserve visuelle | `corpus-fusion` |
| 3 | 0 leurre supprimé sur 19 | 0/19 | oui | `corpus-fusion` |
| 3 | 0 fuite dans métadonnées, annotation, champ, propriété, auteur de révision | métadonnées 2/2, annotation 3/3, champ 1/1, propriété 5/5, auteur de révision 1/1 | oui | `corpus-fusion` |
| 4 | Le classeur incorporé et l'`altChunk` donnent « bloqué » et un code non nul | 2 documents sur 2 bloqués, code 3, en fusion et en règles seules | oui | `pieges-fusion`, `pieges-regles` |
| 4 | 0 fichier exporté avec une zone non lue | 0 sur 45 rapports lus (7 passages de la cli) | oui | lecture des `rapports/*.json` |

Tests : `cargo test --workspace --offline` : 243 réussis, 0 échec, 1 ignoré (doctest, voulu).

### Mesure de bout en bout sur le corpus (104 données, 19 leurres)

| Mode | Supprimées | Leurres supprimés | Documents bloqués | Verdict du juge | Code cli | Code juge |
|---|---|---|---|---|---|---|
| Fusion (règles + bardsai) | 104/104 (100 %) | 0/19 | 0/6 | PROPRE, 6 fichiers sur 6 | 0 | 0 |
| Règles seules | 91/104 (87,5 %) | 0/19 | 0/6 | FUITE, 6 fichiers sur 6 | 0 | 1 |
| Liste de `verite.json` (étape 2) | 104/104 | 0/19 | 0/6 | PROPRE | 0 | 0 |

Restes partiels vus par le juge : fusion 0 ; règles seules 1 faible (« Maxime », prénom d'un nom supprimé).

#### Par catégorie

| Catégorie | Total | Fusion | Règles seules |
|---|---|---|---|
| NOM | 37 | 37 | 33 |
| SOCIETE | 10 | 10 | 1 |
| ADRESSE | 11 | 11 | 11 |
| TEL | 13 | 13 | 13 |
| EMAIL | 7 | 7 | 7 |
| DATE_NAISSANCE | 5 | 5 | 5 |
| SIRET | 5 | 5 | 5 |
| SIREN | 3 | 3 | 3 |
| IBAN | 3 | 3 | 3 |
| NIR | 3 | 3 | 3 |
| TVA | 2 | 2 | 2 |
| MATRICULE | 2 | 2 | 2 |
| PLAQUE | 2 | 2 | 2 |
| RPPS | 1 | 1 | 1 |

#### Fuites par zone

| Emplacement | Total | Fuites en fusion | Fuites en règles seules |
|---|---|---|---|
| corps | 60 | 0 | 5 |
| pied | 8 | 0 | 2 |
| scan | 8 | 0 | 1 |
| commentaire | 4 | 0 | 2 |
| en-tête | 3 | 0 | 1 |
| image | 3 | 0 | 1 |
| champ de formulaire | 1 | 0 | 1 |
| annotation, auteur de révision, lien, métadonnées PDF, note, propriété, révisions insérée et supprimée | 17 | 0 | 0 |

Règles seules, détail des 13 fuites : 9 sociétés et 4 noms.
Le nom du champ de formulaire fuit en règles seules : aucune règle ne le trouve ailleurs dans le document.

#### Autres relevés

- Texte encore cherchable (PyMuPDF `get_text`, fusion) : facture 988 caractères sur 1372, jugement 3192 sur 3810, dossier médical 1036 sur 1383.
- Temps par document en fusion (rapports) : 0,17 à 0,52 s pour un fichier texte ; 2,1 s pour le scan. Corpus entier : 4,8 s.
- Second passage dans le même dossier de sortie : 6 fichiers `-2`, 0 sortie du premier passage changée.
- Originaux : empreintes sha256 égales avant et après les 7 passages.
- `cargo tree -p cli -e normal` : 411 lignes, 0 crate réseau (reqwest, hyper, ureq, rustls, native-tls, openssl, hf-hub, tokio, curl).
- Binaire `anonymiseur` (release) : 30,4 Mo. Bibliothèques chargées : celles du système seulement (`otool -L`).
- Témoin du contrôle minimal : sur les 6 originaux non traités, il voit 84 valeurs distinctes sur 84 (test `le_controle_voit_les_valeurs_d_un_original`).

### Corpus pièges (`corpus-pieges/originaux`, 7 fichiers)

| Fichier | Fusion | Règles seules |
|---|---|---|
| `classeur-incorpore.docx` | BLOQUÉ : zone `word/embeddings/Classeur1.xlsx` non prise en charge | BLOQUÉ, même raison |
| `altchunk-html.docx` | BLOQUÉ : zones `word/afchunk.htm` et `word/embeddings/Classeur1.xlsx` non prises en charge | BLOQUÉ, mêmes raisons |
| `scan-tourne90.pdf` | exporté ; juge 10/10 ; revue visuelle : la société reste lisible (voir « Écarts ») | exporté ; juge 10/10 ; sortie non regardée |
| `scan-incline5.pdf` | exporté ; 10/10 | exporté ; 9/10 (société) |
| `scan-colonnes.pdf` | exporté ; 10/10 ; revue visuelle : « Boulangerie Les » reste lisible | exporté ; 9/10 (société) |
| `scan-fond-gris.pdf` | exporté ; 9/10 : le matricule fuit | exporté ; 2 fuites et 8 données « non contrôlé » par le juge |
| `tableau-adresse.pdf` | exporté ; 4/5 : un téléphone fuit ; 2 restes partiels faibles | exporté ; 3 fuites sur 5 |

- Code de la cli : 3 dans les deux modes. Les 2 DOCX bloqués ne sont pas écrits.
- Juge sur les 5 fichiers exportés en fusion : 43/45, 0 leurre supprimé sur 14, code 1.
- Avec `--retirer-zone word/afchunk.htm --retirer-zone word/embeddings/Classeur1.xlsx` (fusion) : 7 fichiers exportés, cli code 0, juge 60/62, 0 leurre supprimé sur 18, 0 fuite dans les 2 DOCX.
- « 31000 Toulouse » et « 31400 Toulouse » : supprimées dans les 4 scans en fusion, selon le juge.

### Écarts et limites, tels que mesurés

1. **Angle mort du juge sur le scan tourné.** Fichier `scan-tourne90.pdf`, fusion : le juge dit 10/10. Sur l'image de sortie, « Boulangerie Les Trois Épis SARL » est lisible en entier. La détection n'a pas trouvé la société dans le texte lu. Le chiffre réel est 9/10.
2. **Société supprimée en partie sur 2 scans.** `bulletin-paie-scan.pdf` (corpus) et `scan-colonnes.pdf`, fusion : « Trois Épis SARL » est noirci, « Boulangerie Les » reste lisible. Le juge compte la donnée « supprimée », sans reste partiel. Le « 104/104 » du corpus contient donc 1 donnée supprimée en partie seulement.
3. **Revue visuelle faite sur 6 images seulement** : scan du corpus, 4 scans pièges et image du DOCX, en fusion. Les autres sorties n'ont pas été regardées.
4. **Fuites sans blocage.** Une donnée que la détection ne trouve pas n'est pas cherchée par le contrôle. Le document est alors exporté avec la fuite : matricule sur fond gris, téléphone du tableau, 13 données en règles seules. Le blocage couvre les zones non lues et les valeurs détectées qui restent, pas les oublis de la détection.
5. **Contrôle de sortie minimal.** Il relit la sortie avec les mêmes crates `pdf` et `docx` que le caviardage. Il ne fouille pas les octets bruts. Il ne rend pas les pages de texte pour les relire par OCR. Sa recherche est exacte après pliage, avec bornes de mot. La crate `controle` (étape 7) reste une coquille : le moteur ne l'appelle pas.
6. **Champ `rendu_ocr_fait` du rapport.** Dans ce contrôle minimal, il veut dire : « chaque image et chaque page scannée de la sortie est relue par l'OCR, ou listée comme non lue ».
7. **Image sans mot lu** (logo, photo) : elle ne bloque pas. L'outil écrit un avertissement. C'est le choix du risque 15 de l'architecture.
8. **Étape 6 non faite** : adresse sur 2 rangées d'un tableau. Sur `tableau-adresse.pdf`, l'adresse est supprimée avec un reste partiel faible, et un téléphone fuit.
9. **Hors corpus** : les phrases et le document hors corpus de la crate `detection` n'ont pas été repassés par la chaîne entière.
10. **Non exécuté** : `cargo clippy`, compilation Windows et Linux, ouverture des sorties dans Word, LibreOffice et Acrobat, `fouille_pdf.py` et `fouille_docx.py` sur les sorties de la chaîne.
