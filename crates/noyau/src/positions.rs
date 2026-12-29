//! Positions dans un texte : octets UTF-8 (référence) et unités UTF-16 (interface web).

use crate::{Erreur, Resultat};
use serde::{Deserialize, Serialize};

/// Intervalle `[debut, fin)` en octets dans un texte UTF-8.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Intervalle {
    pub debut: usize,
    pub fin: usize,
}

/// Intervalle `[debut, fin)` en unités UTF-16 (indices d'une chaîne JavaScript).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct IntervalleUtf16 {
    pub debut: usize,
    pub fin: usize,
}

impl Intervalle {
    /// Crée un intervalle. Erreur si `debut > fin`.
    pub fn nouveau(debut: usize, fin: usize) -> Resultat<Intervalle> {
        if debut > fin {
            return Err(Erreur::position(format!("début {debut} après la fin {fin}")));
        }
        Ok(Intervalle { debut, fin })
    }

    pub fn longueur(&self) -> usize {
        self.fin.saturating_sub(self.debut)
    }

    pub fn est_vide(&self) -> bool {
        self.fin <= self.debut
    }

    /// Vrai si les deux intervalles ont au moins un octet en commun.
    pub fn chevauche(&self, autre: &Intervalle) -> bool {
        self.debut < autre.fin && autre.debut < self.fin
    }

    /// Vrai si `autre` est entièrement dans `self`.
    pub fn contient(&self, autre: &Intervalle) -> bool {
        self.debut <= autre.debut && autre.fin <= self.fin
    }

    /// Vérifie que l'intervalle tombe dans `texte` et ne coupe aucun caractère.
    pub fn verifier(&self, texte: &str) -> Resultat<()> {
        if self.debut > self.fin {
            return Err(Erreur::position(format!("début {} après la fin {}", self.debut, self.fin)));
        }
        if self.fin > texte.len() {
            return Err(Erreur::position(format!("fin {} après la fin du texte ({} octets)", self.fin, texte.len())));
        }
        if !texte.is_char_boundary(self.debut) || !texte.is_char_boundary(self.fin) {
            return Err(Erreur::position(format!("l'intervalle {}..{} coupe un caractère", self.debut, self.fin)));
        }
        Ok(())
    }

    /// Le morceau de `texte` couvert par l'intervalle.
    pub fn extrait<'a>(&self, texte: &'a str) -> Resultat<&'a str> {
        self.verifier(texte)?;
        Ok(&texte[self.debut..self.fin])
    }

    /// Le même intervalle en unités UTF-16.
    pub fn vers_utf16(&self, texte: &str) -> Resultat<IntervalleUtf16> {
        self.verifier(texte)?;
        let debut = texte[..self.debut].encode_utf16().count();
        let fin = debut + texte[self.debut..self.fin].encode_utf16().count();
        Ok(IntervalleUtf16 { debut, fin })
    }
}

impl IntervalleUtf16 {
    /// Le même intervalle en octets. Erreur s'il coupe une paire de substitution ou sort du texte.
    pub fn vers_octets(&self, texte: &str) -> Resultat<Intervalle> {
        let err = |p: usize| Erreur::position(format!("position UTF-16 {p} hors du texte ou au milieu d'un caractère"));
        if self.debut > self.fin {
            return Err(Erreur::position(format!("début {} après la fin {}", self.debut, self.fin)));
        }
        let debut = utf16_vers_octet(texte, self.debut).ok_or_else(|| err(self.debut))?;
        let fin = utf16_vers_octet(texte, self.fin).ok_or_else(|| err(self.fin))?;
        Ok(Intervalle { debut, fin })
    }
}

/// Convertit une position en octets vers une position en unités UTF-16.
/// `None` si la position sort du texte ou coupe un caractère.
pub fn octet_vers_utf16(texte: &str, octet: usize) -> Option<usize> {
    if octet > texte.len() || !texte.is_char_boundary(octet) {
        return None;
    }
    Some(texte[..octet].encode_utf16().count())
}

/// Convertit une position en unités UTF-16 vers une position en octets.
/// `None` si la position sort du texte ou tombe au milieu d'une paire de substitution.
pub fn utf16_vers_octet(texte: &str, utf16: usize) -> Option<usize> {
    let mut vu = 0usize;
    for (i, c) in texte.char_indices() {
        if vu == utf16 {
            return Some(i);
        }
        if vu > utf16 {
            return None;
        }
        vu += c.len_utf16();
    }
    if vu == utf16 {
        Some(texte.len())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // « é » : 2 octets, 1 unité UTF-16. « 😀 » : 4 octets, 2 unités UTF-16.
    const T: &str = "aé😀b";

    #[test]
    fn octets_vers_utf16() {
        assert_eq!(octet_vers_utf16(T, 0), Some(0));
        assert_eq!(octet_vers_utf16(T, 1), Some(1));
        assert_eq!(octet_vers_utf16(T, 2), None); // milieu de « é »
        assert_eq!(octet_vers_utf16(T, 3), Some(2));
        assert_eq!(octet_vers_utf16(T, 7), Some(4));
        assert_eq!(octet_vers_utf16(T, 8), Some(5));
        assert_eq!(octet_vers_utf16(T, 9), None);
    }

    #[test]
    fn utf16_vers_octets() {
        assert_eq!(utf16_vers_octet(T, 0), Some(0));
        assert_eq!(utf16_vers_octet(T, 2), Some(3));
        assert_eq!(utf16_vers_octet(T, 3), None); // milieu de la paire de « 😀 »
        assert_eq!(utf16_vers_octet(T, 4), Some(7));
        assert_eq!(utf16_vers_octet(T, 5), Some(8));
        assert_eq!(utf16_vers_octet(T, 6), None);
        assert_eq!(utf16_vers_octet("", 0), Some(0));
    }

    #[test]
    fn aller_retour_sur_chaque_frontiere() {
        for (i, _) in T.char_indices().chain(std::iter::once((T.len(), ' '))) {
            let u = octet_vers_utf16(T, i).unwrap();
            assert_eq!(utf16_vers_octet(T, u), Some(i));
        }
    }

    #[test]
    fn intervalle() {
        let i = Intervalle::nouveau(1, 7).unwrap();
        assert_eq!(i.extrait(T).unwrap(), "é😀");
        assert_eq!(i.vers_utf16(T).unwrap(), IntervalleUtf16 { debut: 1, fin: 4 });
        assert_eq!(IntervalleUtf16 { debut: 1, fin: 4 }.vers_octets(T).unwrap(), i);
        assert!(Intervalle::nouveau(3, 2).is_err());
        assert!(Intervalle { debut: 2, fin: 3 }.verifier(T).is_err());
        assert!(Intervalle { debut: 0, fin: 99 }.verifier(T).is_err());
        assert!(IntervalleUtf16 { debut: 0, fin: 3 }.vers_octets(T).is_err());
    }

    #[test]
    fn chevauchement() {
        let a = Intervalle { debut: 0, fin: 5 };
        assert!(a.chevauche(&Intervalle { debut: 4, fin: 9 }));
        assert!(!a.chevauche(&Intervalle { debut: 5, fin: 9 }));
        assert!(a.contient(&Intervalle { debut: 1, fin: 5 }));
        assert!(!a.contient(&Intervalle { debut: 1, fin: 6 }));
        assert_eq!(a.longueur(), 5);
        assert!(Intervalle { debut: 3, fin: 3 }.est_vide());
    }
}
