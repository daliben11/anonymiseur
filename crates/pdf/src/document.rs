//! Lecture du document : ouverture, pages, annotations, champs, métadonnées, structure.
//!
//! Ce module ne modifie rien. L'extraction et le caviardage partent de la même lecture :
//! les identifiants de zone et les textes sont donc les mêmes des deux côtés.

use crate::images;
use crate::interprete::{boite_page, construire_texte, ressources_page, texte_chaine, Analyse, FluxId, Interp, TextePage, ID, M};
use crate::police::{deref, dico, nombre};
use image::DynamicImage;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId};
use noyau::{Erreur, IdZone, Resultat};
use std::collections::HashSet;

/// Ouvre un PDF. Refuse un fichier qui n'est pas un PDF et un PDF chiffré.
pub fn ouvrir(octets: &[u8]) -> Resultat<Document> {
    let tete = &octets[..octets.len().min(1024)];
    if !tete.windows(5).any(|f| f == b"%PDF-") {
        return Err(Erreur::illisible("ce fichier n'est pas un PDF (en-tête %PDF- absent)"));
    }
    let chiffre_brut = || octets.windows(8).any(|f| f == b"/Encrypt");
    let doc = match Document::load_mem(octets) {
        Ok(d) => d,
        Err(_) if chiffre_brut() => return Err(Erreur::DocumentChiffre),
        Err(e) => return Err(Erreur::illisible(format!("structure du PDF illisible ({e})"))),
    };
    // lopdf déchiffre seul un PDF au mot de passe vide. L'outil ne traite aucun PDF chiffré :
    // la sortie garderait ou perdrait la protection sans que l'utilisateur le sache.
    if doc.trailer.has(b"Encrypt") || doc.is_encrypted() || doc.was_encrypted() {
        return Err(Erreur::DocumentChiffre);
    }
    if doc.get_pages().is_empty() {
        return Err(Erreur::illisible("le PDF n'a aucune page lisible"));
    }
    Ok(doc)
}

/// Taille maximale décompressée d'un flux pendant la vérification (protège d'une bombe de décompression).
const TAILLE_MAX_VERIFIEE: u64 = 256 * 1024 * 1024;

/// Vrai si le flux zlib se décompresse sans erreur jusqu'à sa fin (somme de contrôle comprise).
/// `lopdf` est tolérant : il rend le début d'un flux abîmé sans rien dire. Cette lecture est stricte.
fn zlib_intact(octets: &[u8]) -> bool {
    use std::io::Read;
    let mut puits = std::io::sink();
    std::io::copy(&mut flate2::read::ZlibDecoder::new(octets).take(TAILLE_MAX_VERIFIEE), &mut puits).is_ok()
}

/// Signes qu'un PDF est abîmé et que la lecture l'a réparé. Vide pour un fichier sain.
///
/// Quatre signes, tous généraux :
/// - la table des objets a été corrigée ou refaite par la lecture (`xref_recovery` de lopdf) ;
/// - la marque de fin `%%EOF` manque dans les 2048 derniers octets ;
/// - la table annonce un objet que la lecture n'a pas pu charger ;
/// - un flux compressé par `FlateDecode` ne se décompresse pas jusqu'au bout.
///
/// Un PDF réparé peut avoir perdu du texte : l'outil ne voit pas ce qui manque.
pub fn dommages(doc: &Document, octets: &[u8]) -> Vec<String> {
    let mut signes = Vec::new();
    if doc.xref_recovery.is_some() {
        signes.push("la table des objets était fausse ou absente : elle a été refaite".to_string());
    }
    let queue = &octets[octets.len().saturating_sub(2048)..];
    if !queue.windows(5).any(|f| f == b"%%EOF") {
        signes.push("la marque de fin du fichier manque : le fichier est peut-être coupé".to_string());
    }
    let absents = doc
        .reference_table
        .entries
        .iter()
        .filter(|(id, e)| match e {
            lopdf::xref::XrefEntry::Normal { generation, .. } => !doc.objects.contains_key(&(**id, *generation)),
            lopdf::xref::XrefEntry::Compressed { .. } => !doc.objects.contains_key(&(**id, 0)),
            _ => false,
        })
        .count();
    if absents > 0 {
        signes.push(format!("{absents} objet(s) annoncé(s) par le fichier ne se lisent pas"));
    }
    let mut casses = 0usize;
    for o in doc.objects.values() {
        if let Object::Stream(s) = o {
            // Le premier filtre est celui qui s'applique aux octets du fichier.
            let flate_en_tete = s.filters().is_ok_and(|f| f.first().is_some_and(|n| *n == b"FlateDecode"));
            if flate_en_tete && !s.content.is_empty() && !zlib_intact(&s.content) {
                casses += 1;
            }
        }
    }
    if casses > 0 {
        signes.push(format!("{casses} flux compressé(s) ne se lisent pas jusqu'au bout"));
    }
    signes
}

// ---------------------------------------------------------------------------------------------
// Texte porté par un objet
// ---------------------------------------------------------------------------------------------

/// Clés qui ne portent pas de texte de l'utilisateur ou qui remontent vers la page.
fn cle_ignoree(k: &[u8]) -> bool {
    matches!(k, b"P" | b"Parent" | b"Popup" | b"Dest" | b"IRT" | b"Kids")
}

/// Clés techniques : dates et identifiants. Hors du texte montré à la détection.
fn cle_technique(k: &[u8]) -> bool {
    matches!(k, b"M" | b"CreationDate" | b"NM" | b"DA" | b"DS")
}

/// Tout le texte porté par un objet, sans remonter vers la page.
///
/// `fouille` : ajoute les clés techniques et les octets bruts des flux. Sert à chercher une
/// valeur sous toutes ses formes. Sans `fouille`, le texte est propre : il sert à la détection.
pub fn collecter(doc: &Document, o: &Object, prof: usize, fouille: bool, out: &mut String) {
    if prof > 6 {
        return;
    }
    match o {
        Object::String(..) => {
            let t = texte_chaine(o);
            if !t.trim().is_empty() {
                out.push_str(&t);
                out.push('\n');
            }
        }
        Object::Array(a) => a.iter().for_each(|x| collecter(doc, x, prof + 1, fouille, out)),
        Object::Dictionary(d) => collecter_dico(doc, d, prof, fouille, out),
        Object::Stream(s) => {
            collecter_dico(doc, &s.dict, prof, fouille, out);
            let st = s.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()).unwrap_or(b"");
            if st == b"Image" {
                return;
            }
            let data = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
            if let Ok(c) = Content::decode(&data) {
                let res = s.dict.get(b"Resources").ok().and_then(|o| dico(doc, o)).cloned().unwrap_or_default();
                let mut it = Interp::nouveau(doc);
                it.executer(&c.operations, &res, ID, None, 0);
                let t = construire_texte(&it.a.glyphes).texte;
                if !t.trim().is_empty() {
                    out.push_str(&t);
                    out.push('\n');
                }
                for t in &it.a.textes_caches {
                    out.push_str(t);
                    out.push('\n');
                }
            }
            if fouille {
                out.extend(data.iter().take(200_000).map(|c| *c as char));
                out.push('\n');
            }
        }
        Object::Reference(_) => {
            let cible = deref(doc, o);
            if !matches!(cible, Object::Reference(_)) {
                collecter(doc, cible, prof + 1, fouille, out);
            }
        }
        _ => {}
    }
}

pub fn collecter_dico(doc: &Document, d: &Dictionary, prof: usize, fouille: bool, out: &mut String) {
    for (k, v) in d.iter() {
        if cle_ignoree(k) || (!fouille && cle_technique(k)) {
            continue;
        }
        collecter(doc, v, prof + 1, fouille, out);
    }
}

// ---------------------------------------------------------------------------------------------
// Pages
// ---------------------------------------------------------------------------------------------

/// Une annotation ou un champ de formulaire d'une page.
pub struct AnnotLue {
    pub zone: IdZone,
    /// L'élément du tableau `/Annots` (référence, ou dictionnaire direct).
    pub objet: Object,
    pub id: Option<ObjectId>,
    /// Vrai pour un champ de formulaire (`/Subtype /Widget`).
    pub champ: bool,
    pub sous_type: Vec<u8>,
    pub rect: Option<[f64; 4]>,
    /// Texte propre, pour la détection.
    pub texte: String,
    /// Texte de fouille, pour chercher une valeur.
    pub fouille: String,
    /// Identifiant de l'annotation parente (une bulle `Popup` suit son annotation).
    pub parent: Option<ObjectId>,
}

/// Une image d'une page.
pub struct ImagePage {
    pub zone: IdZone,
    pub id: ObjectId,
    /// Places de l'image dans la page (une image peut être dessinée plusieurs fois).
    pub ctms: Vec<M>,
    /// Opérateurs `Do` qui la dessinent.
    pub usages: Vec<(FluxId, usize)>,
    pub largeur: u32,
    pub hauteur: u32,
    pub decodee: DynamicImage,
    /// Vrai si l'image couvre presque toute la page : c'est une page scannée.
    pub page_entiere: bool,
}

pub struct PageLue {
    /// Numéro de page, à partir de 1.
    pub numero: u32,
    pub id: ObjectId,
    pub zone: IdZone,
    /// Opérateurs du flux de la page. Vide si le flux est illisible.
    pub ops: Vec<Operation>,
    pub a: Analyse,
    pub texte: TextePage,
    /// Raisons de ne pas faire confiance à la lecture de la page. Non vide : repli image.
    pub raisons: Vec<String>,
    pub images: Vec<ImagePage>,
    pub annots: Vec<AnnotLue>,
    /// `/MediaBox` : `[x0, y0, x1, y1]`.
    pub boite: [f64; 4],
    /// Images trop petites pour être lues une à une. La relecture de la page entière les couvre.
    pub petites_images: usize,
}

impl PageLue {
    pub fn comprise(&self) -> bool {
        self.raisons.is_empty()
    }
}

pub fn id_zone_page(numero: u32) -> IdZone {
    IdZone::nouveau(format!("page:{numero}/corps"))
}

fn rect_de(doc: &Document, d: &Dictionary) -> Option<[f64; 4]> {
    match d.get(b"Rect").ok().map(|o| deref(doc, o)) {
        Some(Object::Array(r)) if r.len() == 4 => {
            let v: Vec<f64> = r.iter().map(|o| nombre(deref(doc, o)).unwrap_or(0.0)).collect();
            Some([v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
        }
        _ => None,
    }
}

/// Éléments du tableau `/Annots` d'une page.
pub fn annots_de(doc: &Document, pid: ObjectId) -> Vec<Object> {
    match doc.get_dictionary(pid).ok().and_then(|d| d.get(b"Annots").ok()).map(|o| deref(doc, o)) {
        Some(Object::Array(a)) => a.clone(),
        _ => vec![],
    }
}

fn lire_annots(doc: &Document, numero: u32, pid: ObjectId) -> Vec<AnnotLue> {
    let mut out = Vec::new();
    for (k, a) in annots_de(doc, pid).iter().enumerate() {
        let Some(d) = dico(doc, a) else { continue };
        let sous_type = d
            .get(b"Subtype")
            .ok()
            .map(|o| deref(doc, o))
            .and_then(|o| o.as_name().ok())
            .unwrap_or(b"")
            .to_vec();
        let champ = sous_type == b"Widget";
        let (mut texte, mut fouille) = (String::new(), String::new());
        collecter_dico(doc, d, 0, false, &mut texte);
        collecter_dico(doc, d, 0, true, &mut fouille);
        // Un champ de formulaire garde son nom et sa valeur dans ses parents.
        let mut parent = d.get(b"Parent").ok().cloned();
        for _ in 0..8 {
            let Some(pd) = parent.as_ref().and_then(|p| dico(doc, p)) else { break };
            if pd.has(b"Kids") && !pd.has(b"T") && !pd.has(b"V") {
                break;
            }
            for cle in [&b"T"[..], b"V", b"DV", b"TU", b"TM", b"RV"] {
                if let Ok(v) = pd.get(cle) {
                    collecter(doc, v, 0, false, &mut texte);
                    collecter(doc, v, 0, true, &mut fouille);
                }
            }
            parent = pd.get(b"Parent").ok().cloned();
        }
        let genre = if champ { "champ" } else { "annot" };
        out.push(AnnotLue {
            zone: IdZone::nouveau(format!("page:{numero}/{genre}:{}", k + 1)),
            objet: a.clone(),
            id: a.as_reference().ok(),
            champ,
            sous_type,
            rect: rect_de(doc, d),
            texte: texte.trim_end().to_string(),
            fouille,
            parent: d
                .get(b"Parent")
                .ok()
                .and_then(|p| p.as_reference().ok())
                .or_else(|| d.get(b"IRT").ok().and_then(|p| p.as_reference().ok())),
        });
    }
    out
}

/// Lit une page : glyphes, texte, images, annotations, raisons de douter.
pub fn lire_page(doc: &Document, numero: u32, pid: ObjectId) -> PageLue {
    let boite = boite_page(doc, pid, b"MediaBox").unwrap_or([0.0, 0.0, 595.0, 842.0]);
    let res = ressources_page(doc, pid);
    let contenu = doc.get_page_content(pid);
    let (ops, a) = match Content::decode(&contenu) {
        Ok(c) => {
            let mut it = Interp::nouveau(doc);
            it.executer(&c.operations, &res, ID, None, 0);
            (c.operations, it.a)
        }
        Err(e) => {
            let mut a = Analyse::default();
            a.douteuses.push(format!("flux de contenu illisible ({e})"));
            (vec![], a)
        }
    };
    let mut raisons: Vec<String> = Vec::new();
    if a.inconnus > 0 {
        raisons.push(format!("{} glyphe(s) sans table de caractères", a.inconnus));
    }
    raisons.extend(a.douteuses.iter().cloned());
    if a.images_en_ligne > 0 {
        raisons.push(format!("{} image(s) en ligne (BI/ID/EI)", a.images_en_ligne));
    }
    let aire_page = ((boite[2] - boite[0]) * (boite[3] - boite[1])).abs().max(1.0);
    let mut images: Vec<ImagePage> = Vec::new();
    let mut opaques: Vec<String> = Vec::new();
    let mut vues: HashSet<ObjectId> = HashSet::new();
    let mut petites_images = 0usize;
    for im in &a.images {
        if let Some(deja) = images.iter_mut().find(|x| x.id == im.id) {
            deja.ctms.push(im.ctm);
            deja.usages.push((im.flux, im.op));
            continue;
        }
        if !vues.insert(im.id) {
            continue;
        }
        let Ok(Object::Stream(s)) = doc.get_object(im.id) else { continue };
        let (w, h) = images::taille(doc, s);
        if w < images::LARGEUR_MINIMALE || h < images::HAUTEUR_MINIMALE {
            // Une image de quelques pixels ne porte pas de texte à elle seule. Plusieurs petites
            // images côte à côte peuvent en porter (scan découpé en bandes) : la page entière est relue.
            if w >= 2 && h >= 2 {
                petites_images += 1;
            }
            continue;
        }
        // Avec un masque, la page ne montre pas les pixels de l'image seule : le texte peut être
        // porté par le masque. L'image n'est pas lue à part ; la page passe par le repli image.
        if s.dict.has(b"SMask") || s.dict.has(b"Mask") {
            opaques.push(format!("image {} avec un masque de transparence", im.id.0));
            continue;
        }
        match images::decoder(doc, s) {
            Ok(decodee) => {
                let aire = (im.ctm[0] * im.ctm[3] - im.ctm[1] * im.ctm[2]).abs();
                images.push(ImagePage {
                    zone: IdZone::nouveau(format!("page:{numero}/image:{}", im.id.0)),
                    id: im.id,
                    ctms: vec![im.ctm],
                    usages: vec![(im.flux, im.op)],
                    largeur: w,
                    hauteur: h,
                    decodee,
                    page_entiere: aire >= 0.8 * aire_page,
                });
            }
            Err(r) => opaques.push(format!("image {} de format non géré ({r})", im.id.0)),
        }
    }
    raisons.extend(opaques);
    let texte = construire_texte(&a.glyphes);
    PageLue {
        numero,
        id: pid,
        zone: id_zone_page(numero),
        ops,
        a,
        texte,
        raisons,
        images,
        annots: lire_annots(doc, numero, pid),
        boite,
        petites_images,
    }
}

/// Lit toutes les pages, puis relit chaque page comprise sur son image ([`crate::relecture`]).
///
/// L'extraction et le caviardage appellent cette fonction : ils voient les mêmes pages comprises.
pub fn lire_pages(doc: &Document, octets: &[u8], lecteur: Option<&dyn ocr::LecteurOcr>) -> Vec<PageLue> {
    let mut pages: Vec<PageLue> = doc.get_pages().into_iter().map(|(n, pid)| lire_page(doc, n, pid)).collect();
    crate::relecture::verifier_pages(octets, &mut pages, lecteur);
    pages
}

// ---------------------------------------------------------------------------------------------
// Métadonnées, champs hors page, structure
// ---------------------------------------------------------------------------------------------

pub const ZONE_INFO: &str = "info";
pub const ZONE_XMP: &str = "xmp";
pub const ZONE_STRUCTURE: &str = "structure";

/// Texte du dictionnaire `/Info` : une ligne « Clé : valeur » par entrée.
pub fn texte_info(doc: &Document) -> Option<String> {
    let d = dico(doc, doc.trailer.get(b"Info").ok()?)?;
    let mut out = String::new();
    for (k, v) in d.iter() {
        let v = deref(doc, v);
        if let Object::String(..) = v {
            let t = texte_chaine(v);
            if !t.trim().is_empty() {
                out.push_str(&format!("{} : {}\n", String::from_utf8_lossy(k), t.trim()));
            }
        }
    }
    Some(out.trim_end().to_string())
}

/// Identifiants des flux de métadonnées XMP.
pub fn flux_xmp(doc: &Document) -> Vec<ObjectId> {
    let mut ids: Vec<ObjectId> = Vec::new();
    for (id, o) in doc.objects.iter() {
        if let Object::Stream(s) = o {
            if s.dict.get(b"Type").ok().and_then(|t| t.as_name().ok()) == Some(b"Metadata") {
                ids.push(*id);
            }
        }
        let d = match o {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &s.dict,
            _ => continue,
        };
        if let Ok(Object::Reference(m)) = d.get(b"Metadata") {
            if !ids.contains(m) {
                ids.push(*m);
            }
        }
    }
    ids.sort();
    ids.dedup();
    ids
}

/// Texte d'un paquet XMP : les balises sont retirées, les entités courantes décodées.
pub fn texte_xml(data: &[u8]) -> String {
    let s = String::from_utf8_lossy(data);
    let mut out = String::new();
    let mut dans_balise = false;
    for c in s.chars() {
        match c {
            '<' => {
                dans_balise = true;
                if !out.ends_with('\n') && !out.is_empty() {
                    out.push('\n');
                }
            }
            '>' => dans_balise = false,
            _ if !dans_balise => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'");
    out.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Texte de tous les paquets XMP du document.
pub fn texte_xmp(doc: &Document) -> Option<String> {
    let ids = flux_xmp(doc);
    if ids.is_empty() {
        return None;
    }
    let mut out = String::new();
    for id in ids {
        if let Ok(Object::Stream(s)) = doc.get_object(id) {
            let data = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
            let t = texte_xml(&data);
            if !t.is_empty() {
                out.push_str(&t);
                out.push('\n');
            }
        }
    }
    Some(out.trim_end().to_string())
}

/// Un champ de formulaire sans place sur une page.
pub struct ChampHorsPage {
    pub zone: IdZone,
    pub id: ObjectId,
    pub texte: String,
}

/// Champs du formulaire qui ne sont pas des annotations d'une page.
pub fn champs_hors_page(doc: &Document, annots: &HashSet<ObjectId>) -> Vec<ChampHorsPage> {
    let mut out = Vec::new();
    let Some(af) = doc.catalog().ok().and_then(|c| c.get(b"AcroForm").ok()).and_then(|o| dico(doc, o)) else {
        return out;
    };
    let racines: Vec<Object> = match af.get(b"Fields").ok().map(|o| deref(doc, o)) {
        Some(Object::Array(a)) => a.clone(),
        _ => return out,
    };
    let mut pile: Vec<(Object, usize)> = racines.into_iter().map(|o| (o, 0)).collect();
    let mut vus: HashSet<ObjectId> = HashSet::new();
    while let Some((o, prof)) = pile.pop() {
        let Object::Reference(id) = o else { continue };
        if prof > 16 || !vus.insert(id) || annots.contains(&id) {
            continue;
        }
        let Ok(d) = doc.get_dictionary(id) else { continue };
        let enfants: Vec<Object> = match d.get(b"Kids").ok().map(|o| deref(doc, o)) {
            Some(Object::Array(a)) => a.clone(),
            _ => vec![],
        };
        // Un champ dont un enfant est sur une page est lu avec cet enfant.
        let sur_page = enfants.iter().any(|k| matches!(k, Object::Reference(i) if annots.contains(i)));
        if !sur_page {
            let mut t = String::new();
            for cle in [&b"T"[..], b"V", b"DV", b"TU", b"TM", b"RV"] {
                if let Ok(v) = d.get(cle) {
                    collecter(doc, v, 0, false, &mut t);
                }
            }
            if !t.trim().is_empty() {
                out.push(ChampHorsPage {
                    zone: IdZone::nouveau(format!("champ:{}", id.0)),
                    id,
                    texte: t.trim_end().to_string(),
                });
            }
        }
        pile.extend(enfants.into_iter().map(|k| (k, prof + 1)));
    }
    out.sort_by_key(|c| c.id);
    out
}

/// Vrai si la chaîne ressemble à un texte écrit par une personne.
fn est_du_texte(t: &str) -> bool {
    let total = t.chars().count();
    if total == 0 {
        return false;
    }
    let lisibles = t.chars().filter(|c| !c.is_control() && *c != '\u{fffd}').count();
    let lettres = t.chars().filter(|c| c.is_alphanumeric()).count();
    lettres >= 3 && lisibles * 10 >= total * 9
}

fn chaines_structure(doc: &Document, o: &Object, prof: usize, out: &mut Vec<String>) {
    if prof > 8 {
        return;
    }
    match o {
        Object::String(b, _) => {
            if b.len() >= 3 {
                let t = texte_chaine(o);
                if est_du_texte(&t) {
                    out.push(t.trim().to_string());
                }
            }
        }
        Object::Array(a) => a.iter().for_each(|x| chaines_structure(doc, x, prof + 1, out)),
        Object::Dictionary(d) => {
            for (k, v) in d.iter() {
                // identifiants, dates, données binaires, polices
                if matches!(
                    k.as_slice(),
                    b"ID"
                        | b"M"
                        | b"CreationDate"
                        | b"ModDate"
                        | b"NM"
                        | b"DA"
                        | b"DS"
                        | b"Panose"
                        | b"CharSet"
                        | b"Registry"
                        | b"Ordering"
                        | b"Contents"
                        | b"Cert"
                        | b"CheckSum"
                ) {
                    continue;
                }
                chaines_structure(doc, v, prof + 1, out);
            }
        }
        _ => {}
    }
}

/// Texte de la structure du document : signets, étiquettes de page, noms, textes de remplacement,
/// actions, calques. Tout ce qui n'est ni une page, ni une annotation, ni un champ, ni `/Info`.
pub fn texte_structure(doc: &Document, exclus: &HashSet<ObjectId>, textes_caches: &[String]) -> String {
    let mut lignes: Vec<String> = Vec::new();
    for (id, o) in doc.objects.iter() {
        if exclus.contains(id) {
            continue;
        }
        let d = match o {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &s.dict,
            Object::Array(_) => {
                chaines_structure(doc, o, 0, &mut lignes);
                continue;
            }
            _ => continue,
        };
        let genre = d.get(b"Type").ok().and_then(|t| t.as_name().ok()).unwrap_or(b"");
        if matches!(genre, b"Font" | b"FontDescriptor" | b"Annot" | b"Metadata" | b"Sig" | b"XRef" | b"ObjStm") || d.has(b"BaseFont") || d.has(b"FontName") {
            continue;
        }
        chaines_structure(doc, &Object::Dictionary(d.clone()), 0, &mut lignes);
    }
    for t in textes_caches {
        if est_du_texte(t) {
            lignes.push(t.trim().to_string());
        }
    }
    let mut vus: HashSet<String> = HashSet::new();
    lignes.retain(|l| vus.insert(l.clone()));
    lignes.join("\n")
}

/// Vrai si le document porte une signature numérique.
pub fn a_une_signature(doc: &Document) -> bool {
    doc.objects.values().any(|o| {
        let d = match o {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &s.dict,
            _ => return false,
        };
        d.get(b"Type").ok().and_then(|t| t.as_name().ok()) == Some(b"Sig")
            || d.get(b"FT").ok().and_then(|t| t.as_name().ok()) == Some(b"Sig")
            || d.has(b"ByteRange")
    })
}

/// Vrai si le document a des pièces jointes.
pub fn a_des_pieces_jointes(doc: &Document) -> bool {
    let noms = doc.catalog().ok().and_then(|c| c.get(b"Names").ok()).and_then(|o| dico(doc, o));
    noms.is_some_and(|d| d.has(b"EmbeddedFiles"))
        || doc
            .objects
            .values()
            .any(|o| matches!(o, Object::Stream(s) if s.dict.get(b"Type").ok().and_then(|t| t.as_name().ok()) == Some(b"EmbeddedFile")))
}
