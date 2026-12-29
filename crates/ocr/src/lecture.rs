//! Lecture d'une image : orientation, redressement, seuillage, puis choix de la meilleure lecture.
//!
//! Parade du risque 1 : une page tournée ou penchée ne doit pas donner une lecture vide et muette.

use crate::moteur::{MotBrut, MoteurBrut, Seuillage};
use crate::redressement::{en_gris, estimer_pente, orienter, redresser, sans_masses_noires, Affine};
use crate::OptionsOcr;
use image::{DynamicImage, GrayImage};
use noyau::{LectureImage, MotLu, Orientation, Quad, Resultat};

/// Confiance à partir de laquelle un mot compte comme « sûr ».
pub(crate) const CONFIANCE_MOT_SUR: f32 = 60.0;
/// Nombre de mots sûrs sous lequel une lecture ne prouve rien.
pub(crate) const SURS_MIN: usize = 3;
/// Part minimale de mots sûrs parmi les mots lus.
pub(crate) const PART_SURE_MIN: f32 = 0.4;
/// Lecture « franche » : assez de mots sûrs pour ne pas essayer d'autre orientation.
const FRANCHE_SURS: usize = 10;
const FRANCHE_PART: f32 = 0.7;
/// Pente, en degrés, à partir de laquelle l'image est redressée avant la lecture.
const PENTE_MIN: f32 = 0.5;
/// Plus petit côté lisible, en pixels.
const COTE_MIN: u32 = 12;

/// Nombre de lettres et de chiffres d'un mot.
pub(crate) fn nombre_alnum(texte: &str) -> usize {
    texte.chars().filter(|c| c.is_alphanumeric()).count()
}

/// Bilan d'une lecture : mots vus, mots sûrs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Bilan {
    /// Mots avec au moins une lettre ou un chiffre.
    pub vus: usize,
    /// Mots de confiance 60 ou plus, avec 2 lettres ou chiffres au moins.
    pub surs: usize,
    /// Somme des confiances des mots vus.
    pub somme_confiance: f32,
}

impl Bilan {
    pub fn de<'a>(mots: impl Iterator<Item = (&'a str, Option<f32>)>) -> Bilan {
        let mut b = Bilan::default();
        for (texte, confiance) in mots {
            let n = nombre_alnum(texte);
            if n == 0 {
                continue;
            }
            b.vus += 1;
            // Un moteur sans confiance ne peut pas prouver sa lecture : le mot est vu, pas sûr.
            let c = confiance.unwrap_or(0.0);
            b.somme_confiance += c;
            if c >= CONFIANCE_MOT_SUR && n >= 2 {
                b.surs += 1;
            }
        }
        b
    }

    pub fn confiance_moyenne(&self) -> f32 {
        if self.vus == 0 {
            0.0
        } else {
            self.somme_confiance / self.vus as f32
        }
    }

    /// Assez de mots sûrs pour croire la lecture.
    pub fn acceptable(&self) -> bool {
        self.surs >= SURS_MIN && self.surs as f32 >= PART_SURE_MIN * self.vus as f32
    }

    /// Lecture nette : inutile d'essayer une autre orientation.
    pub fn franche(&self) -> bool {
        self.surs >= FRANCHE_SURS && self.surs as f32 >= FRANCHE_PART * self.vus as f32
    }

}

struct Tentative {
    mots: Vec<MotBrut>,
    /// Image lue -> image reçue.
    vers_recue: Affine,
    orientation: Orientation,
    inclinaison: f32,
    seuillage: Seuillage,
    bilan: Bilan,
    /// Le moteur a lu des lignes verticales : la page est tournée d'un quart de tour.
    /// Tesseract lit seul un texte qui descend. Ses boîtes sont justes, mais hautes et étroites.
    verticale: bool,
}

impl Tentative {
    /// Lecture nette et droite : inutile d'essayer une autre orientation.
    fn franche(&self) -> bool {
        self.bilan.franche() && !self.verticale
    }

    /// Une lecture droite passe avant une lecture verticale : ses lignes et ses blocs sont plus sûrs.
    fn note(&self) -> (usize, f32) {
        (if self.verticale { self.bilan.surs / 2 } else { self.bilan.surs }, self.bilan.somme_confiance)
    }

    fn meilleure_que(&self, autre: &Tentative) -> bool {
        self.note() > autre.note()
    }
}

/// Vrai si la plupart des mots sûrs de 3 caractères ou plus sont plus hauts que larges.
fn lignes_verticales(mots: &[MotBrut]) -> bool {
    let (mut verticaux, mut total) = (0, 0);
    for m in mots {
        if m.confiance.unwrap_or(0.0) >= CONFIANCE_MOT_SUR && nombre_alnum(&m.texte) >= 3 {
            total += 1;
            if m.h > 1.2 * m.l {
                verticaux += 1;
            }
        }
    }
    total >= SURS_MIN && verticaux * 2 > total
}

fn plus(o: Orientation, quarts: u32) -> Orientation {
    Orientation::TOUTES[((o.degres() / 90 + quarts) % 4) as usize]
}

fn tenter(moteur: &dyn MoteurBrut, image: &GrayImage, vers_recue: Affine, orientation: Orientation, inclinaison: f32, seuillage: Seuillage) -> Resultat<Tentative> {
    let mots = moteur.lire_brut(image, seuillage)?;
    let bilan = Bilan::de(mots.iter().map(|m| (m.texte.as_str(), m.confiance)));
    Ok(Tentative {
        verticale: lignes_verticales(&mots),
        mots,
        vers_recue,
        orientation,
        inclinaison,
        seuillage,
        bilan,
    })
}

/// Lit une image déjà tournée d'un quart de tour : image redressée d'abord, image telle quelle ensuite.
fn lire_orientee(
    moteur: &dyn MoteurBrut,
    orientee: &GrayImage,
    vers_recue: Affine,
    orientation: Orientation,
    options: &OptionsOcr,
    seuillage: Seuillage,
) -> Resultat<Tentative> {
    let pente = if options.redresser { estimer_pente(orientee).unwrap_or(0.0) } else { 0.0 };
    if pente.abs() < PENTE_MIN {
        return tenter(moteur, orientee, vers_recue, orientation, 0.0, seuillage);
    }
    let (droite, vers_orientee) = redresser(orientee, pente);
    let redressee = tenter(moteur, &droite, vers_recue.apres(&vers_orientee), orientation, pente, seuillage)?;
    if redressee.franche() {
        return Ok(redressee);
    }
    // La mesure de pente a pu se tromper : l'image telle quelle est lue aussi.
    let telle_quelle = tenter(moteur, orientee, vers_recue, orientation, 0.0, seuillage)?;
    Ok(if telle_quelle.meilleure_que(&redressee) { telle_quelle } else { redressee })
}

/// Lit une image avec le moteur donné. Les boîtes rendues sont dans le repère de l'image reçue.
pub(crate) fn lire_avec(moteur: &dyn MoteurBrut, image: &DynamicImage, options: &OptionsOcr) -> Resultat<LectureImage> {
    let mut lectures = lire_toutes_avec(moteur, image, options, false)?;
    Ok(lectures.swap_remove(0))
}

/// Comme [`lire_avec`], puis relit la même image (même orientation, même redressement) avec
/// les autres seuillages si `toutes` est vrai. La première lecture rendue est la meilleure.
///
/// Raison : sur une page à fond gris ou couverte de pavés noirs, aucun seuillage ne lit
/// toute la page. Une recherche de contrôle doit fouiller toutes les lectures.
pub(crate) fn lire_toutes_avec(moteur: &dyn MoteurBrut, image: &DynamicImage, options: &OptionsOcr, toutes: bool) -> Resultat<Vec<LectureImage>> {
    let (largeur, hauteur) = (image.width(), image.height());
    let vide = LectureImage {
        largeur,
        hauteur,
        mots: Vec::new(),
        orientation: Orientation::Deg0,
        inclinaison_degres: 0.0,
    };
    if largeur < COTE_MIN || hauteur < COTE_MIN {
        return Ok(vec![vide]);
    }
    let gris = en_gris(image);
    // 0° d'abord (cas courant), puis les deux quarts de tour, puis la page tête en bas.
    let orientations: &[Orientation] = if options.chercher_orientation {
        &[Orientation::Deg0, Orientation::Deg90, Orientation::Deg270, Orientation::Deg180]
    } else {
        &[Orientation::Deg0]
    };

    let mut meilleure: Option<Tentative> = None;
    let garder = |t: Tentative, meilleure: &mut Option<Tentative>| {
        if meilleure.as_ref().map_or(true, |m| t.meilleure_que(m)) {
            *meilleure = Some(t);
        }
    };
    let mut a_essayer: std::collections::VecDeque<Orientation> = orientations.iter().copied().collect();
    let mut essayees: Vec<Orientation> = Vec::new();
    while let Some(o) = a_essayer.pop_front() {
        if essayees.contains(&o) {
            continue;
        }
        essayees.push(o);
        let (orientee, vers_recue) = orienter(&gris, o);
        let t = lire_orientee(moteur, &orientee, vers_recue, o, options, Seuillage::Otsu)?;
        // Lignes verticales bien lues : le texte descend. Trois quarts de tour de plus le remettent droit.
        if options.chercher_orientation && t.verticale && t.bilan.surs >= SURS_MIN {
            a_essayer.push_front(plus(o, 3));
        }
        garder(t, &mut meilleure);
        if meilleure.as_ref().is_some_and(|m| m.franche()) {
            break;
        }
    }

    // Le seuillage par défaut ne lit rien sur certaines pages (texte gris, fond gris, pavés noirs).
    // Deuxième passe avec 2 autres seuillages : sur la meilleure orientation si elle est connue,
    // sinon sur toutes.
    if meilleure.as_ref().is_some_and(|m| !m.bilan.acceptable()) {
        let connue = meilleure.as_ref().filter(|m| m.bilan.surs >= SURS_MIN).map(|m| m.orientation);
        let cibles: Vec<Orientation> = match connue {
            Some(o) => vec![o],
            None => orientations.to_vec(),
        };
        'passe: for o in cibles {
            let (orientee, vers_recue) = orienter(&gris, o);
            for seuillage in [Seuillage::OtsuAdaptatif, Seuillage::Sauvola] {
                garder(lire_orientee(moteur, &orientee, vers_recue, o, options, seuillage)?, &mut meilleure);
                if meilleure.as_ref().is_some_and(|m| m.franche()) {
                    break 'passe;
                }
            }
        }
    }

    let Some(t) = meilleure else { return Ok(vec![vide]) };
    let mut autres: Vec<Tentative> = Vec::new();
    if toutes {
        let (orientee, vers_orientee) = orienter(&gris, t.orientation);
        let (lue, vers_recue) = if t.inclinaison != 0.0 {
            let (droite, vers) = redresser(&orientee, t.inclinaison);
            (droite, vers_orientee.apres(&vers))
        } else {
            (orientee, vers_orientee)
        };
        for seuillage in [Seuillage::Otsu, Seuillage::OtsuAdaptatif, Seuillage::Sauvola] {
            if seuillage != t.seuillage {
                autres.push(tenter(moteur, &lue, vers_recue, t.orientation, t.inclinaison, seuillage)?);
            }
        }
        // Lecture sans les pavés noirs : ils cachent au seuillage le texte gris qui reste.
        if let Some(sans_paves) = sans_masses_noires(&lue) {
            autres.push(tenter(moteur, &sans_paves, vers_recue, t.orientation, t.inclinaison, Seuillage::Otsu)?);
        }
    }
    Ok(std::iter::once(t).chain(autres).map(|t| en_lecture(t, largeur, hauteur)).collect())
}

/// Ramène les mots d'une tentative dans le repère de l'image reçue.
fn en_lecture(t: Tentative, largeur: u32, hauteur: u32) -> LectureImage {
    let vers = t.vers_recue;
    let verticale = t.verticale;
    let mots = t
        .mots
        .into_iter()
        .map(|m| {
            let coin = |x: f64, y: f64| vers.appliquer(x, y);
            // Ordre des coins : début haut, fin haut, fin bas, début bas, dans le sens de la lecture.
            let coins = if verticale {
                // Le texte descend dans l'image lue : le haut des lettres est à droite.
                [coin(m.x + m.l, m.y), coin(m.x + m.l, m.y + m.h), coin(m.x, m.y + m.h), coin(m.x, m.y)]
            } else {
                [coin(m.x, m.y), coin(m.x + m.l, m.y), coin(m.x + m.l, m.y + m.h), coin(m.x, m.y + m.h)]
            };
            MotLu {
                quad: Quad::nouveau(coins),
                texte: m.texte,
                confiance: m.confiance,
                bloc: m.bloc,
                ligne: m.ligne,
            }
        })
        .collect();
    LectureImage {
        largeur,
        hauteur,
        mots,
        orientation: t.orientation,
        inclinaison_degres: t.inclinaison,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;
    use noyau::Erreur;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Faux moteur : il ne « lit » que si la marque noire est en haut à gauche de l'image.
    /// Il rend alors 12 mots sûrs, dont le premier couvre la marque.
    struct Faux {
        lectures: AtomicUsize,
        /// Seuillage à partir duquel le faux moteur lit.
        seuillage_utile: Seuillage,
    }

    fn marque(gris: &GrayImage) -> Option<(f64, f64, f64, f64)> {
        let noirs: Vec<(u32, u32)> = gris.enumerate_pixels().filter(|(_, _, p)| p.0[0] < 80).map(|(x, y, _)| (x, y)).collect();
        let x0 = noirs.iter().map(|p| p.0).min()?;
        let y0 = noirs.iter().map(|p| p.1).min()?;
        let x1 = noirs.iter().map(|p| p.0).max()? + 1;
        let y1 = noirs.iter().map(|p| p.1).max()? + 1;
        Some((x0 as f64, y0 as f64, (x1 - x0) as f64, (y1 - y0) as f64))
    }

    impl MoteurBrut for Faux {
        fn lire_brut(&self, gris: &GrayImage, seuillage: Seuillage) -> Resultat<Vec<MotBrut>> {
            self.lectures.fetch_add(1, Ordering::SeqCst);
            let Some((x, y, l, h)) = marque(gris) else { return Ok(vec![]) };
            let mot = |texte: &str, x: f64, y: f64, l: f64, h: f64, confiance: f32, ligne: u32| MotBrut {
                texte: texte.into(),
                x,
                y,
                l,
                h,
                confiance: Some(confiance),
                bloc: 0,
                ligne,
            };
            let en_haut_a_gauche = x + l / 2.0 < gris.width() as f64 / 2.0 && y + h / 2.0 < gris.height() as f64 / 2.0;
            // La marque est plus large que haute quand la page est droite.
            if !en_haut_a_gauche || l < 2.0 * h || seuillage != self.seuillage_utile {
                return Ok((0..15).map(|i| mot("x~", 5.0 * i as f64, 0.0, 4.0, 4.0, 12.0, 0)).collect());
            }
            let mut mots = vec![mot("Marchetti", x, y, l, h, 95.0, 0)];
            mots.extend((1..12).map(|i| mot("mot", x + 2.0 * l, y + 3.0 * h * i as f64, l, h, 90.0, i)));
            Ok(mots)
        }
    }

    fn faux(seuillage_utile: Seuillage) -> Faux {
        Faux {
            lectures: AtomicUsize::new(0),
            seuillage_utile,
        }
    }

    /// Page 400 x 600 avec une marque 60 x 12 en (40, 50).
    fn page() -> GrayImage {
        let mut g = GrayImage::from_pixel(400, 600, Luma([255]));
        for y in 50..62 {
            for x in 40..100 {
                g.put_pixel(x, y, Luma([0]));
            }
        }
        g
    }

    fn couvre(l: &LectureImage, attendu: (f64, f64, f64, f64), tolerance: f64) {
        let b = l.mots[0].quad.englobante();
        let (x, y, larg, haut) = attendu;
        assert!(
            (b.x - x).abs() <= tolerance && (b.y - y).abs() <= tolerance && (b.x_max() - (x + larg)).abs() <= tolerance && (b.y_max() - (y + haut)).abs() <= tolerance,
            "boîte {b:?}, attendue {attendu:?}"
        );
    }

    #[test]
    fn page_droite_lue_une_fois() {
        let m = faux(Seuillage::Otsu);
        let l = lire_avec(&m, &DynamicImage::ImageLuma8(page()), &OptionsOcr::default()).unwrap();
        assert_eq!(m.lectures.load(Ordering::SeqCst), 1);
        assert_eq!((l.orientation, l.inclinaison_degres, l.mots.len()), (Orientation::Deg0, 0.0, 12));
        assert_eq!((l.largeur, l.hauteur), (400, 600));
        couvre(&l, (40.0, 50.0, 60.0, 12.0), 0.01);
    }

    #[test]
    fn page_tournee_retrouvee_et_boites_ramenees() {
        for (tourner, attendue) in [
            (Orientation::Deg90, Orientation::Deg270),
            (Orientation::Deg180, Orientation::Deg180),
            (Orientation::Deg270, Orientation::Deg90),
        ] {
            let (recue, _) = orienter(&page(), tourner);
            let ou = marque(&recue).unwrap();
            let l = lire_avec(&faux(Seuillage::Otsu), &DynamicImage::ImageLuma8(recue.clone()), &OptionsOcr::default()).unwrap();
            assert_eq!(l.orientation, attendue, "page tournée de {tourner:?}");
            assert_eq!((l.largeur, l.hauteur), recue.dimensions());
            // La boîte du premier mot est dans le repère de l'image REÇUE.
            couvre(&l, ou, 0.01);
        }
    }

    /// Faux moteur à la manière de Tesseract : il lit aussi le texte qui descend (page tournée
    /// de 90° dans le sens horaire), et rend alors des boîtes hautes et étroites.
    struct LitAussiVertical {
        lectures: AtomicUsize,
    }

    impl MoteurBrut for LitAussiVertical {
        fn lire_brut(&self, gris: &GrayImage, _: Seuillage) -> Resultat<Vec<MotBrut>> {
            self.lectures.fetch_add(1, Ordering::SeqCst);
            let Some((x, y, l, h)) = marque(gris) else { return Ok(vec![]) };
            let mot = |texte: &str, x: f64, y: f64, l: f64, h: f64, ligne: u32| MotBrut {
                texte: texte.into(),
                x,
                y,
                l,
                h,
                confiance: Some(90.0),
                bloc: 0,
                ligne,
            };
            let (cx, cy) = (x + l / 2.0, y + h / 2.0);
            let (lg, ht) = (gris.width() as f64, gris.height() as f64);
            if l > 2.0 * h && cx < lg / 2.0 && cy < ht / 2.0 {
                // Page droite.
                let mut mots = vec![mot("Marchetti", x, y, l, h, 0)];
                mots.extend((1..12).map(|i| mot("mot", x + 2.0 * l, y + 3.0 * h * i as f64, l, h, i)));
                Ok(mots)
            } else if h > 2.0 * l && cx > lg / 2.0 && cy < ht / 2.0 {
                // Page tournée de 90° dans le sens horaire : la marque est en haut à droite.
                let mut mots = vec![mot("Marchetti", x, y, l, h, 0)];
                mots.extend((1..12).map(|i| mot("mot", x - 3.0 * l * i as f64, y + 2.0 * h, l, h, i)));
                Ok(mots)
            } else {
                Ok(vec![])
            }
        }
    }

    #[test]
    fn texte_qui_descend_relu_droit() {
        let (recue, _) = orienter(&page(), Orientation::Deg90);
        let ou = marque(&recue).unwrap();
        let m = LitAussiVertical { lectures: AtomicUsize::new(0) };
        let l = lire_avec(&m, &DynamicImage::ImageLuma8(recue.clone()), &OptionsOcr::default()).unwrap();
        // 1 lecture verticale, puis 1 lecture droite après 3 quarts de tour.
        assert_eq!(m.lectures.load(Ordering::SeqCst), 2);
        assert_eq!(l.orientation, Orientation::Deg270);
        couvre(&l, ou, 0.01);

        // Sans recherche d'orientation, la lecture verticale est gardée, avec le bon sens de lecture.
        let options = OptionsOcr {
            chercher_orientation: false,
            ..OptionsOcr::default()
        };
        let l = lire_avec(&m, &DynamicImage::ImageLuma8(recue), &options).unwrap();
        assert_eq!(l.orientation, Orientation::Deg0);
        couvre(&l, ou, 0.01);
        let q = l.mots[0].quad;
        // Du coin 0 au coin 1 : vers le bas.
        assert!((q.points[1].x - q.points[0].x).abs() < 1e-9 && q.points[1].y > q.points[0].y);
        assert_eq!(crate::juger_lecture(&l, &options), Ok(()));
    }

    #[test]
    fn sans_recherche_d_orientation_la_lecture_reste_mauvaise() {
        let (recue, _) = orienter(&page(), Orientation::Deg90);
        let options = OptionsOcr {
            chercher_orientation: false,
            ..OptionsOcr::default()
        };
        let l = lire_avec(&faux(Seuillage::Otsu), &DynamicImage::ImageLuma8(recue), &options).unwrap();
        assert_eq!(l.orientation, Orientation::Deg0);
        // La lecture n'est pas vide, et le juge la refuse.
        assert!(crate::juger_lecture(&l, &options).is_err());
    }

    #[test]
    fn page_penchee_redressee() {
        // Page avec des lignes (pour la mesure de pente) et la marque, penchée de 5°.
        let mut droite = crate::redressement::tests::page_de_lignes(400, 600);
        // Lignes en gris moyen : le faux moteur ne prend que le noir pour sa marque.
        for p in droite.pixels_mut() {
            if p.0[0] < 128 {
                p.0[0] = 140;
            }
        }
        for y in 0..75 {
            for x in 0..400 {
                droite.put_pixel(x, y, Luma([255]));
            }
        }
        for y in 50..62 {
            for x in 40..100 {
                droite.put_pixel(x, y, Luma([0]));
            }
        }
        let (penchee, vers_droite) = redresser(&droite, -5.0);
        let l = lire_avec(&faux(Seuillage::Otsu), &DynamicImage::ImageLuma8(penchee.clone()), &OptionsOcr::default()).unwrap();
        assert_eq!(l.orientation, Orientation::Deg0);
        assert!((l.inclinaison_degres - 5.0).abs() <= 0.3, "{}", l.inclinaison_degres);
        // Le quadrilatère du premier mot est penché, dans le repère de l'image reçue.
        let q = l.mots[0].quad;
        let pente = ((q.points[1].y - q.points[0].y) / (q.points[1].x - q.points[0].x)).atan().to_degrees();
        assert!((pente - 5.0).abs() <= 0.3, "pente du mot {pente}");
        // Son centre revient sur le centre de la marque de la page droite.
        let (cx, cy) = (q.points.iter().map(|p| p.x).sum::<f64>() / 4.0, q.points.iter().map(|p| p.y).sum::<f64>() / 4.0);
        // `vers_droite` va de l'image penchée vers la page droite.
        let (x, y) = vers_droite.appliquer(cx, cy);
        assert!((x - 70.0).abs() < 3.0 && (y - 56.0).abs() < 3.0, "({x}, {y})");
    }

    #[test]
    fn autre_seuillage_si_rien_n_est_lu() {
        let m = faux(Seuillage::Sauvola);
        let l = lire_avec(&m, &DynamicImage::ImageLuma8(page()), &OptionsOcr::default()).unwrap();
        assert_eq!(l.mots.len(), 12);
        assert!(m.lectures.load(Ordering::SeqCst) > 4);
    }

    #[test]
    fn toutes_les_lectures_gardent_orientation_et_repere() {
        // Faux moteur qui lit avec Sauvola seulement : 1 lecture utile, 2 lectures de bruit.
        let (recue, _) = orienter(&page(), Orientation::Deg180);
        let ou = marque(&recue).unwrap();
        let l = lire_toutes_avec(&faux(Seuillage::Sauvola), &DynamicImage::ImageLuma8(recue), &OptionsOcr::default(), true).unwrap();
        // 3 seuillages, plus 1 lecture sans la masse noire (la marque du faux moteur en est une).
        assert_eq!(l.len(), 4);
        assert!(l.iter().all(|x| x.orientation == Orientation::Deg180));
        assert_eq!((l[0].mots.len(), l[1].mots.len(), l[2].mots.len(), l[3].mots.len()), (12, 15, 15, 0));
        couvre(&l[0], ou, 0.01);
        assert_eq!(lire_toutes_avec(&faux(Seuillage::Otsu), &DynamicImage::ImageLuma8(GrayImage::new(3, 3)), &OptionsOcr::default(), true).unwrap().len(), 1);
    }

    #[test]
    fn image_minuscule_ou_vide() {
        let m = faux(Seuillage::Otsu);
        let l = lire_avec(&m, &DynamicImage::ImageLuma8(GrayImage::new(5, 300)), &OptionsOcr::default()).unwrap();
        assert!(l.mots.is_empty());
        assert_eq!(m.lectures.load(Ordering::SeqCst), 0);
        let blanc = DynamicImage::ImageLuma8(GrayImage::from_pixel(100, 100, Luma([255])));
        assert!(lire_avec(&m, &blanc, &OptionsOcr::default()).unwrap().mots.is_empty());
    }

    #[test]
    fn erreur_du_moteur_remontee() {
        struct Casse;
        impl MoteurBrut for Casse {
            fn lire_brut(&self, _: &GrayImage, _: Seuillage) -> Resultat<Vec<MotBrut>> {
                Err(Erreur::ocr("moteur en panne"))
            }
        }
        let r = lire_avec(&Casse, &DynamicImage::ImageLuma8(page()), &OptionsOcr::default());
        assert!(matches!(r, Err(Erreur::Ocr { .. })), "{r:?}");
    }
}
