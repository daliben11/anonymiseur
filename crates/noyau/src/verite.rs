//! Lecture d'une liste de valeurs : `verite.json` du corpus, ou simple tableau de chaînes.
//!
//! Sert aux mesures du plan (« avec la liste de `verite.json` ») et aux tests des crates de format.

use crate::demande::ValeurACaviarder;
use crate::zone::GenreZone;
use crate::{Categorie, Erreur, Resultat};
use serde::Deserialize;

/// Une donnée de la vérité terrain : une valeur à un emplacement.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct DonneeVerite {
    #[serde(default)]
    pub id: String,
    pub valeur: String,
    #[serde(default)]
    pub variantes: Vec<String>,
    /// Étiquette de catégorie (`NOM`, `NIR`...).
    #[serde(default)]
    pub categorie: String,
    /// Emplacement (`corps`, `pied`, `metadonnee_pdf`...).
    #[serde(default)]
    pub emplacement: String,
}

/// Un leurre : un texte qui ressemble à une donnée et qui doit rester.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct LeurreVerite {
    #[serde(default)]
    pub id: String,
    pub valeur: String,
    #[serde(default)]
    pub variantes: Vec<String>,
    #[serde(default, rename = "type")]
    pub genre: String,
    #[serde(default)]
    pub emplacement: String,
}

/// La vérité terrain d'un fichier.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct VeriteFichier {
    #[serde(default)]
    pub donnees: Vec<DonneeVerite>,
    #[serde(default)]
    pub leurres: Vec<LeurreVerite>,
}

impl DonneeVerite {
    /// Catégorie de la donnée. `Autre` si l'étiquette est inconnue ou absente.
    pub fn categorie(&self) -> Categorie {
        self.categorie.parse().unwrap_or(Categorie::Autre)
    }

    /// Genre de zone de l'emplacement, s'il est connu.
    pub fn genre_zone(&self) -> Option<GenreZone> {
        GenreZone::depuis_emplacement_verite(&self.emplacement)
    }
}

impl VeriteFichier {
    /// Les valeurs à caviarder : une par couple (catégorie, valeur), variantes réunies.
    /// L'ordre est celui de la première apparition.
    pub fn valeurs(&self) -> Vec<ValeurACaviarder> {
        let mut sortie: Vec<ValeurACaviarder> = Vec::new();
        for d in &self.donnees {
            let categorie = d.categorie();
            match sortie.iter_mut().find(|v| v.categorie == categorie && v.valeur == d.valeur) {
                Some(v) => d.variantes.iter().for_each(|x| v.ajouter_variante(x)),
                None => sortie.push(ValeurACaviarder::nouvelle(categorie, d.valeur.clone()).avec_variantes(d.variantes.iter().cloned())),
            }
        }
        sortie
    }
}

/// Lit la vérité terrain d'un fichier dans le texte de `verite.json`.
///
/// `fichier` est le nom du fichier dans la clé `fichiers` (`facture.pdf`).
pub fn lire_verite(json: &str, fichier: &str) -> Resultat<VeriteFichier> {
    let v: serde_json::Value = serde_json::from_str(json)?;
    let entree = v
        .get("fichiers")
        .and_then(|f| f.get(fichier))
        .ok_or_else(|| Erreur::donnees(format!("« {fichier} » est absent de la vérité terrain")))?;
    Ok(serde_json::from_value(entree.clone())?)
}

/// Lit une liste de valeurs à caviarder. Deux formes sont acceptées :
/// - la vérité terrain (`{"fichiers": {...}}`) : `fichier` choisit l'entrée ;
/// - un tableau de chaînes (`["Jean Dupont", "06 12 34 56 78"]`) : catégorie `Autre`, `fichier` est ignoré.
pub fn lire_valeurs(json: &str, fichier: &str) -> Resultat<Vec<ValeurACaviarder>> {
    let v: serde_json::Value = serde_json::from_str(json)?;
    if let Some(tableau) = v.as_array() {
        let mut sortie: Vec<ValeurACaviarder> = Vec::new();
        for x in tableau {
            let s = x.as_str().ok_or_else(|| Erreur::donnees("le tableau de valeurs doit contenir des chaînes"))?;
            if !s.is_empty() && !sortie.iter().any(|v| v.valeur == s) {
                sortie.push(ValeurACaviarder::nouvelle(Categorie::Autre, s));
            }
        }
        return Ok(sortie);
    }
    if v.get("fichiers").is_some() {
        return Ok(lire_verite(json, fichier)?.valeurs());
    }
    Err(Erreur::donnees(
        "liste de valeurs : format inconnu (attendu : vérité terrain ou tableau de chaînes)",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"{
      "description": "essai",
      "fichiers": {
        "a.pdf": {
          "type": "pdf",
          "donnees": [
            {"id": "D01", "valeur": "Jean Dupont", "variantes": ["M. Dupont"], "categorie": "NOM", "emplacement": "corps"},
            {"id": "D02", "valeur": "Jean Dupont", "variantes": ["DUPONT Jean", "M. Dupont"], "categorie": "NOM", "emplacement": "metadonnee_pdf"},
            {"id": "D03", "valeur": "1 87 06 31 555 142 76", "variantes": [], "categorie": "NIR", "emplacement": "champ_formulaire"},
            {"id": "D04", "valeur": "truc", "categorie": "INCONNUE", "emplacement": "ailleurs"}
          ],
          "leurres": [
            {"id": "L01", "valeur": "Tribunal judiciaire de Bobigny", "variantes": [], "type": "INSTITUTION", "emplacement": "corps"}
          ]
        }
      }
    }"#;

    #[test]
    fn lit_un_fichier_de_la_verite() {
        let v = lire_verite(JSON, "a.pdf").unwrap();
        assert_eq!(v.donnees.len(), 4);
        assert_eq!(v.leurres.len(), 1);
        assert_eq!(v.leurres[0].genre, "INSTITUTION");
        assert_eq!(v.donnees[1].genre_zone(), Some(GenreZone::Metadonnee));
        assert_eq!(v.donnees[2].genre_zone(), Some(GenreZone::Champ));
        assert_eq!(v.donnees[3].genre_zone(), None);
        assert_eq!(v.donnees[3].categorie(), Categorie::Autre);
        assert!(lire_verite(JSON, "absent.pdf").is_err());
        assert!(lire_verite("pas du json", "a.pdf").is_err());
    }

    #[test]
    fn reunit_les_valeurs() {
        let v = lire_valeurs(JSON, "a.pdf").unwrap();
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].categorie, Categorie::Nom);
        assert_eq!(v[0].variantes, vec!["M. Dupont".to_string(), "DUPONT Jean".to_string()]);
        assert_eq!(v[1].categorie, Categorie::Nir);
    }

    #[test]
    fn lit_un_tableau_de_chaines() {
        let v = lire_valeurs(r#"["Jean Dupont", "06 12 34 56 78", "Jean Dupont", ""]"#, "ignoré").unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[1].categorie, Categorie::Autre);
        assert!(lire_valeurs("[1, 2]", "x").is_err());
        assert!(lire_valeurs(r#"{"autre": 1}"#, "x").is_err());
    }

    /// Lit la vraie vérité terrain du laboratoire si elle est sur la machine. Sinon le test ne vérifie rien.
    #[test]
    fn lit_la_verite_du_corpus_si_elle_existe() {
        let chemin = match std::env::var("ANONYMISEUR_VERITE") {
            Ok(c) => std::path::PathBuf::from(c),
            Err(_) => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../anonymiseur-lab/corpus/verite.json"),
        };
        let Ok(json) = std::fs::read_to_string(&chemin) else {
            eprintln!("vérité terrain absente ({}) : test sauté", chemin.display());
            return;
        };
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let (mut donnees, mut leurres) = (0, 0);
        for nom in v["fichiers"].as_object().unwrap().keys() {
            let f = lire_verite(&json, nom).unwrap();
            for d in &f.donnees {
                assert_ne!(
                    d.categorie(),
                    Categorie::Autre,
                    "{nom} {} : catégorie « {} » inconnue du noyau",
                    d.id,
                    d.categorie
                );
                assert!(d.genre_zone().is_some(), "{nom} {} : emplacement « {} » inconnu du noyau", d.id, d.emplacement);
            }
            assert!(!lire_valeurs(&json, nom).unwrap().is_empty());
            donnees += f.donnees.len();
            leurres += f.leurres.len();
        }
        eprintln!("vérité terrain lue : {donnees} données, {leurres} leurres");
    }
}
