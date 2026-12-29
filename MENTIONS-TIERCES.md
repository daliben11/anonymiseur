# Mentions tierces

Le code du projet est sous licence Apache-2.0 (`LICENSE`). Il emploie les éléments suivants.

## Copiés dans ce dépôt

| Élément | Licence | Texte |
|---|---|---|
| pdf.js, avec ses polices, profils et modules wasm | Apache-2.0, et licences propres aux polices et modules | `crates/appli/ui/vendor/pdfjs/` |
| docx-preview | Apache-2.0 | `crates/appli/ui/vendor/docx/LICENSE-docx-preview` |
| JSZip | MIT (double licence MIT / GPL-3.0, option MIT retenue) | `crates/appli/ui/vendor/docx/LICENSE-jszip.md` |
| API JavaScript de Tauri | MIT ou Apache-2.0 | `crates/appli/ui/vendor/tauri/` |
| Listes des communes, départements et régions | Insee, Code officiel géographique 2026, Licence Ouverte 2.0 | `crates/detection/donnees/` |

## Téléchargés à la compilation

| Élément | Licence |
|---|---|
| Modèle `bardsai/eu-pii-anonimization-multilang` | Apache-2.0 |
| Tesseract et son modèle français | Apache-2.0 |
| Leptonica | BSD-2-Clause |
| ONNX Runtime | MIT |
| Crates Rust | Voir `Cargo.lock`. Surtout MIT ou Apache-2.0 ; quelques-unes en MPL-2.0, BSD, ISC, Zlib et Unicode-3.0 |
