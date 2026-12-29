//! Relecture de la page entière : ce que la page MONTRE est comparé à ce que l'extraction LIT.
//!
//! Raison (défauts G1 à G3 de la contre-vérification) : une page était jugée sur son texte et sur
//! ses images prises une par une. Un texte dessiné en tracés, un scan découpé en petites images
//! ou un texte porté par un masque passaient donc pour « lus ».
//!
//! Règle : chaque page comprise est rendue en image, puis lue par l'OCR. Un mot lu sur l'image
//! doit être « expliqué » :
//! - il est dans le texte extrait de la page (ou d'une annotation) ;
//! - ou il est posé sur une image que l'outil lit à part (zone image ou scan).
//!
//! Si des mots restent sans explication, la page n'est plus « comprise » : l'extraction et le
//! caviardage la traitent par le repli image (page rendue, OCR, pavés). Si l'OCR échoue, la zone
//! de la page devient `Illisible`.
//!
//! Sans OCR, la comparaison est impossible. Seuls des indices de structure restent : une page
//! sans aucun texte qui porte des tracés ou des petites images n'est pas comprise.
//!
//! Limites :
//! - la règle dépend de l'OCR : un mot que Tesseract ne lit pas sur l'image reste invisible ;
//! - un logo dessiné en tracés, s'il porte des mots, envoie toute sa page au repli image.

use crate::document::PageLue;
use crate::images::Rendu;
use crate::interprete::{app, M};
use crate::recherche::{pli_ocr, plier};
use noyau::{Boite, LectureImage};
use ocr::LecteurOcr;
use std::sync::Mutex;

/// Résolution du rendu de relecture. La même que l'extraction d'une page non comprise.
const DPI_RELECTURE: f32 = 200.0;
/// Confiance (0 à 100) à partir de laquelle un mot lu compte.
const CONFIANCE_SURE: f32 = 60.0;
/// Confiance à partir de laquelle un seul mot sans explication suffit.
const CONFIANCE_FORTE: f32 = 85.0;
/// Nombre minimal de lettres et de chiffres d'un mot qui compte.
const LONGUEUR_MOT: usize = 3;
/// Nombre minimal de lettres et de chiffres d'un mot « fort ».
const LONGUEUR_FORTE: usize = 5;
/// Nombre de mots sûrs sans explication à partir duquel la page n'est plus comprise.
const INEXPLIQUES_MAX: usize = 3;

/// Ce que la relecture d'une page a trouvé.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BilanRelecture {
    /// Mots sûrs lus sur l'image de la page, hors des images lues à part.
    pub surs: usize,
    /// Mots sûrs que le texte extrait n'explique pas.
    pub inexpliques: Vec<String>,
    /// Parmi eux, les mots longs lus avec une confiance forte.
    pub forts: usize,
}

impl BilanRelecture {
    /// Raison de ne plus croire le texte extrait. `None` : la page reste comprise.
    pub fn raison(&self) -> Option<String> {
        if self.forts >= 1 || self.inexpliques.len() >= INEXPLIQUES_MAX {
            Some(format!(
                "la page montre du texte que l'extraction ne lit pas ({} mot(s) lu(s) sur l'image de la page, sur {}, absent(s) du texte extrait)",
                self.inexpliques.len(),
                self.surs
            ))
        } else {
            None
        }
    }
}

/// Lettres et chiffres d'un texte plié, confusions de l'OCR réduites.
fn cle(s: &str) -> Vec<char> {
    plier(s).into_iter().filter(|c| c.is_alphanumeric()).map(pli_ocr).collect()
}

/// Vrai si `motif` est dans `texte`, à `k` erreurs près (insertion, oubli, échange).
fn contient_a_peu_pres(texte: &[char], motif: &[char], k: usize) -> bool {
    if motif.is_empty() {
        return true;
    }
    // Recherche approchée de Sellers : la première ligne vaut 0, le motif peut commencer partout.
    let mut colonne: Vec<usize> = (0..=motif.len()).collect();
    for &c in texte {
        let mut diagonale = colonne[0];
        for (j, &m) in motif.iter().enumerate() {
            let cout = if m == c { 0 } else { 1 };
            let nouveau = (diagonale + cout).min(colonne[j] + 1).min(colonne[j + 1] + 1);
            diagonale = colonne[j + 1];
            colonne[j + 1] = nouveau;
        }
        if colonne[motif.len()] <= k {
            return true;
        }
    }
    false
}

/// Vrai si le mot plié est dans le texte connu. Un mot long tolère des erreurs de lecture.
fn explique(connu: &[char], mot: &[char]) -> bool {
    if connu.windows(mot.len()).any(|f| f == mot) {
        return true;
    }
    let k = match mot.len() {
        0..=4 => 0,
        5..=8 => 1,
        _ => 2,
    };
    k > 0 && contient_a_peu_pres(connu, mot, k)
}

/// Boîte, en pixels du rendu, d'une image placée par `ctm` dans la page.
fn boite_image(m: M, ctm: M) -> Boite {
    let coins = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(u, v)| {
        let (x, y) = app(ctm, u, v);
        app(m, x, y)
    });
    let x0 = coins.iter().map(|p| p.0).fold(f64::MAX, f64::min);
    let x1 = coins.iter().map(|p| p.0).fold(f64::MIN, f64::max);
    let y0 = coins.iter().map(|p| p.1).fold(f64::MAX, f64::min);
    let y1 = coins.iter().map(|p| p.1).fold(f64::MIN, f64::max);
    Boite::depuis_coins(x0, y0, x1, y1)
}

/// Compare la lecture de l'image de la page avec le texte extrait.
/// `m` : matrice des points de la page vers les pixels du rendu.
pub fn comparer(page: &PageLue, lecture: &LectureImage, m: M) -> BilanRelecture {
    let mut connu = cle(&page.texte.texte);
    for a in &page.annots {
        connu.push(' ');
        connu.extend(cle(&a.texte));
    }
    for t in &page.a.textes_caches {
        connu.push(' ');
        connu.extend(cle(t));
    }
    let lues_a_part: Vec<Boite> = page
        .images
        .iter()
        .flat_map(|im| im.ctms.iter().map(|ctm| boite_image(m, *ctm).dilatee(2.0)))
        .collect();
    let mut bilan = BilanRelecture::default();
    for mot in &lecture.mots {
        let confiance = mot.confiance.unwrap_or(100.0);
        let c = cle(&mot.texte);
        if confiance < CONFIANCE_SURE || c.len() < LONGUEUR_MOT {
            continue;
        }
        let b = mot.quad.englobante();
        let centre = noyau::Point {
            x: b.x + b.largeur / 2.0,
            y: b.y + b.hauteur / 2.0,
        };
        if lues_a_part.iter().any(|i| i.contient_point(centre)) {
            continue;
        }
        bilan.surs += 1;
        if !explique(&connu, &c) {
            if confiance >= CONFIANCE_FORTE && c.len() >= LONGUEUR_FORTE {
                bilan.forts += 1;
            }
            bilan.inexpliques.push(mot.texte.clone());
        }
    }
    bilan
}

/// Indice de structure, sans OCR : une page sans aucun texte qui porte des tracés ou des
/// petites images.
fn raison_sans_ocr(page: &PageLue) -> Option<String> {
    if !page.a.glyphes.is_empty() {
        return None;
    }
    if page.petites_images == 0 && page.a.traces == 0 {
        return None;
    }
    Some(format!(
        "page sans texte, avec {} tracé(s) et {} petite(s) image(s) que l'outil ne lit pas un par un",
        page.a.traces, page.petites_images
    ))
}

/// Mémoire des relectures : l'extraction puis le caviardage relisent le même fichier.
/// Clé : taille et empreinte des octets, nom du lecteur. Valeur : raison par numéro de page.
type Memoire = Vec<((usize, u64, String), Vec<(u32, Option<String>)>)>;
static MEMOIRE: Mutex<Memoire> = Mutex::new(Vec::new());
const MEMOIRE_MAX: usize = 4;

fn empreinte(octets: &[u8]) -> u64 {
    // FNV-1a 64 bits : sert seulement à reconnaître le même fichier dans le même processus.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &o in octets {
        h ^= o as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Relit une page comprise. `Ok(None)` : la page reste comprise.
fn relire(rendu: &Rendu, rang: usize, page: &PageLue, lecteur: &dyn LecteurOcr) -> Option<String> {
    let (img, m) = match rendu.page(rang, DPI_RELECTURE / 72.0) {
        Ok(r) => r,
        Err(e) => return Some(format!("la page n'a pas pu être rendue en image pour être relue ({e})")),
    };
    match lecteur.lire(&img) {
        Ok(lecture) => comparer(page, &lecture, m).raison(),
        Err(e) => Some(format!("la page n'a pas pu être relue sur son image : l'OCR a échoué ({e})")),
    }
}

/// Ajoute à chaque page comprise la raison trouvée par la relecture, s'il y en a une.
pub fn verifier_pages(octets: &[u8], pages: &mut [PageLue], lecteur: Option<&dyn LecteurOcr>) {
    let Some(lecteur) = lecteur else {
        for p in pages.iter_mut().filter(|p| p.comprise()) {
            if let Some(r) = raison_sans_ocr(p) {
                p.raisons.push(r);
            }
        }
        return;
    };
    if pages.iter().all(|p| !p.comprise()) {
        return;
    }
    let cle_memoire = (octets.len(), empreinte(octets), lecteur.nom().to_string());
    let connues = MEMOIRE
        .lock()
        .ok()
        .and_then(|m| m.iter().find(|(k, _)| *k == cle_memoire).map(|(_, v)| v.clone()));
    let raisons: Vec<(u32, Option<String>)> = match connues {
        Some(v) => v,
        None => {
            let rendu = Rendu::ouvrir(octets);
            let v: Vec<(u32, Option<String>)> = pages
                .iter()
                .enumerate()
                .filter(|(_, p)| p.comprise())
                .map(|(rang, p)| {
                    let raison = match &rendu {
                        Ok(r) => relire(r, rang, p, lecteur),
                        Err(e) => Some(format!("le fichier n'a pas pu être rendu en image pour être relu ({e})")),
                    };
                    (p.numero, raison)
                })
                .collect();
            if let Ok(mut m) = MEMOIRE.lock() {
                if m.len() >= MEMOIRE_MAX {
                    m.remove(0);
                }
                m.push((cle_memoire, v.clone()));
            }
            v
        }
    };
    for p in pages.iter_mut().filter(|p| p.comprise()) {
        if let Some((_, Some(r))) = raisons.iter().find(|(n, _)| *n == p.numero) {
            p.raisons.push(r.clone());
        }
    }
}

/// Outil de mesure : le bilan de relecture de chaque page comprise, sans mémoire.
/// Rend `(numéro de page, bilan)`.
pub fn mesurer(octets: &[u8], pages: &[PageLue], lecteur: &dyn LecteurOcr) -> Vec<(u32, Result<BilanRelecture, String>)> {
    let rendu = Rendu::ouvrir(octets);
    pages
        .iter()
        .enumerate()
        .filter(|(_, p)| p.comprise())
        .map(|(rang, p)| {
            let bilan = match &rendu {
                Err(e) => Err(e.to_string()),
                Ok(r) => r
                    .page(rang, DPI_RELECTURE / 72.0)
                    .map_err(|e| e.to_string())
                    .and_then(|(img, m)| lecteur.lire(&img).map(|l| comparer(p, &l, m)).map_err(|e| e.to_string())),
            };
            (p.numero, bilan)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> Vec<char> {
        cle(s)
    }

    #[test]
    fn mot_explique_ou_non() {
        let connu = c("Mme Jeanne Durand habite au 12 rue des Lilas.");
        assert!(explique(&connu, &c("Durand")));
        assert!(explique(&connu, &c("DURAND,")));
        // une erreur de lecture sur un mot de 5 lettres ou plus
        assert!(explique(&connu, &c("Durond")));
        assert!(explique(&connu, &c("Jeanme")));
        // un mot court ne tolère aucune erreur
        assert!(!explique(&connu, &c("rua")));
        assert!(!explique(&connu, &c("Quintrec")));
        assert!(!explique(&connu, &c("0613572468")));
    }

    #[test]
    fn recherche_approchee() {
        let t: Vec<char> = "abcdefghij".chars().collect();
        let m = |s: &str| s.chars().collect::<Vec<char>>();
        assert!(contient_a_peu_pres(&t, &m("cdef"), 0));
        assert!(contient_a_peu_pres(&t, &m("cdxf"), 1));
        assert!(!contient_a_peu_pres(&t, &m("cdxf"), 0));
        assert!(contient_a_peu_pres(&t, &m("cdfg"), 1));
        assert!(!contient_a_peu_pres(&t, &m("zzzz"), 2));
    }

    #[test]
    fn seuils() {
        let mut b = BilanRelecture {
            surs: 40,
            inexpliques: vec!["a".into(), "b".into()],
            forts: 0,
        };
        assert!(b.raison().is_none(), "deux mots courts ou peu sûrs : erreurs de lecture possibles");
        b.forts = 1;
        assert!(b.raison().is_some());
        b.forts = 0;
        b.inexpliques.push("c".into());
        assert!(b.raison().is_some());
    }
}
