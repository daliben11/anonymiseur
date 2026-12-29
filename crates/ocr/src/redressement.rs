//! Géométrie de la lecture : quart de tour, pente, redressement, encre.
//!
//! Chaque image transformée garde une [`Affine`] qui ramène un point de l'image lue vers
//! l'image reçue. Les boîtes des mots repartent donc dans le repère de l'image reçue.

use image::{DynamicImage, GrayImage, Luma};
use noyau::Orientation;

/// Écart au gris médian (sur 255) à partir duquel un pixel compte comme de l'encre.
const ENCRE_ECART: i32 = 24;
/// Plus grande pente cherchée, en degrés. Au-delà, la page reste illisible et l'export se bloque.
const PENTE_MAX: f32 = 15.0;
/// Gain minimal de netteté des rangées pour croire à une pente.
const GAIN_MIN: f64 = 1.05;

/// Transformation affine : `x' = a·x + b·y + c`, `y' = d·x + e·y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Affine {
    pub const IDENTITE: Affine = Affine {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 0.0,
        e: 1.0,
        f: 0.0,
    };

    pub fn appliquer(&self, x: f64, y: f64) -> (f64, f64) {
        (self.a * x + self.b * y + self.c, self.d * x + self.e * y + self.f)
    }

    /// Rend la transformation « `interne` d'abord, puis `self` ».
    pub fn apres(&self, interne: &Affine) -> Affine {
        Affine {
            a: self.a * interne.a + self.b * interne.d,
            b: self.a * interne.b + self.b * interne.e,
            c: self.a * interne.c + self.b * interne.f + self.c,
            d: self.d * interne.a + self.e * interne.d,
            e: self.d * interne.b + self.e * interne.e,
            f: self.d * interne.c + self.e * interne.f + self.f,
        }
    }
}

/// Image en niveaux de gris. Une image avec transparence est posée sur un fond blanc.
pub(crate) fn en_gris(image: &DynamicImage) -> GrayImage {
    if !image.color().has_alpha() {
        return image.to_luma8();
    }
    let rgba = image.to_rgba8();
    let mut gris = GrayImage::new(rgba.width(), rgba.height());
    for (x, y, p) in rgba.enumerate_pixels() {
        let [r, v, b, alpha] = p.0;
        let lum = 0.2126 * r as f32 + 0.7152 * v as f32 + 0.0722 * b as f32;
        let a = alpha as f32 / 255.0;
        gris.put_pixel(x, y, Luma([(lum * a + 255.0 * (1.0 - a)).round().clamp(0.0, 255.0) as u8]));
    }
    gris
}

/// Tourne l'image d'un multiple de 90° dans le sens horaire.
/// Rend l'image tournée et la transformation « image tournée -> image d'origine ».
pub(crate) fn orienter(gris: &GrayImage, orientation: Orientation) -> (GrayImage, Affine) {
    let (l, h) = (gris.width() as f64, gris.height() as f64);
    match orientation {
        Orientation::Deg0 => (gris.clone(), Affine::IDENTITE),
        // (x, y) d'origine va en (h - y, x) : donc (u, v) revient en (v, h - u).
        Orientation::Deg90 => (
            image::imageops::rotate90(gris),
            Affine {
                a: 0.0,
                b: 1.0,
                c: 0.0,
                d: -1.0,
                e: 0.0,
                f: h,
            },
        ),
        Orientation::Deg180 => (
            image::imageops::rotate180(gris),
            Affine {
                a: -1.0,
                b: 0.0,
                c: l,
                d: 0.0,
                e: -1.0,
                f: h,
            },
        ),
        // (x, y) d'origine va en (y, l - x) : donc (u, v) revient en (l - v, u).
        Orientation::Deg270 => (
            image::imageops::rotate270(gris),
            Affine {
                a: 0.0,
                b: -1.0,
                c: l,
                d: 1.0,
                e: 0.0,
                f: 0.0,
            },
        ),
    }
}

/// Gris médian de l'image : le fond, pour une page de texte.
pub(crate) fn gris_median(gris: &GrayImage) -> u8 {
    let mut histo = [0u64; 256];
    for p in gris.as_raw() {
        histo[*p as usize] += 1;
    }
    let moitie = (gris.as_raw().len() as u64).div_ceil(2);
    let mut cumul = 0;
    for (niveau, n) in histo.iter().enumerate() {
        cumul += n;
        if cumul >= moitie {
            return niveau as u8;
        }
    }
    255
}

/// Part des pixels qui s'écartent du fond, de 0 à 1.
pub(crate) fn part_encre_gris(gris: &GrayImage) -> f32 {
    let total = gris.as_raw().len();
    if total == 0 {
        return 0.0;
    }
    let fond = gris_median(gris) as i32;
    let encre = gris.as_raw().iter().filter(|p| (**p as i32 - fond).abs() > ENCRE_ECART).count();
    encre as f32 / total as f32
}

/// Gris sous lequel un pixel compte comme « noir franc ».
const NOIR_FRANC: u8 = 16;
/// Demi-épaisseur, en pixels, d'une masse noire : un trait de lettre plus fin reste.
const COEUR: i64 = 3;

/// Efface les masses noires pleines (pavés de caviardage, aplats) : elles prennent le gris du fond.
///
/// Raison : sur une page à texte gris, des pavés noirs tirent le seuillage vers le noir, et
/// Tesseract ne lit plus le texte qui reste. Les traits fins (moins de 7 pixels) sont gardés.
/// `None` si l'image a moins de 0,1 % de pixels dans une masse noire.
pub(crate) fn sans_masses_noires(gris: &GrayImage) -> Option<GrayImage> {
    let (l, h) = (gris.width() as i64, gris.height() as i64);
    let brut = gris.as_raw();
    let noir = |x: i64, y: i64| x >= 0 && y >= 0 && x < l && y < h && brut[(y * l + x) as usize] < NOIR_FRANC;
    // Cœur d'une masse : noir, avec du noir à 3 pixels dans les 4 directions.
    let mut coeur = vec![false; brut.len()];
    let mut nombre = 0usize;
    for y in 0..h {
        for x in 0..l {
            if noir(x, y) && noir(x - COEUR, y) && noir(x + COEUR, y) && noir(x, y - COEUR) && noir(x, y + COEUR) {
                coeur[(y * l + x) as usize] = true;
                nombre += 1;
            }
        }
    }
    if nombre * 1000 < brut.len() {
        return None;
    }
    let fond = gris_median(gris);
    let mut sortie = gris.clone();
    // Tout pixel sombre à 4 pixels d'un cœur part avec la masse (bord du pavé compris).
    let rayon = COEUR + 1;
    for y in 0..h {
        for x in 0..l {
            if brut[(y * l + x) as usize] >= 128 {
                continue;
            }
            let mut pres = false;
            'voisins: for dy in -rayon..=rayon {
                let yy = y + dy;
                if yy < 0 || yy >= h {
                    continue;
                }
                for dx in -rayon..=rayon {
                    let xx = x + dx;
                    if xx >= 0 && xx < l && coeur[(yy * l + xx) as usize] {
                        pres = true;
                        break 'voisins;
                    }
                }
            }
            if pres {
                sortie.put_pixel(x as u32, y as u32, Luma([fond]));
            }
        }
    }
    Some(sortie)
}

/// Points d'encre d'une image réduite, comptés depuis le centre.
fn points_encre(gris: &GrayImage) -> (Vec<(f32, f32)>, usize) {
    let (l, h) = (gris.width() as usize, gris.height() as usize);
    let pas = (l.max(h)).div_ceil(700).max(1);
    let (lr, hr) = (l / pas, h / pas);
    if lr < 8 || hr < 8 {
        return (Vec::new(), 0);
    }
    let brut = gris.as_raw();
    let mut reduit = vec![0u8; lr * hr];
    for yr in 0..hr {
        for xr in 0..lr {
            let mut somme = 0u32;
            for dy in 0..pas {
                let debut = (yr * pas + dy) * l + xr * pas;
                somme += brut[debut..debut + pas].iter().map(|p| *p as u32).sum::<u32>();
            }
            reduit[yr * lr + xr] = (somme / (pas * pas) as u32) as u8;
        }
    }
    let fond = {
        let mut tri = reduit.clone();
        let milieu = tri.len() / 2;
        *tri.select_nth_unstable(milieu).1 as i32
    };
    let (cx, cy) = (lr as f32 / 2.0, hr as f32 / 2.0);
    let mut points = Vec::new();
    for yr in 0..hr {
        for xr in 0..lr {
            if (reduit[yr * lr + xr] as i32 - fond).abs() > ENCRE_ECART {
                points.push((xr as f32 - cx, yr as f32 - cy));
            }
        }
    }
    // Assez de points pour une mesure, pas plus.
    let saut = points.len().div_ceil(60_000).max(1);
    if saut > 1 {
        points = points.into_iter().step_by(saut).collect();
    }
    (points, lr + hr + 2)
}

/// Netteté des rangées pour un angle : somme des carrés du nombre de points par rangée.
/// Elle est haute quand les lignes de texte sont horizontales après une rotation de `-angle`.
fn nettete(points: &[(f32, f32)], cases: usize, angle_degres: f32) -> f64 {
    let (s, c) = angle_degres.to_radians().sin_cos();
    let mut histo = vec![0u32; cases];
    let decalage = cases as f32 / 2.0;
    for (x, y) in points {
        let rangee = (y * c - x * s + decalage).round();
        if rangee >= 0.0 && (rangee as usize) < cases {
            histo[rangee as usize] += 1;
        }
    }
    histo.iter().map(|n| (*n as f64) * (*n as f64)).sum()
}

/// Estime la pente des lignes de texte, en degrés, sens horaire (repère de l'image, y vers le bas).
///
/// - `None` : l'image n'a pas assez d'encre pour une mesure.
/// - `Some(0.0)` : aucune pente nette.
///
/// Méthode : profil de projection. Le moteur d'OCR ne sert pas à cette mesure.
pub(crate) fn estimer_pente(gris: &GrayImage) -> Option<f32> {
    let (points, cases) = points_encre(gris);
    if points.len() < 40 {
        return None;
    }
    let droite = nettete(&points, cases, 0.0);
    let mut meilleur = (0.0f32, droite);
    let pas_large = (2.0 * PENTE_MAX) as i32 * 2;
    for k in 0..=pas_large {
        let angle = -PENTE_MAX + k as f32 * 0.5;
        let n = nettete(&points, cases, angle);
        if n > meilleur.1 {
            meilleur = (angle, n);
        }
    }
    let centre = meilleur.0;
    for k in -4..=4 {
        let angle = centre + k as f32 * 0.1;
        let n = nettete(&points, cases, angle);
        if n > meilleur.1 {
            meilleur = (angle, n);
        }
    }
    if meilleur.1 < droite * GAIN_MIN {
        return Some(0.0);
    }
    Some((meilleur.0 * 10.0).round() / 10.0)
}

/// Redresse une image dont les lignes penchent de `pente_degres` (sens horaire).
///
/// La toile grandit : aucun pixel de l'image n'est perdu. Le vide prend le gris du fond.
/// Rend l'image redressée et la transformation « image redressée -> image d'origine ».
pub(crate) fn redresser(gris: &GrayImage, pente_degres: f32) -> (GrayImage, Affine) {
    let (l, h) = (gris.width() as f64, gris.height() as f64);
    let (s, c) = (pente_degres as f64).to_radians().sin_cos();
    let ls = (l * c.abs() + h * s.abs()).ceil().max(1.0);
    let hs = (l * s.abs() + h * c.abs()).ceil().max(1.0);
    // Une ligne horizontale de la sortie suit la direction (cos, sin) dans l'image d'origine.
    let vers_origine = Affine {
        a: c,
        b: -s,
        c: l / 2.0 - c * ls / 2.0 + s * hs / 2.0,
        d: s,
        e: c,
        f: h / 2.0 - s * ls / 2.0 - c * hs / 2.0,
    };
    let fond = gris_median(gris);
    let (li, hi) = (gris.width() as i64, gris.height() as i64);
    let brut = gris.as_raw();
    let lire = |x: i64, y: i64| -> f64 {
        if x < 0 || y < 0 || x >= li || y >= hi {
            fond as f64
        } else {
            brut[(y * li + x) as usize] as f64
        }
    };
    let mut sortie = GrayImage::new(ls as u32, hs as u32);
    for (u, v, p) in sortie.enumerate_pixels_mut() {
        // Centre du pixel de sortie, puis centre du pixel d'origine.
        let (x, y) = vers_origine.appliquer(u as f64 + 0.5, v as f64 + 0.5);
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        if x0 < -1 || y0 < -1 || x0 >= li || y0 >= hi {
            *p = Luma([fond]);
            continue;
        }
        let haut = lire(x0, y0) * (1.0 - fx) + lire(x0 + 1, y0) * fx;
        let bas = lire(x0, y0 + 1) * (1.0 - fx) + lire(x0 + 1, y0 + 1) * fx;
        *p = Luma([(haut * (1.0 - fy) + bas * fy).round().clamp(0.0, 255.0) as u8]);
    }
    (sortie, vers_origine)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Page blanche avec des « lignes de texte » : rangées de petits pavés sombres.
    pub(crate) fn page_de_lignes(l: u32, h: u32) -> GrayImage {
        let mut g = GrayImage::from_pixel(l, h, Luma([255]));
        let mut y = h / 8;
        while y + 12 < h - h / 8 {
            let mut x = l / 8;
            while x + 40 < l - l / 8 {
                for dy in 0..10 {
                    for dx in 0..30 {
                        g.put_pixel(x + dx, y + dy, Luma([20]));
                    }
                }
                x += 40;
            }
            y += 30;
        }
        g
    }

    #[test]
    fn quart_de_tour_et_retour() {
        let mut g = GrayImage::from_pixel(40, 30, Luma([255]));
        g.put_pixel(7, 3, Luma([0]));
        for o in Orientation::TOUTES {
            let (t, vers) = orienter(&g, o);
            let (u, v, _) = t.enumerate_pixels().find(|(_, _, p)| p.0[0] == 0).unwrap();
            let (x, y) = vers.appliquer(u as f64 + 0.5, v as f64 + 0.5);
            assert!((x - 7.5).abs() < 1e-9 && (y - 3.5).abs() < 1e-9, "{o:?} : ({x}, {y})");
        }
        assert_eq!(orienter(&g, Orientation::Deg90).0.dimensions(), (30, 40));
    }

    #[test]
    fn pente_mesuree_puis_annulee() {
        let droite = page_de_lignes(600, 800);
        assert_eq!(estimer_pente(&droite), Some(0.0));
        for pente in [5.0f32, -3.0, 1.0] {
            // Redresser d'un angle opposé fabrique une page penchée.
            let (penchee, _) = redresser(&droite, -pente);
            let mesure = estimer_pente(&penchee).unwrap();
            assert!((mesure - pente).abs() <= 0.3, "pente {pente} mesurée {mesure}");
            let (corrigee, _) = redresser(&penchee, mesure);
            assert!(estimer_pente(&corrigee).unwrap().abs() <= 0.3);
        }
    }

    #[test]
    fn redressement_garde_les_positions() {
        let mut g = GrayImage::from_pixel(300, 200, Luma([255]));
        for dy in 0..9 {
            for dx in 0..9 {
                g.put_pixel(200 + dx, 50 + dy, Luma([0]));
            }
        }
        let (r, vers) = redresser(&g, 7.0);
        assert!(r.width() > 300 && r.height() > 200);
        // Centre de la tache dans l'image redressée, ramené dans l'image d'origine.
        let noirs: Vec<(f64, f64)> = r.enumerate_pixels().filter(|(_, _, p)| p.0[0] < 60).map(|(u, v, _)| (u as f64 + 0.5, v as f64 + 0.5)).collect();
        assert!(!noirs.is_empty());
        let n = noirs.len() as f64;
        let (u, v) = (noirs.iter().map(|p| p.0).sum::<f64>() / n, noirs.iter().map(|p| p.1).sum::<f64>() / n);
        let (x, y) = vers.appliquer(u, v);
        assert!((x - 204.5).abs() < 1.0 && (y - 54.5).abs() < 1.0, "({x}, {y})");
    }

    #[test]
    fn masses_noires_effacees_traits_gardes() {
        let mut g = GrayImage::from_pixel(200, 100, Luma([230]));
        // Un pavé noir de 80 x 30 et un trait noir de 3 pixels d'épaisseur.
        for y in 20..50 {
            for x in 20..100 {
                g.put_pixel(x, y, Luma([0]));
            }
        }
        for y in 70..73 {
            for x in 20..180 {
                g.put_pixel(x, y, Luma([0]));
            }
        }
        let s = sans_masses_noires(&g).unwrap();
        assert!((20..50).all(|y| (20..100).all(|x| s.get_pixel(x, y).0[0] == 230)), "le pavé reste");
        assert!((20..180).all(|x| s.get_pixel(x, 71).0[0] == 0), "le trait est parti");
        // Sans masse noire : rien à faire.
        assert!(sans_masses_noires(&page_de_lignes(200, 200)).is_none() || page_de_lignes(200, 200).get_pixel(30, 30).0[0] < 16);
        assert!(sans_masses_noires(&GrayImage::from_pixel(50, 50, Luma([255]))).is_none());
    }

    #[test]
    fn composition() {
        let t = Affine {
            a: 0.0,
            b: 1.0,
            c: 3.0,
            d: -1.0,
            e: 0.0,
            f: 5.0,
        };
        let u = Affine {
            a: 2.0,
            b: 0.0,
            c: 1.0,
            d: 0.0,
            e: 2.0,
            f: -1.0,
        };
        let (x, y) = u.appliquer(4.0, 6.0);
        assert_eq!(t.apres(&u).appliquer(4.0, 6.0), t.appliquer(x, y));
    }

    #[test]
    fn encre_et_transparence() {
        let blanc = GrayImage::from_pixel(50, 50, Luma([250]));
        assert_eq!(part_encre_gris(&blanc), 0.0);
        assert_eq!(estimer_pente(&blanc), None);
        let page = page_de_lignes(200, 200);
        assert!(part_encre_gris(&page) > 0.05);
        // Un pixel noir transparent est du fond blanc.
        let rgba = image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 0, 0]));
        assert!(en_gris(&DynamicImage::ImageRgba8(rgba)).as_raw().iter().all(|p| *p == 255));
    }
}
