//! Jeton `[CAT_n]` et table des jetons d'un document.

use crate::texte::cle_valeur;
use crate::{Categorie, Erreur, Resultat};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Jeton de remplacement : `[NOM_1]`, `[DATE_NAISSANCE_2]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Jeton {
    pub categorie: Categorie,
    /// Rang dans la catégorie, à partir de 1.
    pub rang: u32,
}

impl Jeton {
    pub fn nouveau(categorie: Categorie, rang: u32) -> Jeton {
        Jeton { categorie, rang }
    }

    /// Le jeton sans crochets : `NOM_1`. Pour les endroits où un crochet est interdit (adresse de lien).
    pub fn sans_crochets(&self) -> String {
        format!("{}_{}", self.categorie.etiquette(), self.rang)
    }
}

impl fmt::Display for Jeton {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}_{}]", self.categorie.etiquette(), self.rang)
    }
}

impl FromStr for Jeton {
    type Err = Erreur;

    /// Lit `[NOM_1]` ou `NOM_1`.
    fn from_str(s: &str) -> Resultat<Jeton> {
        let err = || Erreur::donnees(format!("jeton illisible : « {s} »"));
        let interieur = match (s.strip_prefix('['), s.strip_suffix(']')) {
            (Some(_), Some(_)) => &s[1..s.len() - 1],
            (None, None) => s,
            _ => return Err(err()),
        };
        let (cat, rang) = interieur.rsplit_once('_').ok_or_else(err)?;
        if rang.is_empty() || !rang.bytes().all(|b| b.is_ascii_digit()) {
            return Err(err());
        }
        let rang: u32 = rang.parse().map_err(|_| err())?;
        if rang == 0 {
            return Err(err());
        }
        Ok(Jeton {
            categorie: cat.parse().map_err(|_| err())?,
            rang,
        })
    }
}

/// Une ligne de la table : un jeton, sa valeur et ses autres formes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntreeJeton {
    pub jeton: Jeton,
    /// Première forme rencontrée.
    pub valeur: String,
    /// Autres écritures de la même valeur.
    pub variantes: Vec<String>,
}

/// Table jeton → valeur d'un document.
///
/// Deux écritures de la même valeur (casse, accents, séparateurs) reçoivent le même jeton.
///
/// ATTENTION : cette table contient les données personnelles en clair.
/// Elle n'est pas écrite par défaut dans le rapport (risque 17).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TableJetons {
    entrees: Vec<EntreeJeton>,
}

impl TableJetons {
    pub fn nouvelle() -> TableJetons {
        TableJetons::default()
    }

    fn position(&self, categorie: Categorie, cle: &str) -> Option<usize> {
        self.entrees
            .iter()
            .position(|e| e.jeton.categorie == categorie && (cle_valeur(&e.valeur) == cle || e.variantes.iter().any(|v| cle_valeur(v) == cle)))
    }

    /// Rend le jeton de la valeur. Le crée si la valeur est nouvelle dans sa catégorie.
    pub fn jeton_pour(&mut self, categorie: Categorie, valeur: &str) -> Jeton {
        let cle = cle_valeur(valeur);
        if let Some(i) = self.position(categorie, &cle) {
            let e = &mut self.entrees[i];
            if e.valeur != valeur && !e.variantes.iter().any(|v| v == valeur) {
                e.variantes.push(valeur.to_string());
            }
            return e.jeton;
        }
        let rang = self
            .entrees
            .iter()
            .filter(|e| e.jeton.categorie == categorie)
            .map(|e| e.jeton.rang)
            .max()
            .unwrap_or(0)
            + 1;
        let jeton = Jeton { categorie, rang };
        self.entrees.push(EntreeJeton {
            jeton,
            valeur: valeur.to_string(),
            variantes: Vec::new(),
        });
        jeton
    }

    /// Ajoute une autre forme à un jeton existant (« J. Dupont » pour « Jean Dupont »).
    /// La forme recevra ensuite le même jeton. Erreur si le jeton n'est pas dans la table.
    pub fn ajouter_variante(&mut self, jeton: Jeton, forme: &str) -> Resultat<()> {
        let e = self
            .entrees
            .iter_mut()
            .find(|e| e.jeton == jeton)
            .ok_or_else(|| Erreur::donnees(format!("jeton {jeton} absent de la table")))?;
        if e.valeur != forme && !e.variantes.iter().any(|v| v == forme) {
            e.variantes.push(forme.to_string());
        }
        Ok(())
    }

    /// Le jeton d'une valeur déjà connue, sans rien créer.
    pub fn chercher(&self, categorie: Categorie, valeur: &str) -> Option<Jeton> {
        self.position(categorie, &cle_valeur(valeur)).map(|i| self.entrees[i].jeton)
    }

    /// La ligne d'un jeton.
    pub fn entree(&self, jeton: Jeton) -> Option<&EntreeJeton> {
        self.entrees.iter().find(|e| e.jeton == jeton)
    }

    pub fn entrees(&self) -> &[EntreeJeton] {
        &self.entrees
    }

    pub fn len(&self) -> usize {
        self.entrees.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entrees.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ecriture_et_lecture() {
        let j = Jeton::nouveau(Categorie::DateNaissance, 2);
        assert_eq!(j.to_string(), "[DATE_NAISSANCE_2]");
        assert_eq!(j.sans_crochets(), "DATE_NAISSANCE_2");
        assert_eq!("[DATE_NAISSANCE_2]".parse::<Jeton>().unwrap(), j);
        assert_eq!("NOM_12".parse::<Jeton>().unwrap(), Jeton::nouveau(Categorie::Nom, 12));
        for faux in ["[NOM_1", "NOM_1]", "[NOM]", "[NOM_0]", "[NOM_x]", "[TRUC_1]", "", "[NOM_+1]"] {
            assert!(faux.parse::<Jeton>().is_err(), "{faux} doit être refusé");
        }
    }

    #[test]
    fn meme_valeur_meme_jeton() {
        let mut t = TableJetons::nouvelle();
        let a = t.jeton_pour(Categorie::Nom, "Jean Dupont-Martin");
        let b = t.jeton_pour(Categorie::Nom, "JEAN DUPONT MARTIN");
        let c = t.jeton_pour(Categorie::Nom, "Hélène Marchetti");
        let d = t.jeton_pour(Categorie::Societe, "Jean Dupont-Martin");
        assert_eq!(a, b);
        assert_eq!(a.to_string(), "[NOM_1]");
        assert_eq!(c.to_string(), "[NOM_2]");
        assert_eq!(d.to_string(), "[SOCIETE_1]");
        assert_eq!(t.len(), 3);
        assert_eq!(t.entree(a).unwrap().variantes, vec!["JEAN DUPONT MARTIN".to_string()]);
    }

    #[test]
    fn identifiant_avec_ou_sans_espaces() {
        let mut t = TableJetons::nouvelle();
        let a = t.jeton_pour(Categorie::Nir, "1 87 06 31 555 142 76");
        assert_eq!(t.jeton_pour(Categorie::Nir, "187063155514276"), a);
        assert_eq!(t.chercher(Categorie::Nir, "1.87.06.31.555.142.76"), Some(a));
        assert_eq!(t.chercher(Categorie::Nir, "287063155514276"), None);
    }

    #[test]
    fn variante_ajoutee() {
        let mut t = TableJetons::nouvelle();
        let a = t.jeton_pour(Categorie::Nom, "Jean Dupont");
        t.ajouter_variante(a, "M. Dupont").unwrap();
        t.ajouter_variante(a, "M. Dupont").unwrap();
        assert_eq!(t.jeton_pour(Categorie::Nom, "m. dupont"), a);
        assert_eq!(t.entree(a).unwrap().variantes.len(), 2);
        assert!(t.ajouter_variante(Jeton::nouveau(Categorie::Nom, 9), "x").is_err());
    }

    #[test]
    fn json() {
        let mut t = TableJetons::nouvelle();
        t.jeton_pour(Categorie::Email, "a@b.fr");
        let s = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<TableJetons>(&s).unwrap(), t);
    }
}
