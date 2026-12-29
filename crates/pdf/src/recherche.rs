//! Recherche des valeurs à caviarder dans une suite d'atomes (glyphes ou mots lus par l'OCR).
//!
//! Règles (celles du prototype) :
//! - sans casse, sans accents, ligatures développées ;
//! - les séparateurs sont ignorés à l'intérieur d'une valeur ;
//! - une valeur qui contient une lettre doit commencer et finir sur une limite de mot.

use noyau::{DemandeCaviardage, IdZone};
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// Nombre minimal de lettres et de chiffres d'une valeur cherchée.
pub const LONGUEUR_MINIMALE: usize = 3;

/// Plie un texte : NFKD, sans accents, minuscules, ligatures développées.
pub fn plier(s: &str) -> Vec<char> {
    let mut out = Vec::new();
    for c in s.chars() {
        match c {
            'œ' | 'Œ' => out.extend(['o', 'e']),
            'æ' | 'Æ' => out.extend(['a', 'e']),
            'ß' => out.extend(['s', 's']),
            _ => {
                for d in c.to_string().nfkd() {
                    if is_combining_mark(d) {
                        continue;
                    }
                    out.extend(d.to_lowercase());
                }
            }
        }
    }
    out
}

/// Confusions courantes de l'OCR ramenées à un seul signe.
pub fn pli_ocr(c: char) -> char {
    match c {
        'o' => '0',
        'l' | 'i' => '1',
        's' => '5',
        'b' => '8',
        'z' => '2',
        'g' | 'q' => '9',
        _ => c,
    }
}

/// Une forme à chercher.
#[derive(Clone, Debug)]
pub struct Aiguille {
    /// Lettres et chiffres de la forme pliée.
    pub compact: Vec<char>,
    /// Vrai si la forme doit commencer et finir sur une limite de mot.
    pub bornes: bool,
    /// Rang du remplacement de la demande. `None` : forme tirée d'une détection.
    pub remplacement: Option<usize>,
}

impl Aiguille {
    /// `None` si la forme a moins de 3 lettres ou chiffres.
    pub fn nouvelle(brut: &str, remplacement: Option<usize>) -> Option<Aiguille> {
        let compact: Vec<char> = plier(brut).into_iter().filter(|c| c.is_alphanumeric()).collect();
        if compact.len() < LONGUEUR_MINIMALE {
            return None;
        }
        let bornes = compact.iter().any(|c| c.is_alphabetic());
        Some(Aiguille { compact, bornes, remplacement })
    }
}

/// Les formes à chercher dans une zone : valeurs de la demande dont la portée couvre la zone,
/// avec leurs variantes. Les doublons sont retirés.
pub fn aiguilles_pour(demande: &DemandeCaviardage, zone: &IdZone) -> Vec<Aiguille> {
    let mut out: Vec<Aiguille> = Vec::new();
    for (k, r) in demande.remplacements.iter().enumerate() {
        if !r.concerne(zone) {
            continue;
        }
        for forme in r.valeur.formes() {
            if let Some(a) = Aiguille::nouvelle(forme, Some(k)) {
                if !out.iter().any(|x| x.compact == a.compact) {
                    out.push(a);
                }
            }
        }
    }
    out
}

/// Suite de signes alphanumériques pliés. Chaque signe garde le rang de son atome.
#[derive(Default)]
pub struct Flux {
    car: Vec<char>,
    atome: Vec<usize>,
    sep_avant: Vec<bool>,
    sep: bool,
    ocr: bool,
}

/// Une occurrence : premier atome, dernier atome, rang de l'aiguille.
pub type Occurrence = (usize, usize, usize);

impl Flux {
    /// `ocr` : plie aussi les confusions de lecture (0 / O, 1 / l...).
    pub fn nouveau(ocr: bool) -> Flux {
        Flux {
            sep: true,
            ocr,
            ..Default::default()
        }
    }

    /// Marque une limite de mot avant le prochain signe.
    pub fn separer(&mut self) {
        self.sep = true;
    }

    pub fn pousser(&mut self, atome: usize, texte: &str) {
        for c in plier(texte) {
            if c.is_alphanumeric() {
                self.car.push(if self.ocr { pli_ocr(c) } else { c });
                self.atome.push(atome);
                self.sep_avant.push(self.sep);
                self.sep = false;
            } else {
                self.sep = true;
            }
        }
    }

    pub fn chercher(&self, aiguilles: &[Aiguille]) -> Vec<Occurrence> {
        let mut res = Vec::new();
        let n = self.car.len();
        for (k, a) in aiguilles.iter().enumerate() {
            let cible: Vec<char> = if self.ocr {
                a.compact.iter().map(|c| pli_ocr(*c)).collect()
            } else {
                a.compact.clone()
            };
            let m = cible.len();
            if m == 0 || m > n {
                continue;
            }
            let mut i = 0;
            while i + m <= n {
                if self.car[i..i + m] == cible[..] {
                    let debut_ok = !a.bornes || self.sep_avant[i];
                    let fin_ok = !a.bornes || i + m == n || self.sep_avant[i + m];
                    if debut_ok && fin_ok {
                        res.push((self.atome[i], self.atome[i + m - 1], k));
                    }
                }
                i += 1;
            }
        }
        res
    }
}

pub fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let c = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + c);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Rangs des aiguilles trouvées dans une chaîne simple (métadonnées, annotations). Sans doublon.
pub fn trouvees(texte: &str, aiguilles: &[Aiguille]) -> Vec<usize> {
    if aiguilles.is_empty() || texte.is_empty() {
        return Vec::new();
    }
    let mut f = Flux::nouveau(false);
    f.pousser(0, texte);
    let mut v: Vec<usize> = f.chercher(aiguilles).into_iter().map(|(_, _, k)| k).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// Vrai si une aiguille est dans la chaîne.
pub fn contient(texte: &str, aiguilles: &[Aiguille]) -> bool {
    !trouvees(texte, aiguilles).is_empty()
}

/// Mots lus par l'OCR à noircir.
///
/// 1. Recherche exacte, confusions de lecture pliées.
/// 2. Recherche tolérante : une suite de mots entiers dont la forme compacte est proche de la
///    valeur (distance d'édition bornée à 1/6 de la longueur, valeurs de 8 signes au moins).
///    La suite doit être minimale : retirer le premier ou le dernier mot doit éloigner de la valeur.
///
/// Rend les mots pris et, pour chaque aiguille, le nombre d'occurrences.
pub fn mots_a_noircir(mots: &[&str], aiguilles: &[Aiguille]) -> (Vec<bool>, Vec<usize>) {
    let mut pris = vec![false; mots.len()];
    let mut comptes = vec![0usize; aiguilles.len()];
    if aiguilles.is_empty() || mots.is_empty() {
        return (pris, comptes);
    }
    let mut f = Flux::nouveau(true);
    for (i, m) in mots.iter().enumerate() {
        f.separer();
        f.pousser(i, m);
    }
    for (a, b, k) in f.chercher(aiguilles) {
        comptes[k] += 1;
        for p in pris.iter_mut().take(b + 1).skip(a) {
            *p = true;
        }
    }
    let compacts: Vec<Vec<char>> = mots
        .iter()
        .map(|m| plier(m).into_iter().filter(|c| c.is_alphanumeric()).map(pli_ocr).collect())
        .collect();
    for (k, a) in aiguilles.iter().enumerate() {
        let cible: Vec<char> = a.compact.iter().map(|c| pli_ocr(*c)).collect();
        let n = cible.len();
        if n < 8 {
            continue;
        }
        let tol = (n / 6).max(1);
        for i in 0..mots.len() {
            if compacts[i].is_empty() {
                continue;
            }
            let mut cumul: Vec<char> = Vec::new();
            for j in i..mots.len().min(i + 14) {
                cumul.extend(&compacts[j]);
                if cumul.len() > n + tol {
                    break;
                }
                if cumul.len() + tol >= n && !compacts[j].is_empty() {
                    let d = levenshtein(&cumul, &cible);
                    let sans_premier = levenshtein(&cumul[compacts[i].len()..], &cible);
                    let sans_dernier = levenshtein(&cumul[..cumul.len() - compacts[j].len()], &cible);
                    if d <= tol && (j == i || (d < sans_premier && d < sans_dernier)) {
                        // une suite qui recoupe une occurrence déjà prise n'est pas une occurrence de plus
                        if !pris[i..=j].iter().any(|p| *p) {
                            comptes[k] += 1;
                        }
                        for p in pris.iter_mut().take(j + 1).skip(i) {
                            *p = true;
                        }
                    }
                }
            }
        }
    }
    (pris, comptes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aig(v: &[&str]) -> Vec<Aiguille> {
        v.iter().filter_map(|s| Aiguille::nouvelle(s, None)).collect()
    }

    #[test]
    fn pliage() {
        assert_eq!(plier("Hélène ŒUVRE ﬁn").into_iter().collect::<String>(), "helene oeuvre fin");
    }

    #[test]
    fn separateurs_ignores_dans_une_valeur() {
        let a = aig(&["1 87 06 31 555 142 76", "FR76 3000 6000 0112 3456 7890 189"]);
        assert!(contient("NIR : 1870631555142 76.", &a));
        assert!(contient("IBAN FR7630006000011234567890189", &a));
        assert!(!contient("NIR : 1 87 06 31 555 142 77", &a));
    }

    #[test]
    fn un_nom_demande_des_limites_de_mot() {
        let a = aig(&["Tessand"]);
        assert!(contient("M. TESSAND, gérant", &a));
        assert!(!contient("la tessandière", &a));
        assert!(!contient("Montessand", &a));
        // les lettres espacées restent trouvées
        assert!(contient("T e s s a n d", &a));
    }

    #[test]
    fn valeur_trop_courte() {
        assert!(Aiguille::nouvelle("Li", None).is_none());
        assert!(Aiguille::nouvelle("A-1", None).is_none());
        assert!(Aiguille::nouvelle("Léa", None).is_some());
    }

    #[test]
    fn mots_ocr_exacts_et_approches() {
        let a = aig(&["Hélène Marchetti", "FR76 3000 6000 0112 3456 7890 189"]);
        // « O » lu à la place de « 0 », un chiffre faux dans l'IBAN
        let mots = [
            "Mme",
            "Helene",
            "Marchetti",
            "IBAN",
            ":",
            "FR76",
            "30O0",
            "6000",
            "0112",
            "3456",
            "7890",
            "188",
            "Dans",
        ];
        let (pris, comptes) = mots_a_noircir(&mots, &a);
        let noirs: Vec<&str> = mots.iter().zip(&pris).filter(|(_, p)| **p).map(|(m, _)| *m).collect();
        assert_eq!(noirs, vec!["Helene", "Marchetti", "FR76", "30O0", "6000", "0112", "3456", "7890", "188"]);
        assert_eq!(comptes, vec![1, 1]);
    }
}
