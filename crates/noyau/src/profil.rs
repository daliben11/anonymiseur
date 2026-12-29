//! Choix de l'utilisateur : profil, catégories cochées, termes à caviarder et termes à garder.
//!
//! - [`Profil`] : un jeu de catégories cochées au départ.
//! - [`ChoixCategories`] : les catégories cochées. Il part d'un profil, puis l'utilisateur coche ou décoche.
//! - [`TermesUtilisateur`] : les termes que l'utilisateur ajoute à la main.
//!
//! La crate `detection` applique ces choix. Ce module ne porte que les types.

use crate::{Categorie, Erreur, Resultat};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

/// Catégories du profil « Masquage » : données personnelles directes, plus les références.
const MASQUAGE: [Categorie; 19] = [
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
    Categorie::Auteur,
    Categorie::Autre,
];

/// Profil de caviardage. Le profil par défaut est [`Profil::Masquage`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profil {
    /// Données personnelles directes et références (facture, commande, dossier, contrat, client...).
    #[default]
    Masquage,
    /// Le profil « Masquage », plus les dates et les montants.
    AnonymisationStricte,
}

impl Profil {
    pub const TOUS: [Profil; 2] = [Profil::Masquage, Profil::AnonymisationStricte];

    /// Catégories cochées au départ dans ce profil, dans l'ordre de [`Categorie::TOUTES`].
    pub fn categories(&self) -> &'static [Categorie] {
        match self {
            Profil::Masquage => &MASQUAGE,
            Profil::AnonymisationStricte => &Categorie::TOUTES,
        }
    }

    /// Nom du profil pour l'utilisateur.
    pub fn libelle(&self) -> &'static str {
        match self {
            Profil::Masquage => "Masquage",
            Profil::AnonymisationStricte => "Anonymisation stricte",
        }
    }

    /// Nom du profil dans le JSON et sur la ligne de commande : `masquage`, `anonymisation_stricte`.
    pub fn etiquette(&self) -> &'static str {
        match self {
            Profil::Masquage => "masquage",
            Profil::AnonymisationStricte => "anonymisation_stricte",
        }
    }
}

impl fmt::Display for Profil {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.etiquette())
    }
}

impl FromStr for Profil {
    type Err = Erreur;

    /// Lit `masquage`, `anonymisation_stricte` ou `anonymisation-stricte`.
    fn from_str(s: &str) -> Resultat<Profil> {
        let s = s.replace('-', "_");
        Profil::TOUS.iter().copied().find(|p| p.etiquette() == s).ok_or_else(|| Erreur::donnees(format!("profil inconnu : « {s} »")))
    }
}

/// Les catégories cochées.
///
/// Dans le JSON : une liste d'étiquettes, par exemple `["NOM","REF"]`.
/// Une détection de source `Manuelle` n'est jamais filtrée par ce choix : voir [`ChoixCategories::garde`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ChoixCategories {
    cochees: BTreeSet<Categorie>,
}

impl ChoixCategories {
    /// Les catégories cochées au départ dans un profil.
    pub fn depuis_profil(profil: Profil) -> ChoixCategories {
        ChoixCategories { cochees: profil.categories().iter().copied().collect() }
    }

    /// Aucune catégorie cochée.
    pub fn aucune() -> ChoixCategories {
        ChoixCategories { cochees: BTreeSet::new() }
    }

    /// Toutes les catégories cochées.
    pub fn toutes() -> ChoixCategories {
        ChoixCategories { cochees: Categorie::TOUTES.iter().copied().collect() }
    }

    /// Coche une catégorie. Rend vrai si le choix a changé.
    pub fn cocher(&mut self, categorie: Categorie) -> bool {
        self.cochees.insert(categorie)
    }

    /// Décoche une catégorie. Rend vrai si le choix a changé.
    pub fn decocher(&mut self, categorie: Categorie) -> bool {
        self.cochees.remove(&categorie)
    }

    /// Coche (`cochee` vrai) ou décoche une catégorie. Rend vrai si le choix a changé.
    pub fn regler(&mut self, categorie: Categorie, cochee: bool) -> bool {
        if cochee {
            self.cocher(categorie)
        } else {
            self.decocher(categorie)
        }
    }

    pub fn est_cochee(&self, categorie: Categorie) -> bool {
        self.cochees.contains(&categorie)
    }

    /// Les catégories cochées, dans l'ordre de [`Categorie::TOUTES`].
    pub fn cochees(&self) -> Vec<Categorie> {
        self.cochees.iter().copied().collect()
    }

    pub fn len(&self) -> usize {
        self.cochees.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cochees.is_empty()
    }

    /// Le profil dont ce choix est la copie exacte, s'il y en a un.
    pub fn profil(&self) -> Option<Profil> {
        Profil::TOUS.iter().copied().find(|p| ChoixCategories::depuis_profil(*p) == *self)
    }

    /// Vrai si une détection de cette catégorie et de cette source doit être caviardée.
    /// Un ajout manuel est toujours gardé : l'utilisateur l'a demandé.
    pub fn garde(&self, categorie: Categorie, source: crate::Source) -> bool {
        source == crate::Source::Manuelle || self.est_cochee(categorie)
    }
}

impl Default for ChoixCategories {
    /// Le profil par défaut : « Masquage ».
    fn default() -> ChoixCategories {
        ChoixCategories::depuis_profil(Profil::default())
    }
}

impl From<Profil> for ChoixCategories {
    fn from(profil: Profil) -> ChoixCategories {
        ChoixCategories::depuis_profil(profil)
    }
}

impl FromIterator<Categorie> for ChoixCategories {
    fn from_iter<I: IntoIterator<Item = Categorie>>(iter: I) -> ChoixCategories {
        ChoixCategories { cochees: iter.into_iter().collect() }
    }
}

/// Les termes donnés par l'utilisateur.
///
/// - `a_caviarder` : chaque occurrence du terme est caviardée, quelle que soit sa catégorie.
/// - `a_garder` : le terme reste lisible, même si la détection le propose.
///
/// La comparaison ignore la casse, les accents et les espaces. Elle exige des limites de mot.
/// Si un terme est dans les deux listes, `a_caviarder` gagne.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TermesUtilisateur {
    pub a_caviarder: Vec<String>,
    pub a_garder: Vec<String>,
}

impl TermesUtilisateur {
    pub fn nouveaux() -> TermesUtilisateur {
        TermesUtilisateur::default()
    }

    /// Ajoute un terme à caviarder. Un terme vide, ou déjà présent, n'est pas ajouté. Rend vrai si la liste a changé.
    pub fn ajouter_a_caviarder(&mut self, terme: &str) -> bool {
        ajouter(&mut self.a_caviarder, terme)
    }

    /// Ajoute un terme à garder. Un terme vide, ou déjà présent, n'est pas ajouté. Rend vrai si la liste a changé.
    pub fn ajouter_a_garder(&mut self, terme: &str) -> bool {
        ajouter(&mut self.a_garder, terme)
    }

    /// Retire un terme des deux listes. Rend vrai si une liste a changé.
    pub fn retirer(&mut self, terme: &str) -> bool {
        let cle = crate::texte::cle_valeur(terme);
        let avant = self.a_caviarder.len() + self.a_garder.len();
        self.a_caviarder.retain(|t| crate::texte::cle_valeur(t) != cle);
        self.a_garder.retain(|t| crate::texte::cle_valeur(t) != cle);
        avant != self.a_caviarder.len() + self.a_garder.len()
    }

    pub fn est_vide(&self) -> bool {
        self.a_caviarder.is_empty() && self.a_garder.is_empty()
    }
}

fn ajouter(liste: &mut Vec<String>, terme: &str) -> bool {
    let terme = terme.trim();
    let cle = crate::texte::cle_valeur(terme);
    if terme.is_empty() || liste.iter().any(|t| crate::texte::cle_valeur(t) == cle) {
        return false;
    }
    liste.push(terme.to_string());
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Source;

    #[test]
    fn profil_masquage_par_defaut() {
        assert_eq!(Profil::default(), Profil::Masquage);
        let c = ChoixCategories::default();
        assert_eq!(c, ChoixCategories::depuis_profil(Profil::Masquage));
        assert!(c.est_cochee(Categorie::Nom) && c.est_cochee(Categorie::Reference) && c.est_cochee(Categorie::DateNaissance));
        assert!(!c.est_cochee(Categorie::Date) && !c.est_cochee(Categorie::Montant));
        assert_eq!(c.profil(), Some(Profil::Masquage));
    }

    #[test]
    fn profil_strict_ajoute_dates_et_montants() {
        let m = ChoixCategories::depuis_profil(Profil::Masquage);
        let s = ChoixCategories::from(Profil::AnonymisationStricte);
        assert_eq!(s, ChoixCategories::toutes());
        let en_plus: Vec<Categorie> = s.cochees().into_iter().filter(|c| !m.est_cochee(*c)).collect();
        assert_eq!(en_plus, vec![Categorie::Date, Categorie::Montant]);
        // tout ce qui est coché en « Masquage » l'est aussi en « Anonymisation stricte »
        assert!(m.cochees().iter().all(|c| s.est_cochee(*c)));
        assert_eq!(s.profil(), Some(Profil::AnonymisationStricte));
    }

    #[test]
    fn cocher_et_decocher() {
        let mut c = ChoixCategories::depuis_profil(Profil::Masquage);
        assert!(c.decocher(Categorie::Reference));
        assert!(!c.decocher(Categorie::Reference));
        assert!(!c.est_cochee(Categorie::Reference));
        assert_eq!(c.profil(), None);
        assert!(c.cocher(Categorie::Reference));
        assert_eq!(c.profil(), Some(Profil::Masquage));
        assert!(c.regler(Categorie::Date, true) && c.regler(Categorie::Montant, true));
        assert_eq!(c.profil(), Some(Profil::AnonymisationStricte));
        assert!(!c.regler(Categorie::Date, true));
        assert!(ChoixCategories::aucune().is_empty());
        assert_eq!(ChoixCategories::toutes().len(), Categorie::TOUTES.len());
        let deux: ChoixCategories = [Categorie::Nom, Categorie::Tel].into_iter().collect();
        assert_eq!(deux.cochees(), vec![Categorie::Tel, Categorie::Nom]);
    }

    #[test]
    fn un_ajout_manuel_n_est_jamais_filtre() {
        let c = ChoixCategories::aucune();
        assert!(c.garde(Categorie::Autre, Source::Manuelle));
        assert!(!c.garde(Categorie::Nom, Source::Modele));
        assert!(ChoixCategories::default().garde(Categorie::Nom, Source::Modele));
        assert!(!ChoixCategories::default().garde(Categorie::Date, Source::RegleContexte));
    }

    #[test]
    fn json() {
        assert_eq!(serde_json::to_string(&Profil::AnonymisationStricte).unwrap(), "\"anonymisation_stricte\"");
        assert_eq!(serde_json::from_str::<Profil>("\"masquage\"").unwrap(), Profil::Masquage);
        for p in Profil::TOUS {
            assert_eq!(p.etiquette().parse::<Profil>().unwrap(), p);
            assert_eq!(serde_json::to_string(&p).unwrap(), format!("\"{}\"", p.etiquette()));
        }
        assert_eq!("anonymisation-stricte".parse::<Profil>().unwrap(), Profil::AnonymisationStricte);
        assert!("strict".parse::<Profil>().is_err());

        let deux: ChoixCategories = [Categorie::Reference, Categorie::Nom].into_iter().collect();
        let s = serde_json::to_string(&deux).unwrap();
        assert_eq!(s, r#"["NOM","REF"]"#);
        assert_eq!(serde_json::from_str::<ChoixCategories>(&s).unwrap(), deux);
        assert!(serde_json::from_str::<ChoixCategories>(r#"["XYZ"]"#).is_err());

        let mut t = TermesUtilisateur::nouveaux();
        t.ajouter_a_caviarder("Projet Albatros");
        t.ajouter_a_garder("Saunier Duval");
        let s = serde_json::to_string(&t).unwrap();
        assert_eq!(s, r#"{"a_caviarder":["Projet Albatros"],"a_garder":["Saunier Duval"]}"#);
        assert_eq!(serde_json::from_str::<TermesUtilisateur>(&s).unwrap(), t);
        // un champ absent vaut une liste vide
        assert_eq!(serde_json::from_str::<TermesUtilisateur>("{}").unwrap(), TermesUtilisateur::default());
    }

    #[test]
    fn termes() {
        let mut t = TermesUtilisateur::nouveaux();
        assert!(t.est_vide());
        assert!(t.ajouter_a_caviarder("  Projet Albatros "));
        assert_eq!(t.a_caviarder, vec!["Projet Albatros".to_string()]);
        // même terme, autre casse et autres espaces : pas de doublon
        assert!(!t.ajouter_a_caviarder("projet  ALBATROS"));
        assert!(!t.ajouter_a_caviarder("   "));
        assert!(t.ajouter_a_garder("Lyon"));
        assert!(!t.est_vide());
        assert!(t.retirer("PROJET ALBATROS"));
        assert!(!t.retirer("absent"));
        assert!(t.a_caviarder.is_empty() && t.a_garder.len() == 1);
    }
}
