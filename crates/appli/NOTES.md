# Appli de bureau (Tauri v2)

## Lancer

```bash
open dist/Anonymiseur.app        # depuis la racine du projet, ou double-clic dans le Finder
```

Le modèle est dans le bundle (324 Mo au total). L'appli n'a besoin d'aucun autre fichier.
L'appli n'est pas signée par un compte développeur Apple. Sur un autre Mac, macOS la bloquera au premier lancement.

## Construire

```bash
cd crates/appli
npm ci --ignore-scripts                       # outils de construction, une seule fois
export CARGO_TARGET_DIR=<dossier hors du dépôt>
export TESSERACT_RS_CACHE_DIR=<racine>/cache/tessrs-cache
./node_modules/.bin/tauri build --bundles app
ditto $CARGO_TARGET_DIR/release/bundle/macos/Anonymiseur.app ../../dist/Anonymiseur.app
```

## Fichiers

| Fichier | Rôle |
|---|---|
| `src/coeur.rs` | File, réglages, tâches de fond, export. Sans fenêtre. |
| `src/main.rs` | Fenêtre, commandes, dialogues, dépôt natif, recherche du modèle. |
| `src/autotest.rs`, `autotest/` | Pilotage automatique. Seulement avec la fonction Cargo `autotest`. |
| `ui/` | Interface. `ui/vendor/` contient pdf.js, docx-preview et JSZip : aucun CDN. |
| `tests/coeur.rs` | Tests du cœur, en règles seules. |

## Règles tenues par le code

- L'interface ne reçoit et ne donne aucun chemin libre. Elle envoie un identifiant de document.
- La vue « après » montre les octets du fichier produit par le moteur, pas un calque.
- Un document bloqué n'est jamais écrit sur le disque. Son aperçu reste en mémoire.
- Les aperçus vont dans un dossier temporaire privé. L'appli l'efface à la fermeture.
  Au lancement, elle efface aussi les restes d'un arrêt brutal.
- L'interface n'a aucun droit fs, shell, http, opener ni dialogue. La CSP refuse toute adresse distante.
- Si le modèle manque, l'appli attend l'accord de l'utilisateur avant de travailler en règles seules.

## Comportements à connaître

- Un réglage (profil, catégorie, terme) relance la détection de TOUTE la file. Le document affiché passe en premier.
- Un réglage annule les exports en attente. L'appli le dit : « Export annulé : un réglage a changé. »
- Un numéro « à vérifier » que l'utilisateur a coché reste coché après une nouvelle détection.
- Un SVG avec des tracés bloque un DOCX, même pour un simple logo. « Retirer » enlève le dessin et lève le blocage.
- Sélection à la souris dans « AVANT » : glisser, ou double-cliquer sur un mot. « Caviarder ce texte » ou Entrée valide, Échap annule.
  - PDF et scans : la sélection prend les mots lus par le moteur, en entier. Un mot que l'OCR n'a pas lu ne se sélectionne pas.
  - Une sélection PDF reste dans une seule page.
  - Le texte est retiré partout dans ce document. Un texte de moins de 3 caractères est retiré seulement à sa place.
- Outil « Rectangle » (PDF seulement) : cache une signature, un logo, une photo ou une écriture à la main.
  - Tout ce qu'il couvre est retiré du fichier : texte, pixels, tracés, annotations. Il agit à cette place seulement.
  - S'il couvre un dessin en tracés, la page entière devient une image : son texte n'est plus cherchable. Un message le dit.
  - Une annotation touchée part en entier. Une image utilisée sur plusieurs pages est noircie sur toutes.
  - Le moteur vérifie que la zone est noire dans la page produite. Sinon, l'export est bloqué.
- Zoom de 50 % à 400 %, commun aux deux volets : boutons, ⌘ +, ⌘ −, ⌘ 0, ⌘ + molette, ou pincement.
- Décocher agit par valeur, dans tout le document.
- Si une valeur décochée est contenue dans une autre valeur cochée, elle reste retirée à cet endroit.
- docx-preview n'affiche ni les commentaires, ni certaines zones de texte. Leurs valeurs sont dans la liste, sans surlignage.
- Une image d'un DOCX n'a pas de surlignage à gauche. Dans un PDF, les scans et les images en ont un.
- WebKit ne dessine pas une fenêtre cachée. Les pages se dessinent quand la fenêtre redevient visible.

## Vérifier

```bash
cargo test -p appli
CARGO_TARGET_DIR=<...> crates/appli/outils/lancer-autotest.sh <dossier d'entrée> <dossier de sortie neuf>
```

L'autotest ouvre la vraie fenêtre, clique dans la vraie interface et prend des images.
Le dossier d'entrée doit contenir `facture.pdf`, `courrier-rh.docx` et `classeur-incorpore.docx` du laboratoire.
`ANONYMISEUR_AUTOTEST_TOURS=12` lance le mode endurance : il ouvre chaque document 12 fois.

Résultat du 2026-12-29, sur 9 documents fictifs : 21 étapes sur 21.
- Analyse des 9 documents : 15,7 s. Plus long arrêt de l'interface : 21 ms.
- Sonde réseau locale : aucune requête de l'appli, malgré 8 essais forcés.

## Non vérifié

- Le glisser-déposer réel depuis le Finder, et les trois dialogues natifs : ils demandent un geste humain.
- Le mode clair, à l'écran : les captures sont en mode sombre.
- Windows et Linux.
- De vrais documents.
