//! OCR : lit les mots d'une image, avec boîtes et confiance.
//!
//! Porté de `spikes/ocr` (Tesseract statique, recherche approchée, suites de chiffres).
//!
//! Règles de la crate :
//! - Elle dépend de `noyau` seulement, parmi les crates du workspace.
//! - Les boîtes rendues sont dans le repère de l'image REÇUE, même si la lecture a tourné
//!   ou redressé l'image.
//! - Un échec muet est interdit (risque 1). Après [`LecteurOcr::lire`], l'appelant passe la
//!   lecture à [`juger_lecture_avec_image`] (ou à [`juger_lecture`]). Un refus rend la zone
//!   `Illisible` et bloque l'export.
//!
//! Fonction Cargo `tesseract` : lie Tesseract et Leptonica en statique, modèle français dans
//! le binaire. Elle est coupée par défaut. Sans elle, [`Tesseract::nouveau`] rend une erreur.
//! Le fichier `README.md` de la crate donne les variables d'environnement de la compilation.
//!
//! Parcours type :
//! ```ignore
//! let ocr = ocr::Tesseract::nouveau(ocr::OptionsOcr::default())?;
//! let lecture = ocr.lire(&image)?;
//! if let Err(raison) = ocr::juger_lecture_avec_image(&lecture, &image, ocr.options()) {
//!     // zone illisible : l'export se bloque
//! }
//! for c in ocr::chercher_valeurs(&lecture, &valeurs) {
//!     ocr::noircir(&mut image, &c.boites);
//! }
//! ```

// Sans la fonction `tesseract`, la chaîne de lecture ne sert qu'aux tests.
#![cfg_attr(not(feature = "tesseract"), allow(dead_code))]

mod lecture;
mod moteur;
mod recherche;
mod redressement;

pub use image::DynamicImage;
use lecture::Bilan;
use noyau::{Boite, LectureImage, Quad, Resultat, ValeurACaviarder};

/// Part de pixels d'encre à partir de laquelle une image « porte quelque chose ».
pub const PART_ENCRE_MIN: f32 = 0.001;

/// Réglages d'un lecteur OCR. Fixés à la création du lecteur.
#[derive(Clone, Debug, PartialEq)]
pub struct OptionsOcr {
    /// Langue Tesseract. `fra` par défaut.
    pub langue: String,
    /// Lire l'image dans les 4 orientations et garder la meilleure (risque 1).
    pub chercher_orientation: bool,
    /// Redresser une image penchée avant la lecture.
    pub redresser: bool,
    /// Résolution de l'image, si elle est connue.
    pub dpi: Option<u32>,
    /// Confiance moyenne (0 à 100) sous laquelle [`juger_lecture`] refuse la lecture.
    pub confiance_minimale: f32,
}

impl Default for OptionsOcr {
    fn default() -> OptionsOcr {
        OptionsOcr {
            langue: "fra".to_string(),
            chercher_orientation: true,
            redresser: true,
            dpi: None,
            confiance_minimale: 60.0,
        }
    }
}

/// Un moteur d'OCR. Les crates `pdf`, `docx` et `controle` reçoivent un `&dyn LecteurOcr`.
/// Un test peut fournir un faux lecteur.
pub trait LecteurOcr: Send + Sync {
    /// Nom du moteur, pour le rapport (`tesseract 5.5.5 fra`).
    fn nom(&self) -> &str;

    /// Lit les mots de l'image.
    ///
    /// - Cherche l'orientation et redresse l'image si les options le demandent.
    /// - Rend les mots dans l'ordre du moteur : bloc, ligne, puis position dans la ligne.
    /// - Rend les boîtes en pixels de l'image reçue.
    /// - Erreur [`noyau::Erreur::Ocr`] si le moteur échoue. Une image sans texte n'est pas une erreur.
    fn lire(&self, image: &DynamicImage) -> Resultat<LectureImage>;

    /// Lit l'image de plusieurs façons, pour une recherche qui ne doit rien manquer
    /// (contrôle de sortie, tour de vérification après noircissement).
    ///
    /// La première lecture est celle de [`LecteurOcr::lire`]. Les suivantes relisent la même
    /// image avec d'autres réglages du moteur. Chaque lecture se fouille à part avec
    /// [`chercher_valeurs`] : leurs mots ne se mélangent pas.
    ///
    /// Raison : sur une page à fond gris ou couverte de pavés noirs, aucun réglage de
    /// Tesseract ne lit toute la page (mesuré : 0, 118 et 82 mots selon le seuillage).
    ///
    /// Par défaut : la seule lecture de `lire`.
    fn lire_toutes(&self, image: &DynamicImage) -> Resultat<Vec<LectureImage>> {
        Ok(vec![self.lire(image)?])
    }

    /// Juge une lecture de ce lecteur avec ses propres réglages. `Err(raison)` : la zone est
    /// `Illisible` et bloque l'export.
    ///
    /// Les crates `pdf` et `docx` appellent cette méthode : elles ne connaissent pas les
    /// réglages du lecteur.
    ///
    /// - `page_entiere` vrai (scan, page rendue) : une lecture sans mot est refusée si l'image
    ///   porte de l'encre ([`juger_lecture_avec_image`]).
    /// - `page_entiere` faux (image incorporée) : seule la confiance moyenne décide. Une lecture
    ///   sans mot est acceptée : un logo ou une photo n'a pas de texte ; l'appelant avertit
    ///   l'utilisateur (risque 15).
    ///
    /// Par défaut : réglages par défaut ([`OptionsOcr::default`]).
    fn juger(&self, lecture: &LectureImage, image: &DynamicImage, page_entiere: bool) -> Result<(), String> {
        juger_avec(lecture, image, page_entiere, &OptionsOcr::default())
    }
}

/// Jugement commun d'une lecture : voir [`LecteurOcr::juger`].
pub fn juger_avec(lecture: &LectureImage, image: &DynamicImage, page_entiere: bool, options: &OptionsOcr) -> Result<(), String> {
    if page_entiere {
        return juger_lecture_avec_image(lecture, image, options);
    }
    // Une image incorporée peut porter 1 ou 2 mots (tampon, signature tapée) : la règle des
    // « 3 mots sûrs » d'une page ne vaut pas ici. Seule la confiance moyenne décide.
    match lecture.confiance_moyenne() {
        Some(c) if c < options.confiance_minimale => Err(format!(
            "lecture OCR peu sûre : confiance {c:.0} sur 100 en moyenne, {:.0} demandé",
            options.confiance_minimale
        )),
        _ => Ok(()),
    }
}

/// Tesseract lié en statique, modèle français dans le binaire.
pub struct Tesseract {
    options: OptionsOcr,
    #[cfg(feature = "tesseract")]
    moteur: moteur::tess::MoteurTesseract,
}

impl Tesseract {
    /// Prépare le moteur. Erreur [`noyau::Erreur::Ocr`] si la fonction Cargo `tesseract`
    /// est coupée ou si le modèle de langue manque.
    #[cfg(feature = "tesseract")]
    pub fn nouveau(options: OptionsOcr) -> Resultat<Tesseract> {
        let moteur = moteur::tess::MoteurTesseract::nouveau(&options)?;
        Ok(Tesseract { options, moteur })
    }

    /// Prépare le moteur. Erreur [`noyau::Erreur::Ocr`] si la fonction Cargo `tesseract`
    /// est coupée ou si le modèle de langue manque.
    #[cfg(not(feature = "tesseract"))]
    pub fn nouveau(options: OptionsOcr) -> Resultat<Tesseract> {
        let _ = options;
        Err(noyau::Erreur::ocr(
            "OCR absent de ce binaire : la crate `ocr` est compilée sans la fonction `tesseract`",
        ))
    }

    /// Les réglages du lecteur.
    pub fn options(&self) -> &OptionsOcr {
        &self.options
    }
}

impl LecteurOcr for Tesseract {
    #[cfg(feature = "tesseract")]
    fn nom(&self) -> &str {
        &self.moteur.nom
    }

    #[cfg(feature = "tesseract")]
    fn lire(&self, image: &DynamicImage) -> Resultat<LectureImage> {
        lecture::lire_avec(&self.moteur, image, &self.options)
    }

    #[cfg(feature = "tesseract")]
    fn lire_toutes(&self, image: &DynamicImage) -> Resultat<Vec<LectureImage>> {
        lecture::lire_toutes_avec(&self.moteur, image, &self.options, true)
    }

    fn juger(&self, lecture: &LectureImage, image: &DynamicImage, page_entiere: bool) -> Result<(), String> {
        juger_avec(lecture, image, page_entiere, &self.options)
    }

    #[cfg(not(feature = "tesseract"))]
    fn nom(&self) -> &str {
        "tesseract (absent)"
    }

    #[cfg(not(feature = "tesseract"))]
    fn lire(&self, _image: &DynamicImage) -> Resultat<LectureImage> {
        // Inatteignable : sans la fonction `tesseract`, `nouveau` ne rend jamais de lecteur.
        Err(noyau::Erreur::ocr("OCR absent de ce binaire"))
    }
}

/// Juge si une lecture est assez sûre pour servir au caviardage.
///
/// `Err(raison)` : la zone doit devenir `Illisible { raison }` et bloquer l'export.
///
/// Règles, sur les mots qui portent une lettre ou un chiffre :
/// - 3 mots sûrs au moins (confiance 60 ou plus, 2 lettres ou chiffres au moins) ;
/// - 40 % de mots sûrs au moins ;
/// - confiance moyenne au moins égale à `options.confiance_minimale`.
///
/// Une lecture SANS AUCUN MOT est acceptée ici : cette fonction ne voit pas l'image, donc
/// elle ne sépare pas une image vide d'une image illisible. Pour une page ou une image
/// entière, appeler [`juger_lecture_avec_image`].
///
/// Ces seuils sont généraux. Ils n'ont vu aucun vrai scan.
pub fn juger_lecture(lecture: &LectureImage, options: &OptionsOcr) -> Result<(), String> {
    let b = Bilan::de(lecture.mots.iter().map(|m| (m.texte.as_str(), m.confiance)));
    if lecture.mots.is_empty() {
        return Ok(());
    }
    let orientation = if options.chercher_orientation { "orientation non trouvée ou " } else { "" };
    if !b.acceptable() {
        return Err(format!(
            "lecture OCR trop peu sûre ({orientation}image illisible) : {} mot(s) sûr(s) sur {} lu(s)",
            b.surs, b.vus
        ));
    }
    if b.confiance_moyenne() < options.confiance_minimale {
        return Err(format!(
            "confiance OCR trop basse : {:.0} sur 100 en moyenne, {:.0} demandé ({} mot(s) sûr(s) sur {})",
            b.confiance_moyenne(),
            options.confiance_minimale,
            b.surs,
            b.vus
        ));
    }
    Ok(())
}

/// Comme [`juger_lecture`], avec l'image lue : refuse aussi une image qui porte de l'encre
/// et où l'OCR ne lit aucun mot.
///
/// Une photo, un logo ou une écriture à la main sont donc refusés : l'OCR ne prouve pas
/// qu'ils sont sans texte (risque 15). L'utilisateur retire ou couvre la zone.
pub fn juger_lecture_avec_image(lecture: &LectureImage, image: &DynamicImage, options: &OptionsOcr) -> Result<(), String> {
    juger_lecture(lecture, options)?;
    if lecture.mots.is_empty() {
        let encre = part_encre(image);
        if encre >= PART_ENCRE_MIN {
            return Err(format!("aucun mot lu par l'OCR, alors que l'image porte de l'encre ({:.1} % des pixels)", 100.0 * encre));
        }
    }
    Ok(())
}

/// Part des pixels qui s'écartent du gris du fond, de 0 à 1. Une page blanche rend 0.
pub fn part_encre(image: &DynamicImage) -> f32 {
    redressement::part_encre_gris(&redressement::en_gris(image))
}

/// Règle qui a trouvé une valeur dans les mots lus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegleRecherche {
    /// Égalité après pliage.
    Exacte,
    /// Distance d'édition bornée, sosies chiffre / lettre tolérés.
    Approchee,
    /// Suite de chiffres : extension, identifiant à clé valide, ou proche d'un identifiant connu.
    SuiteDeChiffres,
}

/// Une valeur retrouvée dans les mots d'une lecture.
#[derive(Clone, Debug, PartialEq)]
pub struct CorrespondanceOcr {
    /// Rang de la valeur dans la liste reçue. `None` pour une suite de chiffres sans valeur connue.
    pub valeur: Option<usize>,
    /// Rangs des mots de la lecture à noircir.
    pub mots: Vec<usize>,
    pub regle: RegleRecherche,
    /// Distance d'édition entre la valeur et le texte lu. 0 pour une lecture exacte.
    pub distance: usize,
    /// Boîtes à noircir, en pixels de l'image reçue : les mots, les espaces entre eux,
    /// et une marge si la lecture est approchée.
    /// Un mot penché donne plusieurs boîtes droites en escalier.
    pub boites: Vec<Boite>,
}

/// Repère de lecture d'une image : les lignes de texte y sont horizontales.
struct RepereLecture {
    cos: f64,
    sin: f64,
}

impl RepereLecture {
    /// Direction moyenne des mots : du coin 0 au coin 1 de chaque quadrilatère.
    fn de(lecture: &LectureImage) -> RepereLecture {
        let (mut sx, mut sy) = (0.0, 0.0);
        for m in &lecture.mots {
            let (a, b) = (m.quad.points[0], m.quad.points[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let n = (dx * dx + dy * dy).sqrt();
            if n > 0.0 {
                sx += dx / n;
                sy += dy / n;
            }
        }
        let n = (sx * sx + sy * sy).sqrt();
        if n > 0.0 {
            RepereLecture { cos: sx / n, sin: sy / n }
        } else {
            RepereLecture { cos: 1.0, sin: 0.0 }
        }
    }

    fn vers_lecture(&self, x: f64, y: f64) -> (f64, f64) {
        (x * self.cos + y * self.sin, -x * self.sin + y * self.cos)
    }

    fn vers_image(&self, u: f64, v: f64) -> (f64, f64) {
        (u * self.cos - v * self.sin, u * self.sin + v * self.cos)
    }

    /// Boîte droite d'un mot dans le repère de lecture.
    fn boite(&self, quad: &Quad) -> Boite {
        Quad::nouveau(quad.coins().map(|(x, y)| self.vers_lecture(x, y))).englobante()
    }

    /// Quadrilatère, dans l'image, d'une boîte droite du repère de lecture.
    fn quad(&self, b: &Boite) -> Quad {
        Quad::nouveau(Quad::depuis_boite(b).coins().map(|(u, v)| self.vers_image(u, v)))
    }
}

/// Couvre un quadrilatère avec des boîtes droites.
/// Un quadrilatère droit donne 1 boîte. Un quadrilatère penché est coupé en tranches, pour
/// que le pavé ne déborde pas de plus d'un quart de sa hauteur sur les lignes voisines.
fn boites_du_quad(q: &Quad) -> Vec<Boite> {
    let p = q.points;
    let long = (p[1].x - p[0].x, p[1].y - p[0].y);
    let court = (p[3].x - p[0].x, p[3].y - p[0].y);
    let derive = long.0.abs().min(long.1.abs());
    let epaisseur = (court.0 * court.0 + court.1 * court.1).sqrt().max(1.0);
    let tranches = ((derive / (0.25 * epaisseur)).ceil() as usize).clamp(1, 64);
    (0..tranches)
        .map(|k| {
            let (t0, t1) = (k as f64 / tranches as f64, (k + 1) as f64 / tranches as f64);
            let a = (p[0].x + long.0 * t0, p[0].y + long.1 * t0);
            let b = (p[0].x + long.0 * t1, p[0].y + long.1 * t1);
            Quad::nouveau([a, b, (b.0 + court.0, b.1 + court.1), (a.0 + court.0, a.1 + court.1)]).englobante()
        })
        .collect()
}

/// Cherche les valeurs dans les mots lus : recherche exacte, puis approchée, puis règle des
/// suites de chiffres. La recherche se fait bloc par bloc (risque 14).
///
/// Les blocs sont refaits ici à partir de la place des mots : une ligne du lecteur est coupée
/// à chaque grand vide, et les morceaux placés l'un sous l'autre forment un bloc.
/// Les champs `bloc` et `ligne` de [`noyau::MotLu`] gardent le découpage du moteur.
///
/// Chaque mot à noircir reçoit une marge de 18 % de sa hauteur (2 pixels au moins).
pub fn chercher_valeurs(lecture: &LectureImage, valeurs: &[ValeurACaviarder]) -> Vec<CorrespondanceOcr> {
    let repere = RepereLecture::de(lecture);
    let mots: Vec<recherche::MotR> = lecture
        .mots
        .iter()
        .map(|m| {
            let b = repere.boite(&m.quad);
            recherche::MotR {
                texte: m.texte.clone(),
                x: b.x,
                y: b.y,
                l: b.largeur,
                h: b.hauteur,
                ligne: m.ligne,
            }
        })
        .collect();
    let formes: Vec<Vec<String>> = valeurs.iter().map(|v| v.formes().map(str::to_string).collect()).collect();
    let cadre = Boite::nouvelle(0.0, 0.0, lecture.largeur as f64, lecture.hauteur as f64);
    recherche::choisir(&mots, &formes)
        .into_iter()
        .map(|d| {
            let mut droites: Vec<Boite> = d
                .mots
                .iter()
                .map(|&i| {
                    let m = &mots[i];
                    Boite::nouvelle(m.x, m.y, m.l, m.h).dilatee((0.18 * m.h).max(2.0))
                })
                .collect();
            droites.extend(d.zones.iter().map(|(x, y, l, h)| Boite::nouvelle(*x, *y, *l, *h)));
            let boites = droites
                .iter()
                .filter(|b| !b.est_vide())
                .flat_map(|b| boites_du_quad(&repere.quad(b)))
                .filter_map(|b| b.intersection(&cadre))
                .collect();
            CorrespondanceOcr {
                valeur: d.valeur,
                mots: d.mots,
                regle: d.regle,
                distance: d.distance,
                boites,
            }
        })
        .collect()
}

/// Mesure de la lecture d'une écriture : meilleure place dans les mots lus, sans tolérance.
#[derive(Clone, Debug, PartialEq)]
pub struct MesureLecture {
    /// Nombre d'erreurs de caractère (lettres et chiffres seulement, sans accent ni casse).
    pub distance: usize,
    /// Nombre de lettres et de chiffres de l'écriture cherchée.
    pub longueur: usize,
    /// Texte lu à cette place, plié.
    pub lu: String,
    /// Nombre d'erreurs que la recherche approchée tolère pour cette écriture.
    pub tolerance: usize,
}

/// Mesure comment une écriture a été lue (outil de mesure, pas de décision).
/// `None` si la lecture est vide ou si l'écriture n'a ni lettre ni chiffre.
pub fn mesurer_lecture(lecture: &LectureImage, forme: &str) -> Option<MesureLecture> {
    let motif = recherche::normaliser(forme);
    let cars: Vec<char> = lecture.mots.iter().flat_map(|m| recherche::normaliser(&m.texte)).collect();
    let t = recherche::meilleure(&motif, &cars, false)?;
    Some(MesureLecture {
        distance: t.distance,
        longueur: motif.len(),
        lu: cars[t.debut..t.fin].iter().collect(),
        tolerance: recherche::seuil(&motif),
    })
}

/// Noircit des boîtes dans l'image (pixels noirs opaques). Les boîtes sont en pixels de l'image.
///
/// Une boîte qui dépasse de l'image est coupée au bord. Une image 16 bits ou à virgule passe
/// en 8 bits : ses pixels hors boîtes gardent leur valeur arrondie.
pub fn noircir(image: &mut DynamicImage, boites: &[Boite]) {
    let (l, h) = (image.width() as f64, image.height() as f64);
    let rectangles: Vec<(u32, u32, u32, u32)> = boites
        .iter()
        .filter_map(|b| {
            let (x0, y0) = (b.x.floor().clamp(0.0, l), b.y.floor().clamp(0.0, h));
            let (x1, y1) = (b.x_max().ceil().clamp(0.0, l), b.y_max().ceil().clamp(0.0, h));
            (x1 > x0 && y1 > y0).then_some((x0 as u32, y0 as u32, x1 as u32, y1 as u32))
        })
        .collect();
    if rectangles.is_empty() {
        return;
    }
    macro_rules! peindre {
        ($tampon:expr, $noir:expr) => {
            for (x0, y0, x1, y1) in &rectangles {
                for y in *y0..*y1 {
                    for x in *x0..*x1 {
                        $tampon.put_pixel(x, y, $noir);
                    }
                }
            }
        };
    }
    match image {
        DynamicImage::ImageLuma8(t) => peindre!(t, image::Luma([0])),
        DynamicImage::ImageLumaA8(t) => peindre!(t, image::LumaA([0, 255])),
        DynamicImage::ImageRgb8(t) => peindre!(t, image::Rgb([0, 0, 0])),
        DynamicImage::ImageRgba8(t) => peindre!(t, image::Rgba([0, 0, 0, 255])),
        autre => {
            let mut t = autre.to_rgba8();
            peindre!(t, image::Rgba([0, 0, 0, 255]));
            *autre = DynamicImage::ImageRgba8(t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyau::{Categorie, MotLu, Orientation};

    fn mot(texte: &str, x: f64, y: f64, confiance: f32, ligne: u32) -> MotLu {
        MotLu {
            texte: texte.into(),
            quad: Boite::nouvelle(x, y, 10.0 * texte.chars().count() as f64, 20.0).into(),
            confiance: Some(confiance),
            bloc: 0,
            ligne,
        }
    }

    fn lecture(mots: Vec<MotLu>) -> LectureImage {
        LectureImage {
            largeur: 1000,
            hauteur: 400,
            mots,
            orientation: Orientation::Deg0,
            inclinaison_degres: 0.0,
        }
    }

    #[test]
    fn sans_la_fonction_tesseract_le_lecteur_dit_pourquoi() {
        if cfg!(not(feature = "tesseract")) {
            let e = Tesseract::nouveau(OptionsOcr::default()).err().unwrap();
            assert!(matches!(e, noyau::Erreur::Ocr { .. }));
        }
    }

    #[cfg(feature = "tesseract")]
    #[test]
    fn tesseract_statique_page_blanche() {
        let lecteur = Tesseract::nouveau(OptionsOcr::default()).expect("modèle français dans le binaire");
        assert!(lecteur.nom().starts_with("tesseract ") && lecteur.nom().ends_with(" fra"), "{}", lecteur.nom());
        let blanche = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(400, 300, image::Luma([255])));
        let l = lecteur.lire(&blanche).unwrap();
        assert!(l.mots.is_empty());
        assert_eq!(juger_lecture_avec_image(&l, &blanche, lecteur.options()), Ok(()));
        assert_eq!(lecteur.lire_toutes(&blanche).unwrap().len(), 3);
        let inconnue = OptionsOcr {
            langue: "zzz".into(),
            ..OptionsOcr::default()
        };
        assert!(matches!(Tesseract::nouveau(inconnue), Err(noyau::Erreur::Ocr { .. })));
    }

    #[test]
    fn jugement() {
        let o = OptionsOcr::default();
        let bons: Vec<MotLu> = (0..8).map(|i| mot("Bonjour", 80.0 * i as f64, 0.0, 92.0, 0)).collect();
        assert_eq!(juger_lecture(&lecture(bons.clone()), &o), Ok(()));

        // Page tournée lue sans recherche d'orientation : beaucoup de mots, aucun sûr.
        let bruit: Vec<MotLu> = (0..40).map(|i| mot("x|", 20.0 * i as f64, 0.0, 18.0, 0)).collect();
        let raison = juger_lecture(&lecture(bruit.clone()), &o).unwrap_err();
        assert!(raison.contains("0 mot(s) sûr(s) sur 40"), "{raison}");

        // Assez de mots sûrs, mais confiance moyenne sous le seuil demandé.
        let mut moyens = bons.clone();
        moyens.extend((0..10).map(|i| mot("flou", 50.0 * i as f64, 40.0, 25.0, 1)));
        assert!(juger_lecture(&lecture(moyens.clone()), &o).unwrap_err().contains("confiance OCR trop basse"));
        let large = OptionsOcr {
            confiance_minimale: 40.0,
            ..OptionsOcr::default()
        };
        assert_eq!(juger_lecture(&lecture(moyens), &large), Ok(()));

        // 2 mots sûrs seulement : la lecture ne prouve rien.
        assert!(juger_lecture(&lecture(bons[..2].to_vec()), &o).is_err());
        // Les signes sans lettre ni chiffre ne comptent pas.
        let mut avec_traits = bons;
        avec_traits.extend((0..30).map(|i| mot("|", 10.0 * i as f64, 80.0, 5.0, 2)));
        assert_eq!(juger_lecture(&lecture(avec_traits), &o), Ok(()));
    }

    #[test]
    fn image_sans_mot() {
        let o = OptionsOcr::default();
        let vide = lecture(vec![]);
        assert_eq!(juger_lecture(&vide, &o), Ok(()));
        let blanche = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(1000, 400, image::Luma([255])));
        assert_eq!(part_encre(&blanche), 0.0);
        assert_eq!(juger_lecture_avec_image(&vide, &blanche, &o), Ok(()));
        let mut encree = blanche.clone();
        noircir(&mut encree, &[Boite::nouvelle(100.0, 100.0, 300.0, 50.0)]);
        assert!(part_encre(&encree) > PART_ENCRE_MIN);
        assert!(juger_lecture_avec_image(&vide, &encree, &o).unwrap_err().contains("aucun mot lu"));
    }

    #[test]
    fn valeurs_trouvees_et_boites() {
        let l = lecture(vec![
            mot("Madame", 100.0, 100.0, 95.0, 0),
            mot("Irène", 170.0, 100.0, 95.0, 0),
            mot("Vasseur,", 230.0, 100.0, 95.0, 0),
            mot("née", 320.0, 100.0, 95.0, 0),
        ]);
        let valeurs = [
            ValeurACaviarder::nouvelle(Categorie::Autre, "Absent du texte"),
            ValeurACaviarder::nouvelle(Categorie::Autre, "Irène VASSEUR").avec_variantes(["Mme Vasseur"]),
        ];
        let c = chercher_valeurs(&l, &valeurs);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].valeur, c[0].mots.clone(), c[0].regle, c[0].distance), (Some(1), vec![1, 2], RegleRecherche::Exacte, 0));
        // 2 mots avec leur marge, plus le vide entre eux.
        assert_eq!(c[0].boites.len(), 3);
        let marge = 0.18 * 20.0;
        let proche = |a: &Boite, b: Boite| (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6 && (a.largeur - b.largeur).abs() < 1e-6 && (a.hauteur - b.hauteur).abs() < 1e-6;
        assert!(proche(&c[0].boites[0], Boite::nouvelle(170.0, 100.0, 50.0, 20.0).dilatee(marge)), "{:?}", c[0].boites);
        assert!(proche(&c[0].boites[2], Boite::nouvelle(220.0, 100.0, 10.0, 20.0)), "{:?}", c[0].boites);

        let mut image = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(1000, 400, image::Rgb([255, 255, 255])));
        noircir(&mut image, &c[0].boites);
        let rvb = image.to_rgb8();
        assert_eq!(rvb.get_pixel(175, 110).0, [0, 0, 0]);
        assert_eq!(rvb.get_pixel(225, 110).0, [0, 0, 0]);
        assert_eq!(rvb.get_pixel(300, 110).0, [0, 0, 0]);
        // « Madame » et « née » restent.
        assert_eq!(rvb.get_pixel(130, 110).0, [255, 255, 255]);
        assert_eq!(rvb.get_pixel(330, 110).0, [255, 255, 255]);
    }

    #[test]
    fn mots_tournes_d_un_quart_de_tour() {
        // Page reçue tournée : le texte se lit de haut en bas. Coins dans l'ordre de la lecture.
        let vertical = |texte: &str, x: f64, y: f64, long: f64| MotLu {
            texte: texte.into(),
            quad: Quad::nouveau([(x + 20.0, y), (x + 20.0, y + long), (x, y + long), (x, y)]),
            confiance: Some(90.0),
            bloc: 0,
            ligne: 0,
        };
        let l = lecture(vec![vertical("Irène", 500.0, 50.0, 50.0), vertical("Vasseur", 500.0, 110.0, 70.0), vertical("ici", 500.0, 190.0, 30.0)]);
        let c = chercher_valeurs(&l, &[ValeurACaviarder::nouvelle(Categorie::Autre, "Irène Vasseur")]);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].mots, vec![0, 1]);
        let tout = noyau::geometrie::englobante_de(&c[0].boites).unwrap();
        let marge = 0.18 * 20.0;
        let attendu = Boite::nouvelle(500.0, 50.0, 20.0, 130.0).dilatee(marge);
        for (a, b) in [(tout.x, attendu.x), (tout.y, attendu.y), (tout.x_max(), attendu.x_max()), (tout.y_max(), attendu.y_max())] {
            assert!((a - b).abs() < 1e-6, "{tout:?} / {attendu:?}");
        }
    }

    #[test]
    fn mot_penche_en_escalier() {
        // Mot de 300 x 20 penché de 5° : une seule boîte droite ferait 46 de haut.
        let (s, c) = 5.0f64.to_radians().sin_cos();
        let q = Quad::nouveau([(100.0, 100.0), (100.0 + 300.0 * c, 100.0 + 300.0 * s), (100.0 + 300.0 * c - 20.0 * s, 100.0 + 300.0 * s + 20.0 * c), (100.0 - 20.0 * s, 100.0 + 20.0 * c)]);
        let b = boites_du_quad(&q);
        assert!(b.len() >= 5, "{}", b.len());
        assert!(b.iter().all(|x| x.hauteur <= 26.0), "{b:?}");
        // Les tranches couvrent tout le quadrilatère.
        let tout = noyau::geometrie::englobante_de(&b).unwrap();
        let e = q.englobante();
        assert!((tout.x - e.x).abs() < 1e-9 && (tout.y_max() - e.y_max()).abs() < 1e-9 && (tout.largeur - e.largeur).abs() < 1e-9);
        // Un quadrilatère droit reste une boîte.
        assert_eq!(boites_du_quad(&Boite::nouvelle(1.0, 2.0, 30.0, 8.0).into()), vec![Boite::nouvelle(1.0, 2.0, 30.0, 8.0)]);
    }

    #[test]
    fn noircir_coupe_au_bord_et_garde_le_type() {
        let mut gris = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(20, 10, image::Luma([200])));
        noircir(&mut gris, &[Boite::nouvelle(-5.0, -5.0, 8.5, 8.0), Boite::nouvelle(50.0, 50.0, 5.0, 5.0), Boite::nouvelle(3.0, 3.0, 0.0, 4.0)]);
        let g = gris.as_luma8().expect("le type Luma8 est gardé");
        assert_eq!((g.get_pixel(0, 0).0, g.get_pixel(3, 2).0, g.get_pixel(4, 2).0, g.get_pixel(3, 3).0), ([0], [0], [200], [200]));
        let mut seize = DynamicImage::ImageLuma16(image::ImageBuffer::from_pixel(4, 4, image::Luma([65535u16])));
        noircir(&mut seize, &[Boite::nouvelle(0.0, 0.0, 1.0, 1.0)]);
        let t = seize.to_rgba8();
        assert_eq!((t.get_pixel(0, 0).0, t.get_pixel(1, 1).0), ([0, 0, 0, 255], [255, 255, 255, 255]));
    }

    #[test]
    fn mesure() {
        let l = lecture(vec![mot("IBAN", 0.0, 0.0, 90.0, 0), mot("FR76", 50.0, 0.0, 90.0, 0), mot("3OO0", 100.0, 0.0, 90.0, 0)]);
        let m = mesurer_lecture(&l, "FR76 3000").unwrap();
        assert_eq!((m.distance, m.longueur, m.lu.as_str()), (2, 8, "fr763oo0"));
        assert_eq!(mesurer_lecture(&lecture(vec![]), "FR76"), None);
    }
}
