//! Contrôle de sortie indépendant.
//!
//! Le contrôle relit le fichier écrit par un autre chemin que le caviardage. Il fait trois lectures :
//! 1. [`fouiller_octets`] : les octets du fichier, décodés de toutes les façons connues ;
//! 2. [`relire_par_rendu`] : chaque page PDF rendue EN ENTIER puis lue par l'OCR ; chaque image
//!    d'un DOCX lue par l'OCR ;
//! 3. [`inventorier`] : la liste de ce que le contrôle n'a pas pu lire.
//!
//! [`controler`] fait les trois et réunit les résultats.
//!
//! Règles de la crate :
//! - Elle dépend de `noyau` et de `ocr`. Elle n'appelle NI `pdf` NI `docx`, ni `lopdf`, ni `quick-xml`.
//!   PDF : octets bruts, `flate2`, `hayro-syntax` et rendu `hayro`. DOCX : `zip`, puis les octets.
//! - Toute partie que le contrôle ne sait pas lire va dans `parties_non_lues`. Elle bloque l'export.
//! - Le nom d'une partie qui porte une valeur n'est jamais écrit dans un message.
//!
//! Limites connues :
//! - La lecture 2 partage Tesseract avec le caviardage des scans. Un mot que Tesseract ne lit ni
//!   avant ni après échappe aux deux.
//! - PDF : une image présente dans le fichier mais que la page ne montre pas n'est pas lue par l'OCR.
//! - PDF : un texte écrit avec une police à codage propre n'est pas lisible dans les octets ;
//!   seule la lecture 2 le voit.
//! - DOCX : le contrôle ne met pas le document en page. Le texte est cherché dans les octets ;
//!   seules les images passent par l'OCR.
//! - Une valeur de moins de 3 lettres ou chiffres n'est pas cherchée.

mod docx;
mod octets;
mod pdf;
mod recherche;

use noyau::{Erreur, FormatDocument, Fuite, LectureControle, PartieNonLue, Resultat, ResultatControle, ValeurACaviarder};
pub use ocr::LecteurOcr;
use ocr::{DynamicImage, RegleRecherche};
use recherche::{Chercheur, Niveau, TextePlie};

/// Fait les trois lectures du fichier de sortie et réunit les résultats.
///
/// - `valeurs` : toutes les valeurs qui devaient disparaître (`DemandeCaviardage::toutes_les_valeurs`).
/// - Si `ocr` vaut `None`, la lecture 2 ne tourne pas et `rendu_ocr_fait` vaut `false` :
///   la règle de blocage refuse alors l'export.
/// - Erreur seulement si le fichier entier est illisible (PDF sans en-tête, archive ZIP illisible).
pub fn controler(octets: &[u8], format: FormatDocument, valeurs: &[ValeurACaviarder], ocr: Option<&dyn LecteurOcr>) -> Resultat<ResultatControle> {
    let mut resultat = ResultatControle {
        fuites: fouiller_octets(octets, format, valeurs)?,
        parties_non_lues: inventorier(octets, format)?,
        ..Default::default()
    };
    if let Some(lecteur) = ocr {
        let relecture = relire_par_rendu(octets, format, valeurs, lecteur)?;
        resultat.fuites.extend(relecture.fuites);
        for p in relecture.non_lues {
            if !resultat.parties_non_lues.contains(&p) {
                resultat.parties_non_lues.push(p);
            }
        }
        resultat.pages_relues = relecture.pages_relues;
        resultat.images_relues = relecture.images_relues;
        resultat.rendu_ocr_fait = true;
    }
    Ok(resultat)
}

fn verifier_pdf(octets: &[u8]) -> Resultat<()> {
    if FormatDocument::depuis_octets(octets) == Some(FormatDocument::Pdf) {
        Ok(())
    } else {
        Err(Erreur::illisible("contrôle : le fichier de sortie n'est pas un PDF"))
    }
}

fn fuites_de(valeurs: &[ValeurACaviarder], trouvees: Vec<(String, Vec<usize>)>) -> Vec<Fuite> {
    let mut fuites = Vec::new();
    for (emplacement, rangs) in trouvees {
        for r in rangs {
            fuites.push(Fuite {
                categorie: Some(valeurs[r].categorie),
                valeur: valeurs[r].valeur.clone(),
                lecture: LectureControle::Octets,
                emplacement: emplacement.clone(),
                approchee: false,
            });
        }
    }
    fuites
}

/// Lecture 1 : fouille des octets.
///
/// PDF :
/// - chaque objet du fichier brut, même hors de la table des objets (ancienne révision) ;
/// - chaque flux décompressé (tous les filtres) ; les flux d'objets et les métadonnées XMP ;
/// - chaînes `( )` avec codes en octal, chaînes hexadécimales, UTF-16, UTF-8 ; chaînes des
///   opérateurs `Tj` et `TJ` recollées ; noms d'objets (`/Nom`, codes `#xx`) ; adresses (`%xx`).
///
/// DOCX :
/// - le NOM de chaque partie de l'archive ; les octets bruts de l'archive ; ses commentaires ;
/// - chaque partie XML : texte brut (attributs, cibles des relations, entités décodées), puis
///   texte recollé sans les balises ;
/// - chaque contenu en base64 d'une partie XML, décodé ;
/// - chaque partie binaire (formes longues seulement : 8 lettres ou chiffres au moins).
///
/// Une forme de moins de 8 lettres ou chiffres doit commencer et finir sur une limite de mot.
/// Une fuite trouvée ici porte `approchee = false`.
pub fn fouiller_octets(octets: &[u8], format: FormatDocument, valeurs: &[ValeurACaviarder]) -> Resultat<Vec<Fuite>> {
    let chercheur = Chercheur::nouveau(valeurs);
    match format {
        FormatDocument::Pdf => {
            verifier_pdf(octets)?;
            if chercheur.est_vide() {
                return Ok(Vec::new());
            }
            let analyse = pdf::analyser(octets);
            Ok(fuites_de(valeurs, pdf::fouiller_unites(&chercheur, &analyse.unites)))
        }
        FormatDocument::Docx => Ok(fuites_de(valeurs, docx::analyser(octets, &chercheur)?.fuites)),
    }
}

/// Résultat de la lecture 2.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RelectureRendu {
    pub fuites: Vec<Fuite>,
    pub pages_relues: u32,
    pub images_relues: u32,
    /// Pages ou images que l'OCR n'a pas pu relire.
    pub non_lues: Vec<PartieNonLue>,
}

/// Cherche les valeurs dans les lectures d'une image et ajoute les fuites.
fn fouiller_image(
    image: &DynamicImage,
    emplacement: &str,
    valeurs: &[ValeurACaviarder],
    chercheur: &Chercheur,
    lecteur: &dyn LecteurOcr,
    sortie: &mut RelectureRendu,
) -> bool {
    let lectures = match lecteur.lire_toutes(image) {
        Ok(l) => l,
        Err(e) => {
            sortie.non_lues.push(PartieNonLue {
                partie: emplacement.to_string(),
                raison: format!("l'OCR a échoué ({e})"),
            });
            return false;
        }
    };
    // par valeur : Some(false) = lecture exacte, Some(true) = lecture approchée
    let mut etat: Vec<Option<bool>> = vec![None; valeurs.len()];
    for lecture in &lectures {
        // recherche du contrôle : exacte, sur le texte lu
        let (texte, _) = lecture.texte_et_boites(None);
        let mut trouvees = vec![false; valeurs.len()];
        chercheur.chercher(&TextePlie::nouveau(&texte), Niveau::Texte, &mut trouvees);
        for (r, t) in trouvees.iter().enumerate() {
            if *t {
                etat[r] = Some(false);
            }
        }
        // recherche de la crate `ocr` : approchée, bloc par bloc, suites de chiffres
        for c in ocr::chercher_valeurs(lecture, valeurs) {
            let Some(r) = c.valeur else { continue };
            let approchee = c.regle != RegleRecherche::Exacte;
            etat[r] = match etat[r] {
                Some(false) => Some(false),
                _ => Some(approchee),
            };
        }
    }
    for (r, e) in etat.iter().enumerate() {
        if let Some(approchee) = e {
            sortie.fuites.push(Fuite {
                categorie: Some(valeurs[r].categorie),
                valeur: valeurs[r].valeur.clone(),
                lecture: LectureControle::RenduOcr,
                emplacement: emplacement.to_string(),
                approchee: *approchee,
            });
        }
    }
    true
}

/// Lecture 2 : rendu puis OCR.
///
/// - PDF : chaque page est rendue en entier par hayro, à 200 points par pouce, puis lue par
///   toutes les lectures de l'OCR ([`LecteurOcr::lire_toutes`]). Le rendu ne dépend pas de la façon
///   dont le texte est écrit dans le fichier : police, tracés, images en morceaux, masques.
/// - DOCX : chaque image de l'archive est lue par l'OCR, quelle que soit son extension, et aussi
///   chaque image encodée en base64 dans une partie XML.
/// - Une valeur est cherchée de deux façons : exacte (recherche du contrôle) et approchée
///   ([`ocr::chercher_valeurs`]). Une fuite trouvée seulement par la seconde porte `approchee = true`.
/// - Une page non rendue, une image non décodée ou un échec de l'OCR vont dans `non_lues`.
pub fn relire_par_rendu(octets: &[u8], format: FormatDocument, valeurs: &[ValeurACaviarder], ocr: &dyn LecteurOcr) -> Resultat<RelectureRendu> {
    let chercheur = Chercheur::nouveau(valeurs);
    let mut sortie = RelectureRendu::default();
    match format {
        FormatDocument::Pdf => {
            verifier_pdf(octets)?;
            let mut non_rendues = Vec::new();
            let mut lues = 0u32;
            let mut relecture = RelectureRendu::default();
            pdf::rendre_pages(octets, &mut non_rendues, |numero, image| {
                if fouiller_image(image, &format!("page {numero}"), valeurs, &chercheur, ocr, &mut relecture) {
                    lues += 1;
                }
            });
            sortie = relecture;
            sortie.pages_relues = lues;
            sortie.non_lues.extend(non_rendues);
        }
        FormatDocument::Docx => {
            // avec les valeurs : le nom d'une partie qui porte une valeur n'est pas écrit dans l'emplacement
            let images = docx::analyser(octets, &chercheur)?.images;
            for im in images {
                match image::load_from_memory(&im.octets) {
                    Ok(img) => {
                        if fouiller_image(&img, &im.emplacement, valeurs, &chercheur, ocr, &mut sortie) {
                            sortie.images_relues += 1;
                        }
                    }
                    Err(e) => sortie.non_lues.push(PartieNonLue {
                        partie: im.emplacement,
                        raison: format!("image que le contrôle n'a pas pu décoder ({e})"),
                    }),
                }
            }
        }
    }
    Ok(sortie)
}

/// Lecture 3 : inventaire des parties que le contrôle ne sait pas lire.
///
/// - DOCX : archive incorporée (classeur, document), objet OLE, image EMF ou WMF, PDF ou RTF
///   incorporé, document MIME, partie binaire de genre inconnu, contenu base64 qui est un de ces
///   conteneurs. Le genre vient des octets de la partie, pas de son extension.
/// - PDF : fichier que le contrôle n'a pas pu ouvrir, PDF chiffré, PDF sans page, pièce jointe,
///   flux qu'aucun des deux chemins n'a pu décoder.
///
/// Les pages non rendues et les images non décodées sont listées par [`relire_par_rendu`].
pub fn inventorier(octets: &[u8], format: FormatDocument) -> Resultat<Vec<PartieNonLue>> {
    match format {
        FormatDocument::Pdf => {
            verifier_pdf(octets)?;
            Ok(pdf::analyser(octets).non_lues)
        }
        FormatDocument::Docx => Ok(docx::analyser(octets, &Chercheur::nouveau(&[]))?.non_lues),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docx::tests::archive;
    use noyau::{Boite, Categorie, LectureImage, MotLu, Orientation};

    /// Faux lecteur : rend des mots fixes pour toute image.
    struct FauxOcr(Vec<&'static str>);

    impl LecteurOcr for FauxOcr {
        fn nom(&self) -> &str {
            "faux"
        }
        fn lire(&self, image: &DynamicImage) -> Resultat<LectureImage> {
            let mots = self
                .0
                .iter()
                .enumerate()
                .map(|(i, t)| MotLu {
                    texte: t.to_string(),
                    quad: Boite::nouvelle(10.0 + 120.0 * i as f64, 10.0, 100.0, 20.0).into(),
                    confiance: Some(95.0),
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

    struct OcrEnPanne;
    impl LecteurOcr for OcrEnPanne {
        fn nom(&self) -> &str {
            "en panne"
        }
        fn lire(&self, _: &DynamicImage) -> Resultat<LectureImage> {
            Err(Erreur::ocr("moteur absent"))
        }
    }

    fn valeurs(v: &[&str]) -> Vec<ValeurACaviarder> {
        v.iter().map(|s| ValeurACaviarder::nouvelle(Categorie::Nom, *s)).collect()
    }

    fn png(largeur: u32, hauteur: u32) -> Vec<u8> {
        let img = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(largeur, hauteur, image::Luma([255])));
        let mut sortie = std::io::Cursor::new(Vec::new());
        img.write_to(&mut sortie, image::ImageFormat::Png).unwrap();
        sortie.into_inner()
    }

    /// Un PDF d'une page, écrit à la main : un flux de contenu en clair, une police standard.
    fn pdf_simple(contenu: &str, info: &str) -> Vec<u8> {
        let mut o: Vec<u8> = b"%PDF-1.4\n".to_vec();
        let mut places = Vec::new();
        let corps = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{contenu}\nendstream", contenu.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
            info.to_string(),
        ];
        for (i, c) in corps.iter().enumerate() {
            places.push(o.len());
            o.extend_from_slice(format!("{} 0 obj\n{c}\nendobj\n", i + 1).as_bytes());
        }
        let table = o.len();
        o.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", corps.len() + 1).as_bytes());
        for p in &places {
            o.extend_from_slice(format!("{p:010} 00000 n \n").as_bytes());
        }
        o.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{table}\n%%EOF\n", corps.len() + 1).as_bytes());
        o
    }

    #[test]
    fn pdf_fuites_dans_le_contenu_et_dans_les_informations() {
        let pdf = pdf_simple(
            "BT /F1 12 Tf 72 720 Td [(Mme Z\\351phy) -10 (rine Valcourt)] TJ ET",
            "<< /Author (Barnabe Quintrec) /Producer (essai) >>",
        );
        let v = valeurs(&["Zéphyrine Valcourt", "Barnabé Quintrec", "Absent Dufichier"]);
        let fuites = fouiller_octets(&pdf, FormatDocument::Pdf, &v).unwrap();
        assert!(fuites.iter().any(|f| f.valeur == "Zéphyrine Valcourt" && f.emplacement.starts_with("objet 4")), "{fuites:?}");
        assert!(fuites.iter().any(|f| f.valeur == "Barnabé Quintrec" && f.emplacement.contains("/Info")), "{fuites:?}");
        assert!(fuites.iter().all(|f| f.valeur != "Absent Dufichier" && !f.approchee && f.lecture == LectureControle::Octets));
        assert!(inventorier(&pdf, FormatDocument::Pdf).unwrap().is_empty());
    }

    #[test]
    fn pdf_relu_par_rendu() {
        let pdf = pdf_simple("BT /F1 12 Tf 72 720 Td (Bonjour) Tj ET", "<< /Producer (essai) >>");
        let v = valeurs(&["Barnabé Quintrec", "Zéphyrine Valcourt"]);
        // le faux lecteur « voit » un nom sur la page : lecture exacte, puis lecture approchée
        let r = relire_par_rendu(&pdf, FormatDocument::Pdf, &v, &FauxOcr(vec!["M.", "Barnabé", "Quintrec", "Zéphyrime", "Valcourt"])).unwrap();
        assert_eq!((r.pages_relues, r.images_relues), (1, 0));
        assert!(r.non_lues.is_empty());
        let exacte = r.fuites.iter().find(|f| f.valeur == "Barnabé Quintrec").expect("nom lu");
        assert_eq!((exacte.emplacement.as_str(), exacte.approchee, exacte.lecture), ("page 1", false, LectureControle::RenduOcr));
        let approchee = r.fuites.iter().find(|f| f.valeur == "Zéphyrine Valcourt").expect("nom lu avec une erreur");
        assert!(approchee.approchee);
        // contrôle complet : sans OCR, il est incomplet
        let c = controler(&pdf, FormatDocument::Pdf, &v, None).unwrap();
        assert!(!c.rendu_ocr_fait && !c.est_propre());
        let c = controler(&pdf, FormatDocument::Pdf, &v, Some(&FauxOcr(vec!["Bonjour"]))).unwrap();
        assert!(c.est_propre(), "{c:?}");
        assert_eq!(c.pages_relues, 1);
        // l'OCR en panne : la page n'est pas relue
        let c = controler(&pdf, FormatDocument::Pdf, &v, Some(&OcrEnPanne)).unwrap();
        assert_eq!(c.pages_relues, 0);
        assert_eq!(c.parties_non_lues.len(), 1);
        assert_eq!(c.parties_non_lues[0].partie, "page 1");
    }

    #[test]
    fn pdf_pas_un_pdf() {
        assert!(controler(b"bonjour", FormatDocument::Pdf, &[], None).is_err());
        // un PDF sans structure : ouvert par aucun des deux chemins, tout est à l'inventaire
        let c = controler(b"%PDF-1.7\nrien", FormatDocument::Pdf, &[], Some(&FauxOcr(vec![]))).unwrap();
        assert!(!c.parties_non_lues.is_empty());
    }

    #[test]
    fn docx_images_et_base64() {
        let b64 = {
            // image PNG encodée à la main en base64
            const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let d = png(120, 40);
            let mut s = String::new();
            for p in d.chunks(3) {
                let n = (u32::from(p[0]) << 16) | (u32::from(*p.get(1).unwrap_or(&0)) << 8) | u32::from(*p.get(2).unwrap_or(&0));
                s.push(T[(n >> 18) as usize & 63] as char);
                s.push(T[(n >> 12) as usize & 63] as char);
                s.push(if p.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
                s.push(if p.len() > 2 { T[n as usize & 63] as char } else { '=' });
            }
            s
        };
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg"><image href="data:image/png;base64,{b64}"/></svg>"#);
        let z = archive(&[
            ("word/document.xml", b"<w:document/>"),
            ("word/media/image1.png", &png(200, 80)),
            ("word/media/dessin.svg", svg.as_bytes()),
            ("word/media/image2.jpg", b"\xFF\xD8\xFF image abimee"),
        ]);
        let v = valeurs(&["Barnabé Quintrec"]);
        let r = relire_par_rendu(&z, FormatDocument::Docx, &v, &FauxOcr(vec!["Barnabe", "Quintrec"])).unwrap();
        assert_eq!((r.pages_relues, r.images_relues), (0, 2), "l'image de l'archive et l'image du SVG");
        assert_eq!(r.fuites.len(), 2);
        assert_eq!(r.fuites[0].emplacement, "partie « word/media/image1.png »");
        assert!(r.fuites[1].emplacement.contains("dessin.svg") && r.fuites[1].emplacement.contains("base64"));
        assert_eq!(r.non_lues.len(), 1, "l'image abîmée n'est pas un succès muet");
        assert!(r.non_lues[0].partie.contains("image2.jpg"));
        let c = controler(&z, FormatDocument::Docx, &v, Some(&FauxOcr(vec!["rien"]))).unwrap();
        assert!(c.fuites.is_empty());
        assert_eq!(c.images_relues, 2);
        assert!(!c.est_propre(), "une image non décodée bloque");
    }

    #[test]
    fn docx_propre() {
        let z = archive(&[
            ("[Content_Types].xml", b"<Types/>"),
            ("word/document.xml", "<w:document><w:body><w:p><w:r><w:t>Dossier de [NOM_1].</w:t></w:r></w:p></w:body></w:document>".as_bytes()),
        ]);
        let c = controler(&z, FormatDocument::Docx, &valeurs(&["Barnabé Quintrec"]), Some(&FauxOcr(vec![]))).unwrap();
        assert!(c.est_propre(), "{c:?}");
    }
}
