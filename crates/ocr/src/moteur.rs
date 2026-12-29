//! Moteur brut : une lecture d'une image grise, sans orientation ni redressement.
//!
//! Le moteur réel est Tesseract, lié en statique (fonction Cargo `tesseract`).
//! Les tests passent un faux moteur au même trait.

use image::GrayImage;
use noyau::Resultat;

/// Un mot tel que le moteur le rend, en pixels de l'image LUE.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MotBrut {
    pub texte: String,
    pub x: f64,
    pub y: f64,
    pub l: f64,
    pub h: f64,
    /// Confiance de 0 à 100.
    pub confiance: Option<f32>,
    /// Rang du bloc du moteur.
    pub bloc: u32,
    /// Rang de la ligne du moteur dans la page.
    pub ligne: u32,
}

/// Méthode de seuillage de Tesseract (variable `thresholding_method`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Seuillage {
    /// Otsu global : méthode par défaut.
    Otsu,
    /// Otsu adaptatif de Leptonica.
    OtsuAdaptatif,
    /// Sauvola.
    Sauvola,
}

impl Seuillage {
    pub fn code(&self) -> &'static str {
        match self {
            Seuillage::Otsu => "0",
            Seuillage::OtsuAdaptatif => "1",
            Seuillage::Sauvola => "2",
        }
    }
}

pub(crate) trait MoteurBrut: Send + Sync {
    fn lire_brut(&self, gris: &GrayImage, seuillage: Seuillage) -> Resultat<Vec<MotBrut>>;
}

/// Lit la sortie TSV de Tesseract.
/// Colonnes : level page block par line word left top width height conf text.
pub(crate) fn lire_tsv(tsv: &str) -> Vec<MotBrut> {
    let mut mots = Vec::new();
    let mut blocs_vus: Vec<u32> = Vec::new();
    let mut lignes_vues: Vec<(u32, u32, u32)> = Vec::new();
    for l in tsv.lines() {
        let c: Vec<&str> = l.splitn(12, '\t').collect();
        if c.len() < 12 || c[0] != "5" {
            continue;
        }
        let texte = c[11].trim().to_string();
        if texte.is_empty() {
            continue;
        }
        let n = |i: usize| c[i].trim().parse::<f64>().unwrap_or(0.0);
        let cle = (n(2) as u32, n(3) as u32, n(4) as u32);
        let bloc = rang(&mut blocs_vus, cle.0);
        let ligne = rang(&mut lignes_vues, cle);
        let conf = n(10) as f32;
        mots.push(MotBrut {
            texte,
            x: n(6),
            y: n(7),
            l: n(8),
            h: n(9),
            confiance: if conf >= 0.0 { Some(conf.min(100.0)) } else { None },
            bloc,
            ligne,
        });
    }
    mots
}

fn rang<T: PartialEq>(vus: &mut Vec<T>, cle: T) -> u32 {
    match vus.iter().position(|k| *k == cle) {
        Some(p) => p as u32,
        None => {
            vus.push(cle);
            (vus.len() - 1) as u32
        }
    }
}

#[cfg(feature = "tesseract")]
pub(crate) mod tess {
    use super::{lire_tsv, MotBrut, MoteurBrut, Seuillage};
    use crate::OptionsOcr;
    use image::GrayImage;
    use noyau::{Erreur, Resultat};
    use std::sync::Mutex;
    use tesseract_rs::TesseractAPI;

    /// Tesseract et Leptonica liés en statique. Le modèle de langue vient du binaire.
    pub(crate) struct MoteurTesseract {
        /// Une lecture fait plusieurs appels (image, puis texte) : un seul fil à la fois.
        api: Mutex<TesseractAPI>,
        dpi: Option<u32>,
        pub nom: String,
    }

    impl MoteurTesseract {
        pub fn nouveau(options: &OptionsOcr) -> Resultat<MoteurTesseract> {
            let api = TesseractAPI::new();
            api.init_embedded(&options.langue).map_err(|e| {
                Erreur::ocr(format!(
                    "le modèle de langue « {} » n'est pas dans le binaire (langues présentes : {:?}) : {e}",
                    options.langue,
                    api.embedded_languages()
                ))
            })?;
            // Mode 3 : analyse de page automatique. C'est le mode mesuré par le prototype.
            api.set_variable("tessedit_pageseg_mode", "3").map_err(|e| Erreur::ocr(format!("réglage de Tesseract : {e}")))?;
            // Les avis de Tesseract ne vont pas sur la sortie d'erreur du programme.
            let _ = api.set_variable("debug_file", if cfg!(windows) { "nul" } else { "/dev/null" });
            Ok(MoteurTesseract {
                api: Mutex::new(api),
                dpi: options.dpi,
                nom: format!("tesseract {} {}", TesseractAPI::version(), options.langue),
            })
        }
    }

    impl MoteurBrut for MoteurTesseract {
        fn lire_brut(&self, gris: &GrayImage, seuillage: Seuillage) -> Resultat<Vec<MotBrut>> {
            let api = self.api.lock().map_err(|_| Erreur::ocr("moteur Tesseract dans un état instable après une panique"))?;
            let (l, h) = gris.dimensions();
            let e = |quoi: &str, e: tesseract_rs::TesseractError| Erreur::ocr(format!("Tesseract, {quoi} : {e}"));
            api.set_variable("thresholding_method", seuillage.code()).map_err(|x| e("seuillage", x))?;
            // Pixels bruts : Leptonica n'a besoin ni de libpng ni de libjpeg.
            api.set_image(gris.as_raw(), l as i32, h as i32, 1, l as i32).map_err(|x| e("image", x))?;
            if let Some(dpi) = self.dpi.filter(|d| *d > 0) {
                api.set_source_resolution(dpi as i32).map_err(|x| e("résolution", x))?;
            }
            let tsv = api.get_tsv_text(0).map_err(|x| e("lecture", x))?;
            let _ = api.clear();
            Ok(lire_tsv(&tsv))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv() {
        let t = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
                 1\t1\t0\t0\t0\t0\t0\t0\t100\t50\t-1\t\n\
                 5\t1\t1\t1\t1\t1\t10\t5\t30\t8\t96.5\tHélène\n\
                 5\t1\t1\t1\t1\t2\t45\t5\t40\t8\t91\tMarchetti\n\
                 5\t1\t1\t1\t2\t1\t10\t20\t30\t8\t40\t \n\
                 5\t1\t2\t1\t1\t1\t10\t40\t30\t8\t12.25\t31400\n";
        let m = lire_tsv(t);
        assert_eq!(m.len(), 3);
        assert_eq!((m[0].texte.as_str(), m[0].x, m[0].y, m[0].l, m[0].h), ("Hélène", 10.0, 5.0, 30.0, 8.0));
        assert_eq!(m[0].confiance, Some(96.5));
        assert_eq!((m[1].bloc, m[1].ligne), (0, 0));
        assert_eq!((m[2].bloc, m[2].ligne), (1, 1));
    }
}
