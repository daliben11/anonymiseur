# Anonymiseur

Cet outil retire les données personnelles d'un fichier PDF ou DOCX, en français.
Il travaille sur votre machine. Il n'envoie aucun document sur le réseau.
Il existe en appli de bureau (avant / après, choix à cocher) et en ligne de commande.

> [!WARNING]
> **Version alpha. Ne l'employez pas encore pour partager de vrais documents sensibles.**
> - L'outil ne trouve pas tout. Une personne doit relire chaque document de sortie.
> - Des défauts graves sont connus : certains fichiers sortent **sans alerte** avec une valeur récupérable.
> - Tout est mesuré sur des documents fictifs.

## Défauts graves connus

- PDF : un texte dessiné en tracés sur une image de fond reste visible, sans alerte.
- PDF : des tracés, des petites images ou des images non affichées peuvent garder une valeur cachée.
- DOCX : une image PNG transparente peut garder un texte caché.
- DOCX : un texte écrit en symboles (`w:sym`) n'est pas lu.
- Le nom du fichier n'est pas traité.
- Scan tourné : les caches sont trop gros, et une donnée peut rester lisible.

Détail et preuves : `CONTRE-VERIFICATION-2.md`.

## Installer

Il n'y a pas encore de version compilée à télécharger. Il faut Rust, CMake et un compilateur C++17.
Seul macOS (Apple Silicon) est essayé. Windows et Linux ne le sont pas.

```bash
bash outils/telecharger-modele.sh                          # environ 295 Mo, une seule fois
export TESSERACT_RS_CACHE_DIR=$PWD/cache/tessrs-cache
cargo build --release -p cli                               # télécharge et compile Tesseract
mkdir -p dist && cp target/release/anonymiseur dist/
```

La compilation et le script du modèle emploient le réseau. L'outil compilé ne l'emploie pas.
Pour l'appli de bureau : `crates/appli/NOTES.md`.

## Mode d'emploi court

Le binaire est `dist/anonymiseur`. Lancez-le depuis ce dossier : il cherche le modèle dans `modeles/`.

```bash
# Un fichier ou un dossier entier. Profil « Masquage » par défaut.
dist/anonymiseur facture.pdf --sortie sorties/
dist/anonymiseur mes-documents/ --sortie sorties/

# Profil « Anonymisation stricte » : en plus, les dates et les montants.
dist/anonymiseur mes-documents/ --sortie sorties/ --profil strict

# Sans modèle (plus rapide, moins complet : ni noms sans civilité, ni sociétés).
dist/anonymiseur mes-documents/ --sortie sorties/ --regles-seules
```

### Nom des sorties

- `facture.pdf` devient `facture.anonymise.pdf`. Même règle pour un `.docx`.
- L'outil ne modifie jamais l'original. Il n'écrase jamais une sortie : il écrit `facture.anonymise-2.pdf`.
- Le dossier de sortie peut être le dossier d'entrée. Les sorties vont alors à côté des originaux.
- Un fichier nommé `*.anonymise.*` n'est jamais repris en entrée.
- Un rapport JSON par document va dans `<sortie>/rapports/`. Il ne contient aucune valeur retirée du texte.
- Attention : l'outil ne traite pas le nom du fichier. Un nom de personne dans ce nom reste dans la sortie et dans le rapport. Renommez le fichier avant de le partager.

### Choisir ce que l'outil retire

| Option | Effet |
|---|---|
| `--profil masquage` | Défaut. Données personnelles directes et références (numéros de facture, de commande, de dossier, de contrat, de client). |
| `--profil strict` | Le profil « Masquage », plus les dates et les montants. |
| `--categories NOM,TEL` | Coche seulement ces catégories, à la place du profil. |
| `--avec-categorie DATE` | Coche une catégorie en plus. |
| `--sans-categorie REF,SOCIETE` | Décoche des catégories. |
| `--ajouter "Projet Atlas"` | Terme à caviarder partout. Option répétable. |
| `--garder "Saunier Duval"` | Terme à garder lisible. Option répétable. |
| `--termes termes.txt` | Fichier de termes (format ci-dessous). |
| `--liste-categories` | Affiche les 21 catégories et les profils. |

Fichier de termes :

```
# Une ligne qui commence par # est ignorée.
[caviarder]
Projet Atlas
Jean Dupont

[garder]
Saunier Duval
Agence nationale de l'habitat
```

- Un terme est cherché sans tenir compte de la casse, des accents ni des espaces.
- Un terme de 2 à 4 mots est aussi cherché avec un point, un tiret bas ou un trait d'union entre ses mots (`jean.dupont`).
- Un terme est cherché tel quel. Pour retirer aussi le nom seul, ajoutez-le : `--ajouter Dupont`.
- Si un terme est dans les deux listes, « caviarder » gagne.

### Contrôle et blocage

1. L'outil caviarde le document.
2. Il relit le fichier écrit par un autre chemin : les octets, puis l'image de chaque page lue par OCR.
3. S'il retrouve une valeur retirée, ou s'il ne peut pas lire une partie, le document est **bloqué**.

- Un document bloqué n'est pas écrit. Le résumé et le rapport disent pourquoi.
- Pour lever le blocage d'une zone non lue : `--retirer-zone <zone>` ou `--couvrir-zone <zone>`.
- `anonymiseur fichier.docx --zones` liste les zones d'un fichier et leur état.
- Le contrôle cherche seulement les valeurs que l'outil a retirées. Une donnée que la détection ne trouve pas reste dans la sortie, sans blocage.

### Messages à connaître

| Message | Sens |
|---|---|
| `FAIT` | Le document est exporté. Relisez-le. |
| `BLOQUÉ` | Le document n'est pas écrit. Les raisons suivent. |
| `PDF abîmé, réparé à la lecture` | Le PDF était abîmé. Une partie du texte est peut-être perdue : comparez la sortie avec l'original. |
| `À vérifier` | Un numéro ressemble à un numéro de sécurité sociale, mais sa clé est fausse. L'outil ne l'a pas retiré. Sa place est dans le rapport (`a_verifier`). |
| `IGNORÉ` | Le fichier n'est pas traité : autre format, doublon, ou sortie de l'outil. |

Si le modèle est absent, l'outil s'arrête avec un message. Il propose `--modele <dossier>` ou `--regles-seules`.
Il ne passe jamais seul en règles seules.

Codes de retour : 0 = tout est exporté ; 1 = erreur, ou aucun document à traiter ; 2 = arguments incorrects ; 3 = un document au moins est bloqué.

`dist/anonymiseur --aide` affiche toutes les options.

## Limites à connaître

- L'outil ne promet jamais « 100 % anonymisé ».
- Hors corpus, en fusion : 18 données retirées sur 20 dans un document neuf (voir `MESURES.md`).
- L'outil travaille par valeur : une valeur retirée une fois est retirée partout dans le document.
- Un DOCX n'est pas mis en page par le contrôle : seules ses images sont relues par OCR.
- Une page PDF qui porte une image à masque de transparence est remplacée par son image : son texte n'est plus cherchable.

## Corriger à la main dans l'appli

- **Sélection** : sélectionnez un texte sur le document de gauche, puis caviardez-le. Marche sur les PDF, les scans et les DOCX.
- **Rectangle** : tracez une zone à noircir, par exemple une signature ou un logo. PDF seulement.
- **Zoom** : de 50 à 400 %.
- Chaque ajout s'annule dans la liste « Ajoutés à la main ».

Limites du rectangle :

- Une annotation touchée est retirée en entier.
- Si le rectangle couvre un dessin en tracés, la page est remplacée par son image : son texte n'est plus cherchable.
- Une image employée sur plusieurs pages est noircie sur toutes ces pages.

## API du moteur, pour l'appli

L'appli appelle la crate `moteur` en deux temps.

```rust
let moteur = Moteur::avec_reglages(detecteur, Some(ocr), Reglages::default());

// Temps 1 : zones, détections avec positions et boîtes, numéros à vérifier.
let analyse = moteur.analyser_avec(&chemin, &reglages)?;
let vue = analyse.vue();                       // forme JSON pour l'écran « avant »

// Revue : décocher, ajouter, agir sur une zone non lue.
let mut selection = Selection::tout(&analyse);
selection.decocher_valeur(Categorie::Tel, "06 12 34 56 78");
selection.ajouter_detection(analyse.detection_manuelle_utf16(&zone, debut, fin, Categorie::Autre)?);
selection.ajouter_valeur("Projet Atlas", Categorie::Autre);

// Temps 2 : caviardage, contrôle, rapport. Rien n'est écrit sur le disque.
let mut document = moteur.produire_analyse(&analyse, &selection, &reglages)?;
if !document.rapport.est_bloque() {
    let chemin_ecrit = moteur::exporter(&mut document, &dossier)?;   // facture.anonymise.pdf
}
```

- `moteur.produire(&chemin, &selection, &reglages)` fait le temps 2 à partir du fichier : il le relit.
- `document.octets` porte le fichier caviardé. La vue « après » affiche ces octets.
- `moteur::rendre_page_png(octets, page, dpi)` rend une page PDF en image, pour les vues « avant » et « après ».
- `moteur.zones_de(octets, format)` rend le texte des zones d'un DOCX, pour sa vue.
- `moteur::trier(chemins, exclus)` liste les `.pdf` et les `.docx` d'un dossier complet.

## Crates

| Crate | Rôle |
|---|---|
| `noyau` | Types communs : zone, détection, boîte, jeton, profil, demande de caviardage, rapport, erreurs. |
| `detection` | Trouve les données dans un texte (règles, puis modèle local). Profils, catégories, termes. |
| `pdf` | Lit les zones d'un PDF et écrit le PDF caviardé. |
| `docx` | Lit les zones d'un DOCX et écrit le DOCX caviardé. |
| `ocr` | Lit les mots d'une image, avec leur boîte. |
| `controle` | Relit le fichier de sortie par un autre chemin : octets, rendu puis OCR, inventaire. |
| `moteur` | Enchaîne les étapes et applique la règle de blocage. API en deux temps pour l'appli. |
| `cli` | Ligne de commande. |
| `appli` | Appli de bureau Tauri : file, vue avant / après, export. |

Dépendances permises :

```
cli ──> moteur ──> detection ──> noyau
           ├──> pdf ──────┬──> noyau
           ├──> docx ─────┤
           ├──> ocr ──────┘
           └──> controle ──> ocr, noyau
```

- `pdf` et `docx` appellent `ocr`. Ils n'appellent pas `detection`.
- `controle` n'appelle ni `pdf` ni `docx`.
- Aucune crate réseau dans l'arbre des binaires.

## Tester

```bash
export TESSERACT_RS_CACHE_DIR=$PWD/cache/tessrs-cache
cargo test --workspace
```

Certains tests lisent un corpus fictif, `anonymiseur-lab`, qui n'est pas encore publié. Sans lui, ces tests sautent.

Refaire les mesures (demande `anonymiseur-lab`) :

```bash
export PATH=/opt/homebrew/bin:$PATH                        # le juge appelle le binaire tesseract
bash outils/mesurer_integration.sh <binaire> <anonymiseur-lab> <python du juge> <dossier neuf>
<python du juge> outils/resumer_mesure.py <dossier neuf>
bash outils/mesurer_blocage.sh <binaire> <fichiers de contournement> <python> <dossier neuf> <mode> [options de la cli]
```

Le fichier `.cargo/config.toml` fixe la langue de Tesseract (français, dans le binaire).

Les versions des crates externes sont figées dans le `Cargo.toml` racine.
Pour ajouter une dépendance à une crate, écrivez `nom = { workspace = true }` dans son `Cargo.toml`.

Deux fonctions sont coupées par défaut dans les crates de bibliothèque :

- `ocr` : fonction `tesseract` (Tesseract lié en statique).
- `detection` : fonction `modele` (ONNX Runtime).

La crate `cli` les active toutes les deux par défaut. `cargo build --workspace` les compile donc.
`cargo build -p cli --no-default-features` donne un binaire sans OCR et sans modèle : l'export est alors toujours bloqué.

## Modèle de détection

Modèle par défaut : `bardsai/eu-pii-anonimization-multilang` (ONNX, Apache-2.0).
Vous pouvez le remplacer par un autre modèle de classification de tokens.
Les fichiers du modèle vont dans `modeles/`. Git ignore ce dossier.

## Licence

Apache-2.0 : voir `LICENSE`. Éléments tiers : voir `MENTIONS-TIERCES.md`.
