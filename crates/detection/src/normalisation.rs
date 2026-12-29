//! Forme composée (NFC) du texte, avec retour aux positions d'origine.
//!
//! Un PDF ou un nom de fichier de macOS écrit parfois « é » en deux caractères : « e » puis un accent
//! combinant. Les motifs des règles attendent « é » en un seul caractère. Les règles et le modèle
//! lisent donc la forme composée. Les positions rendues sont celles du texte d'origine.

use noyau::Detection;
use unicode_normalization::char::canonical_combining_class;
use unicode_normalization::{is_nfc, UnicodeNormalization};

/// Texte composé et carte `octet composé -> octet d'origine`.
pub(crate) struct Compose {
    pub texte: String,
    /// Pour chaque octet du texte composé : début du groupe d'origine. Une entrée de plus pour la fin.
    debuts: Vec<usize>,
    /// Pour chaque octet du texte composé : fin du groupe d'origine.
    fins: Vec<usize>,
}

/// Compose le texte, groupe par groupe (un caractère de base et ses accents combinants).
/// Rend `None` si le texte est déjà composé : c'est le cas courant, sans copie.
pub(crate) fn composer(texte: &str) -> Option<Compose> {
    if is_nfc(texte) {
        return None;
    }
    let mut sortie = String::with_capacity(texte.len());
    let mut debuts = Vec::with_capacity(texte.len() + 1);
    let mut fins = Vec::with_capacity(texte.len());
    let mut caracteres = texte.char_indices().peekable();
    while let Some((debut, _)) = caracteres.next() {
        let mut fin = texte.len();
        while let Some(&(i, c)) = caracteres.peek() {
            if canonical_combining_class(c) == 0 {
                fin = i;
                break;
            }
            caracteres.next();
        }
        let avant = sortie.len();
        sortie.extend(texte[debut..fin].nfc());
        for _ in avant..sortie.len() {
            debuts.push(debut);
            fins.push(fin);
        }
    }
    debuts.push(texte.len());
    Some(Compose { texte: sortie, debuts, fins })
}

impl Compose {
    /// Ramène une détection faite sur le texte composé aux positions du texte d'origine.
    pub(crate) fn vers_origine(&self, origine: &str, d: &Detection) -> Option<Detection> {
        if d.fin <= d.debut || d.fin > self.fins.len() {
            return None;
        }
        let debut = self.debuts[d.debut];
        let fin = self.fins[d.fin - 1];
        Detection::nouvelle(&d.zone, origine, debut, fin, d.categorie, d.source, d.score, &d.detail).ok()
    }
}

/// Lance `detecter` sur la forme composée du texte et rend des détections aux positions d'origine.
pub(crate) fn sur_forme_composee<E>(texte: &str, detecter: impl FnOnce(&str) -> Result<Vec<Detection>, E>) -> Result<Vec<Detection>, E> {
    match composer(texte) {
        None => detecter(texte),
        Some(c) => Ok(detecter(&c.texte)?.iter().filter_map(|d| c.vers_origine(texte, d)).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyau::{Categorie, IdZone, Source};

    #[test]
    fn texte_deja_compose() {
        assert!(composer("Hélène née à Besançon").is_none());
        assert!(composer("").is_none());
    }

    #[test]
    fn compose_et_revient_aux_positions() {
        // « é » et « è » en deux caractères
        let origine = "Mme He\u{301}le\u{300}ne Durand, ici";
        let c = composer(origine).unwrap();
        assert_eq!(c.texte, "Mme Hélène Durand, ici");
        let debut = c.texte.find("Hélène").unwrap();
        let fin = debut + "Hélène Durand".len();
        let zone = IdZone::from("z");
        let d = Detection::nouvelle(&zone, &c.texte, debut, fin, Categorie::Nom, Source::RegleContexte, 0.85, "essai").unwrap();
        let o = c.vers_origine(origine, &d).unwrap();
        assert_eq!(o.valeur, "He\u{301}le\u{300}ne Durand");
        assert_eq!(&origine[o.debut..o.fin], o.valeur);
    }

    #[test]
    fn accent_en_fin_de_texte() {
        let origine = "ne\u{301}";
        let c = composer(origine).unwrap();
        assert_eq!(c.texte, "né");
        let zone = IdZone::from("z");
        let d = Detection::nouvelle(&zone, &c.texte, 0, c.texte.len(), Categorie::Autre, Source::Regle, 1.0, "essai").unwrap();
        assert_eq!(c.vers_origine(origine, &d).unwrap().valeur, origine);
    }
}
