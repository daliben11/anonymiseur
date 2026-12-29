//! Pliage du texte : minuscules, sans accents, avec la carte des positions d'origine.
//!
//! Ce pliage est le pliage commun, sans tolérance d'OCR.
//! La crate `ocr` garde son propre pliage pour les confusions de lecture (0 / O, 1 / l...).

/// Plie un caractère : minuscule, sans accent, apostrophes, espaces et tirets unifiés.
/// Un caractère peut donner 0, 1 ou 2 caractères (« œ » donne « oe »).
pub fn plier_car(c: char, sortie: &mut String) {
    for m in c.to_lowercase() {
        match m {
            'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => sortie.push('a'),
            'ç' => sortie.push('c'),
            'é' | 'è' | 'ê' | 'ë' => sortie.push('e'),
            'î' | 'ï' | 'í' | 'ì' => sortie.push('i'),
            'ô' | 'ö' | 'ó' | 'ò' | 'õ' => sortie.push('o'),
            'ù' | 'û' | 'ü' | 'ú' => sortie.push('u'),
            'ÿ' | 'ý' => sortie.push('y'),
            'ñ' => sortie.push('n'),
            'œ' => sortie.push_str("oe"),
            'æ' => sortie.push_str("ae"),
            '’' | '‘' | 'ʼ' | '`' | '´' => sortie.push('\''),
            // espaces insécables et fines
            '\u{00a0}' | '\u{202f}' | '\u{2009}' | '\u{2007}' => sortie.push(' '),
            // traits d'union : césure, insécable, chiffres
            '‐' | '‑' | '‒' => sortie.push('-'),
            // accents combinants (texte en forme décomposée), césure invisible, espace de largeur nulle
            '\u{0300}'..='\u{036f}' | '\u{00ad}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}' => {}
            autre => sortie.push(autre),
        }
    }
}

/// Plie une chaîne, sans carte de positions.
pub fn plier(s: &str) -> String {
    let mut sortie = String::with_capacity(s.len());
    for c in s.chars() {
        plier_car(c, &mut sortie);
    }
    sortie
}

/// Clé de comparaison d'une valeur : pliée, lettres et chiffres seulement.
///
/// « Jean  DUPONT-Martin » et « jean dupont martin » ont la même clé.
/// Si la valeur n'a ni lettre ni chiffre, la clé est la valeur pliée entière.
pub fn cle_valeur(s: &str) -> String {
    let plie = plier(s);
    let compact: String = plie.chars().filter(|c| c.is_alphanumeric()).collect();
    if compact.is_empty() {
        plie
    } else {
        compact
    }
}

/// Vrai si `texte[debut..fin]` est bordé par des limites de mot.
///
/// Une limite de mot : le bord du texte, ou un caractère qui n'est ni lettre ni chiffre.
/// Sert à ne pas caviarder un nom au milieu d'un mot commun (risque 8).
pub fn bornes_de_mot(texte: &str, debut: usize, fin: usize) -> bool {
    if debut > fin || fin > texte.len() || !texte.is_char_boundary(debut) || !texte.is_char_boundary(fin) {
        return false;
    }
    let avant = texte[..debut].chars().next_back().map_or(true, |c| !c.is_alphanumeric());
    let apres = texte[fin..].chars().next().map_or(true, |c| !c.is_alphanumeric());
    avant && apres
}

/// Texte plié et carte `octet plié -> octet d'origine`.
#[derive(Clone, Debug)]
pub struct Plie {
    pub texte: String,
    carte: Vec<usize>,
    longueur_origine: usize,
}

impl Plie {
    pub fn nouveau(texte: &str) -> Plie {
        let mut sortie = String::with_capacity(texte.len());
        let mut carte = Vec::with_capacity(texte.len() + 1);
        for (i, c) in texte.char_indices() {
            let avant = sortie.len();
            plier_car(c, &mut sortie);
            for _ in avant..sortie.len() {
                carte.push(i);
            }
        }
        carte.push(texte.len());
        Plie {
            texte: sortie,
            carte,
            longueur_origine: texte.len(),
        }
    }

    /// Position d'origine du DÉBUT d'une correspondance trouvée à `pos` dans le texte plié.
    pub fn origine(&self, pos: usize) -> usize {
        self.carte[pos.min(self.carte.len() - 1)]
    }

    /// Position d'origine de la FIN d'une correspondance qui finit à `pos` (exclu) dans le texte plié.
    ///
    /// - Un caractère effacé par le pliage juste après la correspondance (accent combinant,
    ///   césure invisible) est inclus.
    /// - Si la correspondance finit au milieu des caractères pliés d'un seul caractère
    ///   d'origine (« œ » donne « oe »), la fin est poussée après ce caractère.
    pub fn fin_origine(&self, pos: usize) -> usize {
        if pos == 0 {
            return 0;
        }
        let pos = pos.min(self.carte.len() - 1);
        let dernier = self.carte[pos - 1];
        let suivant = self.carte[pos];
        if suivant == dernier {
            self.carte[pos..].iter().copied().find(|&o| o > dernier).unwrap_or(self.longueur_origine)
        } else {
            suivant
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plie_accents_et_casse() {
        assert_eq!(plier("Hélène ŒUVRÉ"), "helene oeuvre");
        assert_eq!(plier("l’Été"), "l'ete");
        assert_eq!(plier("Dupont\u{2011}Martin"), "dupont-martin");
        assert_eq!(plier("1\u{00a0}87\u{202f}06"), "1 87 06");
        // forme décomposée : e + accent combinant
        assert_eq!(plier("He\u{0301}le\u{0300}ne"), "helene");
        // césure invisible et espace de largeur nulle
        assert_eq!(plier("Mar\u{00ad}chet\u{200b}ti"), "marchetti");
    }

    #[test]
    fn cle_de_valeur() {
        assert_eq!(cle_valeur("Jean  DUPONT-Martin"), cle_valeur("jean dupont martin"));
        assert_eq!(cle_valeur("1 87 06 31 555 142 76"), "187063155514276");
        assert_eq!(cle_valeur("---"), "---");
    }

    #[test]
    fn limites_de_mot() {
        let t = "la tessandière de Tessand, rue Rose";
        let d = t.find("tessand").unwrap();
        assert!(!bornes_de_mot(t, d, d + "tessand".len()));
        let d = t.find("Tessand").unwrap();
        assert!(bornes_de_mot(t, d, d + "Tessand".len()));
        let d = t.find("Rose").unwrap();
        assert!(bornes_de_mot(t, d, t.len()));
        assert!(bornes_de_mot(t, 0, 2));
        assert!(!bornes_de_mot(t, 0, 999));
    }

    #[test]
    fn carte_des_positions() {
        let t = "M. Éric ŒUVRÉ, né";
        let p = Plie::nouveau(t);
        assert_eq!(p.texte, "m. eric oeuvre, ne");
        let d = p.texte.find("eric").unwrap();
        let (o1, o2) = (p.origine(d), p.fin_origine(d + 4));
        assert_eq!(&t[o1..o2], "Éric");
        let d = p.texte.find("oeuvre").unwrap();
        let (o1, o2) = (p.origine(d), p.fin_origine(d + 6));
        assert_eq!(&t[o1..o2], "ŒUVRÉ");
        // fin du texte
        assert_eq!(p.fin_origine(p.texte.len()), t.len());
        // accent combinant après la correspondance : inclus
        let t = "He\u{0301} la";
        let p = Plie::nouveau(t);
        assert_eq!(&t[p.origine(0)..p.fin_origine(2)], "He\u{0301}");
    }

    #[test]
    fn fin_au_milieu_d_un_caractere_double() {
        let t = "cœur";
        let p = Plie::nouveau(t);
        assert_eq!(p.texte, "coeur");
        // « co » finit au milieu de « œ » : la fin couvre « œ » entier
        assert_eq!(&t[p.origine(0)..p.fin_origine(2)], "cœ");
        assert_eq!(&t[p.origine(0)..p.fin_origine(5)], "cœur");
        assert_eq!(p.fin_origine(0), 0);
    }
}
