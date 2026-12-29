//! Détection : une donnée personnelle trouvée dans une zone.

use crate::positions::{Intervalle, IntervalleUtf16};
use crate::zone::{IdZone, Zone};
use crate::{Categorie, Resultat};
use serde::{Deserialize, Serialize};

/// Origine d'une détection. L'ordre donne la priorité en cas de chevauchement : le plus grand gagne.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Modèle local.
    Modele,
    /// Autre occurrence ou autre forme d'une valeur déjà détectée, dans la même zone ou dans une autre.
    Propagation,
    /// Règle de contexte : le motif et les mots voisins décident, sans clé de contrôle.
    RegleContexte,
    /// Règle validée : clé, Luhn, mod 97 ou format strict.
    Regle,
    /// Ajout de l'utilisateur dans la revue.
    Manuelle,
}

/// Une donnée personnelle trouvée dans le texte d'une zone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Detection {
    pub zone: IdZone,
    /// Début, en octets dans le texte de la zone.
    pub debut: usize,
    /// Fin (exclue), en octets.
    pub fin: usize,
    pub categorie: Categorie,
    /// Le texte trouvé, tel qu'il est écrit dans la zone.
    pub valeur: String,
    pub source: Source,
    /// Score de 0 à 1. Une règle validée et un ajout manuel valent 1.
    pub score: f32,
    /// Nom de la règle ou du modèle. Pour le rapport.
    pub detail: String,
}

impl Detection {
    /// Crée une détection sur `texte[debut..fin]`. Erreur si l'intervalle sort du texte ou coupe un caractère.
    #[allow(clippy::too_many_arguments)]
    pub fn nouvelle(
        zone: &IdZone,
        texte: &str,
        debut: usize,
        fin: usize,
        categorie: Categorie,
        source: Source,
        score: f32,
        detail: &str,
    ) -> Resultat<Detection> {
        let valeur = Intervalle { debut, fin }.extrait(texte)?.to_string();
        Ok(Detection {
            zone: zone.clone(),
            debut,
            fin,
            categorie,
            valeur,
            source,
            score,
            detail: detail.to_string(),
        })
    }

    /// Crée une détection dans une zone.
    pub fn dans_zone(zone: &Zone, debut: usize, fin: usize, categorie: Categorie, source: Source, score: f32, detail: &str) -> Resultat<Detection> {
        Detection::nouvelle(&zone.id, &zone.texte, debut, fin, categorie, source, score, detail)
    }

    pub fn intervalle(&self) -> Intervalle {
        Intervalle {
            debut: self.debut,
            fin: self.fin,
        }
    }

    /// L'intervalle en unités UTF-16, pour l'interface. `texte` est le texte de la zone.
    pub fn intervalle_utf16(&self, texte: &str) -> Resultat<IntervalleUtf16> {
        self.intervalle().vers_utf16(texte)
    }

    /// Vrai si les deux détections sont dans la même zone et se chevauchent.
    pub fn chevauche(&self, autre: &Detection) -> bool {
        self.zone == autre.zone && self.intervalle().chevauche(&autre.intervalle())
    }

    /// Vérifie que la détection tombe dans la zone et que sa valeur est bien le texte à cet endroit.
    pub fn verifier(&self, zone: &Zone) -> Resultat<()> {
        if self.zone != zone.id {
            return Err(crate::Erreur::position(format!("la détection vise la zone {} et non {}", self.zone, zone.id)));
        }
        let lu = self.intervalle().extrait(&zone.texte)?;
        if lu != self.valeur {
            return Err(crate::Erreur::position(format!(
                "zone {} : le texte à {}..{} n'est pas la valeur annoncée",
                zone.id, self.debut, self.fin
            )));
        }
        Ok(())
    }
}

/// Retire les chevauchements, zone par zone.
///
/// Quand deux détections se chevauchent, celle qui reste est : la source la plus forte,
/// puis la plus longue, puis le meilleur score, puis la première dans le texte.
/// Le résultat est trié par zone puis par début.
///
/// C'est un garde-fou commun avant le caviardage. La crate `detection` a sa propre fusion,
/// plus fine (rognage, collage d'une voie et d'un code postal...).
pub fn retirer_chevauchements(mut detections: Vec<Detection>) -> Vec<Detection> {
    detections.sort_by(|a, b| {
        b.source
            .cmp(&a.source)
            .then((b.fin - b.debut).cmp(&(a.fin - a.debut)))
            .then(b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.zone.cmp(&b.zone))
            .then(a.debut.cmp(&b.debut))
    });
    let mut gardees: Vec<Detection> = Vec::with_capacity(detections.len());
    for d in detections {
        if d.fin > d.debut && !gardees.iter().any(|g| g.chevauche(&d)) {
            gardees.push(d);
        }
    }
    gardees.sort_by(|a, b| a.zone.cmp(&b.zone).then(a.debut.cmp(&b.debut)));
    gardees
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zone::GenreZone;

    fn det(zone: &str, texte: &str, valeur: &str, c: Categorie, s: Source, score: f32) -> Detection {
        let d = texte.find(valeur).unwrap();
        Detection::nouvelle(&IdZone::from(zone), texte, d, d + valeur.len(), c, s, score, "test").unwrap()
    }

    const T: &str = "Mme Hélène Marchetti, née le 3 mai 1987, NIR 2 87 05 31 555 142 08.";

    #[test]
    fn creation() {
        let z = Zone::lue("z1", GenreZone::Corps, T);
        let d = T.find("Hélène").unwrap();
        let x = Detection::dans_zone(&z, d, d + "Hélène Marchetti".len(), Categorie::Nom, Source::Modele, 0.93, "bardsai").unwrap();
        assert_eq!(x.valeur, "Hélène Marchetti");
        assert!(x.verifier(&z).is_ok());
        // « é » compte 2 octets et 1 unité UTF-16
        let u = x.intervalle_utf16(T).unwrap();
        assert_eq!(u.fin - u.debut, 16);
        assert_eq!(x.fin - x.debut, 18);
        // intervalle qui coupe un caractère
        assert!(Detection::dans_zone(&z, d + 2, d + 5, Categorie::Nom, Source::Modele, 0.5, "").is_err());
        // autre zone
        let autre = Zone::lue("z2", GenreZone::Pied, T);
        assert!(x.verifier(&autre).is_err());
        // texte changé
        let change = Zone::lue("z1", GenreZone::Corps, T.replace("Hélène", "Helene"));
        assert!(x.verifier(&change).is_err());
    }

    #[test]
    fn chevauchement_dans_la_meme_zone_seulement() {
        let a = det("z1", T, "Hélène Marchetti", Categorie::Nom, Source::Modele, 0.9);
        let b = det("z1", T, "Marchetti", Categorie::Nom, Source::Propagation, 0.8);
        let c = det("z2", T, "Marchetti", Categorie::Nom, Source::Propagation, 0.8);
        assert!(a.chevauche(&b));
        assert!(!a.chevauche(&c));
    }

    #[test]
    fn la_source_la_plus_forte_gagne() {
        let modele = det("z1", T, "87 05 31 555", Categorie::Tel, Source::Modele, 0.99);
        let regle = det("z1", T, "2 87 05 31 555 142 08", Categorie::Nir, Source::Regle, 1.0);
        let nom = det("z1", T, "Hélène Marchetti", Categorie::Nom, Source::Modele, 0.9);
        let v = retirer_chevauchements(vec![modele, regle.clone(), nom.clone()]);
        assert_eq!(v, vec![nom, regle]);
    }

    #[test]
    fn a_source_egale_la_plus_longue_gagne() {
        let court = det("z1", T, "Marchetti", Categorie::Nom, Source::Modele, 0.99);
        let long = det("z1", T, "Hélène Marchetti", Categorie::Nom, Source::Modele, 0.7);
        let autre_zone = det("z0", T, "Marchetti", Categorie::Nom, Source::Modele, 0.99);
        let v = retirer_chevauchements(vec![court, long.clone(), autre_zone.clone()]);
        assert_eq!(v, vec![autre_zone, long]);
    }

    #[test]
    fn json() {
        let d = det("z1", T, "Hélène Marchetti", Categorie::Nom, Source::RegleContexte, 0.8);
        let s = serde_json::to_string(&d).unwrap();
        assert!(s.contains(r#""categorie":"NOM""#));
        assert!(s.contains(r#""source":"regle_contexte""#));
        assert_eq!(serde_json::from_str::<Detection>(&s).unwrap(), d);
        assert!(Source::Manuelle > Source::Regle && Source::Regle > Source::RegleContexte);
        assert!(Source::RegleContexte > Source::Propagation && Source::Propagation > Source::Modele);
    }
}
