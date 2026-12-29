//! Modèle local de classification de tokens (ONNX Runtime sur le processeur), par `ort` et `tokenizers`.
//!
//! Le code marche pour tout modèle de classification de tokens exporté en ONNX, avec un schéma
//! d'étiquettes `B-…` / `I-…` ou sans préfixe. Modèle par défaut du produit :
//! `bardsai/eu-pii-anonimization-multilang` (Apache-2.0).
//!
//! Contenu attendu du dossier du modèle :
//! - `tokenizer.json` ;
//! - `config.json`, avec la table `id2label` ;
//! - un fichier ONNX : `onnx/model_quantized.onnx`, `model_quantized.onnx`, `onnx/model.onnx` ou `model.onnx` ;
//! - `categories.json` (facultatif) : table `{"ETIQUETTE": "CATEGORIE"}` qui remplace la table par défaut.
//!
//! Rien n'est téléchargé à l'exécution. Ce module n'existe qu'avec la fonction Cargo `modele`.
//!
//! Portage de `spikes/detection/src/modele.rs` (struct `Camembert`).

use crate::ModeleNer;
use noyau::{Categorie, Detection, Erreur, IdZone, Resultat, Source};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Nombre maximal de tokens d'une fenêtre (limite des modèles de la famille BERT).
const TOKENS_MAX: usize = 512;
/// Taille d'une fenêtre, en mots, et recouvrement entre deux fenêtres.
const MOTS_PAR_FENETRE: usize = 150;
const RECOUVREMENT: usize = 40;

/// Emplacements acceptés pour le fichier ONNX, par ordre de préférence.
const FICHIERS_ONNX: [&str; 4] = ["onnx/model_quantized.onnx", "model_quantized.onnx", "onnx/model.onnx", "model.onnx"];

/// Table par défaut : étiquette du modèle (sans `B-` ni `I-`) vers catégorie.
///
/// - `PER`, `ORG` : schéma CoNLL (camembert-ner). `LOC` et `MISC` ne sont pas repris : une ville seule n'est pas une adresse.
/// - `PERSON_NAME`, `ORGANIZATION_NAME`, `POSTAL_ADDRESS` : 3 des 35 classes de bardsai. Les numéros, les dates
///   et les e-mails restent aux règles, qui ont une clé de contrôle.
fn categorie_par_defaut(etiquette: &str) -> Option<Categorie> {
    match etiquette {
        "PER" | "PERSON_NAME" => Some(Categorie::Nom),
        "ORG" | "ORGANIZATION_NAME" => Some(Categorie::Societe),
        "POSTAL_ADDRESS" => Some(Categorie::Adresse),
        _ => None,
    }
}

fn sans_prefixe(etiquette: &str) -> &str {
    etiquette.strip_prefix("B-").or_else(|| etiquette.strip_prefix("I-")).unwrap_or(etiquette)
}

/// Découpe le texte en fenêtres de `max_mots` mots (séparés par des blancs), avec recouvrement.
/// Rend des intervalles d'octets.
pub(crate) fn fenetres(texte: &str, max_mots: usize, recouvrement: usize) -> Vec<(usize, usize)> {
    let mut mots: Vec<(usize, usize)> = Vec::new();
    let mut debut = None;
    for (i, c) in texte.char_indices() {
        match (c.is_whitespace(), debut) {
            (false, None) => debut = Some(i),
            (true, Some(d)) => {
                mots.push((d, i));
                debut = None;
            }
            _ => {}
        }
    }
    if let Some(d) = debut {
        mots.push((d, texte.len()));
    }
    let mut out = Vec::new();
    let pas = max_mots.saturating_sub(recouvrement).max(1);
    let mut i = 0;
    while i < mots.len() {
        let j = (i + max_mots).min(mots.len());
        out.push((mots[i].0, mots[j - 1].1));
        if j == mots.len() {
            break;
        }
        i += pas;
    }
    out
}

/// Garde une seule détection par intervalle identique (les fenêtres se recouvrent).
fn dedoublonner(mut v: Vec<Detection>) -> Vec<Detection> {
    v.sort_by(|a, b| (a.debut, a.fin).cmp(&(b.debut, b.fin)).then(b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal)));
    v.dedup_by(|b, a| a.debut == b.debut && a.fin == b.fin && a.categorie == b.categorie);
    v
}

/// Milieu d'une fenêtre, placé sur un blanc. `None` si la fenêtre n'a pas de blanc intérieur.
fn milieu_sur_un_blanc(texte: &str, debut: usize, fin: usize) -> Option<usize> {
    let cible = debut + (fin - debut) / 2;
    let blancs = texte[debut..fin].char_indices().filter(|(_, c)| c.is_whitespace()).map(|(i, _)| debut + i).filter(|&i| i > debut && i < fin);
    blancs.min_by_key(|&i| i.abs_diff(cible))
}

/// Entité en cours de lecture : intervalle, catégorie, somme des scores, nombre de tokens.
#[derive(Clone, Copy)]
struct EnCours {
    debut: usize,
    fin: usize,
    categorie: Categorie,
    somme: f32,
    tokens: u32,
}

/// Modèle de classification de tokens chargé en mémoire.
pub(crate) struct ModeleTokens {
    session: ort::session::Session,
    tokenizer: tokenizers::Tokenizer,
    /// Catégorie de chaque classe du modèle, dans l'ordre de `id2label`. `None` : classe ignorée.
    categories: Vec<Option<Categorie>>,
    /// Vrai si le modèle attend l'entrée `token_type_ids` (famille BERT).
    types_de_token: bool,
    nom: String,
}

fn erreur(dossier: &Path, detail: impl std::fmt::Display) -> Erreur {
    Erreur::modele(format!("{} : {detail}", dossier.display()))
}

fn lire_json(dossier: &Path, nom: &str) -> Resultat<serde_json::Value> {
    let chemin = dossier.join(nom);
    let texte = std::fs::read_to_string(&chemin).map_err(|e| erreur(dossier, format!("{nom} illisible : {e}")))?;
    serde_json::from_str(&texte).map_err(|e| erreur(dossier, format!("{nom} n'est pas du JSON valide : {e}")))
}

/// Cherche le fichier ONNX dans le dossier du modèle.
pub(crate) fn fichier_onnx(dossier: &Path) -> Option<PathBuf> {
    FICHIERS_ONNX.iter().map(|f| dossier.join(f)).find(|p| p.is_file())
}

impl ModeleTokens {
    pub(crate) fn charger(dossier: &Path, fils: usize) -> Resultat<ModeleTokens> {
        if !dossier.is_dir() {
            return Err(erreur(dossier, "le dossier du modèle n'existe pas"));
        }
        let onnx = fichier_onnx(dossier).ok_or_else(|| erreur(dossier, format!("fichier ONNX absent (cherché : {})", FICHIERS_ONNX.join(", "))))?;
        if !dossier.join("tokenizer.json").is_file() {
            return Err(erreur(dossier, "tokenizer.json absent"));
        }
        // Étiquettes : config.json, table id2label.
        let config = lire_json(dossier, "config.json")?;
        let carte = config["id2label"].as_object().ok_or_else(|| erreur(dossier, "id2label absent de config.json"))?;
        let mut etiquettes = vec![String::new(); carte.len()];
        for (k, v) in carte {
            let i: usize = k.parse().map_err(|_| erreur(dossier, "id2label : clé non numérique"))?;
            let place = etiquettes.get_mut(i).ok_or_else(|| erreur(dossier, "id2label : numéro de classe hors de la table"))?;
            *place = v.as_str().unwrap_or("O").to_string();
        }
        // Table étiquette -> catégorie : fichier du dossier, sinon table par défaut.
        let table: Option<HashMap<String, Categorie>> = if dossier.join("categories.json").is_file() {
            let json = lire_json(dossier, "categories.json")?;
            let objet = json.as_object().ok_or_else(|| erreur(dossier, "categories.json doit être un objet"))?;
            let mut t = HashMap::new();
            for (k, v) in objet {
                let c: Categorie = v.as_str().unwrap_or("").parse().map_err(|e| erreur(dossier, format!("categories.json, « {k} » : {e}")))?;
                t.insert(k.clone(), c);
            }
            Some(t)
        } else {
            None
        };
        let categories: Vec<Option<Categorie>> = etiquettes
            .iter()
            .map(|e| match &table {
                Some(t) => t.get(sans_prefixe(e)).copied(),
                None => categorie_par_defaut(sans_prefixe(e)),
            })
            .collect();
        if categories.iter().all(Option::is_none) {
            return Err(erreur(dossier, "aucune étiquette du modèle n'a de catégorie : ajoutez un fichier categories.json"));
        }
        let mut constructeur = ort::session::Session::builder().map_err(|e| erreur(dossier, format!("ONNX Runtime : {e}")))?;
        if fils > 0 {
            constructeur = constructeur.with_intra_threads(fils).map_err(|e| erreur(dossier, format!("ONNX Runtime : {e}")))?;
        }
        let session = constructeur.commit_from_file(&onnx).map_err(|e| erreur(dossier, format!("chargement de {} : {e}", onnx.display())))?;
        let types_de_token = session.inputs.iter().any(|e| e.name == "token_type_ids");
        let tokenizer = tokenizers::Tokenizer::from_file(dossier.join("tokenizer.json")).map_err(|e| erreur(dossier, format!("tokenizer.json : {e}")))?;
        let nom = dossier.file_name().and_then(|s| s.to_str()).unwrap_or("modele").to_string();
        Ok(ModeleTokens { session, tokenizer, categories, types_de_token, nom })
    }

    /// Classe les tokens d'une fenêtre `texte[base..fin]` et ajoute les entités trouvées à `out`.
    /// Une fenêtre de plus de 512 tokens est coupée en deux, sur un blanc.
    fn lire_fenetre(&self, zone: &IdZone, texte: &str, base: usize, fin: usize, out: &mut Vec<Detection>) -> Resultat<()> {
        let enc = self.tokenizer.encode(&texte[base..fin], true).map_err(|e| Erreur::modele(format!("découpage en tokens : {e}")))?;
        if enc.get_ids().len() > TOKENS_MAX {
            if let Some(milieu) = milieu_sur_un_blanc(texte, base, fin) {
                self.lire_fenetre(zone, texte, base, milieu, out)?;
                return self.lire_fenetre(zone, texte, milieu, fin, out);
            }
        }
        // Sans blanc où couper, la fenêtre est tronquée : la fin d'un « mot » de plus de 512 tokens n'est pas lue.
        let n = enc.get_ids().len().min(TOKENS_MAX);
        if n == 0 {
            return Ok(());
        }
        let e = |x: &dyn std::fmt::Display| Erreur::modele(format!("inférence : {x}"));
        let ids = ndarray::Array2::from_shape_vec((1, n), enc.get_ids()[..n].iter().map(|&x| x as i64).collect()).map_err(|x| e(&x))?;
        let masque = ndarray::Array2::from_shape_vec((1, n), vec![1i64; n]).map_err(|x| e(&x))?;
        let sorties = if self.types_de_token {
            let types = ndarray::Array2::<i64>::zeros((1, n));
            let entrees = ort::inputs!["input_ids" => ids, "attention_mask" => masque, "token_type_ids" => types].map_err(|x| e(&x))?;
            self.session.run(entrees).map_err(|x| e(&x))?
        } else {
            let entrees = ort::inputs!["input_ids" => ids, "attention_mask" => masque].map_err(|x| e(&x))?;
            self.session.run(entrees).map_err(|x| e(&x))?
        };
        let logits = sorties.get("logits").ok_or_else(|| Erreur::modele("le modèle n'a pas de sortie « logits »"))?;
        let logits = logits.try_extract_tensor::<f32>().map_err(|x| e(&x))?;
        let forme = logits.shape();
        if forme.len() != 3 || forme[1] < n || forme[2] != self.categories.len() {
            return Err(Erreur::modele(format!("sortie du modèle de forme {forme:?} : {} classes attendues", self.categories.len())));
        }
        let offsets = enc.get_offsets();
        let speciaux = enc.get_special_tokens_mask();
        let mut cours: Option<EnCours> = None;
        for i in 0..n {
            if speciaux[i] == 1 {
                continue;
            }
            // classe la plus probable et sa probabilité (softmax)
            let ligne: Vec<f32> = (0..self.categories.len()).map(|k| logits[[0, i, k]]).collect();
            let max = ligne.iter().cloned().fold(f32::MIN, f32::max);
            let somme: f32 = ligne.iter().map(|x| (x - max).exp()).sum();
            let k = ligne.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal)).map(|(k, _)| k).unwrap_or(0);
            let p = 1.0 / somme;
            let cat = self.categories[k];
            let (mut a, b) = (base + offsets[i].0, base + offsets[i].1);
            if b > texte.len() || !texte.is_char_boundary(a) || !texte.is_char_boundary(b) {
                continue;
            }
            while a < b && texte[a..b].starts_with(char::is_whitespace) {
                a += texte[a..].chars().next().map_or(1, char::len_utf8);
            }
            if a >= b {
                continue;
            }
            cours = match (cat, cours) {
                // le token continue l'entité : même catégorie, collé ou séparé par un seul blanc.
                // a <= c.fin : certains tokenizers rendent des positions qui se recouvrent.
                (Some(c), Some(x)) if c == x.categorie && (a <= x.fin || (a - x.fin <= 1 && texte[x.fin..a].chars().all(|s| s == ' ' || s == '\n' || s == '\u{a0}'))) => {
                    Some(EnCours { fin: b.max(x.fin), somme: x.somme + p, tokens: x.tokens + 1, ..x })
                }
                (Some(c), ancien) => {
                    self.fermer(zone, texte, ancien, out);
                    Some(EnCours { debut: a, fin: b, categorie: c, somme: p, tokens: 1 })
                }
                (None, ancien) => {
                    self.fermer(zone, texte, ancien, out);
                    None
                }
            };
        }
        self.fermer(zone, texte, cours, out);
        Ok(())
    }

    /// Termine une entité : étend aux limites du mot (un token peut couper un mot) et calcule le score moyen.
    fn fermer(&self, zone: &IdZone, texte: &str, cours: Option<EnCours>, out: &mut Vec<Detection>) {
        let Some(x) = cours else { return };
        let (mut a, mut b) = (x.debut, x.fin);
        while let Some(ch) = texte[..a].chars().next_back() {
            if ch.is_alphanumeric() || ch == '-' {
                a -= ch.len_utf8();
            } else {
                break;
            }
        }
        while let Some(ch) = texte[b..].chars().next() {
            if ch.is_alphanumeric() || ch == '-' {
                b += ch.len_utf8();
            } else {
                break;
            }
        }
        let score = x.somme / x.tokens as f32;
        if a < b {
            if let Ok(d) = Detection::nouvelle(zone, texte, a, b, x.categorie, Source::Modele, score, &self.nom) {
                out.push(d);
            }
        }
    }
}

impl ModeleNer for ModeleTokens {
    fn nom(&self) -> &str {
        &self.nom
    }

    fn detecter(&self, zone: &IdZone, texte: &str) -> Resultat<Vec<Detection>> {
        let mut out: Vec<Detection> = Vec::new();
        for (base, fin) in fenetres(texte, MOTS_PAR_FENETRE, RECOUVREMENT) {
            self.lire_fenetre(zone, texte, base, fin, &mut out)?;
        }
        Ok(dedoublonner(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fenetres_couvrent_le_texte() {
        let t = "un deux trois quatre cinq six sept huit neuf dix";
        let f = fenetres(t, 4, 2);
        assert_eq!(&t[f[0].0..f[0].1], "un deux trois quatre");
        assert_eq!(&t[f[1].0..f[1].1], "trois quatre cinq six");
        assert_eq!(f.last().unwrap().1, t.len());
        assert!(fenetres("", 4, 2).is_empty());
        assert!(fenetres("  \n ", 4, 2).is_empty());
    }

    #[test]
    fn coupe_au_milieu_sur_un_blanc() {
        let t = "aaaa bbbb cccc dddd";
        let m = milieu_sur_un_blanc(t, 0, t.len()).unwrap();
        assert_eq!(&t[..m], "aaaa bbbb");
        assert_eq!(milieu_sur_un_blanc("abcdef", 0, 6), None);
    }

    #[test]
    fn table_par_defaut() {
        assert_eq!(categorie_par_defaut(sans_prefixe("B-PERSON_NAME")), Some(Categorie::Nom));
        assert_eq!(categorie_par_defaut(sans_prefixe("I-ORG")), Some(Categorie::Societe));
        assert_eq!(categorie_par_defaut(sans_prefixe("I-POSTAL_ADDRESS")), Some(Categorie::Adresse));
        assert_eq!(categorie_par_defaut(sans_prefixe("B-LOC")), None);
        assert_eq!(categorie_par_defaut(sans_prefixe("O")), None);
    }

    #[test]
    fn dossier_incomplet() {
        let dossier = std::env::temp_dir().join(format!("modele-test-{}", std::process::id()));
        assert!(ModeleTokens::charger(&dossier, 1).is_err());
        std::fs::create_dir_all(&dossier).unwrap();
        let e = ModeleTokens::charger(&dossier, 1).err().unwrap().to_string();
        assert!(e.contains("ONNX absent"), "{e}");
        std::fs::remove_dir_all(&dossier).unwrap();
    }
}
