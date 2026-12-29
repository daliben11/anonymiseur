//! Caviardage : retrait des glyphes dans les flux, pavés, images, repli image, nettoyage, écriture.
//!
//! Deux temps :
//! 1. Le plan. Le document n'est pas modifié. Chaque page est lue comme à l'extraction, puis
//!    le plan note quoi retirer. Les positions des détections restent donc valables.
//! 2. L'application. Les flux, les images et les objets sont réécrits, puis le fichier entier.

use crate::document::{self, AnnotLue, ImagePage, PageLue, ZONE_INFO, ZONE_STRUCTURE, ZONE_XMP};
use crate::images::{self, BilanImage, Rendu, TravailImage};
use crate::interprete::{app, ecart_entre, inverse, quad_de, reecrire, texte_chaine, FluxId, GlypheVu, Quad4, Retrait, M};
use crate::police::{deref, dico};
use crate::recherche::{aiguilles_pour, contient, trouvees, Aiguille, Flux, LONGUEUR_MINIMALE};
use image::DynamicImage;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use noyau::{
    ActionSurZone, ActionZone, Boite, Categorie, DemandeCaviardage, Detection, Erreur, GenreZone, IdZone, ModeImages, PorteeValeur, RemplacementFait, Repere,
    Resultat, SortieCaviardage, ValeurACaviarder,
};
use ocr::LecteurOcr;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};

// ---------------------------------------------------------------------------------------------
// Compte des remplacements
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct Compteur {
    /// (zone, genre, partie, rang du remplacement, catégorie) -> nombre
    lignes: Vec<(IdZone, GenreZone, String, Option<usize>, Option<Categorie>, usize)>,
}

impl Compteur {
    fn ajouter(&mut self, zone: &IdZone, genre: GenreZone, partie: &str, remplacement: Option<usize>, categorie: Option<Categorie>, nombre: usize) {
        if nombre == 0 {
            return;
        }
        match self.lignes.iter_mut().find(|l| &l.0 == zone && l.3 == remplacement && l.4 == categorie) {
            Some(l) => l.5 += nombre,
            None => self.lignes.push((zone.clone(), genre, partie.to_string(), remplacement, categorie, nombre)),
        }
    }

    fn par_aiguille(&mut self, zone: &IdZone, genre: GenreZone, partie: &str, aiguilles: &[Aiguille], comptes: &[usize], demande: &DemandeCaviardage) {
        for (a, c) in aiguilles.iter().zip(comptes) {
            let categorie = a.remplacement.map(|k| demande.remplacements[k].valeur.categorie);
            self.ajouter(zone, genre, partie, a.remplacement, categorie, *c);
        }
    }

    fn finir(self, demande: &DemandeCaviardage) -> Vec<RemplacementFait> {
        self.lignes
            .into_iter()
            .map(|(zone, genre, partie, k, categorie, nombre)| RemplacementFait {
                zone: Some(zone),
                genre,
                partie: Some(partie),
                categorie,
                jeton: k.and_then(|k| demande.remplacements[k].valeur.jeton),
                nombre,
            })
            .collect()
    }
}

/// Rang du remplacement de la demande qui a la même forme que `valeur`.
fn remplacement_de(demande: &DemandeCaviardage, valeur: &str, categorie: Categorie) -> Option<usize> {
    let cible = Aiguille::nouvelle(valeur, None)?;
    demande.remplacements.iter().position(|r| {
        r.valeur.categorie == categorie
            && r.valeur
                .formes()
                .any(|f| Aiguille::nouvelle(f, None).is_some_and(|a| a.compact == cible.compact))
    })
}

/// Les formes à chercher dans une zone sans position fiable (annotation, champ, structure, image) :
/// valeurs de la demande, plus la valeur de chaque détection de cette zone.
fn aiguilles_avec_detections(demande: &DemandeCaviardage, zone: &IdZone) -> Vec<Aiguille> {
    let mut out = aiguilles_pour(demande, zone);
    for d in demande.detections_pour(zone) {
        if let Some(mut a) = Aiguille::nouvelle(&d.valeur, None) {
            a.remplacement = remplacement_de(demande, &d.valeur, d.categorie);
            if !out.iter().any(|x| x.compact == a.compact) {
                out.push(a);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Recherche dans les glyphes
// ---------------------------------------------------------------------------------------------

/// Glyphes à retirer : recherche dans l'ordre du flux, puis dans l'ordre de lecture géométrique.
/// Rend les glyphes pris et le nombre d'occurrences par aiguille.
pub fn glyphes_a_retirer(g: &[GlypheVu], aiguilles: &[Aiguille]) -> (Vec<bool>, Vec<usize>) {
    let mut retire = vec![false; g.len()];
    let mut comptes = vec![0usize; aiguilles.len()];
    if aiguilles.is_empty() || g.is_empty() {
        return (retire, comptes);
    }
    let ordre_flux: Vec<usize> = (0..g.len()).collect();
    let cmp = |a: f64, b: f64| a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal);
    let mut horiz: Vec<usize> = (0..g.len())
        .filter(|i| (g[*i].quad[1].1 - g[*i].quad[0].1).abs() < 0.1 * g[*i].hauteur.max(0.01))
        .collect();
    horiz.sort_by(|a, b| cmp(g[*b].quad[0].1, g[*a].quad[0].1));
    let mut ordre_geo: Vec<usize> = Vec::new();
    let mut ligne: Vec<usize> = Vec::new();
    let mut y_ligne = f64::NAN;
    for i in horiz {
        let y = g[i].quad[0].1;
        if ligne.is_empty() || (y - y_ligne).abs() <= 0.4 * g[i].hauteur.max(1.0) {
            if ligne.is_empty() {
                y_ligne = y;
            }
            ligne.push(i);
        } else {
            ligne.sort_by(|a, b| cmp(g[*a].quad[0].0, g[*b].quad[0].0));
            ordre_geo.append(&mut ligne);
            y_ligne = y;
            ligne.push(i);
        }
    }
    ligne.sort_by(|a, b| cmp(g[*a].quad[0].0, g[*b].quad[0].0));
    ordre_geo.append(&mut ligne);
    for ordre in [ordre_flux, ordre_geo] {
        let mut f = Flux::nouveau(false);
        let mut prec: Option<usize> = None;
        for (pos, i) in ordre.iter().enumerate() {
            if let Some(p) = prec {
                if ecart_entre(&g[p], &g[*i]) {
                    f.separer();
                }
            }
            f.pousser(pos, &g[*i].texte);
            prec = Some(*i);
        }
        for (a, b, k) in f.chercher(aiguilles) {
            let mut nouveau = false;
            for pos in a..=b {
                nouveau |= !retire[ordre[pos]];
                retire[ordre[pos]] = true;
            }
            if nouveau {
                comptes[k] += 1;
            }
            // le « + » ou la parenthèse qui ouvre un numéro part avec lui
            if a > 0 && matches!(g[ordre[a - 1]].texte.as_str(), "+" | "(") {
                retire[ordre[a - 1]] = true;
            }
        }
    }
    (retire, comptes)
}

/// Regroupe les glyphes retirés en pavés : un pavé par suite continue sur une même ligne.
pub fn paves(g: &[GlypheVu], retire: &[bool]) -> Vec<Quad4> {
    let mut out: Vec<Quad4> = Vec::new();
    let mut cour: Option<(usize, usize)> = None;
    let fermer = |c: Option<(usize, usize)>, out: &mut Vec<Quad4>| {
        if let Some((a, b)) = c {
            out.push(quad_de(g, a, b));
        }
    };
    for i in 0..g.len() {
        if !retire[i] || g[i].hauteur < 0.01 {
            fermer(cour.take(), &mut out);
            continue;
        }
        match cour {
            Some((a, b)) => {
                let (ex, ey) = g[b].quad[1];
                let (sx, sy) = g[i].quad[0];
                let d = ((ex - sx).powi(2) + (ey - sy).powi(2)).sqrt();
                if d < 1.0 * g[i].hauteur && g[i].flux == g[b].flux {
                    cour = Some((a, i));
                } else {
                    fermer(cour.take(), &mut out);
                    cour = Some((i, i));
                }
            }
            None => cour = Some((i, i)),
        }
    }
    fermer(cour.take(), &mut out);
    for q in out.iter_mut() {
        let cx = q.iter().map(|p| p.0).sum::<f64>() / 4.0;
        let cy = q.iter().map(|p| p.1).sum::<f64>() / 4.0;
        for p in q.iter_mut() {
            p.0 += if p.0 >= cx { 0.7 } else { -0.7 };
            p.1 += if p.1 >= cy { 0.7 } else { -0.7 };
        }
    }
    out
}

fn quad_de_rect(r: [f64; 4]) -> Quad4 {
    [(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])]
}

fn ops_paves(quads: &[Quad4]) -> Vec<Operation> {
    let r = |v: f64| Object::Real((v * 100.0).round() / 100.0);
    let mut ops = vec![Operation::new("q", vec![]), Operation::new("g", vec![Object::Integer(0)])];
    for q in quads {
        ops.push(Operation::new("m", vec![r(q[0].0), r(q[0].1)]));
        for p in &q[1..] {
            ops.push(Operation::new("l", vec![r(p.0), r(p.1)]));
        }
        ops.push(Operation::new("h", vec![]));
        ops.push(Operation::new("f", vec![]));
    }
    ops.push(Operation::new("Q", vec![]));
    ops
}

/// Boîte droite, en pixels, d'un quadrilatère de la page vu par la matrice `m`.
fn boite_pixels(m: M, q: &Quad4) -> Boite {
    let pts: Vec<(f64, f64)> = q.iter().map(|p| app(m, p.0, p.1)).collect();
    let x0 = pts.iter().map(|p| p.0).fold(f64::MAX, f64::min);
    let x1 = pts.iter().map(|p| p.0).fold(f64::MIN, f64::max);
    let y0 = pts.iter().map(|p| p.1).fold(f64::MAX, f64::min);
    let y1 = pts.iter().map(|p| p.1).fold(f64::MIN, f64::max);
    Boite::depuis_coins(x0, y0, x1, y1)
}

/// Matrice qui passe des points de la page aux pixels d'une image placée par `ctm`.
fn page_vers_image(ctm: M, largeur: u32, hauteur: u32) -> Option<M> {
    let inv = inverse(ctm)?;
    // carré unité (u, v) -> pixels (u * l, (1 - v) * h)
    let (l, h) = (largeur as f64, hauteur as f64);
    Some(crate::interprete::mul(inv, [l, 0.0, 0.0, -h, 0.0, h]))
}

/// Matrice qui passe des pixels d'une image placée par `ctm` aux points de la page.
pub fn image_vers_page(ctm: M, largeur: u32, hauteur: u32) -> M {
    let (l, h) = (largeur.max(1) as f64, hauteur.max(1) as f64);
    crate::interprete::mul([1.0 / l, 0.0, 0.0, -1.0 / h, 0.0, 1.0], ctm)
}

// ---------------------------------------------------------------------------------------------
// Chaînes cachées
// ---------------------------------------------------------------------------------------------

/// Vide chaque chaîne (3 octets au moins) qui porte une valeur. Rend le nombre de chaînes vidées.
fn balayer_chaines(o: &mut Object, aiguilles: &[Aiguille], n: &mut usize) {
    match o {
        Object::String(b, _) => {
            if b.len() >= LONGUEUR_MINIMALE && contient(&texte_chaine(&Object::String(b.clone(), lopdf::StringFormat::Literal)), aiguilles) {
                b.clear();
                *n += 1;
            }
        }
        Object::Array(a) => a.iter_mut().for_each(|x| balayer_chaines(x, aiguilles, n)),
        Object::Dictionary(d) => d.iter_mut().for_each(|(_, v)| balayer_chaines(v, aiguilles, n)),
        Object::Stream(s) => s.dict.iter_mut().for_each(|(_, v)| balayer_chaines(v, aiguilles, n)),
        _ => {}
    }
}

/// Texte caché du contenu marqué (`/ActualText`, `/Alt`, `/E` des opérateurs BDC et DP).
fn balayer_contenu_marque(ops: &mut [Operation], aiguilles: &[Aiguille]) -> usize {
    let mut n = 0;
    for op in ops.iter_mut() {
        if op.operator == "BDC" || op.operator == "DP" {
            for o in op.operands.iter_mut() {
                balayer_chaines(o, aiguilles, &mut n);
            }
        }
    }
    n
}

// ---------------------------------------------------------------------------------------------
// Plan
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct PlanImage {
    action: Option<ActionZone>,
    /// Pavés demandés, en pixels de l'image.
    boites: Vec<Boite>,
}

struct PlanPage {
    retire: Vec<bool>,
    /// Pavés à dessiner sur la page, en points.
    quads: Vec<Quad4>,
    /// Pavés demandés en pixels du rendu de la page (page non comprise).
    boites_rendu: Vec<Boite>,
    annots_otees: Vec<bool>,
    images: Vec<PlanImage>,
    action: Option<ActionZone>,
    repli: bool,
    /// Un rectangle de l'utilisateur couvre un dessin qui ne se retire pas morceau par morceau.
    dessin_couvert: bool,
}

/// Nombre de traits et de rectangles seuls sous un pavé au-delà duquel ils peuvent former un dessin
/// (code-barres, code QR, lettres en traits).
const TRAITS_SEULS_MAX: usize = 6;

/// Vrai si le pavé `b` couvre un contenu que la réécriture fine laisserait dans le fichier, sous le noir :
/// tracé (signature, logo vectoriel), petite image non traitée une à une, texte de remplacement caché.
fn couvre_un_dessin(p: &PageLue, b: &Boite) -> bool {
    let touche = |x0: f64, y0: f64, x1: f64, y1: f64| x0 <= b.x_max() && x1 >= b.x && y0 <= b.y_max() && y1 >= b.y;
    let mut seuls = 0;
    for s in &p.a.segments {
        let [x0, y0, x1, y1] = s.boite.map(f64::from);
        if touche(x0 - 1.0, y0 - 1.0, x1 + 1.0, y1 + 1.0) {
            if !s.simple {
                return true;
            }
            seuls += 1;
        }
    }
    let petite = |i: &crate::interprete::ImageVue| {
        let c = boite_pixels(i.ctm, &quad_de_rect([0.0, 0.0, 1.0, 1.0]));
        !p.images.iter().any(|x| x.id == i.id) && touche(c.x, c.y, c.x_max(), c.y_max())
    };
    seuls > TRAITS_SEULS_MAX || !p.a.textes_caches.is_empty() || p.a.images.iter().any(petite)
}

fn zone_inconnue(quoi: &str, zone: &IdZone) -> Erreur {
    Erreur::demande(format!("{quoi} vise la zone « {zone} », qui n'existe pas dans ce document"))
}

/// Numéro de page d'un identifiant `page:N/...`.
fn page_de(zone: &IdZone) -> Option<u32> {
    zone.as_str().strip_prefix("page:")?.split('/').next()?.parse().ok()
}

fn verifier_detection(d: &Detection, texte: &str) -> Resultat<()> {
    if texte.get(d.debut..d.fin) != Some(d.valeur.as_str()) {
        return Err(Erreur::position(format!(
            "zone {} : le texte à {}..{} n'est pas la valeur annoncée",
            d.zone, d.debut, d.fin
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Application
// ---------------------------------------------------------------------------------------------

fn remplacer_page_par_image(doc: &mut Document, pid: ObjectId, img: &DynamicImage, echelle: f64) -> Resultat<()> {
    let (wp, hp) = (img.width() as f64 / echelle, img.height() as f64 / echelle);
    let id_img = doc.add_object(Object::Stream(images::flux_image(img, None)?));
    let contenu = format!("q {wp:.3} 0 0 {hp:.3} 0 0 cm /Im0 Do Q");
    let id_c = doc.add_object(Stream::new(Dictionary::new(), contenu.into_bytes()));
    let mut xo = Dictionary::new();
    xo.set("Im0", Object::Reference(id_img));
    let mut r = Dictionary::new();
    r.set("XObject", Object::Dictionary(xo));
    let page = doc.get_dictionary_mut(pid).map_err(Erreur::interne)?;
    page.set("Contents", Object::Reference(id_c));
    page.set("Resources", Object::Dictionary(r));
    page.set(
        "MediaBox",
        Object::Array(vec![Object::Integer(0), Object::Integer(0), Object::Real(wp), Object::Real(hp)]),
    );
    for k in [
        &b"CropBox"[..],
        b"Rotate",
        b"Annots",
        b"TrimBox",
        b"BleedBox",
        b"ArtBox",
        b"Thumb",
        b"B",
        b"Metadata",
        b"PieceInfo",
    ] {
        page.remove(k);
    }
    Ok(())
}

/// Remplace le contenu d'une page : page vide (`couvrir` faux) ou pavé noir sur toute la page.
fn vider_page(doc: &mut Document, page: &PageLue, couvrir: bool) -> Resultat<()> {
    let b = page.boite;
    let contenu = if couvrir {
        format!("q 0 g {:.2} {:.2} {:.2} {:.2} re f Q", b[0], b[1], b[2] - b[0], b[3] - b[1])
    } else {
        String::new()
    };
    let id_c = doc.add_object(Stream::new(Dictionary::new(), contenu.into_bytes()));
    let d = doc.get_dictionary_mut(page.id).map_err(Erreur::interne)?;
    d.set("Contents", Object::Reference(id_c));
    d.set("Resources", Object::Dictionary(Dictionary::new()));
    for k in [&b"Annots"[..], b"Thumb", b"B", b"Metadata", b"PieceInfo"] {
        d.remove(k);
    }
    Ok(())
}

fn hacher(octets: &[u8], sel: u8) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    sel.hash(&mut h);
    octets.hash(&mut h);
    h.finish()
}

/// Ce que le nettoyage a retiré.
#[derive(Default)]
struct Nettoyage {
    info: bool,
    xmp: usize,
    pieces_jointes: bool,
    xfa: bool,
    champs_retires: usize,
    chaines: usize,
    flux_vides: Vec<u32>,
    cles_catalogue: usize,
}

/// Clés du catalogue gardées dans la sortie (ISO 32000), hors métadonnées, pièces jointes et signatures.
const CLES_DU_CATALOGUE: [&[u8]; 20] = [
    b"Type",
    b"Version",
    b"Extensions",
    b"Pages",
    b"PageLabels",
    b"Names",
    b"Dests",
    b"ViewerPreferences",
    b"PageLayout",
    b"PageMode",
    b"Outlines",
    b"Threads",
    b"OpenAction",
    b"AA",
    b"URI",
    b"AcroForm",
    b"StructTreeRoot",
    b"MarkInfo",
    b"Lang",
    b"OCProperties",
];

/// Retire les textes de remplacement de la structure (« Signature de Mme X » sur une image).
/// Un rectangle dit que ce dessin est à cacher, mais rien ne dit de façon sûre quel texte le décrit.
fn retirer_textes_de_remplacement(doc: &mut Document) {
    for (_, o) in doc.objects.iter_mut() {
        if let Object::Dictionary(d) = o {
            if d.has(b"S") && d.has(b"P") && (d.has(b"K") || d.has(b"Pg") || d.has(b"Alt")) {
                for k in [&b"Alt"[..], b"ActualText", b"E", b"T"] {
                    d.remove(k);
                }
            }
        }
    }
}

/// Pages où un rectangle demandé n'est pas entièrement noir dans la sortie. `octets` : l'original, qui donne
/// la place du rectangle ; la page produite garde la même taille à l'écran.
fn rectangles_non_noirs(octets: &[u8], sortie: &[u8], paves: &[(u32, Boite)]) -> Resultat<Vec<u32>> {
    if paves.is_empty() {
        return Ok(Vec::new());
    }
    let (avant, apres) = (Rendu::ouvrir(octets)?, Rendu::ouvrir(sortie)?);
    let mut pages: Vec<u32> = paves.iter().map(|p| p.0).collect();
    pages.sort_unstable();
    pages.dedup();
    let mut mauvaises = Vec::new();
    for page in pages {
        let echelle = 1.5;
        let (original, m) = avant.page(page as usize - 1, echelle)?;
        let image = apres.page(page as usize - 1, echelle)?.0.to_luma8();
        let (w, h) = (image.width() as i64, image.height() as i64);
        // La taille peut différer d'un pixel d'arrondi, pas plus.
        let meme_taille = (original.width() as i64 - w).abs() <= 2 && (original.height() as i64 - h).abs() <= 2;
        let noir = |b: &Boite| {
            let r = boite_pixels(m, &quad_de_rect([b.x, b.y, b.x_max(), b.y_max()]));
            let (x0, y0) = ((r.x + 2.0).ceil().max(0.0) as i64, (r.y + 2.0).ceil().max(0.0) as i64);
            let (x1, y1) = (((r.x_max() - 2.0).floor() as i64).min(w), ((r.y_max() - 2.0).floor() as i64).min(h));
            (y0..y1).all(|y| (x0..x1).all(|x| image.get_pixel(x as u32, y as u32).0[0] < 60))
        };
        if !meme_taille || !paves.iter().filter(|p| p.0 == page).all(|p| noir(&p.1)) {
            mauvaises.push(page);
        }
    }
    Ok(mauvaises)
}

fn nettoyer(doc: &mut Document, aiguilles: &[Aiguille], retires: &HashSet<ObjectId>, champs_vides: &[ObjectId]) -> Nettoyage {
    let mut n = Nettoyage {
        info: doc.trailer.remove(b"Info").is_some(),
        ..Default::default()
    };
    for (_, o) in doc.objects.iter_mut() {
        let d = match o {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &mut s.dict,
            _ => continue,
        };
        for k in [&b"Metadata"[..], b"PieceInfo"] {
            if d.remove(k).is_some() {
                n.xmp += 1;
            }
        }
        // Miniature d'une page et versions de rechange d'une image : elles gardent l'aspect d'origine.
        d.remove(b"Thumb");
        d.remove(b"Alternates");
    }
    let ids_meta: Vec<ObjectId> = doc
        .objects
        .iter()
        .filter(|(_, o)| matches!(o, Object::Stream(s) if s.dict.get(b"Type").ok().and_then(|t| t.as_name().ok()) == Some(b"Metadata")))
        .map(|(id, _)| *id)
        .collect();
    for id in &ids_meta {
        doc.objects.remove(id);
    }
    // pièces jointes
    let noms = doc.catalog().ok().and_then(|c| c.get(b"Names").ok().cloned());
    match noms {
        Some(Object::Reference(id)) => {
            if let Ok(d) = doc.get_dictionary_mut(id) {
                n.pieces_jointes = d.remove(b"EmbeddedFiles").is_some();
            }
        }
        Some(Object::Dictionary(_)) => {
            if let Ok(c) = doc.catalog_mut() {
                if let Ok(Object::Dictionary(d)) = c.get_mut(b"Names") {
                    n.pieces_jointes = d.remove(b"EmbeddedFiles").is_some();
                }
            }
        }
        _ => {}
    }
    // Catalogue : seules les clés de la norme restent. Une clé privée (un `/Info` mis là par un
    // logiciel, par exemple) part avec les clés liées aux pièces jointes et aux signatures.
    if let Ok(c) = doc.catalog_mut() {
        let cles: Vec<Vec<u8>> = c.iter().map(|(k, _)| k.clone()).collect();
        for k in cles {
            if !CLES_DU_CATALOGUE.contains(&k.as_slice()) {
                c.remove(&k);
                n.cles_catalogue += 1;
            }
        }
    }
    let ids_fichiers: Vec<ObjectId> = doc
        .objects
        .iter()
        .filter(|(_, o)| matches!(o, Object::Stream(s) if s.dict.get(b"Type").ok().and_then(|t| t.as_name().ok()) == Some(b"EmbeddedFile")))
        .map(|(id, _)| *id)
        .collect();
    for id in &ids_fichiers {
        doc.objects.remove(id);
        n.pieces_jointes = true;
    }
    // champs de formulaire hors page qui portent une valeur : leur valeur est retirée
    for id in champs_vides {
        if let Ok(d) = doc.get_dictionary_mut(*id) {
            for k in [&b"V"[..], b"DV", b"RV", b"AP"] {
                d.remove(k);
            }
            n.champs_retires += 1;
        }
    }
    // formulaire : champs dont l'annotation est partie
    let af = doc.catalog().ok().and_then(|c| c.get(b"AcroForm").ok().cloned());
    let af_id = match &af {
        Some(Object::Reference(id)) => Some(*id),
        _ => None,
    };
    if let Some(mut d) = af.as_ref().and_then(|o| dico(doc, o)).cloned() {
        n.xfa = d.remove(b"XFA").is_some();
        let mut partis: HashSet<ObjectId> = retires.clone();
        let champs: Vec<Object> = match d.get(b"Fields").ok().map(|o| deref(doc, o)) {
            Some(Object::Array(a)) => a.clone(),
            _ => vec![],
        };
        for f in &champs {
            if let (Object::Reference(id), Some(fd)) = (f, dico(doc, f)) {
                if let Some(Object::Array(k)) = fd.get(b"Kids").ok().map(|o| deref(doc, o)) {
                    if !k.is_empty() && k.iter().all(|x| matches!(x, Object::Reference(i) if partis.contains(i))) {
                        partis.insert(*id);
                    }
                }
            }
        }
        let reste: Vec<Object> = champs
            .iter()
            .filter(|f| !matches!(f, Object::Reference(i) if partis.contains(i)))
            .cloned()
            .collect();
        n.champs_retires += champs.len() - reste.len();
        for f in &reste {
            if let Object::Reference(id) = f {
                if let Ok(fd) = doc.get_dictionary_mut(*id) {
                    if let Ok(Object::Array(k)) = fd.get_mut(b"Kids") {
                        k.retain(|x| !matches!(x, Object::Reference(i) if partis.contains(i)));
                    }
                }
            }
        }
        let vide = reste.is_empty();
        d.set("Fields", Object::Array(reste));
        if vide {
            if let Ok(c) = doc.catalog_mut() {
                c.remove(b"AcroForm");
            }
        } else if let Some(id) = af_id {
            doc.objects.insert(id, Object::Dictionary(d));
        } else if let Ok(c) = doc.catalog_mut() {
            c.set("AcroForm", Object::Dictionary(d));
        }
    }
    for id in retires {
        doc.objects.remove(id);
    }
    doc.prune_objects();
    for (_, o) in doc.objects.iter_mut() {
        balayer_chaines(o, aiguilles, &mut n.chaines);
    }
    // dernier filet : un flux (hors image et police) qui porte encore une valeur est vidé
    if !aiguilles.is_empty() {
        for (id, o) in doc.objects.iter_mut() {
            let Object::Stream(s) = o else { continue };
            let st = s.dict.get(b"Subtype").ok().and_then(|t| t.as_name().ok()).unwrap_or(b"").to_vec();
            if st == b"Image" || s.dict.has(b"Length1") || st == b"Type1C" || st == b"CIDFontType0C" || st == b"OpenType" {
                continue;
            }
            let data = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
            let limite = data.len().min(2_000_000);
            let latin: String = data[..limite].iter().map(|c| *c as char).collect();
            if contient(&latin, aiguilles) || contient(&String::from_utf8_lossy(&data[..limite]), aiguilles) {
                s.set_plain_content(Vec::new());
                n.flux_vides.push(id.0);
            }
        }
    }
    n.xmp += ids_meta.len();
    n
}

/// Écrit le fichier caviardé. Voir [`crate::caviarder`].
pub fn caviarder(octets: &[u8], demande: &DemandeCaviardage, lecteur: Option<&dyn LecteurOcr>) -> Resultat<SortieCaviardage> {
    let mut doc = document::ouvrir(octets)?;
    let options = &demande.options;
    let echelle = (options.dpi.clamp(36, 600) as f32) / 72.0;
    let mut avertissements: Vec<String> = Vec::new();
    let mut parties_retirees: Vec<String> = Vec::new();
    let mut parties_non_traitees: Vec<String> = Vec::new();
    let mut actions_appliquees: Vec<ActionSurZone> = Vec::new();
    let mut compteur = Compteur::default();

    // ---------------------------------------------------------------- lecture, comme à l'extraction
    let pages: Vec<PageLue> = document::lire_pages(&doc, octets, lecteur);
    let ids_annots: HashSet<ObjectId> = pages.iter().flat_map(|p| p.annots.iter().filter_map(|a| a.id)).collect();
    let champs = document::champs_hors_page(&doc, &ids_annots);
    let texte_info = document::texte_info(&doc);
    let texte_xmp = document::texte_xmp(&doc);
    let signature = document::a_une_signature(&doc);
    let pieces_jointes = document::a_des_pieces_jointes(&doc);

    // ---------------------------------------------------------------- zones connues et contrôle de la demande
    let mut connues: HashSet<IdZone> = [ZONE_INFO, ZONE_XMP, ZONE_STRUCTURE].into_iter().map(IdZone::from).collect();
    for p in &pages {
        connues.insert(p.zone.clone());
        if p.comprise() {
            connues.extend(p.images.iter().map(|i| i.zone.clone()));
        }
        connues.extend(p.annots.iter().map(|a| a.zone.clone()));
    }
    connues.extend(champs.iter().map(|c| c.zone.clone()));
    for d in &demande.detections {
        if !connues.contains(&d.zone) {
            return Err(zone_inconnue("une détection", &d.zone));
        }
    }
    for a in &demande.actions {
        if !connues.contains(&a.zone) {
            return Err(zone_inconnue("une action", &a.zone));
        }
    }
    for r in &demande.remplacements {
        if let PorteeValeur::Zones(zs) = &r.portee {
            if let Some(z) = zs.iter().find(|z| !connues.contains(*z)) {
                return Err(zone_inconnue("une valeur", z));
            }
        }
        if r.valeur.formes().all(|f| Aiguille::nouvelle(f, None).is_none()) {
            avertissements.push(format!(
                "Une valeur {} a moins de {LONGUEUR_MINIMALE} lettres ou chiffres : l'outil ne la cherche pas dans le texte.",
                r.valeur.categorie.etiquette()
            ));
        }
    }
    for p in &demande.paves {
        if let Some(z) = &p.zone {
            if !connues.contains(z) {
                return Err(zone_inconnue("un pavé", z));
            }
        }
        let page = p.page.or_else(|| p.zone.as_ref().and_then(page_de));
        match page {
            Some(n) if pages.iter().any(|x| x.numero == n) => {}
            Some(n) => return Err(Erreur::demande(format!("un pavé vise la page {n}, qui n'existe pas"))),
            None => return Err(Erreur::demande("un pavé ne dit ni sa page ni sa zone")),
        }
        if p.repere == Repere::Pixels && p.zone.is_none() {
            return Err(Erreur::demande("un pavé en pixels doit nommer sa zone (image ou page lue par l'OCR)"));
        }
    }

    // ---------------------------------------------------------------- plan, page par page
    let mut plans: Vec<PlanPage> = Vec::with_capacity(pages.len());
    for p in &pages {
        let partie = format!("page {}", p.numero);
        let aig = aiguilles_pour(demande, &p.zone);
        let (mut retire, comptes) = glyphes_a_retirer(&p.a.glyphes, &aig);
        compteur.par_aiguille(&p.zone, GenreZone::Corps, &partie, &aig, &comptes, demande);
        // détections placées dans le texte de la page
        if p.comprise() {
            for d in demande.detections_pour(&p.zone) {
                verifier_detection(d, &p.texte.texte)?;
                let mut nouveau = false;
                for (i, (a, b)) in p.texte.portees.iter().enumerate() {
                    if *a < d.fin && d.debut < *b {
                        nouveau |= !retire[i];
                        retire[i] = true;
                    }
                }
                if nouveau {
                    compteur.ajouter(
                        &p.zone,
                        GenreZone::Corps,
                        &partie,
                        remplacement_de(demande, &d.valeur, d.categorie),
                        Some(d.categorie),
                        1,
                    );
                }
            }
        }
        // pavés demandés
        let mut quads_demandes: Vec<Quad4> = Vec::new();
        let mut boites_rendu: Vec<Boite> = Vec::new();
        let mut paves_points: Vec<Boite> = Vec::new();
        let mut plans_images: Vec<PlanImage> = p.images.iter().map(|_| PlanImage::default()).collect();
        for pave in &demande.paves {
            let page = pave.page.or_else(|| pave.zone.as_ref().and_then(page_de));
            if page != Some(p.numero) {
                continue;
            }
            match pave.repere {
                Repere::PointsPdf => {
                    let b = pave.boite;
                    for (i, g) in p.a.glyphes.iter().enumerate() {
                        // une lettre couverte au cinquième part en entier : son texte ne reste pas sous le noir
                        let lettre = boite_pixels(crate::interprete::ID, &g.quad);
                        let centre = noyau::Point { x: lettre.x + lettre.largeur / 2.0, y: lettre.y + lettre.hauteur / 2.0 };
                        if b.contient_point(centre) || lettre.part_couverte_par(&b) >= 0.2 {
                            retire[i] = true;
                        }
                    }
                    paves_points.push(b);
                    quads_demandes.push(quad_de_rect([b.x, b.y, b.x_max(), b.y_max()]));
                }
                Repere::Pixels => {
                    let z = pave.zone.as_ref().expect("contrôlé plus haut");
                    if let Some(k) = p.images.iter().position(|i| &i.zone == z).filter(|_| p.comprise()) {
                        plans_images[k].boites.push(pave.boite);
                    } else if z == &p.zone && !p.comprise() {
                        boites_rendu.push(pave.boite);
                    } else {
                        return Err(Erreur::demande(format!("un pavé en pixels vise la zone « {z} », qui n'est pas une image")));
                    }
                }
            }
        }
        let mut quads = paves(&p.a.glyphes, &retire);
        quads.extend(quads_demandes);
        // annotations et champs
        let mut annots_otees = vec![false; p.annots.len()];
        for (k, a) in p.annots.iter().enumerate() {
            let genre = if a.champ { GenreZone::Champ } else { GenreZone::Annotation };
            let aig_a = aiguilles_pour(demande, &a.zone);
            let trouvees_a = trouvees(&a.fouille, &aig_a);
            let detections = demande.detections_pour(&a.zone);
            for d in &detections {
                verifier_detection(d, &a.texte)?;
            }
            let action = demande.action_pour(&a.zone);
            // une annotation se dessine PAR-DESSUS la page : sous un rectangle, elle part en entier
            let couverte = a
                .rect
                .is_some_and(|r| paves_points.iter().any(|b| b.intersection(&Boite::depuis_coins(r[0], r[1], r[2], r[3])).is_some()));
            if couverte && trouvees_a.is_empty() && detections.is_empty() && action.is_none() {
                annots_otees[k] = true;
                continue;
            }
            if trouvees_a.is_empty() && detections.is_empty() && action.is_none() {
                continue;
            }
            annots_otees[k] = true;
            let partie_a = format!("page {}, {}", p.numero, if a.champ { "champ de formulaire" } else { "annotation" });
            for i in &trouvees_a {
                let r = aig_a[*i].remplacement;
                compteur.ajouter(&a.zone, genre, &partie_a, r, r.map(|r| demande.remplacements[r].valeur.categorie), 1);
            }
            for d in &detections {
                let r = remplacement_de(demande, &d.valeur, d.categorie);
                if !trouvees_a.iter().any(|i| r.is_some() && aig_a[*i].remplacement == r) {
                    compteur.ajouter(&a.zone, genre, &partie_a, r, Some(d.categorie), 1);
                }
            }
            if let Some(action) = action {
                actions_appliquees.push(ActionSurZone { zone: a.zone.clone(), action });
            }
            // une note repliée, une bulle et un lien n'ont pas de texte visible dans leur rectangle
            let visible = !matches!(a.sous_type.as_slice(), b"Text" | b"Popup" | b"Link");
            if let Some(r) = a.rect {
                if (visible && action != Some(ActionZone::Retirer)) || action == Some(ActionZone::Couvrir) {
                    quads.push(quad_de_rect(r));
                }
            }
        }
        // une bulle suit son annotation
        let otees_ids: HashSet<ObjectId> = p.annots.iter().zip(&annots_otees).filter(|(_, o)| **o).filter_map(|(a, _)| a.id).collect();
        for (k, a) in p.annots.iter().enumerate() {
            if a.parent.is_some_and(|id| otees_ids.contains(&id)) {
                annots_otees[k] = true;
            }
        }
        // images
        for (k, im) in p.images.iter().enumerate() {
            plans_images[k].action = demande.action_pour(&im.zone).or(if options.images == ModeImages::Pave {
                Some(ActionZone::Couvrir)
            } else {
                None
            });
        }
        let dessin_couvert = paves_points.iter().any(|b| couvre_un_dessin(p, b));
        plans.push(PlanPage {
            retire,
            quads,
            boites_rendu,
            annots_otees,
            images: plans_images,
            action: demande.action_pour(&p.zone),
            repli: !p.comprise() || options.tout_en_image || dessin_couvert,
            dessin_couvert,
        });
    }

    // ---------------------------------------------------------------- métadonnées et structure : comptes
    let aig_structure = aiguilles_avec_detections(demande, &IdZone::from(ZONE_STRUCTURE));
    for (zone, texte, partie) in [(ZONE_INFO, &texte_info, "/Info"), (ZONE_XMP, &texte_xmp, "métadonnées XMP")] {
        if let Some(t) = texte {
            let z = IdZone::from(zone);
            let aig = aiguilles_avec_detections(demande, &z);
            for i in trouvees(t, &aig) {
                let r = aig[i].remplacement;
                compteur.ajouter(&z, GenreZone::Metadonnee, partie, r, r.map(|r| demande.remplacements[r].valeur.categorie), 1);
            }
        }
    }
    let mut champs_vides: Vec<ObjectId> = Vec::new();
    let mut aig_champs: Vec<Aiguille> = Vec::new();
    for c in &champs {
        let aig = aiguilles_avec_detections(demande, &c.zone);
        let t = trouvees(&c.texte, &aig);
        let action = demande.action_pour(&c.zone);
        if !t.is_empty() || !demande.detections_pour(&c.zone).is_empty() || action.is_some() {
            champs_vides.push(c.id);
            for i in t {
                let r = aig[i].remplacement;
                compteur.ajouter(
                    &c.zone,
                    GenreZone::Champ,
                    "champ de formulaire",
                    r,
                    r.map(|r| demande.remplacements[r].valeur.categorie),
                    1,
                );
            }
            if let Some(action) = action {
                actions_appliquees.push(ActionSurZone { zone: c.zone.clone(), action });
            }
            aig_champs.extend(aig.into_iter().filter(|a| a.remplacement.is_none()));
        }
    }
    // Formes du balayage final : valeurs de portée « document » ou « structure », plus les détections des zones sans position.
    let mut aig_balayage = aig_structure.clone();
    for a in aig_champs {
        if !aig_balayage.iter().any(|x| x.compact == a.compact) {
            aig_balayage.push(a);
        }
    }

    // ---------------------------------------------------------------- application
    let mut rendu: Option<Rendu> = None;
    let mut retires: HashSet<ObjectId> = HashSet::new();
    let mut retraits_formes: HashMap<ObjectId, HashMap<usize, Vec<Retrait>>> = HashMap::new();
    let mut supprimes_formes: HashMap<ObjectId, HashSet<usize>> = HashMap::new();
    let mut formes: BTreeMap<ObjectId, Vec<Operation>> = BTreeMap::new();
    /// Travail sur un objet image, réuni sur toutes les pages qui le dessinent.
    #[derive(Default)]
    struct TravailObjet {
        zones: Vec<IdZone>,
        boites: Vec<Boite>,
        action: Option<ActionZone>,
        page_entiere: bool,
    }
    let mut travaux: BTreeMap<ObjectId, TravailObjet> = BTreeMap::new();

    for (rang, (p, plan)) in pages.iter().zip(&plans).enumerate() {
        let partie = format!("page {}", p.numero);
        let tous_annots: Vec<ObjectId> = p.annots.iter().filter_map(|a| a.id).collect();
        // -------- action de l'utilisateur sur la page entière
        if let Some(action) = plan.action {
            vider_page(&mut doc, p, action == ActionZone::Couvrir)?;
            retires.extend(tous_annots);
            actions_appliquees.push(ActionSurZone { zone: p.zone.clone(), action });
            for im in &p.images {
                if let Some(a) = demande.action_pour(&im.zone) {
                    actions_appliquees.push(ActionSurZone {
                        zone: im.zone.clone(),
                        action: a,
                    });
                }
            }
            continue;
        }
        // -------- repli image
        if plan.repli {
            if rendu.is_none() {
                rendu = Some(Rendu::ouvrir(octets)?);
            }
            let (mut img, m) = rendu.as_ref().expect("ouvert").page(rang, echelle)?;
            let mut boites: Vec<Boite> = plan.quads.iter().map(|q| boite_pixels(m, q).dilatee(1.0)).collect();
            boites.extend(plan.boites_rendu.iter().copied());
            let mut aig = aiguilles_avec_detections(demande, &p.zone);
            let mut detections: Vec<&Detection> = if p.comprise() { Vec::new() } else { demande.detections_pour(&p.zone) };
            let mut image_a_lire = false;
            for (im, pi) in p.images.iter().zip(&plan.images) {
                // page comprise rendue en image (option « tout en image ») : ses images gardent leur zone
                for a in aiguilles_avec_detections(demande, &im.zone) {
                    if !aig.iter().any(|x| x.compact == a.compact) {
                        aig.push(a);
                    }
                }
                for ctm in &im.ctms {
                    if pi.action.is_some() {
                        boites.push(boite_pixels(m, &[app(*ctm, 0.0, 0.0), app(*ctm, 1.0, 0.0), app(*ctm, 1.0, 1.0), app(*ctm, 0.0, 1.0)]).dilatee(1.0));
                    }
                    let vers_page = image_vers_page(*ctm, im.largeur, im.hauteur);
                    for b in &pi.boites {
                        let q = [
                            app(vers_page, b.x, b.y_max()),
                            app(vers_page, b.x_max(), b.y_max()),
                            app(vers_page, b.x_max(), b.y),
                            app(vers_page, b.x, b.y),
                        ];
                        boites.push(boite_pixels(m, &q).dilatee(1.0));
                    }
                }
                match pi.action {
                    Some(action) => actions_appliquees.push(ActionSurZone { zone: im.zone.clone(), action }),
                    None => image_a_lire = true,
                }
            }
            detections.retain(|d| d.zone == p.zone);
            let mut zones_lues: Vec<&IdZone> = vec![&p.zone];
            zones_lues.extend(p.images.iter().map(|i| &i.zone));
            let travail = TravailImage {
                boites,
                aiguilles: &aig,
                valeurs: valeurs_ocr(demande, &zones_lues),
                detections,
                tours: options.tours_ocr_max,
                page_entiere: true,
            };
            let bilan = images::traiter_image(&mut img, lecteur, &travail);
            compter_image(&mut compteur, &p.zone, GenreZone::Corps, &partie, &aig, &bilan, demande);
            let lue_sans_ocr = p.comprise() && !image_a_lire;
            if lecteur.is_none() && !lue_sans_ocr {
                parties_non_traitees.push(format!("{partie} : rendue en image sans relecture (OCR absent)"));
            }
            if let Some(e) = &bilan.erreur_ocr {
                parties_non_traitees.push(format!("{partie} : rendue en image, relecture en échec ({e})"));
            }
            // Une page comprise sans image à lire est couverte par ses pavés : la lecture OCR n'est qu'un filet de plus.
            if let Some(r) = bilan.lecture_refusee.as_ref().filter(|_| !lue_sans_ocr) {
                parties_non_traitees.push(format!("{partie} : rendue en image, {r}"));
            }
            if bilan.reste_lisible {
                vider_page(&mut doc, p, true)?;
                avertissements.push(format!(
                    "Page {} : une valeur restait lisible après {} lectures. La page entière est couverte d'un pavé.",
                    p.numero, bilan.tours
                ));
            } else {
                remplacer_page_par_image(&mut doc, p.id, &img, echelle as f64)?;
                let raison = if p.comprise() && plan.dessin_couvert {
                    "un rectangle couvre un dessin ou une signature".to_string()
                } else if p.comprise() {
                    "option « tout en image »".to_string()
                } else {
                    p.raisons.join(" ; ")
                };
                avertissements.push(format!(
                    "Page {} : remplacée par son image caviardée ({raison}). Son texte n'est plus cherchable.",
                    p.numero
                ));
            }
            retires.extend(tous_annots);
            continue;
        }
        // -------- caviardage fin
        let mut par_flux: HashMap<FluxId, HashMap<usize, Vec<Retrait>>> = HashMap::new();
        for (i, g) in p.a.glyphes.iter().enumerate() {
            if plan.retire[i] {
                par_flux
                    .entry(g.flux)
                    .or_default()
                    .entry(g.op)
                    .or_default()
                    .push((g.elem, g.debut, g.len, g.ajust));
            }
        }
        let mut supprimes: HashMap<FluxId, HashSet<usize>> = HashMap::new();
        for (im, pi) in p.images.iter().zip(&plan.images) {
            let t = travaux.entry(im.id).or_default();
            t.zones.push(im.zone.clone());
            t.page_entiere |= im.page_entiere;
            t.boites.extend(pi.boites.iter().copied());
            // le texte de la page au-dessus de l'image est aussi noirci dans ses pixels (scan avec couche texte)
            for ctm in &im.ctms {
                if let Some(vers_image) = page_vers_image(*ctm, im.largeur, im.hauteur) {
                    for q in &plan.quads {
                        let b = boite_pixels(vers_image, q);
                        if b.x_max() >= 0.0 && b.x <= im.largeur as f64 && b.y_max() >= 0.0 && b.y <= im.hauteur as f64 {
                            t.boites.push(b.dilatee(1.0));
                        }
                    }
                }
            }
            match pi.action {
                Some(ActionZone::Retirer) => {
                    for (flux, op) in &im.usages {
                        supprimes.entry(*flux).or_default().insert(*op);
                    }
                    actions_appliquees.push(ActionSurZone {
                        zone: im.zone.clone(),
                        action: ActionZone::Retirer,
                    });
                    t.action = t.action.or(Some(ActionZone::Retirer));
                }
                Some(ActionZone::Couvrir) => {
                    actions_appliquees.push(ActionSurZone {
                        zone: im.zone.clone(),
                        action: ActionZone::Couvrir,
                    });
                    t.action = Some(ActionZone::Couvrir);
                }
                None => {}
            }
        }
        for (id, fops) in &p.a.flux {
            formes.entry(*id).or_insert_with(|| fops.clone());
            if let Some(r) = par_flux.remove(&Some(*id)) {
                let cible = retraits_formes.entry(*id).or_default();
                for (op, v) in r {
                    cible.entry(op).or_default().extend(v);
                }
            }
            if let Some(s) = supprimes.remove(&Some(*id)) {
                supprimes_formes.entry(*id).or_default().extend(s);
            }
        }
        let mut ops = p.ops.clone();
        let n_bdc = balayer_contenu_marque(&mut ops, &aig_balayage);
        let vide_r = HashMap::new();
        let vide_s = HashSet::new();
        let retraits_page = par_flux.get(&None).unwrap_or(&vide_r);
        let supprimes_page = supprimes.get(&None).unwrap_or(&vide_s);
        if !retraits_page.is_empty() || !supprimes_page.is_empty() || !plan.quads.is_empty() || n_bdc > 0 {
            let mut neuf = vec![Operation::new("q", vec![])];
            neuf.extend(reecrire(&ops, retraits_page, supprimes_page));
            neuf.push(Operation::new("Q", vec![]));
            if !plan.quads.is_empty() {
                neuf.extend(ops_paves(&plan.quads));
            }
            let data = Content { operations: neuf }.encode().map_err(Erreur::interne)?;
            doc.change_page_content(p.id, data).map_err(Erreur::interne)?;
        }
        if plan.annots_otees.iter().any(|o| *o) {
            let garde: Vec<Object> = p
                .annots
                .iter()
                .zip(&plan.annots_otees)
                .filter(|(_, o)| !**o)
                .map(|(a, _)| a.objet.clone())
                .collect();
            let otees: Vec<&AnnotLue> = p.annots.iter().zip(&plan.annots_otees).filter(|(_, o)| **o).map(|(a, _)| a).collect();
            parties_retirees.push(format!("{partie} : {} annotation(s) ou champ(s)", otees.len()));
            retires.extend(otees.iter().filter_map(|a| a.id));
            let d = doc.get_dictionary_mut(p.id).map_err(Erreur::interne)?;
            if garde.is_empty() {
                d.remove(b"Annots");
            } else {
                d.set("Annots", Object::Array(garde));
            }
        }
    }

    // -------- XObjects formulaires : une seule réécriture, pour toutes les pages qui les dessinent
    for (id, fops) in &formes {
        let mut fops = fops.clone();
        let n_bdc = balayer_contenu_marque(&mut fops, &aig_balayage);
        let r = retraits_formes.get(id);
        let s = supprimes_formes.get(id);
        if r.is_some() || s.is_some() || n_bdc > 0 {
            let data = Content {
                operations: reecrire(&fops, r.unwrap_or(&HashMap::new()), s.unwrap_or(&HashSet::new())),
            }
            .encode()
            .map_err(Erreur::interne)?;
            if let Ok(Object::Stream(st)) = doc.get_object_mut(*id) {
                st.set_plain_content(data);
            }
        }
    }

    // -------- images : un seul passage par objet
    let images_par_id: HashMap<ObjectId, &ImagePage> = pages.iter().flat_map(|p| p.images.iter().map(|i| (i.id, i))).collect();
    for (id, t) in &travaux {
        let im = images_par_id[id];
        let zone = &t.zones[0];
        let genre = if t.page_entiere { GenreZone::Scan } else { GenreZone::Image };
        let partie = format!("page {}, image {}", page_de(zone).unwrap_or(0), id.0);
        if t.action.is_some() {
            doc.objects.insert(*id, Object::Stream(images::flux_pave()));
            continue;
        }
        let mut aig: Vec<Aiguille> = Vec::new();
        let mut detections: Vec<&Detection> = Vec::new();
        for z in &t.zones {
            for a in aiguilles_avec_detections(demande, z) {
                if !aig.iter().any(|x| x.compact == a.compact) {
                    aig.push(a);
                }
            }
            detections.extend(demande.detections_pour(z));
        }
        let mut img = im.decodee.clone();
        let travail = TravailImage {
            boites: t.boites.clone(),
            aiguilles: &aig,
            valeurs: valeurs_ocr(demande, &t.zones.iter().collect::<Vec<_>>()),
            detections,
            tours: options.tours_ocr_max,
            page_entiere: t.page_entiere,
        };
        let bilan = images::traiter_image(&mut img, lecteur, &travail);
        compter_image(&mut compteur, zone, genre, &partie, &aig, &bilan, demande);
        if lecteur.is_none() {
            parties_non_traitees.push(format!("{partie} : non lue (OCR absent)"));
        }
        if let Some(e) = &bilan.erreur_ocr {
            parties_non_traitees.push(format!("{partie} : lecture en échec ({e})"));
        }
        if let Some(r) = &bilan.lecture_refusee {
            parties_non_traitees.push(format!("{partie} : {r}"));
        }
        if bilan.reste_lisible {
            doc.objects.insert(*id, Object::Stream(images::flux_pave()));
            avertissements.push(format!(
                "{partie} : une valeur restait lisible après {} lectures. L'image est remplacée par un pavé.",
                bilan.tours
            ));
        } else if bilan.modifiee {
            let ancien = match doc.get_object(*id) {
                Ok(Object::Stream(s)) => Some(s.dict.clone()),
                _ => None,
            };
            doc.objects.insert(*id, Object::Stream(images::flux_image(&img, ancien.as_ref())?));
        }
    }

    // -------- nettoyage
    if demande.paves.iter().any(|p| p.repere == Repere::PointsPdf) {
        retirer_textes_de_remplacement(&mut doc);
    }
    let n = nettoyer(&mut doc, &aig_balayage, &retires, &champs_vides);
    if n.info {
        parties_retirees.push("/Info (auteur, titre, dates, logiciel)".to_string());
    }
    if n.xmp > 0 {
        parties_retirees.push("métadonnées XMP et données privées des logiciels (/Metadata, /PieceInfo)".to_string());
    }
    if n.pieces_jointes || pieces_jointes {
        parties_retirees.push("pièces jointes".to_string());
        avertissements.push("Le PDF avait des pièces jointes. L'outil ne les lit pas : il les a retirées.".to_string());
    }
    if n.xfa {
        parties_retirees.push("formulaire XFA".to_string());
    }
    if n.cles_catalogue > 0 {
        parties_retirees.push(format!(
            "{} entrée(s) du catalogue hors norme ou liées aux métadonnées, pièces jointes et signatures",
            n.cles_catalogue
        ));
    }
    if n.champs_retires > 0 {
        parties_retirees.push(format!("{} champ(s) de formulaire", n.champs_retires));
    }
    if n.chaines > 0 {
        compteur.ajouter(
            &IdZone::from(ZONE_STRUCTURE),
            GenreZone::Structure,
            "chaînes du document (signets, noms, actions)",
            None,
            None,
            n.chaines,
        );
    }
    for id in &n.flux_vides {
        avertissements.push(format!("L'objet {id} portait encore une valeur dans ses octets : l'outil a vidé son contenu."));
    }
    if signature {
        avertissements.push("Le PDF portait une signature numérique. Elle n'est plus valide après le caviardage.".to_string());
    }
    if texte_xmp.as_deref().is_some_and(|t| t.contains("pdfaid") || t.contains("PDF/A")) || octets.windows(11).any(|f| f == b"pdfaid:part") {
        avertissements.push("Le PDF se disait conforme PDF/A. La sortie ne garde pas cette conformité.".to_string());
    }
    parties_retirees.push("anciennes révisions et objets sans lien (le fichier est réécrit en entier)".to_string());

    // -------- écriture
    doc.prune_objects();
    doc.renumber_objects();
    doc.compress();
    // La queue du fichier ne garde que la racine : pas d'`/Info`, pas d'ancien `/ID`, pas de `/Prev`.
    let cles: Vec<Vec<u8>> = doc.trailer.iter().map(|(k, _)| k.clone()).collect();
    for k in cles {
        if k != b"Root" {
            doc.trailer.remove(&k);
        }
    }
    let mut premier: Vec<u8> = Vec::new();
    doc.save_to(&mut premier).map_err(|e| Erreur::interne(format!("écriture du PDF : {e}")))?;
    // Nouvel identifiant, tiré du contenu de la sortie : il ne relie pas la sortie à l'original.
    let id: Vec<u8> = hacher(&premier, 1).to_be_bytes().into_iter().chain(hacher(&premier, 2).to_be_bytes()).collect();
    let chaine = Object::String(id, lopdf::StringFormat::Hexadecimal);
    doc.trailer.set("ID", Object::Array(vec![chaine.clone(), chaine]));
    let mut sortie: Vec<u8> = Vec::with_capacity(premier.len() + 64);
    doc.save_to(&mut sortie).map_err(|e| Erreur::interne(format!("écriture du PDF : {e}")))?;
    parties_retirees.push("identifiant /ID de l'original (remplacé)".to_string());

    // -------- les rectangles de l'utilisateur sont-ils vraiment noirs dans la page produite ?
    let paves: Vec<(u32, Boite)> = demande
        .paves
        .iter()
        .filter(|p| p.repere == Repere::PointsPdf)
        .filter_map(|p| Some((p.page.or_else(|| p.zone.as_ref().and_then(page_de))?, p.boite)))
        .filter(|(n, _)| pages.iter().zip(&plans).any(|(p, plan)| p.numero == *n && plan.action.is_none()))
        .collect();
    for page in rectangles_non_noirs(octets, &sortie, &paves)? {
        parties_non_traitees.push(format!("page {page} : un rectangle demandé n'est pas entièrement noir dans la sortie"));
    }

    let mut s = SortieCaviardage::nouvelle(sortie);
    s.remplacements = compteur.finir(demande);
    s.actions_appliquees = actions_appliquees;
    s.parties_retirees = parties_retirees;
    s.parties_non_traitees = parties_non_traitees;
    s.avertissements = avertissements;
    Ok(s)
}

/// Valeurs à chercher par la crate `ocr` dans la lecture de ces zones :
/// les valeurs de leur portée, plus la valeur de chaque détection qui les vise.
fn valeurs_ocr(demande: &DemandeCaviardage, zones: &[&IdZone]) -> Vec<ValeurACaviarder> {
    let mut v: Vec<ValeurACaviarder> = Vec::new();
    for r in demande.remplacements.iter().filter(|r| zones.iter().any(|z| r.concerne(z))) {
        if !v.contains(&r.valeur) {
            v.push(r.valeur.clone());
        }
    }
    for z in zones {
        for d in demande.detections_pour(z) {
            if !v.iter().any(|x| x.formes().any(|f| f == d.valeur)) {
                v.push(ValeurACaviarder::nouvelle(d.categorie, d.valeur.clone()));
            }
        }
    }
    v
}

fn compter_image(compteur: &mut Compteur, zone: &IdZone, genre: GenreZone, partie: &str, aig: &[Aiguille], bilan: &BilanImage, demande: &DemandeCaviardage) {
    compteur.par_aiguille(zone, genre, partie, aig, &bilan.comptes, demande);
    compteur.ajouter(zone, genre, partie, None, None, bilan.positionnelles);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interprete::mul;

    fn glyphe(texte: &str, x: f64, y: f64) -> GlypheVu {
        GlypheVu {
            flux: None,
            op: 0,
            elem: 0,
            debut: 0,
            len: 1,
            texte: texte.to_string(),
            quad: [(x, y - 2.0), (x + 6.0, y - 2.0), (x + 6.0, y + 8.0), (x, y + 8.0)],
            ajust: -600.0,
            hauteur: 10.0,
        }
    }

    fn ligne(texte: &str, x0: f64, y: f64) -> Vec<GlypheVu> {
        texte.chars().enumerate().map(|(i, c)| glyphe(&c.to_string(), x0 + 6.0 * i as f64, y)).collect()
    }

    #[test]
    fn matrices_d_image() {
        // image de 400 × 200 pixels dessinée sur 200 × 100 points en (100, 400)
        let ctm: M = [200.0, 0.0, 0.0, 100.0, 100.0, 400.0];
        let vers_image = page_vers_image(ctm, 400, 200).unwrap();
        let vers_page = image_vers_page(ctm, 400, 200);
        // le coin haut gauche de l'image est en (100, 500) sur la page
        assert_eq!(app(vers_page, 0.0, 0.0), (100.0, 500.0));
        assert_eq!(app(vers_page, 400.0, 200.0), (300.0, 400.0));
        let (x, y) = app(vers_image, 150.0, 450.0);
        assert!((x - 100.0).abs() < 1e-9 && (y - 100.0).abs() < 1e-9);
        let aller_retour = mul(vers_page, vers_image);
        for (a, b) in aller_retour.iter().zip([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]) {
            assert!((a - b).abs() < 1e-9);
        }
        let b = boite_pixels(vers_image, &quad_de_rect([100.0, 400.0, 200.0, 450.0]));
        assert_eq!(b, Boite::nouvelle(0.0, 100.0, 200.0, 100.0));
    }

    #[test]
    fn valeur_dans_l_ordre_geometrique_quand_le_flux_est_inverse() {
        // le flux écrit « Durand » avant « Jeanne », sur la même ligne
        let mut g = ligne("Durand", 148.0, 700.0);
        g.extend(ligne("Jeanne", 100.0, 700.0));
        let aig = vec![Aiguille::nouvelle("Jeanne Durand", Some(0)).unwrap()];
        let (retire, comptes) = glyphes_a_retirer(&g, &aig);
        assert!(retire.iter().all(|r| *r));
        assert_eq!(comptes, vec![1]);
        // deux mots séparés par un blanc : un pavé par suite continue
        assert_eq!(paves(&g, &retire).len(), 2);
    }

    #[test]
    fn valeur_sur_deux_lignes_et_limites_de_mot() {
        let mut g = ligne("12 rue des Lilas", 100.0, 700.0);
        g.extend(ligne("31000 Toulouse", 100.0, 686.0));
        g.extend(ligne("Toulouseville", 100.0, 672.0));
        let aig = vec![
            Aiguille::nouvelle("12 rue des Lilas 31000 Toulouse", None).unwrap(),
            Aiguille::nouvelle("Toulouse", None).unwrap(),
        ];
        let (retire, comptes) = glyphes_a_retirer(&g, &aig);
        assert!(retire[..30].iter().all(|r| *r), "l'adresse sur deux lignes est prise en entier");
        assert!(retire[30..].iter().all(|r| !*r), "« Toulouseville » reste : pas de limite de mot");
        assert_eq!(comptes[0], 1);
        // un pavé par ligne ; l'espace entre les mots est un glyphe : la suite est continue
        assert_eq!(paves(&g, &retire).len(), 2);
    }

    #[test]
    fn le_plus_d_un_numero_part_avec_lui() {
        let g = ligne("Tel +33 6 39 98 52 40.", 100.0, 700.0);
        let aig = vec![Aiguille::nouvelle("33 6 39 98 52 40", None).unwrap()];
        let (retire, _) = glyphes_a_retirer(&g, &aig);
        let reste: String = g.iter().zip(&retire).filter(|(_, r)| !**r).map(|(g, _)| g.texte.as_str()).collect();
        assert_eq!(reste.replace(' ', ""), "Tel.");
    }

    #[test]
    fn numero_de_page_d_une_zone() {
        assert_eq!(page_de(&IdZone::from("page:12/image:5")), Some(12));
        assert_eq!(page_de(&IdZone::from("page:3/corps")), Some(3));
        assert_eq!(page_de(&IdZone::from("structure")), None);
    }
}
