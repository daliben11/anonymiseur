//! Catégories de données personnelles.

use crate::{Erreur, Resultat};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Catégorie d'une donnée personnelle.
///
/// Les 14 premières sont celles de la vérité terrain du corpus.
/// `Reference`, `Date` et `Montant` ne sont pas des données personnelles directes : voir [`crate::Profil`].
/// L'étiquette (`NIR`, `DATE_NAISSANCE`...) sert dans les jetons `[CAT_n]` et dans le JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Categorie {
    Nir,
    Siren,
    Siret,
    Tva,
    Iban,
    Tel,
    Email,
    Plaque,
    Rpps,
    Adresse,
    DateNaissance,
    Matricule,
    Nom,
    Societe,
    /// Numéro de carte bancaire. Aucune règle n'existe dans les prototypes.
    CarteBancaire,
    /// Numéro de passeport ou de carte d'identité. Aucune règle n'existe dans les prototypes.
    PieceIdentite,
    /// Numéro de référence : facture, commande, dossier, contrat, client, sinistre... Jeton `[REF_n]`.
    #[serde(rename = "REF")]
    Reference,
    /// Toute date qui n'est pas une date de naissance. Profil « Anonymisation stricte ».
    Date,
    /// Montant en euros. Profil « Anonymisation stricte ».
    Montant,
    /// Auteur d'une révision, d'un commentaire ou d'une propriété, quand sa valeur n'est pas une détection.
    Auteur,
    /// Ajout manuel sans catégorie, ou valeur d'une liste sans catégorie.
    Autre,
}

impl Categorie {
    /// Toutes les catégories, dans l'ordre de la déclaration.
    pub const TOUTES: [Categorie; 21] = [
        Categorie::Nir,
        Categorie::Siren,
        Categorie::Siret,
        Categorie::Tva,
        Categorie::Iban,
        Categorie::Tel,
        Categorie::Email,
        Categorie::Plaque,
        Categorie::Rpps,
        Categorie::Adresse,
        Categorie::DateNaissance,
        Categorie::Matricule,
        Categorie::Nom,
        Categorie::Societe,
        Categorie::CarteBancaire,
        Categorie::PieceIdentite,
        Categorie::Reference,
        Categorie::Date,
        Categorie::Montant,
        Categorie::Auteur,
        Categorie::Autre,
    ];

    /// Étiquette en majuscules, la même que dans le JSON.
    pub fn etiquette(&self) -> &'static str {
        match self {
            Categorie::Nir => "NIR",
            Categorie::Siren => "SIREN",
            Categorie::Siret => "SIRET",
            Categorie::Tva => "TVA",
            Categorie::Iban => "IBAN",
            Categorie::Tel => "TEL",
            Categorie::Email => "EMAIL",
            Categorie::Plaque => "PLAQUE",
            Categorie::Rpps => "RPPS",
            Categorie::Adresse => "ADRESSE",
            Categorie::DateNaissance => "DATE_NAISSANCE",
            Categorie::Matricule => "MATRICULE",
            Categorie::Nom => "NOM",
            Categorie::Societe => "SOCIETE",
            Categorie::CarteBancaire => "CARTE_BANCAIRE",
            Categorie::PieceIdentite => "PIECE_IDENTITE",
            Categorie::Reference => "REF",
            Categorie::Date => "DATE",
            Categorie::Montant => "MONTANT",
            Categorie::Auteur => "AUTEUR",
            Categorie::Autre => "AUTRE",
        }
    }

    /// Nom court en français, pour la case à cocher de l'interface.
    pub fn libelle(&self) -> &'static str {
        match self {
            Categorie::Nir => "Numéros de sécurité sociale",
            Categorie::Siren => "Numéros SIREN",
            Categorie::Siret => "Numéros SIRET",
            Categorie::Tva => "Numéros de TVA",
            Categorie::Iban => "IBAN",
            Categorie::Tel => "Téléphones",
            Categorie::Email => "Adresses e-mail",
            Categorie::Plaque => "Plaques d'immatriculation",
            Categorie::Rpps => "Numéros RPPS",
            Categorie::Adresse => "Adresses postales",
            Categorie::DateNaissance => "Dates de naissance",
            Categorie::Matricule => "Matricules",
            Categorie::Nom => "Noms de personnes",
            Categorie::Societe => "Sociétés",
            Categorie::CarteBancaire => "Cartes bancaires",
            Categorie::PieceIdentite => "Pièces d'identité",
            Categorie::Reference => "Références",
            Categorie::Date => "Dates",
            Categorie::Montant => "Montants",
            Categorie::Auteur => "Auteurs du document",
            Categorie::Autre => "Autres termes",
        }
    }

    /// Vrai pour un identifiant écrit avec des séparateurs libres (espaces, points, tirets).
    ///
    /// Pour ces catégories, la recherche d'une valeur ignore les séparateurs :
    /// « 1 87 06 31 555 142 76 » et « 187063155514276 » sont la même valeur.
    pub fn est_compacte(&self) -> bool {
        matches!(
            self,
            Categorie::Nir
                | Categorie::Siren
                | Categorie::Siret
                | Categorie::Tva
                | Categorie::Iban
                | Categorie::Tel
                | Categorie::Plaque
                | Categorie::Rpps
                | Categorie::Matricule
                | Categorie::CarteBancaire
                | Categorie::PieceIdentite
                | Categorie::Reference
        )
    }
}

impl fmt::Display for Categorie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.etiquette())
    }
}

impl FromStr for Categorie {
    type Err = Erreur;

    fn from_str(s: &str) -> Resultat<Categorie> {
        Categorie::TOUTES
            .iter()
            .copied()
            .find(|c| c.etiquette() == s)
            .ok_or_else(|| Erreur::donnees(format!("catégorie inconnue : « {s} »")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn etiquette_egale_au_json() {
        for c in Categorie::TOUTES {
            assert_eq!(serde_json::to_string(&c).unwrap(), format!("\"{}\"", c.etiquette()));
            assert_eq!(c.etiquette().parse::<Categorie>().unwrap(), c);
            assert_eq!(c.to_string(), c.etiquette());
        }
    }

    #[test]
    fn toutes_sont_distinctes() {
        let mut v: Vec<&str> = Categorie::TOUTES.iter().map(|c| c.etiquette()).collect();
        v.sort();
        v.dedup();
        assert_eq!(v.len(), Categorie::TOUTES.len());
    }

    #[test]
    fn inconnue() {
        assert!("nom".parse::<Categorie>().is_err());
        assert!(serde_json::from_str::<Categorie>("\"XYZ\"").is_err());
    }

    #[test]
    fn compacte() {
        assert!(Categorie::Nir.est_compacte());
        assert!(!Categorie::Nom.est_compacte());
        assert!(!Categorie::Adresse.est_compacte());
        assert!(Categorie::Reference.est_compacte());
        assert!(!Categorie::Date.est_compacte() && !Categorie::Montant.est_compacte());
    }

    #[test]
    fn reference_date_montant() {
        assert_eq!(serde_json::to_string(&Categorie::Reference).unwrap(), "\"REF\"");
        assert_eq!("REF".parse::<Categorie>().unwrap(), Categorie::Reference);
        assert!("REFERENCE".parse::<Categorie>().is_err());
        assert_eq!(crate::Jeton::nouveau(Categorie::Reference, 1).to_string(), "[REF_1]");
        assert_eq!("[REF_3]".parse::<crate::Jeton>().unwrap(), crate::Jeton::nouveau(Categorie::Reference, 3));
        assert_eq!(crate::Jeton::nouveau(Categorie::Date, 2).to_string(), "[DATE_2]");
        assert_eq!(crate::Jeton::nouveau(Categorie::Montant, 1).to_string(), "[MONTANT_1]");
        // le jeton d'une date de naissance ne se lit pas comme une date
        assert_eq!("[DATE_NAISSANCE_2]".parse::<crate::Jeton>().unwrap().categorie, Categorie::DateNaissance);
        let mut libelles: Vec<&str> = Categorie::TOUTES.iter().map(|c| c.libelle()).collect();
        libelles.sort();
        libelles.dedup();
        assert_eq!(libelles.len(), Categorie::TOUTES.len());
    }
}
