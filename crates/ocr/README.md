# ocr

Lit les mots d'une image : texte, boîte, confiance. Cherche des valeurs dans les mots lus. Noircit des boîtes.

Moteur : Tesseract 5.5.5 et Leptonica, liés en statique par `tesseract-rs` 0.6.1. Le modèle français est dans le binaire.

## Compiler

La fonction Cargo `tesseract` est coupée par défaut. Sans elle, `Tesseract::nouveau` rend une erreur `Ocr`.

```sh
# Dossier de cache de tesseract-rs : sources, bibliothèques compilées, modèle fra.
export TESSERACT_RS_CACHE_DIR=/chemin/du/cache
export TESSERACT_RS_TESSDATA_LANGUAGES=fra
export TESSERACT_RS_TESSDATA_VARIANT=fast
export TESSERACT_EMBED_LANGUAGES=fra
cargo test  -p ocr --features tesseract
cargo build -p ocr --features tesseract --release --example mesure
```

- Il faut CMake et un compilateur C++17 sur la machine de compilation.
- Si le cache est vide, `tesseract-rs` télécharge les sources et le modèle (risque 12 de l'architecture).
- Sans `TESSERACT_EMBED_LANGUAGES=fra`, le binaire n'a pas le français : `Tesseract::nouveau` le dit.

## Utiliser

1. `Tesseract::nouveau(OptionsOcr::default())` : un lecteur pour toute la file.
2. `lecteur.lire(&image)` : la meilleure lecture. Les boîtes sont en pixels de l'image reçue.
3. `juger_lecture_avec_image(&lecture, &image, options)` : un refus rend la zone `Illisible`.
4. `chercher_valeurs(&lecture, &valeurs)` : mots et boîtes à noircir.
5. `noircir(&mut image, &boites)`.
6. Contrôle : `lecteur.lire_toutes(&image_noircie)`, puis `chercher_valeurs` sur chaque lecture.

## Ce que fait `lire`

1. Lit l'image à 0°. Si la lecture est nette (10 mots sûrs, 70 % de mots sûrs), elle s'arrête là.
2. Sinon lit à 90°, 270° et 180°, et garde la meilleure.
3. Mesure la pente par profil de projection. Si elle dépasse 0,5°, lit l'image redressée.
4. Si rien n'est sûr, relit avec 2 autres seuillages (Otsu adaptatif, Sauvola).

Tesseract lit seul un texte qui descend (page tournée de 90° dans le sens horaire). La crate le voit à la forme des boîtes, et relit la page droite.

## Mesurer

```sh
mesure IMAGE --verite verite.json --fichier bulletin-paie-scan.pdf --sortie noircie.png
```

## Limites

- Les seuils (confiance 60, 3 mots sûrs, 40 %, pente 0,5°) n'ont vu aucun vrai scan.
- `juger_lecture` ne voit pas une lecture partielle : une moitié de page bien lue passe.
- Pente cherchée entre -15° et +15°.
- Le contrôle par relecture partage Tesseract avec la lecture. La revue visuelle d'un scan reste obligatoire.
