//! Images incorporées : lecture par l'OCR injecté, noircissement des mots qui portent une valeur,
//! contrôle par une nouvelle lecture, pavé neutre en dernier recours.
//!
//! L'image d'origine est remplacée dans le paquet, jamais recouverte. Elle est toujours ré-encodée :
//! ses métadonnées (EXIF, blocs de texte PNG) partent.

use crate::motifs::{caviarder_flux, Morceau, Moteur, ValeurMoteur};
use crate::partie::Etat;
use image::{DynamicImage, ImageFormat, ImageReader, Rgba, RgbaImage};
use noyau::{Boite, Erreur, GenreZone, Intervalle, LectureImage, ModeImages, Resultat, ValeurACaviarder, Zone};
use ocr::LecteurOcr;
use std::io::Cursor;

pub(crate) fn decoder(donnees: &[u8]) -> Result<(DynamicImage, ImageFormat), String> {
    let lecteur = ImageReader::new(Cursor::new(donnees)).with_guessed_format().map_err(|e| e.to_string())?;
    let format = lecteur.format().ok_or("format d'image inconnu")?;
    let image = lecteur.decode().map_err(|e| format!("décodage impossible : {e}"))?;
    Ok((image, format))
}

fn encoder(img: &RgbaImage, format: ImageFormat) -> Resultat<Vec<u8>> {
    let mut o = Vec::new();
    let d = DynamicImage::ImageRgba8(img.clone());
    let d = if format == ImageFormat::Jpeg {
        DynamicImage::ImageRgb8(d.to_rgb8())
    } else {
        d
    };
    d.write_to(&mut Cursor::new(&mut o), format)
        .map_err(|e| Erreur::interne(format!("encodage d'une image : {e}")))?;
    Ok(o)
}

/// Pavé neutre : fond gris clair, bord et croix sombres. Il montre qu'une image a été retirée.
fn pave_neutre(w: u32, h: u32) -> RgbaImage {
    let mut img = RgbaImage::from_pixel(w.max(1), h.max(1), Rgba([225, 225, 225, 255]));
    let sombre = Rgba([90, 90, 90, 255]);
    let (w, h) = (img.width(), img.height());
    for x in 0..w {
        for y in 0..h {
            let bord = x < 3 || y < 3 || x + 3 >= w || y + 3 >= h;
            let dy = (x as u64 * h as u64 / w as u64) as i64;
            let diag = (y as i64 - dy).abs() <= 1 || (y as i64 - (h as i64 - 1 - dy)).abs() <= 1;
            if bord || diag {
                img.put_pixel(x, y, sombre);
            }
        }
    }
    img
}

/// Noircit des boîtes (pixels noirs opaques). Une boîte qui dépasse de l'image est rognée.
pub(crate) fn noircir(img: &mut RgbaImage, boites: &[Boite]) {
    let (w, h) = (img.width() as f64, img.height() as f64);
    for b in boites {
        let (x0, y0) = (b.x.floor().clamp(0.0, w) as u32, b.y.floor().clamp(0.0, h) as u32);
        let (x1, y1) = (b.x_max().ceil().clamp(0.0, w) as u32, b.y_max().ceil().clamp(0.0, h) as u32);
        for y in y0..y1 {
            for x in x0..x1 {
                img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            }
        }
    }
}

/// Zone d'une image : son texte lu par l'OCR, avec la boîte de chaque mot.
pub(crate) fn lire_zone(nom: &str, donnees: &[u8], ocr: Option<&dyn LecteurOcr>) -> Zone {
    let illisible = |raison: String| Zone::illisible(nom, GenreZone::Image, raison).avec_partie(nom);
    let image = match decoder(donnees) {
        Ok((image, _)) => image,
        Err(e) => return illisible(format!("image illisible : {e}")),
    };
    let Some(ocr) = ocr else {
        return illisible("OCR absent : le texte de l'image n'est pas lu".to_string());
    };
    match ocr.lire(&image) {
        Ok(lecture) => {
            // Une image incorporée sans mot lu est acceptée (logo, photo) : le moteur avertit.
            if let Err(raison) = ocr.juger(&lecture, &image, false) {
                return illisible(raison);
            }
            let (texte, boites) = lecture.texte_et_boites(None);
            Zone::lue(nom, GenreZone::Image, texte)
                .avec_partie(nom)
                .avec_boites(boites)
                .avec_ocr(lecture.confiance_moyenne())
        }
        Err(e) => illisible(e.to_string()),
    }
}

/// Mots de la lecture qui portent une valeur : (rangs des mots, rangs des valeurs trouvées).
/// La recherche plie le texte avec la tolérance d'OCR (o / 0, l / 1...) et traverse les mots voisins.
fn mots_a_noircir(lecture: &LectureImage, m: &Moteur) -> (Vec<usize>, Vec<usize>) {
    let mut textes: Vec<String> = lecture.mots.iter().map(|x| x.texte.clone()).collect();
    let mut ordre = Vec::with_capacity(textes.len() * 2);
    for i in 0..textes.len() {
        ordre.push(Morceau::T(i));
        ordre.push(Morceau::V(' '));
    }
    let bilan = caviarder_flux(m, &mut textes, &ordre, true, false);
    let mut mots = bilan.touches;
    mots.sort_unstable();
    (mots, bilan.poses.into_iter().map(|p| p.0).collect())
}

/// Boîte à noircir pour un mot : sa boîte englobante, avec une marge.
fn boite_du_mot(lecture: &LectureImage, rang: usize) -> Boite {
    let b = lecture.mots[rang].quad.englobante();
    b.dilatee((b.hauteur / 5.0).max(3.0))
}

/// Une détection à noircir à sa position dans le texte lu de l'image.
pub(crate) struct DetectionImage {
    pub debut: usize,
    pub fin: usize,
    pub attendu: String,
    pub valeur: ValeurMoteur,
}

pub(crate) struct ConsigneImage<'a> {
    pub mode: ModeImages,
    pub tours_max: u8,
    pub moteur: &'a Moteur,
    /// Les mêmes valeurs, pour la recherche de la crate `ocr` (approchée, par bloc, mots penchés).
    pub valeurs: Vec<ValeurACaviarder>,
    /// Pavés demandés, en pixels de l'image.
    pub paves: Vec<Boite>,
    pub detections: Vec<DetectionImage>,
    /// L'utilisateur demande de couvrir toute l'image.
    pub couvrir: bool,
}

pub(crate) enum ResultatImage {
    Remplacee(Vec<u8>),
    /// L'image reste telle quelle, avec la raison.
    NonTraitee(String),
}

/// Traite une image du paquet.
pub(crate) fn traiter(nom: &str, donnees: &[u8], c: &ConsigneImage, ocr: Option<&dyn LecteurOcr>, etat: &mut Etat) -> Resultat<ResultatImage> {
    let (image, format) = match decoder(donnees) {
        Ok(x) => x,
        Err(e) if c.couvrir => {
            return Err(Erreur::demande(format!(
                "{nom} : image illisible ({e}). Elle ne peut pas être couverte : retirez-la."
            )))
        }
        Err(e) => return Ok(ResultatImage::NonTraitee(format!("image illisible : {e}"))),
    };
    let (w, h) = (image.width(), image.height());
    if c.couvrir || c.mode == ModeImages::Pave {
        return Ok(ResultatImage::Remplacee(encoder(&pave_neutre(w, h), format)?));
    }
    let Some(ocr) = ocr else {
        if !c.detections.is_empty() {
            return Err(Erreur::ocr(format!("{nom} : une détection vise cette image, mais l'OCR est absent")));
        }
        return Ok(ResultatImage::NonTraitee("OCR absent : image non lue".to_string()));
    };
    let mut rgba = image.to_rgba8();
    let mut noirci = false;
    /// Boîtes des valeurs trouvées dans une lecture, par les deux recherches, et valeurs à noter.
    fn fouiller(lecture: &LectureImage, c: &ConsigneImage) -> (Vec<Boite>, Vec<ValeurMoteur>) {
        let (mots, valeurs) = mots_a_noircir(lecture, c.moteur);
        let mut notes: Vec<ValeurMoteur> = valeurs.into_iter().map(|v| c.moteur.valeurs[v].clone()).collect();
        let mut boites: Vec<Boite> = mots.iter().map(|i| boite_du_mot(lecture, *i)).collect();
        for x in ocr::chercher_valeurs(lecture, &c.valeurs) {
            if x.mots.iter().all(|i| mots.contains(i)) {
                continue; // déjà trouvée par la recherche locale
            }
            boites.extend(x.boites);
            notes.push(match x.valeur.and_then(|v| c.valeurs.get(v)) {
                Some(v) => ValeurMoteur::nouvelle(v.categorie, v.jeton),
                None => ValeurMoteur::nouvelle(noyau::Categorie::Autre, None),
            });
        }
        (boites, notes)
    }
    for tour in 0..c.tours_max.max(1) {
        // Premier tour : l'image telle que l'extraction l'a lue. Ensuite : toutes les lectures de l'image noircie.
        let lectures = if tour == 0 {
            ocr.lire(&image).map(|l| vec![l])
        } else {
            ocr.lire_toutes(&DynamicImage::ImageRgba8(rgba.clone()))
        };
        let lectures = match lectures {
            Ok(l) => l,
            Err(e) if !noirci => return Ok(ResultatImage::NonTraitee(e.to_string())),
            Err(e) => return Err(e),
        };
        let mut boites: Vec<Boite> = Vec::new();
        if tour == 0 {
            let lecture = &lectures[0];
            if let Err(raison) = ocr.juger(lecture, &image, false) {
                return Ok(ResultatImage::NonTraitee(raison));
            }
            boites.extend(c.paves.iter().copied());
            if !c.detections.is_empty() {
                let (texte, places) = lecture.texte_et_boites(None);
                for d in &c.detections {
                    let lu = Intervalle { debut: d.debut, fin: d.fin }
                        .extrait(&texte)
                        .map_err(|e| Erreur::position(format!("zone {nom} : {e}")))?;
                    if lu != d.attendu {
                        return Err(Erreur::position(format!(
                            "zone {nom} : le texte lu à {}..{} n'est pas la valeur annoncée",
                            d.debut, d.fin
                        )));
                    }
                    let touchees: Vec<usize> = places
                        .iter()
                        .enumerate()
                        .filter(|(_, b)| b.debut < d.fin && d.debut < b.fin)
                        .map(|(i, _)| i)
                        .collect();
                    if touchees.is_empty() {
                        return Err(Erreur::position(format!(
                            "zone {nom} : la détection {}..{} ne couvre aucun mot",
                            d.debut, d.fin
                        )));
                    }
                    boites.extend(touchees.into_iter().map(|i| boite_du_mot(lecture, i)));
                    etat.noter(nom, GenreZone::Image, nom, &d.valeur);
                }
            }
        }
        for lecture in &lectures {
            let (b, notes) = fouiller(lecture, c);
            boites.extend(b);
            if tour == 0 {
                for v in &notes {
                    etat.noter(nom, GenreZone::Image, nom, v);
                }
            }
        }
        if boites.is_empty() {
            return Ok(ResultatImage::Remplacee(encoder(&rgba, format)?));
        }
        noircir(&mut rgba, &boites);
        noirci = true;
    }
    // Dernière lecture : l'image noircie au dernier tour doit être relue avant d'être gardée.
    let reste = match ocr.lire_toutes(&DynamicImage::ImageRgba8(rgba.clone())) {
        Ok(l) => l.iter().any(|l| !fouiller(l, c).0.is_empty()),
        Err(_) => true,
    };
    if !reste {
        return Ok(ResultatImage::Remplacee(encoder(&rgba, format)?));
    }
    etat.avertissements.push(format!(
        "{nom} : l'OCR lit encore une valeur après {} tours de noircissement. L'image est remplacée par un pavé neutre.",
        c.tours_max.max(1)
    ));
    Ok(ResultatImage::Remplacee(encoder(&pave_neutre(w, h), format)?))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::motifs::tests::moteur;
    use noyau::{MotLu, Orientation};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Faux lecteur : un mot est « lu » tant que le centre de sa boîte n'est pas noir.
    pub(crate) struct FauxOcr {
        pub mots: Vec<(&'static str, Boite)>,
        pub lectures: AtomicUsize,
        /// Vrai : le lecteur lit les mots même noircis (pour forcer le pavé).
        pub tetu: bool,
    }

    impl FauxOcr {
        pub(crate) fn nouveau(mots: Vec<(&'static str, Boite)>) -> FauxOcr {
            FauxOcr {
                mots,
                lectures: AtomicUsize::new(0),
                tetu: false,
            }
        }
    }

    impl LecteurOcr for FauxOcr {
        fn nom(&self) -> &str {
            "faux lecteur"
        }
        fn lire(&self, image: &DynamicImage) -> Resultat<LectureImage> {
            self.lectures.fetch_add(1, Ordering::SeqCst);
            let rgba = image.to_rgba8();
            let mots = self
                .mots
                .iter()
                .filter(|(_, b)| self.tetu || rgba.get_pixel((b.x + b.largeur / 2.0) as u32, (b.y + b.hauteur / 2.0) as u32).0 != [0, 0, 0, 255])
                .map(|(t, b)| MotLu {
                    texte: t.to_string(),
                    quad: (*b).into(),
                    confiance: Some(90.0),
                    bloc: 0,
                    ligne: 0,
                })
                .collect();
            Ok(LectureImage {
                largeur: image.width(),
                hauteur: image.height(),
                mots,
                orientation: Orientation::Deg0,
                inclinaison_degres: 0.0,
            })
        }
    }

    pub(crate) fn png_blanc(w: u32, h: u32) -> Vec<u8> {
        encoder(&RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255])), ImageFormat::Png).unwrap()
    }

    pub(crate) fn mots_de_test() -> Vec<(&'static str, Boite)> {
        vec![
            ("Mme", Boite::nouvelle(10.0, 10.0, 30.0, 12.0)),
            ("Cami11e", Boite::nouvelle(50.0, 10.0, 50.0, 12.0)),
            ("Lefèvre", Boite::nouvelle(110.0, 10.0, 50.0, 12.0)),
            ("responsable", Boite::nouvelle(10.0, 40.0, 80.0, 12.0)),
        ]
    }

    fn consigne(m: &Moteur) -> ConsigneImage<'_> {
        ConsigneImage {
            mode: ModeImages::Ocr,
            tours_max: 4,
            moteur: m,
            valeurs: vec![],
            paves: vec![],
            detections: vec![],
            couvrir: false,
        }
    }

    fn noir(octets: &[u8], x: u32, y: u32) -> bool {
        decoder(octets).unwrap().0.to_rgba8().get_pixel(x, y).0 == [0, 0, 0, 255]
    }

    #[test]
    fn mots_noircis_et_relus() {
        let m = moteur();
        let ocr = FauxOcr::nouveau(mots_de_test());
        let mut etat = Etat::default();
        let ResultatImage::Remplacee(o) = traiter("word/media/image1.png", &png_blanc(200, 60), &consigne(&m), Some(&ocr), &mut etat).unwrap() else {
            panic!("image non traitée")
        };
        // « Cami11e Lefèvre » est lu avec une erreur d'OCR : les deux mots sont noircis, les autres restent
        assert!(noir(&o, 75, 16) && noir(&o, 135, 16));
        assert!(!noir(&o, 25, 16) && !noir(&o, 50, 46));
        // 2 lectures : la première trouve la valeur, la seconde ne trouve plus rien
        assert_eq!(ocr.lectures.load(Ordering::SeqCst), 2);
        let faits = etat.remplacements_faits();
        assert_eq!((faits.len(), faits[0].genre, faits[0].nombre), (1, GenreZone::Image, 1));
    }

    #[test]
    fn pave_si_l_ocr_lit_encore() {
        let m = moteur();
        let mut ocr = FauxOcr::nouveau(mots_de_test());
        ocr.tetu = true;
        let mut etat = Etat::default();
        let ResultatImage::Remplacee(o) = traiter("i.png", &png_blanc(200, 60), &consigne(&m), Some(&ocr), &mut etat).unwrap() else {
            panic!()
        };
        let img = decoder(&o).unwrap().0.to_rgba8();
        assert_eq!(img.get_pixel(100, 5).0, [225, 225, 225, 255]);
        assert_eq!(etat.avertissements.len(), 1);
        assert_eq!(ocr.lectures.load(Ordering::SeqCst), 5);
    }

    #[test]
    fn mode_pave_et_ocr_absent() {
        let m = moteur();
        let mut c = consigne(&m);
        let mut etat = Etat::default();
        assert!(matches!(
            traiter("i.png", &png_blanc(50, 50), &c, None, &mut etat).unwrap(),
            ResultatImage::NonTraitee(_)
        ));
        assert!(matches!(
            traiter("i.png", b"pas une image", &c, None, &mut etat).unwrap(),
            ResultatImage::NonTraitee(_)
        ));
        c.mode = ModeImages::Pave;
        let ResultatImage::Remplacee(o) = traiter("i.png", &png_blanc(50, 50), &c, None, &mut etat).unwrap() else {
            panic!()
        };
        assert_eq!(decoder(&o).unwrap().0.to_rgba8().get_pixel(25, 10).0, [225, 225, 225, 255]);
        c.couvrir = true;
        assert!(matches!(
            traiter("i.png", b"pas une image", &c, None, &mut etat),
            Err(Erreur::DemandeInvalide { .. })
        ));
    }

    #[test]
    fn paves_et_detection_par_position() {
        let vide: Vec<&noyau::ValeurACaviarder> = vec![];
        let m = Moteur::nouveau(&vide);
        let ocr = FauxOcr::nouveau(mots_de_test());
        let zone = lire_zone("i.png", &png_blanc(200, 60), Some(&ocr));
        assert_eq!(zone.texte, "Mme Cami11e Lefèvre responsable");
        assert_eq!((zone.boites.len(), zone.origine), (4, noyau::OrigineTexte::Ocr));
        let debut = zone.texte.find("responsable").unwrap();
        let mut c = consigne(&m);
        c.paves.push(Boite::nouvelle(0.0, 50.0, 5.0, 500.0));
        c.detections.push(DetectionImage {
            debut,
            fin: zone.texte.len(),
            attendu: "responsable".into(),
            valeur: ValeurMoteur::nouvelle(noyau::Categorie::Autre, None),
        });
        let mut etat = Etat::default();
        let ResultatImage::Remplacee(o) = traiter("i.png", &png_blanc(200, 60), &c, Some(&ocr), &mut etat).unwrap() else {
            panic!()
        };
        assert!(noir(&o, 50, 46) && noir(&o, 2, 55) && !noir(&o, 75, 16));
        c.detections[0].attendu = "autre".into();
        assert!(matches!(
            traiter("i.png", &png_blanc(200, 60), &c, Some(&ocr), &mut etat),
            Err(Erreur::PositionInvalide { .. })
        ));
    }

    #[test]
    fn zone_illisible_sans_ocr() {
        let z = lire_zone("i.png", &png_blanc(10, 10), None);
        assert!(!z.est_lue() && z.genre == GenreZone::Image);
        let z = lire_zone("i.png", b"xx", Some(&FauxOcr::nouveau(vec![])));
        assert!(!z.est_lue());
    }
}
