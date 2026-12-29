//! Interprète des flux de contenu : place de chaque glyphe, texte de la page, réécriture sans
//! les glyphes à retirer.
//!
//! Opérateurs suivis : q, Q, cm, BT, Tf, Td, TD, Tm, T*, Tc, Tw, Tz, TL, Ts, Tj, TJ, ', ", Do, BI,
//! BDC, DP. Les XObjects formulaires sont suivis sur 8 niveaux, avec l'état texte de l'appelant.

use crate::police::{deref, dico, nombre, Police};
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// Matrice PDF `[a b c d e f]`.
pub type M = [f64; 6];
pub const ID: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
/// Quadrilatère : bas-gauche, bas-droit, haut-droit, haut-gauche, dans l'espace de la page.
pub type Quad4 = [(f64, f64); 4];

/// a puis b.
pub fn mul(a: M, b: M) -> M {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

pub fn app(m: M, x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

pub fn inverse(m: M) -> Option<M> {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 {
        return None;
    }
    Some([
        m[3] / det,
        -m[1] / det,
        -m[2] / det,
        m[0] / det,
        (m[2] * m[5] - m[3] * m[4]) / det,
        (m[1] * m[4] - m[0] * m[5]) / det,
    ])
}

/// `None` : flux de la page. `Some(id)` : flux d'un XObject formulaire.
pub type FluxId = Option<ObjectId>;

/// Un glyphe montré par la page.
#[derive(Clone, Debug)]
pub struct GlypheVu {
    pub flux: FluxId,
    /// Rang de l'opérateur dans son flux.
    pub op: usize,
    /// Rang de l'élément dans le tableau TJ (0 pour Tj).
    pub elem: usize,
    /// Place du code dans la chaîne, en octets.
    pub debut: usize,
    pub len: usize,
    pub texte: String,
    pub quad: Quad4,
    /// Valeur TJ qui remplace l'avance du glyphe.
    pub ajust: f64,
    pub hauteur: f64,
}

/// Une image dessinée par la page.
#[derive(Clone, Debug)]
pub struct ImageVue {
    pub id: ObjectId,
    /// Matrice qui place le carré unité de l'image dans la page.
    pub ctm: M,
    pub flux: FluxId,
    pub op: usize,
}

#[derive(Default)]
pub struct Analyse {
    pub glyphes: Vec<GlypheVu>,
    pub images: Vec<ImageVue>,
    pub images_en_ligne: usize,
    /// Glyphes sans Unicode.
    pub inconnus: usize,
    /// Raisons de ne pas faire confiance à la lecture.
    pub douteuses: Vec<String>,
    /// Opérateurs des XObjects formulaires rencontrés.
    pub flux: BTreeMap<ObjectId, Vec<Operation>>,
    /// Textes du contenu marqué (`/ActualText`, `/Alt`, `/E` des opérateurs BDC et DP).
    pub textes_caches: Vec<String>,
    /// Nombre d'opérateurs qui peignent un tracé ou un dégradé (`f`, `S`, `B`, `sh`...).
    /// Un texte dessiné en tracés ne passe pas par les opérateurs de texte.
    pub traces: usize,
    /// Boîtes droites des morceaux de tracé peints, en points de la page : `[x0, y0, x1, y1]`.
    pub segments: Vec<SegmentPeint>,
}

/// Un morceau de tracé peint sur la page.
#[derive(Clone, Copy, Debug)]
pub struct SegmentPeint {
    pub boite: [f32; 4],
    /// Un seul rectangle ou un seul trait : cadre, fond, ligne d'un tableau. Il ne porte pas de dessin à lui seul.
    pub simple: bool,
}

/// Le tracé en cours, en points de la page.
#[derive(Default)]
struct Chemin {
    segments: Vec<[f32; 4]>,
    courant: Option<(f64, f64)>,
    depart: Option<(f64, f64)>,
}

impl Chemin {
    fn aller(&mut self, p: (f64, f64)) {
        self.courant = Some(p);
        self.depart = Some(p);
    }

    /// Morceau de `courant` au dernier point, contenu dans la boîte de tous les points.
    fn tracer(&mut self, points: &[(f64, f64)]) {
        let tous = self.courant.iter().chain(points);
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for (x, y) in tous {
            let (x, y) = (*x as f32, *y as f32);
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
        self.segments.push(b);
        self.courant = points.last().copied();
    }
}

pub struct Interp<'a> {
    pub doc: &'a Document,
    polices: HashMap<ObjectId, Rc<Police>>,
    pub a: Analyse,
}

#[derive(Clone)]
struct Etat {
    ctm: M,
    police: Option<Rc<Police>>,
    fs: f64,
    tc: f64,
    tw: f64,
    th: f64,
    tl: f64,
    rise: f64,
}

fn n(op: &Operation, i: usize) -> f64 {
    op.operands.get(i).and_then(nombre).unwrap_or(0.0)
}

/// Texte d'une chaîne PDF : UTF-16 avec BOM, sinon octets vus comme Latin-1.
pub fn texte_chaine(o: &Object) -> String {
    match lopdf::decode_text_string(o) {
        Ok(s) => s,
        Err(_) => o.as_str().map(|b| b.iter().map(|c| *c as char).collect()).unwrap_or_default(),
    }
}

fn chaines_de(o: &Object, out: &mut Vec<String>, prof: usize) {
    if prof > 6 {
        return;
    }
    match o {
        Object::String(..) => {
            let t = texte_chaine(o);
            if !t.trim().is_empty() {
                out.push(t);
            }
        }
        Object::Array(a) => a.iter().for_each(|x| chaines_de(x, out, prof + 1)),
        Object::Dictionary(d) => d.iter().for_each(|(_, v)| chaines_de(v, out, prof + 1)),
        _ => {}
    }
}

impl<'a> Interp<'a> {
    pub fn nouveau(doc: &'a Document) -> Interp<'a> {
        Interp {
            doc,
            polices: HashMap::new(),
            a: Analyse::default(),
        }
    }

    fn police(&mut self, res: &Dictionary, nom: &[u8]) -> Option<Rc<Police>> {
        let doc = self.doc;
        let fonts = dico(doc, res.get(b"Font").ok()?)?;
        let o = fonts.get(nom).ok()?;
        if let Object::Reference(id) = o {
            if let Some(p) = self.polices.get(id) {
                return Some(p.clone());
            }
            let p = Rc::new(Police::charger(doc, dico(doc, o)?));
            self.polices.insert(*id, p.clone());
            return Some(p);
        }
        Some(Rc::new(Police::charger(doc, dico(doc, o)?)))
    }

    pub fn executer(&mut self, ops: &[Operation], res: &Dictionary, ctm: M, flux: FluxId, prof: usize) {
        let e = Etat {
            ctm,
            police: None,
            fs: 0.0,
            tc: 0.0,
            tw: 0.0,
            th: 1.0,
            tl: 0.0,
            rise: 0.0,
        };
        self.exec(ops, res, e, flux, prof);
    }

    /// Un XObject formulaire hérite de l'état texte de l'appelant (Tc, Tw, Tz, police...).
    fn exec(&mut self, ops: &[Operation], res: &Dictionary, depart: Etat, flux: FluxId, prof: usize) {
        let doc = self.doc;
        let mut e = depart;
        let mut pile: Vec<Etat> = Vec::new();
        let mut tm = ID;
        let mut tlm = ID;
        let mut chemin = Chemin::default();
        for (i, op) in ops.iter().enumerate() {
            match op.operator.as_str() {
                "q" => pile.push(e.clone()),
                "Q" => {
                    if let Some(p) = pile.pop() {
                        e = p;
                    }
                }
                "cm" => e.ctm = mul([n(op, 0), n(op, 1), n(op, 2), n(op, 3), n(op, 4), n(op, 5)], e.ctm),
                "BT" => {
                    tm = ID;
                    tlm = ID;
                }
                "Tf" => {
                    if let Some(Object::Name(nom)) = op.operands.first() {
                        e.police = self.police(res, nom);
                        if e.police.is_none() {
                            let msg = format!("police {} introuvable", String::from_utf8_lossy(nom));
                            if !self.a.douteuses.contains(&msg) {
                                self.a.douteuses.push(msg);
                            }
                        }
                    }
                    e.fs = n(op, 1);
                }
                "Tc" => e.tc = n(op, 0),
                "Tw" => e.tw = n(op, 0),
                "Tz" => e.th = n(op, 0) / 100.0,
                "TL" => e.tl = n(op, 0),
                "Ts" => e.rise = n(op, 0),
                "Td" => {
                    tlm = mul([1.0, 0.0, 0.0, 1.0, n(op, 0), n(op, 1)], tlm);
                    tm = tlm;
                }
                "TD" => {
                    e.tl = -n(op, 1);
                    tlm = mul([1.0, 0.0, 0.0, 1.0, n(op, 0), n(op, 1)], tlm);
                    tm = tlm;
                }
                "Tm" => {
                    tlm = [n(op, 0), n(op, 1), n(op, 2), n(op, 3), n(op, 4), n(op, 5)];
                    tm = tlm;
                }
                "T*" => {
                    tlm = mul([1.0, 0.0, 0.0, 1.0, 0.0, -e.tl], tlm);
                    tm = tlm;
                }
                "Tj" | "'" | "\"" => {
                    if op.operator != "Tj" {
                        if op.operator == "\"" {
                            e.tw = n(op, 0);
                            e.tc = n(op, 1);
                        }
                        tlm = mul([1.0, 0.0, 0.0, 1.0, 0.0, -e.tl], tlm);
                        tm = tlm;
                    }
                    if let Some(Object::String(b, _)) = op.operands.last() {
                        self.montrer(b, &e, &mut tm, flux, i, 0);
                    }
                }
                "TJ" => {
                    if let Some(Object::Array(arr)) = op.operands.first() {
                        for (k, x) in arr.iter().enumerate() {
                            match x {
                                Object::String(b, _) => self.montrer(b, &e, &mut tm, flux, i, k),
                                o => {
                                    if let Some(v) = nombre(o) {
                                        tm = mul([1.0, 0.0, 0.0, 1.0, -v / 1000.0 * e.fs * e.th, 0.0], tm);
                                    }
                                }
                            }
                        }
                    }
                }
                "BI" => self.a.images_en_ligne += 1,
                "m" => chemin.aller(app(e.ctm, n(op, 0), n(op, 1))),
                "l" => chemin.tracer(&[app(e.ctm, n(op, 0), n(op, 1))]),
                "c" | "v" | "y" => {
                    let points: Vec<(f64, f64)> = (0..op.operands.len() / 2).map(|k| app(e.ctm, n(op, 2 * k), n(op, 2 * k + 1))).collect();
                    chemin.tracer(&points);
                }
                "re" => {
                    let (x, y, l, h) = (n(op, 0), n(op, 1), n(op, 2), n(op, 3));
                    let coins = [(x, y), (x + l, y), (x + l, y + h), (x, y + h)].map(|(a, b)| app(e.ctm, a, b));
                    chemin.aller(coins[0]);
                    chemin.tracer(&coins);
                    chemin.aller(coins[0]);
                }
                "h" => {
                    if let Some(d) = chemin.depart {
                        chemin.tracer(&[d]);
                    }
                }
                "n" => chemin = Chemin::default(),
                "sh" => self.a.traces += 1,
                "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "S" | "s" => {
                    self.a.traces += 1;
                    let fait = std::mem::take(&mut chemin);
                    let simple = fait.segments.len() == 1;
                    self.a.segments.extend(fait.segments.into_iter().map(|boite| SegmentPeint { boite, simple }));
                }
                "BDC" | "DP" => {
                    for o in &op.operands {
                        chaines_de(o, &mut self.a.textes_caches, 0);
                    }
                }
                "Do" => {
                    let Some(Object::Name(nom)) = op.operands.first() else { continue };
                    let Some(xo) = res.get(b"XObject").ok().and_then(|o| dico(doc, o)) else {
                        continue;
                    };
                    let Ok(cible) = xo.get(nom) else { continue };
                    let Object::Reference(id) = cible else { continue };
                    let Object::Stream(s) = deref(doc, cible) else { continue };
                    let st = s.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()).unwrap_or(b"");
                    if st == b"Image" {
                        self.a.images.push(ImageVue {
                            id: *id,
                            ctm: e.ctm,
                            flux,
                            op: i,
                        });
                    } else if st == b"Form" && prof < 8 {
                        let m = match s.dict.get(b"Matrix").ok().map(|o| deref(doc, o)) {
                            Some(Object::Array(a)) if a.len() == 6 => {
                                let v: Vec<f64> = a.iter().map(|o| nombre(deref(doc, o)).unwrap_or(0.0)).collect();
                                [v[0], v[1], v[2], v[3], v[4], v[5]]
                            }
                            _ => ID,
                        };
                        let sous = match self.a.flux.get(id) {
                            Some(o) => o.clone(),
                            None => {
                                let data = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
                                match Content::decode(&data) {
                                    Ok(c) => c.operations,
                                    Err(_) => {
                                        self.a.douteuses.push(format!("XObject formulaire {} illisible", id.0));
                                        continue;
                                    }
                                }
                            }
                        };
                        let res2 = s.dict.get(b"Resources").ok().and_then(|o| dico(doc, o)).cloned().unwrap_or_else(|| res.clone());
                        self.a.flux.insert(*id, sous.clone());
                        let mut e2 = e.clone();
                        e2.ctm = mul(m, e.ctm);
                        self.exec(&sous, &res2, e2, Some(*id), prof + 1);
                    } else if st == b"Form" {
                        self.a.douteuses.push("XObjects formulaires imbriqués sur plus de 8 niveaux".to_string());
                    }
                }
                _ => {}
            }
        }
    }

    fn montrer(&mut self, octets: &[u8], e: &Etat, tm: &mut M, flux: FluxId, op: usize, elem: usize) {
        let Some(p) = e.police.clone() else { return };
        if !p.fiable {
            let msg = format!("{} : {}", p.nom, p.raison);
            if !self.a.douteuses.contains(&msg) {
                self.a.douteuses.push(msg);
            }
        }
        for g in p.decoder(octets) {
            let trm = mul(mul([e.fs * e.th, 0.0, 0.0, e.fs, 0.0, e.rise], *tm), e.ctm);
            let w = g.w / 1000.0;
            let (a, d) = (p.ascent / 1000.0, p.descent / 1000.0);
            let quad = [app(trm, 0.0, d), app(trm, w, d), app(trm, w, a), app(trm, 0.0, a)];
            let tx = (w * e.fs + e.tc + if g.espace { e.tw } else { 0.0 }) * e.th;
            let ajust = if (e.fs * e.th).abs() > 1e-9 { -tx / (e.fs * e.th) * 1000.0 } else { 0.0 };
            let hauteur = ((quad[3].0 - quad[0].0).powi(2) + (quad[3].1 - quad[0].1).powi(2)).sqrt();
            let texte = match g.texte {
                Some(t) => t,
                None => {
                    self.a.inconnus += 1;
                    "\u{fffd}".to_string()
                }
            };
            self.a.glyphes.push(GlypheVu {
                flux,
                op,
                elem,
                debut: g.debut,
                len: g.len,
                texte,
                quad,
                ajust,
                hauteur,
            });
            *tm = mul([1.0, 0.0, 0.0, 1.0, tx, 0.0], *tm);
        }
    }
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// Vrai si un blanc sépare le glyphe `p` du glyphe `i` qui le suit : l'écart dépasse un quart
/// de la hauteur du texte.
pub fn ecart_entre(p: &GlypheVu, i: &GlypheVu) -> bool {
    distance(p.quad[1], i.quad[0]) > 0.25 * i.hauteur.max(p.hauteur)
}

/// Texte d'une page et place de chaque glyphe dans ce texte.
pub struct TextePage {
    pub texte: String,
    /// Pour chaque glyphe : début et fin (exclue) dans le texte, en octets.
    pub portees: Vec<(usize, usize)>,
    /// Mots : premier glyphe, dernier glyphe. Un mot est une suite de glyphes sans blanc.
    pub mots: Vec<(usize, usize)>,
}

/// Construit le texte dans l'ordre du flux.
///
/// - Un écart sur la même ligne donne un espace.
/// - Un changement de ligne donne un saut de ligne.
///
/// L'ordre du flux garde ensemble les lignes d'un même bloc (colonne, cellule de tableau).
pub fn construire_texte(g: &[GlypheVu]) -> TextePage {
    let mut texte = String::new();
    let mut portees = Vec::with_capacity(g.len());
    let mut mots: Vec<(usize, usize)> = Vec::new();
    let mut mot: Option<(usize, usize)> = None;
    for (i, gl) in g.iter().enumerate() {
        if i > 0 {
            let p = &g[i - 1];
            if ecart_entre(p, gl) {
                if let Some(m) = mot.take() {
                    mots.push(m);
                }
                let h = gl.hauteur.max(p.hauteur).max(0.01);
                // direction « vers le haut » du glyphe précédent
                let (ux, uy) = if p.hauteur > 1e-6 {
                    ((p.quad[3].0 - p.quad[0].0) / p.hauteur, (p.quad[3].1 - p.quad[0].1) / p.hauteur)
                } else {
                    (0.0, 1.0)
                };
                let ecart_vertical = (gl.quad[0].0 - p.quad[1].0) * ux + (gl.quad[0].1 - p.quad[1].1) * uy;
                if ecart_vertical.abs() > 0.5 * h {
                    if !texte.ends_with('\n') {
                        texte.push('\n');
                    }
                } else if !texte.ends_with(char::is_whitespace) && !gl.texte.starts_with(char::is_whitespace) {
                    texte.push(' ');
                }
            }
        }
        let debut = texte.len();
        texte.push_str(&gl.texte);
        portees.push((debut, texte.len()));
        if gl.texte.trim().is_empty() {
            if let Some(m) = mot.take() {
                mots.push(m);
            }
        } else {
            mot = Some(match mot {
                Some((a, _)) => (a, i),
                None => (i, i),
            });
        }
    }
    if let Some(m) = mot.take() {
        mots.push(m);
    }
    TextePage { texte, portees, mots }
}

/// Quadrilatère qui couvre les glyphes `a` à `b` d'une même ligne.
pub fn quad_de(g: &[GlypheVu], a: usize, b: usize) -> Quad4 {
    [g[a].quad[0], g[b].quad[1], g[b].quad[2], g[a].quad[3]]
}

fn pousser_nombre(out: &mut Vec<Object>, v: f64) {
    if let Some(Object::Real(r)) = out.last_mut() {
        *r += v;
        return;
    }
    if let Some(Object::Integer(i)) = out.last() {
        let s = *i as f64 + v;
        *out.last_mut().unwrap() = Object::Real(s);
        return;
    }
    out.push(Object::Real(v));
}

/// Un glyphe à retirer d'un opérateur : élément, début, longueur, ajustement.
pub type Retrait = (usize, usize, usize, f64);

/// Réécrit un flux.
///
/// - Chaque glyphe retiré devient un déplacement TJ de même largeur : le texte voisin ne bouge pas.
/// - Les opérateurs de `supprimes` sont retirés (dessin d'une image retirée).
pub fn reecrire(ops: &[Operation], retraits: &HashMap<usize, Vec<Retrait>>, supprimes: &HashSet<usize>) -> Vec<Operation> {
    let mut out = Vec::with_capacity(ops.len());
    for (i, op) in ops.iter().enumerate() {
        if supprimes.contains(&i) {
            continue;
        }
        let Some(r) = retraits.get(&i) else {
            out.push(op.clone());
            continue;
        };
        let elems: Vec<Object> = match op.operator.as_str() {
            "TJ" => match op.operands.first() {
                Some(Object::Array(a)) => a.clone(),
                _ => vec![],
            },
            _ => op.operands.last().cloned().into_iter().collect(),
        };
        let mut arr: Vec<Object> = Vec::new();
        for (k, el) in elems.into_iter().enumerate() {
            match el {
                Object::String(b, fmt) => {
                    let mut ici: Vec<&Retrait> = r.iter().filter(|x| x.0 == k).collect();
                    ici.sort_by_key(|x| x.1);
                    ici.dedup_by_key(|x| x.1);
                    let mut pos = 0;
                    for x in ici {
                        if x.1 > pos {
                            arr.push(Object::String(b[pos..x.1].to_vec(), fmt));
                        }
                        pousser_nombre(&mut arr, x.3);
                        pos = (x.1 + x.2).min(b.len());
                    }
                    if pos < b.len() {
                        arr.push(Object::String(b[pos..].to_vec(), fmt));
                    }
                }
                o => match nombre(&o) {
                    Some(v) => pousser_nombre(&mut arr, v),
                    None => arr.push(o),
                },
            }
        }
        match op.operator.as_str() {
            "'" => out.push(Operation::new("T*", vec![])),
            "\"" => {
                out.push(Operation::new("Tw", vec![op.operands[0].clone()]));
                out.push(Operation::new("Tc", vec![op.operands[1].clone()]));
                out.push(Operation::new("T*", vec![]));
            }
            _ => {}
        }
        out.push(Operation::new("TJ", vec![Object::Array(arr)]));
    }
    out
}

/// Ressources d'une page, avec héritage par `/Parent`.
pub fn ressources_page(doc: &Document, page: ObjectId) -> Dictionary {
    let mut id = page;
    for _ in 0..32 {
        let Ok(d) = doc.get_dictionary(id) else { break };
        if let Some(r) = d.get(b"Resources").ok().and_then(|o| dico(doc, o)) {
            return r.clone();
        }
        match d.get(b"Parent") {
            Ok(Object::Reference(p)) => id = *p,
            _ => break,
        }
    }
    Dictionary::new()
}

/// Une boîte de page (`/MediaBox`, `/CropBox`), avec héritage : `[x0, y0, x1, y1]`.
pub fn boite_page(doc: &Document, page: ObjectId, cle: &[u8]) -> Option<[f64; 4]> {
    let mut id = page;
    for _ in 0..32 {
        let d = doc.get_dictionary(id).ok()?;
        if let Some(Object::Array(a)) = d.get(cle).ok().map(|o| deref(doc, o)) {
            if a.len() == 4 {
                let v: Vec<f64> = a.iter().map(|o| nombre(deref(doc, o)).unwrap_or(0.0)).collect();
                return Some([v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])]);
            }
        }
        match d.get(b"Parent") {
            Ok(Object::Reference(p)) => id = *p,
            _ => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn matrices() {
        let m: M = [2.0, 0.0, 0.0, 3.0, 10.0, 20.0];
        assert_eq!(app(m, 1.0, 1.0), (12.0, 23.0));
        let i = inverse(m).unwrap();
        let (x, y) = app(i, 12.0, 23.0);
        assert!((x - 1.0).abs() < 1e-9 && (y - 1.0).abs() < 1e-9);
        for (a, b) in mul(m, i).iter().zip(ID) {
            assert!((a - b).abs() < 1e-9);
        }
        assert!(inverse([0.0; 6]).is_none());
    }

    #[test]
    fn texte_avec_espaces_et_sauts_de_ligne() {
        // « ab » collés, un écart sur la ligne, « c », puis une ligne plus bas « d »
        let g = vec![
            glyphe("a", 100.0, 700.0),
            glyphe("b", 106.0, 700.0),
            glyphe("c", 130.0, 700.0),
            glyphe("d", 100.0, 686.0),
        ];
        let t = construire_texte(&g);
        assert_eq!(t.texte, "ab c\nd");
        assert_eq!(t.portees, vec![(0, 1), (1, 2), (3, 4), (5, 6)]);
        assert_eq!(t.mots, vec![(0, 1), (2, 2), (3, 3)]);
        assert_eq!(quad_de(&g, 0, 1), [(100.0, 698.0), (112.0, 698.0), (112.0, 708.0), (100.0, 708.0)]);
    }

    #[test]
    fn un_glyphe_espace_ne_double_pas_le_blanc() {
        let g = vec![
            glyphe("é", 100.0, 700.0),
            glyphe(" ", 106.0, 700.0),
            glyphe("b", 112.0, 700.0),
            glyphe(" ", 118.0, 700.0),
            glyphe("c", 140.0, 700.0),
        ];
        let t = construire_texte(&g);
        assert_eq!(t.texte, "é b c");
        assert_eq!(t.mots, vec![(0, 0), (2, 2), (4, 4)]);
        // « é » compte 2 octets
        assert_eq!(t.portees[0], (0, 2));
    }

    #[test]
    fn reecriture_d_un_tj() {
        // (Jean Dupont) Tj : on retire « Dupont » (octets 5 à 10), 600 millièmes par glyphe
        let ops = vec![Operation::new("Tj", vec![Object::string_literal("Jean Dupont")])];
        let retraits: HashMap<usize, Vec<Retrait>> = [(0, (5..11).map(|i| (0, i, 1, -600.0)).collect())].into_iter().collect();
        let out = reecrire(&ops, &retraits, &HashSet::new());
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].operator, "TJ");
        let Object::Array(a) = &out[0].operands[0] else { panic!("tableau attendu") };
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].as_str().unwrap(), b"Jean ");
        assert_eq!(a[1], Object::Real(-3600.0));
    }

    #[test]
    fn reecriture_d_un_tableau_tj_et_suppression_d_un_operateur() {
        let ops = vec![
            Operation::new(
                "TJ",
                vec![Object::Array(vec![
                    Object::string_literal("AB"),
                    Object::Integer(-50),
                    Object::string_literal("CD"),
                ])],
            ),
            Operation::new("Do", vec![Object::Name(b"Im1".to_vec())]),
            Operation::new("'", vec![Object::string_literal("x")]),
        ];
        // retire « B » (élément 0) et « C » (élément 2) ; retire le Do ; retire « x » de l'opérateur « ' »
        let retraits: HashMap<usize, Vec<Retrait>> = [(0, vec![(0, 1, 1, -500.0), (2, 0, 1, -700.0)]), (2, vec![(0, 0, 1, -400.0)])]
            .into_iter()
            .collect();
        let out = reecrire(&ops, &retraits, &[1usize].into_iter().collect());
        let noms: Vec<&str> = out.iter().map(|o| o.operator.as_str()).collect();
        assert_eq!(noms, vec!["TJ", "T*", "TJ"], "l'opérateur « ' » garde son saut de ligne");
        let Object::Array(a) = &out[0].operands[0] else { panic!("tableau attendu") };
        // « A », puis les trois déplacements réunis, puis « D »
        assert_eq!(a.len(), 3);
        assert_eq!(a[1], Object::Real(-1250.0));
        assert_eq!(a[2].as_str().unwrap(), b"D");
    }
}
