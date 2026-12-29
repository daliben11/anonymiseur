//! Recherche des valeurs dans un texte, après pliage.
//!
//! Le pliage : minuscules, sans accents, lettres et chiffres seulement. Les séparateurs sont
//! ignorés à l'intérieur d'une valeur (« 06 13 57 24 68 », « 0613572468 » et « 06.13.57.24.68 »
//! sont la même suite). Le pliage garde la place des séparateurs : une valeur courte doit
//! commencer et finir sur une limite de mot.
//!
//! Ce code est propre au contrôle. Il ne reprend pas la recherche des crates `pdf` et `docx`.

use noyau::texte::plier_car;
use noyau::ValeurACaviarder;

/// Nombre minimal de lettres et de chiffres d'une forme cherchée.
pub(crate) const CLE_MIN: usize = 3;
/// À partir de cette longueur, une forme est cherchée même collée à d'autres lettres,
/// et même dans des données binaires : une rencontre par hasard n'est plus crédible.
pub(crate) const CLE_LONGUE: usize = 8;

/// Niveau de recherche, selon ce que sont les octets fouillés.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Niveau {
    /// Texte : toutes les formes. Une forme courte exige des limites de mot.
    Texte,
    /// Syntaxe PDF brute (opérateurs et nombres mêlés) : seulement les formes qui portent une
    /// lettre. Une suite de chiffres courte se retrouverait par hasard dans les coordonnées.
    Syntaxe,
    /// Données binaires : seulement les formes longues.
    Binaire,
}

struct Forme {
    valeur: usize,
    cle: String,
    longue: bool,
    lettres: bool,
}

/// Les formes à chercher, prêtes pour la recherche.
pub(crate) struct Chercheur {
    formes: Vec<Forme>,
    nombre_valeurs: usize,
}

/// Un texte plié : lettres et chiffres, et la place des limites de mot.
pub(crate) struct TextePlie {
    compact: String,
    /// `bord[i]` : un séparateur (ou le début du texte) précède l'octet `i` de `compact`.
    /// Une case de plus à la fin : toujours vraie.
    bord: Vec<bool>,
}

impl TextePlie {
    pub(crate) fn nouveau(texte: &str) -> TextePlie {
        TextePlie::depuis_cars(texte.chars())
    }

    /// Octets vus comme du Latin-1 : chaque octet est un caractère.
    /// Un texte UTF-16 dont les caractères sont dans le Latin-1 se retrouve aussi : ses octets
    /// nuls sont des séparateurs.
    pub(crate) fn latin1(octets: &[u8]) -> TextePlie {
        TextePlie::depuis_cars(octets.iter().map(|&o| o as char))
    }

    pub(crate) fn depuis_cars(cars: impl Iterator<Item = char>) -> TextePlie {
        let (bas, _) = cars.size_hint();
        let mut compact = String::with_capacity(bas / 2);
        let mut bord: Vec<bool> = Vec::with_capacity(bas / 2 + 1);
        let mut separe = true;
        let mut tampon = String::new();
        let pousser = |c: char, compact: &mut String, bord: &mut Vec<bool>, separe: &mut bool| {
            if c.is_alphanumeric() {
                let avant = compact.len();
                compact.push(c);
                bord.push(*separe);
                bord.extend(std::iter::repeat_n(false, compact.len() - avant - 1));
                *separe = false;
            } else {
                *separe = true;
            }
        };
        for c in cars {
            if c.is_ascii() {
                pousser(c.to_ascii_lowercase(), &mut compact, &mut bord, &mut separe);
                continue;
            }
            match c {
                'ﬁ' => "fi".chars().for_each(|x| pousser(x, &mut compact, &mut bord, &mut separe)),
                'ﬂ' => "fl".chars().for_each(|x| pousser(x, &mut compact, &mut bord, &mut separe)),
                'ﬀ' => "ff".chars().for_each(|x| pousser(x, &mut compact, &mut bord, &mut separe)),
                'ﬃ' => "ffi".chars().for_each(|x| pousser(x, &mut compact, &mut bord, &mut separe)),
                'ﬄ' => "ffl".chars().for_each(|x| pousser(x, &mut compact, &mut bord, &mut separe)),
                'ß' => "ss".chars().for_each(|x| pousser(x, &mut compact, &mut bord, &mut separe)),
                // accents combinants et signes invisibles : ni lettre ni séparateur
                '\u{0300}'..='\u{036f}' | '\u{00ad}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}' => {}
                _ => {
                    tampon.clear();
                    plier_car(c, &mut tampon);
                    for x in tampon.chars() {
                        pousser(x, &mut compact, &mut bord, &mut separe);
                    }
                }
            }
        }
        bord.push(true);
        TextePlie { compact, bord }
    }

    pub(crate) fn est_vide(&self) -> bool {
        self.compact.is_empty()
    }
}

/// Clé d'une forme : la forme pliée, lettres et chiffres seulement.
pub(crate) fn cle(forme: &str) -> String {
    TextePlie::nouveau(forme).compact
}

impl Chercheur {
    pub(crate) fn nouveau(valeurs: &[ValeurACaviarder]) -> Chercheur {
        let mut formes: Vec<Forme> = Vec::new();
        for (rang, v) in valeurs.iter().enumerate() {
            for f in v.formes() {
                let c = cle(f);
                let longueur = c.chars().count();
                if longueur < CLE_MIN || formes.iter().any(|x| x.valeur == rang && x.cle == c) {
                    continue;
                }
                formes.push(Forme {
                    valeur: rang,
                    longue: longueur >= CLE_LONGUE,
                    lettres: c.chars().any(|x| x.is_alphabetic()),
                    cle: c,
                });
            }
        }
        Chercheur {
            formes,
            nombre_valeurs: valeurs.len(),
        }
    }

    pub(crate) fn est_vide(&self) -> bool {
        self.formes.is_empty()
    }

    /// Rangs des valeurs trouvées dans le texte. `trouvees[rang]` passe à vrai.
    pub(crate) fn chercher(&self, texte: &TextePlie, niveau: Niveau, trouvees: &mut [bool]) {
        debug_assert_eq!(trouvees.len(), self.nombre_valeurs);
        if texte.est_vide() {
            return;
        }
        for f in &self.formes {
            if trouvees[f.valeur] {
                continue;
            }
            match niveau {
                Niveau::Texte => {}
                Niveau::Syntaxe if !f.lettres => continue,
                Niveau::Binaire if !f.longue => continue,
                _ => {}
            }
            let mut depart = 0;
            while let Some(p) = texte.compact[depart..].find(&f.cle) {
                let debut = depart + p;
                let fin = debut + f.cle.len();
                if f.longue || (texte.bord[debut] && texte.bord[fin]) {
                    trouvees[f.valeur] = true;
                    break;
                }
                // avance d'un caractère
                depart = debut + texte.compact[debut..].chars().next().map_or(1, char::len_utf8);
            }
        }
    }

    /// Vrai si une valeur au moins est dans le texte.
    pub(crate) fn contient(&self, texte: &str) -> bool {
        let mut t = vec![false; self.nombre_valeurs];
        self.chercher(&TextePlie::nouveau(texte), Niveau::Texte, &mut t);
        t.iter().any(|x| *x)
    }

    pub(crate) fn nombre_valeurs(&self) -> usize {
        self.nombre_valeurs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyau::Categorie;

    fn chercheur(v: &[&str]) -> Chercheur {
        let valeurs: Vec<ValeurACaviarder> = v.iter().map(|s| ValeurACaviarder::nouvelle(Categorie::Autre, *s)).collect();
        Chercheur::nouveau(&valeurs)
    }

    fn trouve(c: &Chercheur, texte: &str, niveau: Niveau) -> Vec<usize> {
        let mut t = vec![false; c.nombre_valeurs()];
        c.chercher(&TextePlie::nouveau(texte), niveau, &mut t);
        t.iter().enumerate().filter(|(_, x)| **x).map(|(i, _)| i).collect()
    }

    #[test]
    fn pliage_et_separateurs() {
        let c = chercheur(&["Barnabé Quintrec", "06 13 57 24 68", "Mai"]);
        assert_eq!(trouve(&c, "M. BARNABE  QUINTREC, tél. 06.13.57.24.68", Niveau::Texte), vec![0, 1]);
        assert_eq!(trouve(&c, "photo_Barnabe_Quintrec.png", Niveau::Texte), vec![0]);
        // forme longue : trouvée même collée
        assert_eq!(trouve(&c, "photoBarnabeQuintrec2", Niveau::Texte), vec![0]);
        // forme en caractères décomposés
        assert_eq!(trouve(&c, "Barnabe\u{0301} Quintrec", Niveau::Texte), vec![0]);
    }

    #[test]
    fn une_forme_courte_exige_des_limites_de_mot() {
        let c = chercheur(&["Mai", "Page"]);
        assert_eq!(trouve(&c, "le 4 mai 2026", Niveau::Texte), vec![0]);
        assert!(trouve(&c, "la mairie, le pageBreakBefore", Niveau::Texte).is_empty());
        assert_eq!(trouve(&c, "Mme PAGE", Niveau::Texte), vec![1]);
    }

    #[test]
    fn niveaux() {
        let c = chercheur(&["38000", "Durand", "FR76 3000 6000 0112 3456 7890 189"]);
        // syntaxe PDF : une suite de chiffres courte n'est pas cherchée dans les opérandes
        assert_eq!(trouve(&c, "1 0 0 1 38 0 0 0 cm (Durand) Tj", Niveau::Syntaxe), vec![1]);
        assert_eq!(trouve(&c, "38000 Grenoble", Niveau::Texte), vec![0]);
        // binaire : seulement les formes longues
        assert_eq!(trouve(&c, "\u{1}durand\u{2} fr7630006000011234567890189", Niveau::Binaire), vec![2]);
    }

    #[test]
    fn latin1_et_utf16() {
        let c = chercheur(&["Zéphyrine Valcourt"]);
        let utf16: Vec<u8> = "Zéphyrine Valcourt".encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
        let mut t = vec![false; 1];
        c.chercher(&TextePlie::latin1(&utf16), Niveau::Texte, &mut t);
        assert!(t[0], "UTF-16 du Latin-1 : les octets nuls sont des séparateurs");
        let latin: Vec<u8> = "Zéphyrine Valcourt".chars().map(|ch| ch as u8).collect();
        let mut t = vec![false; 1];
        c.chercher(&TextePlie::latin1(&latin), Niveau::Texte, &mut t);
        assert!(t[0]);
    }

    #[test]
    fn formes_trop_courtes_ignorees() {
        let c = chercheur(&["M.", "ab"]);
        assert!(c.est_vide());
        assert!(!c.contient("M. ab"));
    }
}
