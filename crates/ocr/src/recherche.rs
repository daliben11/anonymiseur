//! Recherche des valeurs dans les mots lus par l'OCR.
//!
//! Porté de `spikes/ocr/src/recherche.rs` (stratégie « complète »).
//! Ajout : les mots sont regroupés par bloc avant la recherche (risque 14).
//!
//! Trois règles, dans cet ordre :
//! 1. Exacte : égalité après pliage (minuscules, sans accent, lettres et chiffres seulement).
//! 2. Approchée : distance d'édition bornée, sosies chiffre / lettre tolérés.
//! 3. Suites de chiffres : extension d'une suite touchée, identifiant à clé juste,
//!    suite proche d'un identifiant connu.
//!
//! Ordres de lecture :
//! - par bloc : les mots d'une colonne se suivent. Une recherche ne sort pas de son bloc.
//! - ordre du lecteur : ligne par ligne sur toute la largeur. Il sert à la recherche exacte,
//!   et à la recherche approchée d'une valeur qu'aucun bloc ne porte.

use crate::RegleRecherche;
use std::collections::{BTreeMap, BTreeSet};

/// Un mot dans le repère de lecture : la ligne de texte est horizontale.
#[derive(Clone, Debug)]
pub(crate) struct MotR {
    pub texte: String,
    pub x: f64,
    pub y: f64,
    pub l: f64,
    pub h: f64,
    /// Ligne du lecteur.
    pub ligne: u32,
}

/// Minuscule, sans accent, lettres et chiffres ASCII seulement.
pub(crate) fn normaliser(s: &str) -> Vec<char> {
    let mut plie = String::new();
    for c in s.chars() {
        noyau::texte::plier_car(c, &mut plie);
    }
    plie.chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

/// Lettre souvent lue à la place d'un chiffre.
pub(crate) fn sosie_chiffre(c: char) -> Option<char> {
    Some(match c {
        'o' | 'q' | 'd' => '0',
        'l' | 'i' | 't' => '1',
        'z' => '2',
        's' => '5',
        'g' => '9',
        'b' => '8',
        'a' => '4',
        _ => return None,
    })
}

/// Égalité entre un caractère du motif et un caractère lu.
fn egal(motif: char, lu: char, tolerant: bool) -> bool {
    motif == lu || (tolerant && motif.is_ascii_digit() && sosie_chiffre(lu) == Some(motif))
}

/// Suite des caractères pliés d'une liste de mots.
pub(crate) struct Flux {
    pub cars: Vec<char>,
    /// Rang du mot de chaque caractère.
    pub mot: Vec<usize>,
}

pub(crate) fn flux(mots: &[MotR], ordre: &[usize]) -> Flux {
    let mut f = Flux {
        cars: Vec::new(),
        mot: Vec::new(),
    };
    for &i in ordre {
        for c in normaliser(&mots[i].texte) {
            f.cars.push(c);
            f.mot.push(i);
        }
    }
    f
}

#[derive(Clone, Debug)]
pub(crate) struct Trouve {
    pub debut: usize,
    /// Exclu.
    pub fin: usize,
    pub distance: usize,
    /// Pour chaque caractère lu de `debut` à `fin` : vrai s'il est apparié à un caractère du motif.
    pub apparies: Vec<bool>,
}

/// Recherche approchée d'un motif dans un texte (algorithme de Sellers).
/// Rend les correspondances de distance <= k, sans recouvrement, la meilleure d'abord.
pub(crate) fn chercher(motif: &[char], texte: &[char], k: usize, tolerant: bool) -> Vec<Trouve> {
    let m = motif.len();
    let n = texte.len();
    if m == 0 || n == 0 {
        return vec![];
    }
    let mut d = vec![vec![0u32; n + 1]; m + 1];
    for i in 1..=m {
        d[i][0] = i as u32;
        for j in 1..=n {
            let cout = if egal(motif[i - 1], texte[j - 1], tolerant) { 0 } else { 1 };
            d[i][j] = (d[i - 1][j - 1] + cout).min(d[i - 1][j] + 1).min(d[i][j - 1] + 1);
        }
    }
    let mut fins: Vec<usize> = (1..=n).filter(|&j| d[m][j] as usize <= k).collect();
    fins.sort_by_key(|&j| (d[m][j], std::cmp::Reverse(j)));
    let mut pris: Vec<Trouve> = Vec::new();
    for j in fins {
        let (mut i, mut jj) = (m, j);
        let mut apparies = vec![false; j];
        while i > 0 {
            let cout = if jj > 0 && egal(motif[i - 1], texte[jj - 1], tolerant) { 0 } else { 1 };
            if jj > 0 && d[i][jj] == d[i - 1][jj - 1] + cout {
                apparies[jj - 1] = cout == 0;
                i -= 1;
                jj -= 1;
            } else if d[i][jj] == d[i - 1][jj] + 1 {
                i -= 1;
            } else {
                jj -= 1;
            }
        }
        let t = Trouve {
            debut: jj,
            fin: j,
            distance: d[m][j] as usize,
            apparies: apparies[jj..j].to_vec(),
        };
        if t.fin > t.debut && !pris.iter().any(|p| t.debut < p.fin && p.debut < t.fin) {
            pris.push(t);
        }
    }
    pris
}

/// Meilleure correspondance, sans borne. Sert à mesurer le taux d'erreur d'une lecture.
pub(crate) fn meilleure(motif: &[char], texte: &[char], tolerant: bool) -> Option<Trouve> {
    chercher(motif, texte, motif.len(), tolerant).into_iter().next()
}

pub(crate) fn part_chiffres(n: &[char]) -> f32 {
    if n.is_empty() {
        return 0.0;
    }
    n.iter().filter(|c| c.is_ascii_digit()).count() as f32 / n.len() as f32
}

/// Nombre d'erreurs tolérées pour un motif.
pub(crate) fn seuil(motif: &[char]) -> usize {
    let m = motif.len();
    if part_chiffres(motif) >= 0.6 {
        if m >= 7 {
            (m / 6).max(1)
        } else {
            0
        }
    } else if m >= 8 {
        m / 6
    } else {
        0
    }
}

pub(crate) fn nir_valide(ch: &[char]) -> bool {
    if ch.len() != 15 || !ch.iter().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let n: u64 = ch[..13].iter().collect::<String>().parse().unwrap_or(0);
    let cle: u64 = ch[13..].iter().collect::<String>().parse().unwrap_or(0);
    97 - (n % 97) == cle
}

pub(crate) fn luhn_valide(ch: &[char]) -> bool {
    if ch.is_empty() || !ch.iter().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let mut somme = 0;
    for (i, c) in ch.iter().rev().enumerate() {
        let mut v = c.to_digit(10).unwrap_or(0);
        if i % 2 == 1 {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        somme += v;
    }
    somme % 10 == 0
}

pub(crate) fn iban_valide(ch: &[char]) -> bool {
    if ch.len() < 15 || ch.len() > 34 || !ch[..2].iter().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    let mut reste: u32 = 0;
    for c in ch[4..].iter().chain(ch[..4].iter()) {
        let v = match c.to_digit(36) {
            Some(v) => v,
            None => return false,
        };
        reste = if v >= 10 { (reste * 100 + v) % 97 } else { (reste * 10 + v) % 97 };
    }
    reste == 1
}

/// Vrai si la suite est un identifiant dont la clé de contrôle est juste :
/// NIR (15 chiffres), SIRET (14 chiffres, Luhn), IBAN français (27 caractères).
pub(crate) fn identifiant_valide(ch: &[char]) -> bool {
    nir_valide(ch) || (ch.len() == 14 && luhn_valide(ch)) || (ch.len() == 27 && ch[0] == 'f' && ch[1] == 'r' && iban_valide(ch))
}

/// Un mot « de type chiffre » : fait de chiffres et de sosies, avec une moitié de vrais chiffres au moins.
fn mot_chiffre(m: &MotR) -> bool {
    let n = normaliser(&m.texte);
    if n.is_empty() || n.len() > 34 {
        return false;
    }
    let vrais = n.iter().filter(|c| c.is_ascii_digit()).count();
    let ok = n.iter().all(|c| c.is_ascii_digit() || sosie_chiffre(*c).is_some());
    ok && vrais * 2 >= n.len()
}

/// Début possible d'un IBAN : 2 lettres + 2 chiffres (« FR76 »), seul ou suivi de chiffres.
fn mot_tete_iban(m: &MotR) -> bool {
    let n = normaliser(&m.texte);
    n.len() >= 4
        && n[..2].iter().all(|c| c.is_ascii_alphabetic())
        && n[2..].iter().all(|c| c.is_ascii_digit() || sosie_chiffre(*c).is_some())
        && n[2..4].iter().all(|c| c.is_ascii_digit())
}

/// Regroupement géométrique des mots.
pub(crate) struct Blocs {
    /// Morceau de ligne de chaque mot. Deux mots d'un morceau se suivent sans grand vide.
    pub morceau: Vec<u32>,
    /// Mots de chaque bloc, dans l'ordre de lecture du bloc.
    pub blocs: Vec<Vec<usize>>,
}

/// Regroupe les mots par bloc (risque 14).
///
/// 1. Une ligne du lecteur est coupée là où le vide entre 2 mots dépasse 2 hauteurs de mot :
///    c'est une gouttière entre 2 colonnes, ou un grand blanc de tableau.
/// 2. Un morceau rejoint le bloc dont le dernier morceau est juste au-dessus de lui
///    (vide vertical d'au plus 1,5 hauteur, recouvrement horizontal).
///
/// Sans cela, l'OCR lit 2 colonnes ligne par ligne sur toute la largeur, et une valeur écrite
/// sur 2 lignes d'une colonne est mêlée au texte de l'autre colonne.
pub(crate) fn regrouper(mots: &[MotR]) -> Blocs {
    // Lignes du lecteur, mots triés de gauche à droite.
    let mut lignes: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (i, m) in mots.iter().enumerate() {
        lignes.entry(m.ligne).or_default().push(i);
    }
    struct Morceau {
        mots: Vec<usize>,
        x0: f64,
        x1: f64,
        y0: f64,
        y1: f64,
        h: f64,
    }
    let mut morceaux: Vec<Morceau> = Vec::new();
    for (_, mut ms) in lignes {
        ms.sort_by(|a, b| mots[*a].x.total_cmp(&mots[*b].x));
        let mut courant: Vec<usize> = Vec::new();
        let mut fermer = |courant: &mut Vec<usize>| {
            if courant.is_empty() {
                return;
            }
            let ms = std::mem::take(courant);
            let b = |f: fn(&MotR) -> f64, min: bool| ms.iter().map(|i| f(&mots[*i])).fold(if min { f64::INFINITY } else { f64::NEG_INFINITY }, if min { f64::min } else { f64::max });
            morceaux.push(Morceau {
                x0: b(|m| m.x, true),
                x1: b(|m| m.x + m.l, false),
                y0: b(|m| m.y, true),
                y1: b(|m| m.y + m.h, false),
                h: b(|m| m.h, false),
                mots: ms,
            });
        };
        for i in ms {
            if let Some(&p) = courant.last() {
                let (a, m) = (&mots[p], &mots[i]);
                if m.x - (a.x + a.l) > 2.0 * a.h.max(m.h) {
                    fermer(&mut courant);
                }
            }
            courant.push(i);
        }
        fermer(&mut courant);
    }
    morceaux.sort_by(|a, b| a.y0.total_cmp(&b.y0).then(a.x0.total_cmp(&b.x0)));

    let mut blocs: Vec<Vec<usize>> = Vec::new();
    for (k, m) in morceaux.iter().enumerate() {
        let mut choix: Option<(usize, f64)> = None;
        for (b, bloc) in blocs.iter().enumerate() {
            let dernier = &morceaux[*bloc.last().unwrap()];
            let h = dernier.h.max(m.h);
            let vide = m.y0 - dernier.y1;
            let recouvrement = m.x1.min(dernier.x1) - m.x0.max(dernier.x0);
            // Juste dessous : le haut du morceau est sous le milieu du précédent.
            let dessous = m.y0 >= (dernier.y0 + dernier.y1) / 2.0;
            if dessous && vide <= 1.5 * h && recouvrement > 0.0 && choix.map_or(true, |(_, r)| recouvrement > r) {
                choix = Some((b, recouvrement));
            }
        }
        match choix {
            Some((b, _)) => blocs[b].push(k),
            None => blocs.push(vec![k]),
        }
    }
    let mut morceau = vec![0u32; mots.len()];
    for (k, m) in morceaux.iter().enumerate() {
        for &i in &m.mots {
            morceau[i] = k as u32;
        }
    }
    Blocs {
        morceau,
        blocs: blocs.into_iter().map(|b| b.into_iter().flat_map(|k| morceaux[k].mots.iter().copied()).collect()).collect(),
    }
}

/// Suites maximales de mots « chiffre » voisins dans un même morceau de ligne.
fn suites_chiffres(mots: &[MotR], morceau: &[u32], ordre: &[usize]) -> Vec<Vec<usize>> {
    let mut suites: Vec<Vec<usize>> = Vec::new();
    let mut courante: Vec<usize> = Vec::new();
    for &i in ordre {
        let m = &mots[i];
        let type_ok = mot_chiffre(m) || mot_tete_iban(m);
        let voisin = courante.last().is_some_and(|&p| {
            let a = &mots[p];
            morceau[p] == morceau[i] && m.x - (a.x + a.l) < 2.0 * a.h.max(m.h)
        });
        if type_ok && (courante.is_empty() || (voisin && !mot_tete_iban(m))) {
            courante.push(i);
        } else {
            if !courante.is_empty() {
                suites.push(std::mem::take(&mut courante));
            }
            if type_ok {
                courante.push(i);
            }
        }
    }
    if !courante.is_empty() {
        suites.push(courante);
    }
    suites
}

fn chaine_suite(mots: &[MotR], suite: &[usize], plier: bool) -> Vec<char> {
    let mut v = Vec::new();
    for (k, &i) in suite.iter().enumerate() {
        let n = normaliser(&mots[i].texte);
        for (p, c) in n.iter().enumerate() {
            let tete = k == 0 && p < 2 && mot_tete_iban(&mots[i]);
            v.push(if plier && !tete { sosie_chiffre(*c).unwrap_or(*c) } else { *c });
        }
    }
    v
}

pub(crate) fn distance(a: &[char], b: &[char]) -> usize {
    let mut prec: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cour = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let c = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cour[j] = (prec[j - 1] + c).min(prec[j] + 1).min(cour[j - 1] + 1);
        }
        prec = cour;
    }
    prec[b.len()]
}

/// Une décision de noircir des mots.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Decision {
    pub valeur: Option<usize>,
    pub regle: RegleRecherche,
    pub distance: usize,
    pub mots: Vec<usize>,
    /// Pavés en plus des boîtes de mot (x, y, largeur, hauteur), dans le repère de lecture.
    pub zones: Vec<(f64, f64, f64, f64)>,
}

/// Pavés à noircir en plus des boîtes de mot.
/// 1. Le vide entre deux mots voisins d'une même correspondance, dans un même morceau de ligne.
/// 2. Si la lecture est approchée (distance > 0), un caractère a pu ne pas être vu du tout.
///    Aucune boîte ne le couvre. Chaque groupe s'élargit donc, à gauche et à droite, de
///    `distance` caractères (largeur moyenne d'un caractère x 2 pour passer un espace).
fn zones_sup(mots: &[MotR], morceau: &[u32], ms: &[usize], distance: usize) -> Vec<(f64, f64, f64, f64)> {
    let mut zones = Vec::new();
    let groupes: BTreeSet<u32> = ms.iter().map(|&i| morceau[i]).collect();
    for g in groupes {
        let mut groupe: Vec<&MotR> = ms.iter().filter(|&&i| morceau[i] == g).map(|&i| &mots[i]).collect();
        groupe.sort_by(|a, b| a.x.total_cmp(&b.x));
        for w in groupe.windows(2) {
            let (a, b) = (w[0], w[1]);
            let fin_a = a.x + a.l;
            if b.x > fin_a && b.x - fin_a < 3.0 * a.h.max(b.h) {
                let y0 = a.y.min(b.y);
                let y1 = (a.y + a.h).max(b.y + b.h);
                zones.push((fin_a, y0, b.x - fin_a, y1 - y0));
            }
        }
        if distance > 0 {
            let largeur: f64 = groupe.iter().map(|m| m.l).sum();
            let cars: usize = groupe.iter().map(|m| m.texte.chars().count()).sum();
            let ajout = (largeur / cars.max(1) as f64 * 2.0 * distance as f64).ceil();
            let (prem, dern) = (groupe[0], groupe[groupe.len() - 1]);
            zones.push((prem.x - ajout, prem.y, ajout, prem.h));
            zones.push((dern.x + dern.l, dern.y, ajout, dern.h));
        }
    }
    zones
}

/// Choisit les mots à noircir. `formes[v]` : les écritures de la valeur de rang `v`.
pub(crate) fn choisir(mots: &[MotR], formes: &[Vec<String>]) -> Vec<Decision> {
    let Blocs { morceau, blocs } = regrouper(mots);
    let flux_blocs: Vec<Flux> = blocs.iter().map(|b| flux(mots, b)).collect();
    let ordre_lecteur: Vec<usize> = (0..mots.len()).collect();
    let flux_lecteur = flux(mots, &ordre_lecteur);
    let mut total_par_mot = vec![0usize; mots.len()];
    for &i in &flux_lecteur.mot {
        total_par_mot[i] += 1;
    }
    let motifs: Vec<Vec<Vec<char>>> = formes
        .iter()
        .map(|f| {
            let mut m: Vec<Vec<char>> = f.iter().map(|s| normaliser(s)).filter(|n| !n.is_empty()).collect();
            m.sort();
            m.dedup();
            m.sort_by_key(|x| std::cmp::Reverse(x.len()));
            m
        })
        .collect();

    let mut a_noircir: BTreeSet<usize> = BTreeSet::new();
    let mut trouvee = vec![false; formes.len()];
    let mut decisions: Vec<Decision> = Vec::new();

    // Passe 0 : exacte, par bloc puis dans l'ordre du lecteur.
    // Passe 1 : approchée, par bloc.
    // Passe 2 : approchée dans l'ordre du lecteur, pour une valeur que rien n'a trouvée.
    for passe in 0..3 {
        for (v, motifs_v) in motifs.iter().enumerate() {
            if passe == 2 && trouvee[v] {
                continue;
            }
            let lecteur = [&flux_lecteur];
            let cibles: Vec<&Flux> = match passe {
                0 => flux_blocs.iter().chain(lecteur).collect(),
                1 => flux_blocs.iter().collect(),
                _ => lecteur.to_vec(),
            };
            for motif in motifs_v {
                let (k, tolerant) = if passe == 0 { (0, false) } else { (seuil(motif), true) };
                for f in &cibles {
                    for t in chercher(motif, &f.cars, k, tolerant) {
                        let mut compte: BTreeMap<usize, usize> = BTreeMap::new();
                        for (p, pos) in (t.debut..t.fin).enumerate() {
                            let e = compte.entry(f.mot[pos]).or_insert(0);
                            if t.apparies[p] {
                                *e += 1;
                            }
                        }
                        let ms: Vec<usize> = compte.iter().filter(|(i, n)| passe == 0 || **n >= 3 || **n * 2 >= total_par_mot[**i]).map(|(i, _)| *i).collect();
                        if ms.is_empty() {
                            continue;
                        }
                        trouvee[v] = true;
                        let deja = if passe == 0 {
                            decisions.iter().any(|d| d.valeur == Some(v) && d.mots == ms)
                        } else {
                            ms.iter().all(|i| a_noircir.contains(i))
                        };
                        if deja {
                            continue;
                        }
                        a_noircir.extend(ms.iter().copied());
                        decisions.push(Decision {
                            valeur: Some(v),
                            regle: if t.distance == 0 && passe == 0 { RegleRecherche::Exacte } else { RegleRecherche::Approchee },
                            distance: t.distance,
                            zones: zones_sup(mots, &morceau, &ms, t.distance),
                            mots: ms,
                        });
                    }
                }
            }
        }
    }

    // Règle des suites de chiffres.
    let connus: Vec<(usize, Vec<char>)> = motifs
        .iter()
        .enumerate()
        .flat_map(|(v, ms)| ms.iter().map(move |m| (v, m.clone())))
        .filter(|(_, n)| n.len() >= 9 && part_chiffres(n) >= 0.6)
        .collect();
    let ordre_blocs: Vec<usize> = blocs.iter().flatten().copied().collect();
    for suite in suites_chiffres(mots, &morceau, &ordre_blocs) {
        let plie = chaine_suite(mots, &suite, true);
        if plie.len() < 4 {
            continue;
        }
        let touche = suite.iter().any(|i| a_noircir.contains(i));
        let tout = suite.iter().all(|i| a_noircir.contains(i));
        let mut regle: Option<(Option<usize>, usize)> = None;
        if touche && !tout {
            // Extension : une suite de chiffres touchée part en entier.
            regle = Some((None, 0));
        } else if !touche {
            if identifiant_valide(&plie) {
                regle = Some((None, 0));
            } else if plie.len() >= 9 {
                for (v, c) in &connus {
                    let ecart = plie.len().abs_diff(c.len());
                    let d = distance(&plie, c);
                    if ecart <= 3 && d * 100 <= c.len() * 34 {
                        regle = Some((Some(*v), d));
                        break;
                    }
                }
            }
        }
        if let Some((valeur, d)) = regle {
            a_noircir.extend(suite.iter().copied());
            decisions.push(Decision {
                valeur,
                regle: RegleRecherche::SuiteDeChiffres,
                distance: d,
                zones: zones_sup(mots, &morceau, &suite, d),
                mots: suite.clone(),
            });
        }
    }
    decisions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    /// Mots d'une ligne : (texte, x). Largeur : 10 par caractère. Hauteur : 20.
    fn ligne(n: u32, y: f64, mots: &[(&str, f64)]) -> Vec<MotR> {
        mots.iter()
            .map(|(t, x)| MotR {
                texte: t.to_string(),
                x: *x,
                y,
                l: 10.0 * t.chars().count() as f64,
                h: 20.0,
                ligne: n,
            })
            .collect()
    }

    fn textes(mots: &[MotR], d: &Decision) -> String {
        d.mots.iter().map(|i| mots[*i].texte.as_str()).collect::<Vec<_>>().join(" ")
    }

    fn formes(v: &[&[&str]]) -> Vec<Vec<String>> {
        v.iter().map(|f| f.iter().map(|s| s.to_string()).collect()).collect()
    }

    #[test]
    fn cles() {
        assert!(luhn_valide(&c("73282932000074")));
        assert!(!luhn_valide(&c("73282932000075")));
        assert!(iban_valide(&c("fr7630006000011234567890189")));
        assert!(!iban_valide(&c("fr7630006000011234567890188")));
        assert!(nir_valide(&c("255081416802538")));
        assert!(!nir_valide(&c("255081416802539")));
    }

    #[test]
    fn approche() {
        let texte = c("numero187o6315551427bfin");
        let t = chercher(&c("187063155514276"), &texte, 2, true);
        assert_eq!(t.len(), 1);
        assert_eq!((t[0].debut, t[0].fin), (6, 21));
        assert!(chercher(&c("187063155514276"), &texte, 0, false).is_empty());
    }

    #[test]
    fn pliage() {
        assert_eq!(normaliser("Hélène  D’Œuvre-Ça n° 12"), c("helenedoeuvrecan12"));
        assert_eq!(seuil(&c("dupont")), 0);
        assert_eq!(seuil(&c("helenemarchetti")), 2);
        assert_eq!(seuil(&c("0612345678")), 1);
    }

    /// Deux colonnes d'adresse. Le lecteur rend chaque ligne sur toute la largeur.
    fn deux_colonnes() -> Vec<MotR> {
        let mut m = ligne(0, 0.0, &[("Atelier", 0.0), ("Dulac", 80.0), ("Madame", 600.0), ("Irène", 670.0), ("Vasseur", 730.0)]);
        m.extend(ligne(1, 30.0, &[("3", 0.0), ("quai", 20.0), ("Nord", 70.0), ("8", 600.0), ("allée", 620.0), ("des", 680.0), ("Pins", 720.0)]));
        m.extend(ligne(2, 60.0, &[("44000", 0.0), ("Nantes", 60.0), ("44300", 600.0), ("Nantes", 660.0)]));
        m
    }

    #[test]
    fn colonnes_separees_en_blocs() {
        let m = deux_colonnes();
        let b = regrouper(&m);
        assert_eq!(b.blocs.len(), 2);
        let texte = |bloc: &Vec<usize>| bloc.iter().map(|i| m[*i].texte.as_str()).collect::<Vec<_>>().join(" ");
        assert_eq!(texte(&b.blocs[0]), "Atelier Dulac 3 quai Nord 44000 Nantes");
        assert_eq!(texte(&b.blocs[1]), "Madame Irène Vasseur 8 allée des Pins 44300 Nantes");
    }

    #[test]
    fn adresse_sur_deux_lignes_d_une_colonne() {
        // Risque 14 : sans blocs, la forme longue de l'adresse noircit le code postal de l'autre colonne.
        let m = deux_colonnes();
        let d = choisir(&m, &formes(&[&["8 allée des Pins, 44300 Nantes"]]));
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].regle, RegleRecherche::Exacte);
        assert_eq!(textes(&m, &d[0]), "8 allée des Pins 44300 Nantes");
        // Le vide entre les mots d'une même ligne est couvert, pas le vide entre les 2 lignes.
        assert_eq!(d[0].zones.len(), 4);
    }

    #[test]
    fn valeur_a_cheval_sur_un_grand_blanc() {
        // Tableau : le nom et le prénom sont dans 2 cases éloignées de la même ligne.
        let m = ligne(0, 0.0, &[("Vasseur", 0.0), ("Irène", 400.0)]);
        assert_eq!(regrouper(&m).blocs.len(), 2);
        let d = choisir(&m, &formes(&[&["Vasseur Irène"]]));
        assert_eq!(d.len(), 1);
        assert_eq!(textes(&m, &d[0]), "Vasseur Irène");
        // Aucun pavé sur le grand blanc entre les 2 cases.
        assert!(d[0].zones.is_empty());
    }

    #[test]
    fn lecture_approchee_et_marge() {
        // « Vasseur » lu « Vasseui », le « 8 » de l'IBAN lu « B ».
        let m = ligne(0, 0.0, &[("Irène", 0.0), ("Vasseui", 60.0), ("FR76", 300.0), ("3000", 350.0), ("6000", 400.0), ("0112", 450.0), ("3456", 500.0), ("7B90", 550.0), ("189", 600.0)]);
        let d = choisir(&m, &formes(&[&["Irène Vasseur"], &["FR7630006000011234567890189", "FR76 3000 6000 0112 3456 7890 189"]]));
        let nom = d.iter().find(|x| x.valeur == Some(0)).unwrap();
        assert_eq!((nom.regle, nom.distance), (RegleRecherche::Approchee, 1));
        assert_eq!(textes(&m, nom), "Irène Vasseui");
        // 1 vide entre les 2 mots, 2 marges.
        assert_eq!(nom.zones.len(), 3);
        let iban = d.iter().find(|x| x.valeur == Some(1)).unwrap();
        assert_eq!(textes(&m, iban), "FR76 3000 6000 0112 3456 7B90 189");
        assert_eq!(iban.distance, 0);
    }

    #[test]
    fn suites_de_chiffres() {
        // NIR à clé juste, absent de la liste des valeurs.
        let m = ligne(0, 0.0, &[("N°", 0.0), ("2", 40.0), ("55", 60.0), ("08", 90.0), ("14", 120.0), ("168", 150.0), ("025", 190.0), ("38", 230.0)]);
        let d = choisir(&m, &[]);
        assert_eq!(d.len(), 1);
        assert_eq!((d[0].regle, d[0].valeur), (RegleRecherche::SuiteDeChiffres, None));
        assert_eq!(textes(&m, &d[0]), "2 55 08 14 168 025 38");

        // Extension : la valeur connue est le début de la suite lue.
        let m = ligne(0, 0.0, &[("06", 0.0), ("12", 30.0), ("34", 60.0), ("56", 90.0), ("78", 120.0), ("99", 150.0)]);
        let d = choisir(&m, &formes(&[&["06 12 34 56 78"]]));
        assert_eq!(d.len(), 2);
        assert_eq!(d[1].regle, RegleRecherche::SuiteDeChiffres);
        assert_eq!(textes(&m, &d[1]), "06 12 34 56 78 99");

        // Un nombre quelconque reste.
        let m = ligne(0, 0.0, &[("Total", 0.0), ("2", 80.0), ("500,00", 100.0)]);
        assert!(choisir(&m, &formes(&[&["06 12 34 56 78"]])).is_empty());
    }

    #[test]
    fn rien_a_chercher() {
        assert!(choisir(&[], &formes(&[&["Dupont"]])).is_empty());
        let m = ligne(0, 0.0, &[("Bonjour", 0.0)]);
        assert!(choisir(&m, &formes(&[&["", " - "]])).is_empty());
    }
}
