//! Images : décodage, noircissement des pixels, ré-encodage, rendu d'une page, lecture par l'OCR.

use crate::interprete::M;
use crate::police::{deref, nombre};
use crate::recherche::{mots_a_noircir, Aiguille};
use image::{DynamicImage, GrayImage, RgbImage};
use lopdf::{Dictionary, Document, Object, Stream};
use noyau::{Boite, Detection, Erreur, Resultat, ValeurACaviarder};
use ocr::LecteurOcr;

/// Sous cette taille (en pixels), une image n'est pas lue : elle ne peut pas porter de texte lisible.
pub const LARGEUR_MINIMALE: u32 = 80;
pub const HAUTEUR_MINIMALE: u32 = 30;

/// Taille d'une image d'après son dictionnaire.
pub fn taille(doc: &Document, s: &Stream) -> (u32, u32) {
    let lire = |k: &[u8]| s.dict.get(k).ok().map(|o| deref(doc, o)).and_then(nombre).unwrap_or(0.0).max(0.0) as u32;
    (lire(b"Width"), lire(b"Height"))
}

/// Décode une image PDF simple : JPEG, ou données 8 bits en gris ou en RVB.
/// `Err(raison)` si le format n'est pas géré.
pub fn decoder(doc: &Document, s: &Stream) -> Result<DynamicImage, String> {
    let filtres: Vec<Vec<u8>> = s.filters().ok().map(|v| v.into_iter().map(|f| f.to_vec()).collect()).unwrap_or_default();
    let (w, h) = taille(doc, s);
    if w == 0 || h == 0 {
        return Err("taille absente".to_string());
    }
    if s.dict.has(b"ImageMask") {
        return Err("masque 1 bit".to_string());
    }
    if filtres.len() == 1 && filtres[0] == b"DCTDecode" {
        let img = image::load_from_memory_with_format(&s.content, image::ImageFormat::Jpeg).map_err(|e| format!("JPEG illisible ({e})"))?;
        return Ok(match img {
            DynamicImage::ImageLuma8(_) => img,
            _ => DynamicImage::ImageRgb8(img.to_rgb8()),
        });
    }
    if let Some(f) = filtres
        .iter()
        .find(|f| !matches!(f.as_slice(), b"FlateDecode" | b"LZWDecode" | b"ASCII85Decode" | b"ASCIIHexDecode"))
    {
        return Err(format!("filtre {}", String::from_utf8_lossy(f)));
    }
    let bpc = s.dict.get(b"BitsPerComponent").ok().map(|o| deref(doc, o)).and_then(nombre).unwrap_or(0.0) as u32;
    let cs = match s.dict.get(b"ColorSpace").ok().map(|o| deref(doc, o)) {
        Some(Object::Name(n)) => n.clone(),
        _ => return Err("espace de couleur composé".to_string()),
    };
    if bpc != 8 {
        return Err(format!("{bpc} bit(s) par composante"));
    }
    let data = if filtres.is_empty() {
        s.content.clone()
    } else {
        s.decompressed_content().map_err(|e| format!("flux illisible ({e})"))?
    };
    let n = (w as usize) * (h as usize);
    let img = match cs.as_slice() {
        b"DeviceGray" if data.len() >= n => GrayImage::from_raw(w, h, data[..n].to_vec()).map(DynamicImage::ImageLuma8),
        b"DeviceRGB" if data.len() >= n * 3 => RgbImage::from_raw(w, h, data[..n * 3].to_vec()).map(DynamicImage::ImageRgb8),
        autre => return Err(format!("espace de couleur {}", String::from_utf8_lossy(autre))),
    };
    img.ok_or_else(|| "données trop courtes".to_string())
}

/// Noircit un rectangle de pixels `[x0, x1[ × [y0, y1[`.
pub fn noircir_rect(img: &mut DynamicImage, x0: i64, y0: i64, x1: i64, y1: i64) {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let (x0, y0, x1, y1) = (x0.clamp(0, w), y0.clamp(0, h), x1.clamp(0, w), y1.clamp(0, h));
    if !matches!(img, DynamicImage::ImageLuma8(_) | DynamicImage::ImageRgb8(_)) {
        *img = DynamicImage::ImageRgb8(img.to_rgb8());
    }
    match img {
        DynamicImage::ImageLuma8(g) => {
            for y in y0..y1 {
                for x in x0..x1 {
                    g.put_pixel(x as u32, y as u32, image::Luma([0]));
                }
            }
        }
        DynamicImage::ImageRgb8(g) => {
            for y in y0..y1 {
                for x in x0..x1 {
                    g.put_pixel(x as u32, y as u32, image::Rgb([0, 0, 0]));
                }
            }
        }
        _ => {}
    }
}

/// Noircit une boîte en pixels, agrandie de `marge` pixels.
pub fn noircir(img: &mut DynamicImage, b: &Boite, marge: f64) {
    noircir_rect(
        img,
        (b.x - marge).floor() as i64,
        (b.y - marge).floor() as i64,
        (b.x_max() + marge).ceil() as i64,
        (b.y_max() + marge).ceil() as i64,
    );
}

/// Encode en JPEG. Rend les octets et l'espace de couleur PDF.
pub fn encoder_jpeg(img: &DynamicImage, qualite: u8) -> Resultat<(Vec<u8>, &'static str)> {
    let mut buf = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, qualite);
    let (img, cs) = match img {
        DynamicImage::ImageLuma8(_) => (img.clone(), "DeviceGray"),
        DynamicImage::ImageRgb8(_) => (img.clone(), "DeviceRGB"),
        autre => (DynamicImage::ImageRgb8(autre.to_rgb8()), "DeviceRGB"),
    };
    img.write_with_encoder(enc).map_err(|e| Erreur::interne(format!("encodage JPEG : {e}")))?;
    Ok((buf, cs))
}

/// Flux d'une image JPEG qui remplace l'objet d'origine. Le masque `/SMask` de l'ancienne image est gardé.
pub fn flux_image(img: &DynamicImage, ancien: Option<&Dictionary>) -> Resultat<Stream> {
    let (jpeg, cs) = encoder_jpeg(img, 90)?;
    let mut d = Dictionary::new();
    d.set("Type", Object::Name(b"XObject".to_vec()));
    d.set("Subtype", Object::Name(b"Image".to_vec()));
    d.set("Width", Object::Integer(img.width() as i64));
    d.set("Height", Object::Integer(img.height() as i64));
    d.set("ColorSpace", Object::Name(cs.as_bytes().to_vec()));
    d.set("BitsPerComponent", Object::Integer(8));
    d.set("Filter", Object::Name(b"DCTDecode".to_vec()));
    if let Some(a) = ancien {
        for k in [&b"SMask"[..], b"Interpolate"] {
            if let Ok(v) = a.get(k) {
                d.set(k, v.clone());
            }
        }
    }
    Ok(Stream::new(d, jpeg).with_compression(false))
}

/// Image d'un seul pixel noir : un pavé neutre à la place d'une image.
pub fn flux_pave() -> Stream {
    let mut d = Dictionary::new();
    d.set("Type", Object::Name(b"XObject".to_vec()));
    d.set("Subtype", Object::Name(b"Image".to_vec()));
    d.set("Width", Object::Integer(1));
    d.set("Height", Object::Integer(1));
    d.set("ColorSpace", Object::Name(b"DeviceGray".to_vec()));
    d.set("BitsPerComponent", Object::Integer(8));
    Stream::new(d, vec![0u8]).with_compression(false)
}

/// Rendu des pages d'un PDF avec hayro.
pub struct Rendu {
    pdf: hayro::hayro_syntax::Pdf,
}

impl Rendu {
    pub fn ouvrir(octets: &[u8]) -> Resultat<Rendu> {
        let pdf = hayro::hayro_syntax::Pdf::new(octets.to_vec()).map_err(|e| Erreur::illisible(format!("rendu impossible ({e:?})")))?;
        Ok(Rendu { pdf })
    }

    /// Rend une page. `rang` commence à 0. `echelle` = dpi / 72.
    ///
    /// Rend aussi la matrice qui passe des points PDF de la page aux pixels de l'image
    /// (elle tient compte de `/Rotate` et de `/CropBox`).
    pub fn page(&self, rang: usize, echelle: f32) -> Resultat<(DynamicImage, M)> {
        use hayro::hayro_interpret::InterpreterSettings;
        use hayro::vello_cpu::color::palette::css::WHITE;
        use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
        let pages = self.pdf.pages();
        let p = pages
            .iter()
            .nth(rang)
            .ok_or_else(|| Erreur::demande(format!("la page {} n'existe pas", rang + 1)))?;
        let (lp, hp) = p.render_dimensions();
        if lp * echelle >= 65_535.0 || hp * echelle >= 65_535.0 || lp * echelle < 1.0 || hp * echelle < 1.0 {
            return Err(Erreur::demande(format!("page {} : taille de rendu hors limites à cette résolution", rang + 1)));
        }
        let cache = RenderCache::new();
        let pm = render(
            p,
            &cache,
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: echelle,
                y_scale: echelle,
                bg_color: WHITE,
            },
        );
        let (w, h) = (pm.width() as u32, pm.height() as u32);
        // Le fond est blanc et opaque : les composantes prémultipliées sont les couleurs.
        let rgb: Vec<u8> = pm.data_as_u8_slice().chunks_exact(4).flat_map(|px| [px[0], px[1], px[2]]).collect();
        let img = RgbImage::from_raw(w, h, rgb).ok_or_else(|| Erreur::interne("rendu : taille incohérente"))?;
        let t = p.initial_transform(true).as_coeffs();
        let s = echelle as f64;
        let m: M = [t[0] * s, t[1] * s, t[2] * s, t[3] * s, t[4] * s, t[5] * s];
        Ok((DynamicImage::ImageRgb8(img), m))
    }
}

/// Ce qu'il faut retirer d'une image.
pub struct TravailImage<'a> {
    /// Boîtes à noircir d'office, en pixels (pavés demandés, texte de la page au-dessus de l'image).
    pub boites: Vec<Boite>,
    /// Valeurs à chercher dans les mots lus.
    pub aiguilles: &'a [Aiguille],
    /// Les mêmes valeurs, pour la recherche de la crate `ocr` (approchée, par bloc, mots penchés).
    pub valeurs: Vec<ValeurACaviarder>,
    /// Détections placées dans le texte de la première lecture.
    pub detections: Vec<&'a Detection>,
    /// Nombre maximal de tours « lire puis noircir ».
    pub tours: u8,
    /// Vrai pour une page entière (scan, page rendue) : une lecture sans aucun mot est refusée.
    pub page_entiere: bool,
}

#[derive(Default)]
pub struct BilanImage {
    pub modifiee: bool,
    /// Occurrences par aiguille.
    pub comptes: Vec<usize>,
    /// Détections retirées par leur position.
    pub positionnelles: usize,
    pub mots_lus: usize,
    pub mots_noircis: usize,
    pub tours: u8,
    /// L'OCR a échoué : l'image n'est pas contrôlée.
    pub erreur_ocr: Option<String>,
    /// La première lecture n'est pas sûre (voir `ocr::LecteurOcr::juger`) : l'image n'est pas contrôlée.
    pub lecture_refusee: Option<String>,
    /// Une valeur restait lisible après le dernier tour : l'appelant remplace l'image par un pavé.
    pub reste_lisible: bool,
}

/// Noircit dans l'image les boîtes demandées et les mots lus qui portent une valeur.
///
/// Tour 1 : l'OCR lit l'image d'origine. Les mots trouvés sont noircis.
/// Tours suivants : l'OCR relit l'image noircie. Le travail s'arrête quand une lecture ne
/// trouve plus rien. Si le dernier tour trouve encore une valeur, `reste_lisible` est vrai.
pub fn traiter_image(img: &mut DynamicImage, lecteur: Option<&dyn LecteurOcr>, travail: &TravailImage) -> BilanImage {
    let mut bilan = BilanImage {
        comptes: vec![0; travail.aiguilles.len()],
        ..Default::default()
    };
    let appliquer_boites = |img: &mut DynamicImage, bilan: &mut BilanImage| {
        for b in &travail.boites {
            noircir(img, b, 1.0);
            bilan.modifiee = true;
        }
    };
    let Some(lecteur) = lecteur else {
        appliquer_boites(img, &mut bilan);
        return bilan;
    };
    let tours = travail.tours.max(1);
    for tour in 0..tours {
        // Tour 1 : la lecture de l'extraction (les positions des détections y sont valables).
        // Tours suivants : toutes les lectures du lecteur, pour ne rien manquer sur l'image noircie.
        let lectures = if tour == 0 { lecteur.lire(img).map(|l| vec![l]) } else { lecteur.lire_toutes(img) };
        let lectures = match lectures {
            Ok(l) => l,
            Err(e) => {
                bilan.erreur_ocr = Some(e.to_string());
                break;
            }
        };
        bilan.tours = tour + 1;
        let mut a_noircir: Vec<(Boite, f64)> = Vec::new();
        let mut boites_ocr: Vec<Boite> = Vec::new();
        for (rang, lecture) in lectures.iter().enumerate() {
            let textes: Vec<&str> = lecture.mots.iter().map(|m| m.texte.as_str()).collect();
            let (mut pris, comptes) = mots_a_noircir(&textes, travail.aiguilles);
            for (k, c) in comptes.iter().enumerate() {
                bilan.comptes[k] += c;
            }
            if tour == 0 && rang == 0 {
                bilan.mots_lus = lecture.mots.len();
                bilan.lecture_refusee = lecteur.juger(lecture, img, travail.page_entiere).err();
                if !travail.detections.is_empty() {
                    let (texte, boites) = lecture.texte_et_boites(None);
                    for d in &travail.detections {
                        if texte.get(d.debut..d.fin) != Some(d.valeur.as_str()) {
                            continue; // la lecture a changé : la valeur est cherchée par les aiguilles
                        }
                        let mut nouveau = false;
                        for (k, b) in boites.iter().enumerate() {
                            if b.debut < d.fin && d.debut < b.fin {
                                nouveau |= !pris[k];
                                pris[k] = true;
                            }
                        }
                        if nouveau {
                            bilan.positionnelles += 1;
                        }
                    }
                }
            }
            // Recherche de la crate `ocr` : approchée, bloc par bloc, suites de chiffres.
            for c in ocr::chercher_valeurs(lecture, &travail.valeurs) {
                if c.mots.iter().any(|i| !pris[*i]) {
                    bilan.positionnelles += 1;
                    bilan.mots_noircis += c.mots.iter().filter(|i| !pris[**i]).count();
                    boites_ocr.extend(c.boites);
                }
            }
            for i in (0..pris.len()).filter(|i| pris[*i]) {
                let b = lecture.mots[i].quad.englobante();
                a_noircir.push((b, (b.hauteur * 0.18).max(4.0)));
            }
        }
        if tour == 0 {
            appliquer_boites(img, &mut bilan);
        }
        if a_noircir.is_empty() && boites_ocr.is_empty() {
            return bilan;
        }
        for (b, marge) in &a_noircir {
            noircir(img, b, *marge);
            bilan.mots_noircis += 1;
        }
        ocr::noircir(img, &boites_ocr);
        bilan.modifiee = true;
        if tour + 1 == tours {
            bilan.reste_lisible = true;
        }
    }
    if bilan.erreur_ocr.is_some() && bilan.tours == 0 {
        appliquer_boites(img, &mut bilan);
    }
    bilan
}
