//! Une partie XML du paquet : paragraphes, segments de texte, zones avec leur carte, caviardage.
//!
//! Règles :
//! - le flux d'un paragraphe est le texte de tous ses éléments de texte, dans l'ordre du document ;
//! - une tabulation ou un saut de ligne compte pour un espace virtuel, un trait d'union insécable pour un tiret ;
//! - le jeton va dans le premier run touché ; aucun run n'est créé, fusionné ni supprimé ;
//! - un paragraphe imbriqué (zone de texte) a son propre flux ;
//! - les instructions de champ ont un flux séparé du texte visible.

use crate::motifs::{caviarder_chaine, caviarder_flux, Morceau, Moteur, ValeurMoteur};
use crate::xmlmod::{analyser, ecrire, fin_de, local, prefixe, Genre, Noeud};
use noyau::{Categorie, Erreur, GenreZone, Jeton, ModeRevisions, RemplacementFait, Resultat, Zone};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

/// Éléments dont le contenu est du texte de document.
const FEUILLES: [&str; 4] = ["t", "delText", "instrText", "delInstrText"];
/// Attributs techniques jamais modifiés (identifiants, mesures, couleurs, liens internes).
const ATTRS_TECHNIQUES: [&str; 44] = [
    "id",
    "Id",
    "Type",
    "ContentType",
    "Extension",
    "PartName",
    "TargetMode",
    "uri",
    "embed",
    "link",
    "paraId",
    "textId",
    "durableId",
    "date",
    "w",
    "h",
    "cx",
    "cy",
    "x",
    "y",
    "l",
    "t",
    "r",
    "b",
    "left",
    "right",
    "top",
    "bottom",
    "header",
    "footer",
    "gutter",
    "space",
    "linePitch",
    "line",
    "before",
    "after",
    "color",
    "fill",
    "themeColor",
    "type",
    "sz",
    "Ignorable",
    "themeShade",
    "themeTint",
];
/// Éléments dont le texte est un nombre de mise en page : jamais lus ni modifiés.
const PARENTS_TECHNIQUES: [&str; 6] = ["posOffset", "pctPosHOffset", "pctPosVOffset", "pctWidth", "pctHeight", "align"];
/// Éléments dont le texte est une donnée binaire encodée : l'outil ne sait pas la lire.
const PARENTS_BINAIRES: [&str; 3] = ["fldData", "binData", "binaryData"];
/// Marques de révision supprimées avec leur contenu quand on accepte les révisions.
const REV_SUPPR: [&str; 12] = [
    "del",
    "moveFrom",
    "rPrChange",
    "pPrChange",
    "sectPrChange",
    "tblPrChange",
    "tcPrChange",
    "trPrChange",
    "tblGridChange",
    "tblPrExChange",
    "numberingChange",
    "cellDel",
];
/// Marques de révision retirées mais dont on garde le contenu.
const REV_DEBALLE: [&str; 2] = ["ins", "moveTo"];
const REV_BORNES: [&str; 5] = ["moveFromRangeStart", "moveFromRangeEnd", "moveToRangeStart", "moveToRangeEnd", "cellIns"];
/// Éléments retirés en entier quand la partie qu'ils affichent est retirée.
const CONTENEURS: [&str; 5] = ["altChunk", "object", "drawing", "pict", "externalData"];

pub(crate) const S_TXBX: &str = "zones_de_texte";
pub(crate) const S_SUPPR: &str = "revisions_supprimees";
pub(crate) const S_INS: &str = "revisions_inserees";
pub(crate) const S_CHAMPS: &str = "champs";
pub(crate) const S_AUTEURS: &str = "auteurs";
pub(crate) const S_STRUCTURE: &str = "structure";
pub(crate) const S_LIENS: &str = "liens";
pub(crate) const S_BINAIRE: &str = "donnees_binaires";
pub(crate) const S_IMAGE_SVG: &str = "image_incorporee";
pub(crate) const S_TRACES_SVG: &str = "traces";
/// Tracés d'un SVG. Un texte converti en contours est fait de ces éléments : l'outil ne peut pas le lire.
/// Un rectangle, un cercle ou une ellipse seuls ne bloquent pas.
const TRACES_SVG: [&str; 5] = ["path", "polygon", "polyline", "line", "glyph"];

#[derive(Clone, Debug)]
pub(crate) struct Segment {
    /// Nœuds de texte du segment.
    pub textes: Range<usize>,
    /// Élément de texte qui porte le segment (`w:t`). `None` pour un texte hors élément de texte.
    pub porteur: Option<usize>,
    pub texte: String,
    pub suppr: bool,
    pub ins: bool,
    pub instr: bool,
    pub txbx: bool,
    /// Nom local de l'élément parent.
    pub parent: String,
}

#[derive(Default, Clone, Debug)]
pub(crate) struct Para {
    pub vis: Vec<Morceau>,
    /// Nœud XML de chaque morceau virtuel de `vis` (tabulation, saut, trait d'union insécable).
    pub vis_noeuds: Vec<Option<usize>>,
    pub instr: Vec<Morceau>,
    pub txbx: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Structure {
    pub segs: Vec<Segment>,
    pub paras: Vec<Para>,
    /// Segments hors de tout paragraphe (propriétés, valeurs d'un graphique...).
    pub isoles: Vec<usize>,
}

/// Range les nœuds en paragraphes et en segments de texte.
/// `svg` : un élément `text` est un paragraphe, et tout son texte (`tspan` compris) forme un seul flux.
pub(crate) fn structurer(noeuds: &[Noeud], svg: bool) -> Structure {
    let n = noeuds.len();
    let mut st = Structure {
        segs: vec![],
        paras: vec![],
        isoles: vec![],
    };
    // pile : (nom local, dans une suppression, dans une insertion, dans une zone de texte)
    let mut pile: Vec<(String, bool, bool, bool)> = Vec::new();
    let mut ouverts: Vec<Para> = Vec::new();
    let est_para = |l: &str| if svg { l == "text" } else { l == "p" };
    let mut i = 0;
    while i < n {
        let nd = &noeuds[i];
        if nd.supprime {
            i += 1;
            continue;
        }
        let (d, s, t) = pile.last().map_or((false, false, false), |p| (p.1, p.2, p.3));
        match nd.genre {
            Genre::Debut => {
                let l = local(&nd.nom);
                let d2 = d || l == "del" || l == "moveFrom";
                let s2 = s || l == "ins" || l == "moveTo";
                let t2 = t || l == "txbxContent";
                pile.push((l.to_string(), d2, s2, t2));
                if !svg && FEUILLES.contains(&l) {
                    let mut j = i + 1;
                    let mut texte = String::new();
                    while j < n && (noeuds[j].supprime || matches!(noeuds[j].genre, Genre::Texte | Genre::Autre)) {
                        if !noeuds[j].supprime && noeuds[j].genre == Genre::Texte {
                            texte.push_str(&noeuds[j].texte);
                        }
                        j += 1;
                    }
                    let instr = l.ends_with("nstrText");
                    let k = st.segs.len();
                    st.segs.push(Segment {
                        textes: i + 1..j,
                        porteur: Some(i),
                        texte,
                        suppr: d2 || l.starts_with("del"),
                        ins: s2,
                        instr,
                        txbx: t2,
                        parent: l.to_string(),
                    });
                    match ouverts.last_mut() {
                        Some(p) if instr => p.instr.push(Morceau::T(k)),
                        Some(p) => {
                            p.vis.push(Morceau::T(k));
                            p.vis_noeuds.push(None);
                        }
                        None => st.isoles.push(k),
                    }
                    i = j;
                    continue;
                } else if est_para(l) {
                    ouverts.push(Para {
                        txbx: t2,
                        ..Default::default()
                    });
                }
            }
            Genre::Vide => {
                let c = match local(&nd.nom) {
                    "tab" | "br" | "cr" | "ptab" => Some(' '),
                    "noBreakHyphen" => Some('-'),
                    _ => None,
                };
                if let (false, Some(c), Some(p)) = (svg, c, ouverts.last_mut()) {
                    p.vis.push(Morceau::V(c));
                    p.vis_noeuds.push(Some(i));
                }
            }
            Genre::Fin => {
                pile.pop();
                if est_para(local(&nd.nom)) {
                    if let Some(p) = ouverts.pop() {
                        st.paras.push(p);
                    }
                }
            }
            Genre::Texte => {
                let mut j = i;
                let mut texte = String::new();
                while j < n && (noeuds[j].supprime || matches!(noeuds[j].genre, Genre::Texte | Genre::Autre)) {
                    if !noeuds[j].supprime && noeuds[j].genre == Genre::Texte {
                        texte.push_str(&noeuds[j].texte);
                    }
                    j += 1;
                }
                if !texte.trim().is_empty() {
                    let k = st.segs.len();
                    st.segs.push(Segment {
                        textes: i..j,
                        porteur: None,
                        texte,
                        suppr: d,
                        ins: s,
                        instr: false,
                        txbx: t,
                        parent: pile.last().map(|p| p.0.clone()).unwrap_or_default(),
                    });
                    match ouverts.last_mut() {
                        Some(p) if svg => {
                            p.vis.push(Morceau::T(k));
                            p.vis_noeuds.push(None);
                        }
                        _ => st.isoles.push(k),
                    }
                }
                i = j;
                continue;
            }
            Genre::Autre => {}
        }
        i += 1;
    }
    st.paras.extend(ouverts.into_iter().rev());
    st
}

/// Genre et suffixe de la zone principale d'une partie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Base {
    pub genre: GenreZone,
    pub suffixe: &'static str,
}

/// Zone principale d'une partie du paquet, d'après son nom. `principal` : c'est le document principal.
pub(crate) fn base_partie(nom: &str, principal: bool) -> Base {
    let bas = nom.to_lowercase();
    let court = bas.rsplit('/').next().unwrap_or("");
    let base = |genre, suffixe| Base { genre, suffixe };
    let word = bas.starts_with("word/");
    if bas.ends_with(".rels") {
        base(GenreZone::Lien, S_LIENS)
    } else if bas.starts_with("docprops/") {
        base(GenreZone::Propriete, "proprietes")
    } else if principal || (word && court.starts_with("document")) {
        base(GenreZone::Corps, "corps")
    } else if word && court.starts_with("header") {
        base(GenreZone::EnTete, "en_tete")
    } else if word && court.starts_with("footer") {
        base(GenreZone::Pied, "pied")
    } else if word && (court.starts_with("footnotes") || court.starts_with("endnotes")) {
        base(GenreZone::Note, "notes")
    } else if word && court.starts_with("comments") {
        base(GenreZone::Commentaire, "commentaires")
    } else if word && court == "people.xml" {
        base(GenreZone::AuteurRevision, S_AUTEURS)
    } else if bas.contains("/charts/") || bas.contains("/diagrams/") || bas.contains("/drawings/") || bas.ends_with(".vml") || bas.ends_with(".svg") {
        base(GenreZone::ZoneDeTexte, S_TXBX)
    } else {
        base(GenreZone::Autre, "texte")
    }
}

fn genre_de_suffixe(base: Base, suffixe: &str) -> GenreZone {
    if suffixe == base.suffixe {
        return base.genre;
    }
    match suffixe {
        S_TXBX => GenreZone::ZoneDeTexte,
        S_SUPPR => GenreZone::RevisionSupprimee,
        S_INS => GenreZone::RevisionInseree,
        S_CHAMPS => GenreZone::Champ,
        S_AUTEURS => GenreZone::AuteurRevision,
        S_STRUCTURE => GenreZone::Structure,
        S_LIENS => GenreZone::Lien,
        S_IMAGE_SVG => GenreZone::Image,
        _ => GenreZone::Autre,
    }
}

/// Identifiant d'une zone d'une partie XML : `word/document.xml#corps`.
pub(crate) fn id_zone(nom: &str, suffixe: &str) -> String {
    format!("{nom}#{suffixe}")
}

/// Suffixe de la zone qui reçoit un segment.
fn suffixe_seg(base: Base, s: &Segment) -> &'static str {
    if s.instr {
        S_CHAMPS
    } else if s.suppr {
        S_SUPPR
    } else if s.ins {
        S_INS
    } else if s.txbx {
        S_TXBX
    } else {
        base.suffixe
    }
}

/// Zone d'un segment hors paragraphe.
fn suffixe_isole(base: Base, s: &Segment) -> &'static str {
    if s.instr {
        S_CHAMPS
    } else if s.suppr {
        S_SUPPR
    } else if matches!(
        base.genre,
        GenreZone::Propriete | GenreZone::Autre | GenreZone::ZoneDeTexte | GenreZone::AuteurRevision | GenreZone::Lien
    ) {
        base.suffixe
    } else {
        S_STRUCTURE
    }
}

/// Zone d'un attribut qui porte du texte lisible. `None` : l'attribut n'est dans aucune zone.
fn suffixe_attr(element: &str, cle: &str, valeur: &str, rels: bool, externe: bool, styles: bool) -> Option<&'static str> {
    let chiffres = valeur.chars().all(|c| c.is_ascii_digit());
    match cle {
        "author" | "userId" | "lastModifiedBy" | "initials" => Some(S_AUTEURS),
        "Target" if rels && externe => Some(S_LIENS),
        "instr" => Some(S_CHAMPS),
        "descr" | "title" | "alt" | "tooltip" | "displayText" if !styles => Some(S_STRUCTURE),
        "name" if matches!(element, "bookmarkStart" | "docVar") => Some(S_STRUCTURE),
        "val" if !chiffres && matches!(element, "alias" | "tag" | "docVar" | "default" | "statusText" | "helpText") => Some(S_STRUCTURE),
        "value" if element == "listItem" => Some(S_STRUCTURE),
        _ => None,
    }
}

/// Ce que vise un morceau du texte d'une zone.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Cible {
    /// Le texte entier d'un segment.
    Seg { seg: usize },
    /// Un séparateur virtuel (tabulation, saut de ligne).
    Virtuel { noeud: usize },
    /// La valeur d'un attribut. `decode` : le texte de la zone est la valeur décodée du pourcent.
    Attr { noeud: usize, attr: usize, decode: bool },
}

#[derive(Clone, Debug)]
pub(crate) struct MorceauZone {
    pub debut: usize,
    pub fin: usize,
    pub cibles: Vec<Cible>,
}

/// Une zone et la carte de son texte vers les nœuds XML.
#[derive(Clone, Debug)]
pub(crate) struct ZoneCarte {
    pub zone: Zone,
    pub suffixe: &'static str,
    pub morceaux: Vec<MorceauZone>,
}

/// Un contenu que l'outil ne sait pas lire à l'intérieur d'une partie XML.
#[derive(Clone, Debug)]
pub(crate) struct NonLuInterne {
    pub suffixe: &'static str,
    pub genre: GenreZone,
    pub raison: String,
    /// Éléments qui portent ce contenu.
    pub noeuds: Vec<usize>,
}

pub(crate) struct PartieLue {
    pub nom: String,
    pub base: Base,
    pub noeuds: Vec<Noeud>,
    pub st: Structure,
    pub zones: Vec<ZoneCarte>,
    pub non_lus: Vec<NonLuInterne>,
    /// Préfixes liés à l'espace de noms principal de WordprocessingML dans cette partie.
    prefixes_w: HashSet<String>,
    /// Préfixes liés à l'espace de noms des relations.
    prefixes_r: HashSet<String>,
}

impl PartieLue {
    fn est_w(&self, nom: &str) -> bool {
        self.prefixes_w.contains(prefixe(nom))
    }
}

struct Constructeur {
    suffixe: &'static str,
    texte: String,
    morceaux: Vec<MorceauZone>,
    /// Lignes déjà écrites (zone des auteurs) : valeur -> rang du morceau.
    vus: HashMap<String, usize>,
}

struct Constructeurs(Vec<Constructeur>);

impl Constructeurs {
    fn zone(&mut self, suffixe: &'static str) -> &mut Constructeur {
        let i = match self.0.iter().position(|c| c.suffixe == suffixe) {
            Some(i) => i,
            None => {
                self.0.push(Constructeur {
                    suffixe,
                    texte: String::new(),
                    morceaux: vec![],
                    vus: HashMap::new(),
                });
                self.0.len() - 1
            }
        };
        &mut self.0[i]
    }

    /// Ajoute une ligne faite de morceaux (texte, cible). Une ligne sans lettre ni chiffre est ignorée.
    fn ligne(&mut self, suffixe: &'static str, morceaux: &[(&str, Option<Cible>)]) {
        if !morceaux.iter().any(|(t, c)| c.is_some() && !t.trim().is_empty()) {
            return;
        }
        let z = self.zone(suffixe);
        if !z.texte.is_empty() {
            z.texte.push('\n');
        }
        for (t, c) in morceaux {
            let debut = z.texte.len();
            z.texte.push_str(t);
            if let Some(c) = c {
                z.morceaux.push(MorceauZone {
                    debut,
                    fin: z.texte.len(),
                    cibles: vec![c.clone()],
                });
            }
        }
    }

    /// Ajoute une ligne d'une seule valeur. Une valeur déjà écrite reçoit seulement une cible de plus.
    fn ligne_unique(&mut self, suffixe: &'static str, valeur: &str, cible: Cible) {
        let z = self.zone(suffixe);
        if let Some(&i) = z.vus.get(valeur) {
            z.morceaux[i].cibles.push(cible);
            return;
        }
        if !z.texte.is_empty() {
            z.texte.push('\n');
        }
        let debut = z.texte.len();
        z.texte.push_str(valeur);
        z.vus.insert(valeur.to_string(), z.morceaux.len());
        z.morceaux.push(MorceauZone {
            debut,
            fin: z.texte.len(),
            cibles: vec![cible],
        });
    }
}

pub(crate) fn decoder_pourcent(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() && s.is_char_boundary(i + 1) && s.is_char_boundary(i + 3) {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                o.push(v);
                i += 3;
                continue;
            }
        }
        o.push(b[i]);
        i += 1;
    }
    String::from_utf8(o).unwrap_or_else(|_| s.to_string())
}

fn encoder_pourcent(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// Longueur à partir de laquelle un texte isolé peut être un contenu encodé en base64.
const BASE64_MIN: usize = 24;
/// Longueur à partir de laquelle un bloc base64 est un contenu encodé, même si son contenu décodé n'est pas reconnu.
const BASE64_LONG: usize = 256;

/// Décode du base64 (alphabet standard ou « URL »). `None` si le texte n'en est pas.
fn decoder_base64(s: &str) -> Option<Vec<u8>> {
    let mut o = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits, mut fini) = (0u32, 0u32, false);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => {
                fini = true;
                continue;
            }
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        if fini {
            return None;
        }
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            o.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(o)
}

/// Vrai si un texte isolé est un contenu encodé en base64 : l'outil ne lit pas ce qu'il porte.
///
/// Règle générale, sans liste de valeurs : un seul bloc d'au moins 24 caractères de l'alphabet base64, dont le
/// contenu décodé est un texte lisible (UTF-8 ou UTF-16), ou un fichier connu (ZIP, PDF, image, OLE, RTF, gzip).
/// Un bloc d'au moins 256 caractères compte aussi. Une empreinte courte (suite hexadécimale) ne compte pas.
pub(crate) fn ressemble_a_du_base64(texte: &str) -> bool {
    let t = texte.trim();
    let utiles = t.bytes().filter(|c| !c.is_ascii_whitespace()).count();
    if utiles < BASE64_MIN || t.contains(' ') && utiles < BASE64_LONG {
        return false;
    }
    // un nombre ou un mot seul n'est pas un contenu encodé
    let chiffres = t.bytes().filter(u8::is_ascii_digit).count();
    let lettres = t.bytes().filter(u8::is_ascii_alphabetic).count();
    if lettres == 0 || utiles >= BASE64_LONG && chiffres == 0 && !t.bytes().any(|c| c.is_ascii_uppercase()) {
        return false;
    }
    let Some(d) = decoder_base64(t) else { return false };
    if utiles >= BASE64_LONG {
        return true;
    }
    const MAGIES: [&[u8]; 8] = [
        b"PK\x03\x04",
        b"%PDF",
        b"\x89PNG",
        b"\xFF\xD8\xFF",
        b"GIF8",
        b"\xD0\xCF\x11\xE0",
        b"{\\rtf",
        b"\x1F\x8B\x08",
    ];
    if MAGIES.iter().any(|m| d.starts_with(m)) {
        return true;
    }
    let lisible = |cars: &mut dyn Iterator<Item = char>| {
        let (mut bons, mut total) = (0usize, 0usize);
        for c in cars {
            total += 1;
            if c.is_alphanumeric() || c.is_whitespace() || (c.is_ascii_punctuation()) || "«»’€°".contains(c) {
                bons += 1;
            }
        }
        total >= 8 && bons * 100 >= total * 90
    };
    if let Ok(u) = std::str::from_utf8(&d) {
        if lisible(&mut u.chars()) {
            return true;
        }
    }
    if d.len() % 2 == 0 && d.len() >= 16 {
        for gros in [false, true] {
            let unites: Vec<u16> = d
                .chunks_exact(2)
                .map(|c| if gros { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
                .collect();
            if let Ok(u) = String::from_utf16(&unites) {
                if lisible(&mut u.chars()) {
                    return true;
                }
            }
        }
    }
    false
}

fn est_rels(nom: &str) -> bool {
    nom.to_lowercase().ends_with(".rels")
}

fn est_svg(nom: &str) -> bool {
    nom.to_lowercase().ends_with(".svg")
}

/// Lit une partie XML : nœuds, paragraphes, zones avec leur carte.
/// Erreur (texte en français) si le XML est mal formé.
pub(crate) fn lire_partie(nom: &str, src: &[u8], principal: bool) -> Result<PartieLue, String> {
    let noeuds = analyser(src)?;
    let base = base_partie(nom, principal);
    let svg = est_svg(nom);
    let st = structurer(&noeuds, svg);
    let rels = est_rels(nom);
    let styles = nom.to_lowercase().contains("styles");

    let mut prefixes_w = HashSet::new();
    let mut prefixes_r = HashSet::new();
    for nd in &noeuds {
        for (k, v) in &nd.attrs {
            let p = match k.as_str() {
                "xmlns" => "",
                _ => match k.strip_prefix("xmlns:") {
                    Some(p) => p,
                    None => continue,
                },
            };
            if v.contains("wordprocessingml") && v.ends_with("/main") {
                prefixes_w.insert(p.to_string());
            } else if v.contains("officeDocument") && v.ends_with("/relationships") {
                prefixes_r.insert(p.to_string());
            }
        }
    }
    if prefixes_w.is_empty() {
        prefixes_w.insert("w".to_string());
    }
    if prefixes_r.is_empty() {
        prefixes_r.insert("r".to_string());
    }

    let mut c = Constructeurs(Vec::new());
    // la zone principale d'abord, pour un ordre stable
    c.zone(base.suffixe);
    for p in &st.paras {
        let mut vis: Vec<(&str, Option<Cible>)> = Vec::new();
        let mut del: Vec<(&str, Option<Cible>)> = Vec::new();
        let mut ins: Vec<(&str, Option<Cible>)> = Vec::new();
        for (mc, nd) in p.vis.iter().zip(&p.vis_noeuds) {
            match *mc {
                Morceau::V(ch) => {
                    let t = if ch == '-' { "-" } else { " " };
                    vis.push((t, nd.map(|noeud| Cible::Virtuel { noeud })));
                }
                Morceau::T(i) => {
                    let s = &st.segs[i];
                    let piece = (s.texte.as_str(), Some(Cible::Seg { seg: i }));
                    if s.suppr {
                        del.push(piece);
                    } else {
                        if s.ins {
                            ins.push(piece.clone());
                        }
                        vis.push(piece);
                    }
                }
            }
        }
        // une ligne faite seulement de séparateurs virtuels n'est pas du texte
        if vis.iter().any(|(_, c)| matches!(c, Some(Cible::Seg { .. }))) {
            c.ligne(if p.txbx { S_TXBX } else { base.suffixe }, &vis);
        }
        c.ligne(S_SUPPR, &del);
        c.ligne(S_INS, &ins);
        let champ: Vec<(&str, Option<Cible>)> = p
            .instr
            .iter()
            .filter_map(|mc| match mc {
                Morceau::T(i) => Some((st.segs[*i].texte.as_str(), Some(Cible::Seg { seg: *i }))),
                Morceau::V(_) => None,
            })
            .collect();
        c.ligne(S_CHAMPS, &champ);
    }
    let mut binaires: Vec<usize> = Vec::new();
    let mut encodes: Vec<usize> = Vec::new();
    for &k in &st.isoles {
        let s = &st.segs[k];
        let parent = s.parent.as_str();
        if PARENTS_TECHNIQUES.contains(&parent) {
            continue;
        }
        if PARENTS_BINAIRES.contains(&parent) {
            // l'élément parent : le nœud « début » qui précède le texte
            let debut = s
                .porteur
                .unwrap_or_else(|| (0..s.textes.start).rev().find(|&j| noeuds[j].genre == Genre::Debut).unwrap_or(0));
            binaires.push(debut);
            continue;
        }
        if ressemble_a_du_base64(&s.texte) {
            // les nœuds de texte seuls : l'élément reste, vide, si l'utilisateur retire le contenu
            encodes.extend(s.textes.clone());
            continue;
        }
        let suffixe = suffixe_isole(base, s);
        let etiquette = format!("{parent} : ");
        if base.genre == GenreZone::Propriete {
            c.ligne(suffixe, &[(etiquette.as_str(), None), (s.texte.as_str(), Some(Cible::Seg { seg: k }))]);
        } else {
            c.ligne(suffixe, &[(s.texte.as_str(), Some(Cible::Seg { seg: k }))]);
        }
    }
    let mut images_svg: Vec<usize> = Vec::new();
    let mut traces_svg: Vec<usize> = Vec::new();
    for (i, nd) in noeuds.iter().enumerate() {
        if !matches!(nd.genre, Genre::Debut | Genre::Vide) {
            continue;
        }
        let element = local(&nd.nom);
        if svg && TRACES_SVG.contains(&element) {
            traces_svg.push(i);
        }
        let externe = nd.attrs.iter().any(|(k, v)| k == "TargetMode" && v == "External");
        for (a, (k, v)) in nd.attrs.iter().enumerate() {
            if v.trim().is_empty() || k.starts_with("xmlns") {
                continue;
            }
            if svg && element == "image" && local(k) == "href" && v.trim_start().starts_with("data:") {
                images_svg.push(i);
                continue;
            }
            let Some(suffixe) = suffixe_attr(element, local(k), v, rels, externe, styles) else {
                continue;
            };
            if suffixe == S_LIENS {
                let dec = decoder_pourcent(v);
                let decode = dec != *v;
                c.ligne(suffixe, &[(dec.as_str(), Some(Cible::Attr { noeud: i, attr: a, decode }))]);
            } else if suffixe == S_AUTEURS {
                c.ligne_unique(
                    suffixe,
                    v,
                    Cible::Attr {
                        noeud: i,
                        attr: a,
                        decode: false,
                    },
                );
            } else {
                c.ligne(
                    suffixe,
                    &[(
                        v.as_str(),
                        Some(Cible::Attr {
                            noeud: i,
                            attr: a,
                            decode: false,
                        }),
                    )],
                );
            }
        }
    }
    let zones: Vec<ZoneCarte> =
        c.0.into_iter()
            .filter(|z| !z.texte.is_empty())
            .map(|z| ZoneCarte {
                zone: Zone::lue(id_zone(nom, z.suffixe), genre_de_suffixe(base, z.suffixe), z.texte).avec_partie(nom),
                suffixe: z.suffixe,
                morceaux: z.morceaux,
            })
            .collect();
    let mut non_lus = Vec::new();
    if !binaires.is_empty() || !encodes.is_empty() {
        let raison = if encodes.is_empty() {
            "données binaires encodées dans le XML"
        } else {
            "contenu encodé en base64 dans le XML"
        };
        binaires.extend(encodes);
        non_lus.push(NonLuInterne {
            suffixe: S_BINAIRE,
            genre: GenreZone::ObjetIncorpore,
            raison: raison.to_string(),
            noeuds: binaires,
        });
    }
    if !images_svg.is_empty() {
        non_lus.push(NonLuInterne {
            suffixe: S_IMAGE_SVG,
            genre: GenreZone::Image,
            raison: "image incorporée dans un dessin SVG".to_string(),
            noeuds: images_svg,
        });
    }
    if !traces_svg.is_empty() {
        non_lus.push(NonLuInterne {
            suffixe: S_TRACES_SVG,
            genre: GenreZone::ObjetIncorpore,
            raison: "dessin SVG en tracés : un texte dessiné ne se lit pas".to_string(),
            noeuds: traces_svg,
        });
    }
    Ok(PartieLue {
        nom: nom.to_string(),
        base,
        noeuds,
        st,
        zones,
        non_lus,
        prefixes_w,
        prefixes_r,
    })
}

/// Un remplacement compté pour le rapport.
struct Fait {
    genre: GenreZone,
    partie: String,
    categorie: Option<Categorie>,
    jeton: Option<Jeton>,
    nombre: usize,
}

/// État partagé entre les parties : mêmes auteurs -> mêmes jetons, compteurs pour le rapport.
#[derive(Default)]
pub(crate) struct Etat {
    auteurs: HashMap<String, String>,
    initiales: HashMap<String, String>,
    organisations: HashMap<String, String>,
    /// Plus grand rang déjà pris par la demande pour les jetons AUTEUR et SOCIETE.
    pub rang_auteur: u32,
    pub rang_societe: u32,
    /// (zone, partie, texte du jeton) -> compte. Une zone vide : l'endroit n'est dans aucune zone (attribut divers).
    remplacements: BTreeMap<(String, String, String), Fait>,
    pub avertissements: Vec<String>,
    pub rsid_retires: usize,
    pub revisions_retirees: usize,
    pub champs_personnels: usize,
}

impl Etat {
    pub(crate) fn noter(&mut self, zone: &str, genre: GenreZone, partie: &str, v: &ValeurMoteur) {
        self.noter_brut(zone, genre, partie, Some(v.categorie), v.jeton, &v.texte_jeton);
    }

    pub(crate) fn noter_brut(&mut self, zone: &str, genre: GenreZone, partie: &str, categorie: Option<Categorie>, jeton: Option<Jeton>, texte: &str) {
        self.remplacements
            .entry((zone.to_string(), partie.to_string(), texte.to_string()))
            .or_insert(Fait {
                genre,
                partie: partie.to_string(),
                categorie,
                jeton,
                nombre: 0,
            })
            .nombre += 1;
    }

    /// Jeton d'un auteur que la demande ne connaît pas : `[AUTEUR_n]`, le même pour le même nom.
    fn auteur(&mut self, original: &str) -> String {
        if let Some(j) = self.auteurs.get(original) {
            return j.clone();
        }
        self.rang_auteur += 1;
        let j = Jeton::nouveau(Categorie::Auteur, self.rang_auteur).to_string();
        self.auteurs.insert(original.to_string(), j.clone());
        j
    }

    fn organisation(&mut self, original: &str) -> String {
        if let Some(j) = self.organisations.get(original) {
            return j.clone();
        }
        self.rang_societe += 1;
        let j = Jeton::nouveau(Categorie::Societe, self.rang_societe).to_string();
        self.organisations.insert(original.to_string(), j.clone());
        j
    }

    fn initiales(&mut self, original: &str) -> String {
        let n = self.initiales.len() + 1;
        self.initiales.entry(original.to_string()).or_insert_with(|| format!("A{n}")).clone()
    }

    pub(crate) fn remplacements_faits(&self) -> Vec<RemplacementFait> {
        self.remplacements
            .iter()
            .map(|((zone, _, _), f)| RemplacementFait {
                zone: (!zone.is_empty()).then(|| zone.as_str().into()),
                genre: f.genre,
                partie: Some(f.partie.clone()),
                categorie: f.categorie,
                jeton: f.jeton,
                nombre: f.nombre,
            })
            .collect()
    }
}

/// Une détection à retirer à sa position dans le texte d'une zone de la partie.
pub(crate) struct EditionDetection {
    pub suffixe: String,
    pub debut: usize,
    pub fin: usize,
    /// Le texte annoncé à cette position.
    pub attendu: String,
    pub valeur: ValeurMoteur,
}

/// Ce qu'il faut faire dans une partie XML.
pub(crate) struct Consignes<'a> {
    /// Valeurs cherchées dans tout le document.
    pub global: &'a Moteur,
    /// Valeurs cherchées dans une seule zone de la partie : (suffixe de la zone, moteur).
    pub restreints: Vec<(String, &'a Moteur)>,
    pub detections: Vec<EditionDetection>,
    pub revisions: ModeRevisions,
    /// Identifiants de relation (`rId5`) dont la partie visée est retirée : l'élément qui l'affiche part aussi.
    pub rids_a_retirer: HashSet<String>,
    /// Partie `.rels` : relations à retirer, par identifiant.
    pub relations_a_retirer: HashSet<String>,
    /// `[Content_Types].xml` : noms de partie (en minuscules, avec la barre de tête) à retirer.
    pub types_a_retirer: HashSet<String>,
    /// Contenus non lus de la partie (suffixes) à retirer sur demande de l'utilisateur.
    pub internes_a_retirer: Vec<String>,
    /// Partie `.rels` : nouvelle cible (`Target`) d'une relation, par identifiant. Sert quand une partie est renommée.
    pub cibles_a_reecrire: HashMap<String, String>,
    /// `[Content_Types].xml` : nouveau nom d'une partie renommée. Clé : ancien nom, en minuscules, avec la barre de
    /// tête. Valeur : nouveau nom, avec la barre de tête.
    pub types_a_renommer: HashMap<String, String>,
}

/// Fusionne des éditions (début, fin, jeton) qui se chevauchent dans un même texte.
fn fusionner_editions(mut e: Vec<(usize, usize, Option<String>)>) -> Vec<(usize, usize, Option<String>)> {
    e.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    let mut out: Vec<(usize, usize, Option<String>)> = Vec::new();
    for x in e {
        match out.last_mut() {
            Some(l) if x.0 < l.1 => {
                // Une édition sans jeton est la suite d'une valeur dont le jeton est déjà posé ailleurs.
                let jeton = match (&l.2, &x.2) {
                    (None, _) if x.1 <= l.1 => None,
                    (_, None) if x.0 == l.0 && x.1 >= l.1 => None,
                    (Some(a), _) => Some(a.clone()),
                    (None, b) => b.clone(),
                };
                l.1 = l.1.max(x.1);
                l.2 = jeton;
            }
            _ => out.push(x),
        }
    }
    out
}

fn appliquer_editions(texte: &mut String, editions: Vec<(usize, usize, Option<String>)>) -> Resultat<()> {
    for (a, b, j) in fusionner_editions(editions).into_iter().rev() {
        if b > texte.len() || !texte.is_char_boundary(a) || !texte.is_char_boundary(b) {
            return Err(Erreur::position(format!("édition {a}..{b} hors du texte")));
        }
        texte.replace_range(a..b, j.as_deref().unwrap_or(""));
    }
    Ok(())
}

/// Travail en cours sur les textes d'une partie.
struct Passe<'a> {
    nom: &'a str,
    base: Base,
    segs: &'a [Segment],
    textes: Vec<String>,
    touches: Vec<bool>,
    a_retirer: Vec<usize>,
}

impl Passe<'_> {
    /// Cherche les valeurs du moteur dans un flux et pose les jetons.
    fn passer(&mut self, m: &Moteur, ordre: &[(Morceau, Option<usize>)], isole: bool, etat: &mut Etat) {
        if !ordre.iter().any(|x| matches!(x.0, Morceau::T(_))) {
            return;
        }
        let morceaux: Vec<Morceau> = ordre.iter().map(|x| x.0).collect();
        let bilan = caviarder_flux(m, &mut self.textes, &morceaux, false, false);
        for (v, t) in &bilan.poses {
            let suffixe = if isole {
                suffixe_isole(self.base, &self.segs[*t])
            } else {
                suffixe_seg(self.base, &self.segs[*t])
            };
            etat.noter(&id_zone(self.nom, suffixe), genre_de_suffixe(self.base, suffixe), self.nom, &m.valeurs[*v]);
        }
        self.a_retirer.extend(bilan.avales.iter().filter_map(|r| ordre[*r].1));
        for t in bilan.touches {
            self.touches[t] = true;
        }
    }
}

/// Caviarde une partie XML. Renvoie `None` si la partie ne change pas (elle est alors recopiée telle quelle).
pub(crate) fn caviarder_partie(mut p: PartieLue, src: &[u8], c: &Consignes, etat: &mut Etat) -> Resultat<Option<Vec<u8>>> {
    let nom = p.nom.clone();
    let base = p.base;
    let rels = est_rels(&nom);
    let word = nom.to_lowercase().starts_with("word/");
    let mut change = false;
    let segs = p.st.segs.clone();
    let mut passe = Passe {
        nom: &nom,
        base,
        segs: &segs,
        textes: segs.iter().map(|s| s.texte.clone()).collect(),
        touches: vec![false; segs.len()],
        a_retirer: Vec::new(),
    };

    // 1. Détections, à leur position dans le texte d'origine.
    let mut ed_segs: HashMap<usize, Vec<(usize, usize, Option<String>)>> = HashMap::new();
    let mut ed_attrs: HashMap<(usize, usize, bool), Vec<(usize, usize, Option<String>)>> = HashMap::new();
    for d in &c.detections {
        let z = p
            .zones
            .iter()
            .find(|z| z.suffixe == d.suffixe)
            .ok_or_else(|| Erreur::demande(format!("zone inconnue : {}", id_zone(&nom, &d.suffixe))))?;
        let id = z.zone.id.clone();
        let lu = noyau::Intervalle { debut: d.debut, fin: d.fin }
            .extrait(&z.zone.texte)
            .map_err(|e| Erreur::position(format!("zone {id} : {e}")))?;
        if lu != d.attendu {
            return Err(Erreur::position(format!(
                "zone {id} : le texte à {}..{} n'est pas la valeur annoncée",
                d.debut, d.fin
            )));
        }
        let mut premier = true;
        for m in z.morceaux.iter().filter(|m| m.debut < d.fin && d.debut < m.fin) {
            let (a, b) = (d.debut.max(m.debut) - m.debut, d.fin.min(m.fin) - m.debut);
            let mut pose = false;
            for cible in &m.cibles {
                match cible {
                    Cible::Seg { seg } => {
                        ed_segs.entry(*seg).or_default().push((a, b, premier.then(|| d.valeur.texte_jeton.clone())));
                        pose = true;
                    }
                    Cible::Attr { noeud, attr, decode } => {
                        let jeton = if z.suffixe == S_LIENS {
                            d.valeur.jeton_nu()
                        } else {
                            d.valeur.texte_jeton.clone()
                        };
                        ed_attrs.entry((*noeud, *attr, *decode)).or_default().push((a, b, premier.then_some(jeton)));
                        pose = true;
                    }
                    // un séparateur au milieu de la valeur part avec elle
                    Cible::Virtuel { noeud } if d.debut < m.debut && d.fin > m.fin => passe.a_retirer.push(*noeud),
                    Cible::Virtuel { .. } => {}
                }
            }
            if pose {
                premier = false;
            }
        }
        if premier {
            return Err(Erreur::position(format!(
                "zone {id} : la détection {}..{} ne couvre aucun texte modifiable",
                d.debut, d.fin
            )));
        }
        etat.noter(id.as_str(), z.zone.genre, &nom, &d.valeur);
    }
    for (seg, editions) in ed_segs {
        appliquer_editions(&mut passe.textes[seg], editions)?;
        passe.touches[seg] = true;
    }
    for ((noeud, attr, decode), editions) in ed_attrs {
        let brut = p.noeuds[noeud].attrs[attr].1.clone();
        let mut valeur = if decode { decoder_pourcent(&brut) } else { brut };
        appliquer_editions(&mut valeur, editions)?;
        p.noeuds[noeud].attrs[attr].1 = if decode { encoder_pourcent(&valeur) } else { valeur };
        p.noeuds[noeud].modifie = true;
        change = true;
    }

    // 2. Liste des rsid : retirée en entier.
    let n = p.noeuds.len();
    let mut i = 0;
    while i < n {
        let nd = &p.noeuds[i];
        if word && !nd.supprime && matches!(nd.genre, Genre::Debut | Genre::Vide) && local(&nd.nom) == "rsids" && p.est_w(&nd.nom) {
            let f = fin_de(&p.noeuds, i);
            p.noeuds[i..=f].iter_mut().for_each(|x| x.supprime = true);
            etat.rsid_retires += 1;
            change = true;
            i = f + 1;
        } else {
            i += 1;
        }
    }

    // 3. Retraits demandés : contenus non lus, relations, types, éléments qui affichent une partie retirée.
    let mut plages: Vec<(usize, usize)> = Vec::new();
    for nl in p.non_lus.iter().filter(|nl| c.internes_a_retirer.iter().any(|s| s == nl.suffixe)) {
        plages.extend(nl.noeuds.iter().map(|&i| (i, fin_de(&p.noeuds, i))));
    }
    if rels && !c.relations_a_retirer.is_empty() {
        for (i, nd) in p.noeuds.iter().enumerate() {
            if matches!(nd.genre, Genre::Debut | Genre::Vide)
                && local(&nd.nom) == "Relationship"
                && nd.attrs.iter().any(|(k, v)| k == "Id" && c.relations_a_retirer.contains(v))
            {
                plages.push((i, fin_de(&p.noeuds, i)));
            }
        }
    }
    if !c.types_a_retirer.is_empty() {
        for (i, nd) in p.noeuds.iter().enumerate() {
            if matches!(nd.genre, Genre::Debut | Genre::Vide)
                && local(&nd.nom) == "Override"
                && nd
                    .attrs
                    .iter()
                    .any(|(k, v)| k == "PartName" && c.types_a_retirer.contains(&decoder_pourcent(v).to_lowercase()))
            {
                plages.push((i, fin_de(&p.noeuds, i)));
            }
        }
    }
    if rels && !c.cibles_a_reecrire.is_empty() {
        for nd in p.noeuds.iter_mut() {
            if !matches!(nd.genre, Genre::Debut | Genre::Vide) || local(&nd.nom) != "Relationship" {
                continue;
            }
            let Some(nouvelle) = nd.attrs.iter().find(|(k, _)| k == "Id").and_then(|(_, v)| c.cibles_a_reecrire.get(v)) else {
                continue;
            };
            if let Some(a) = nd.attrs.iter_mut().find(|(k, _)| k == "Target") {
                a.1 = encoder_pourcent(nouvelle);
                nd.modifie = true;
                change = true;
            }
        }
    }
    if !c.types_a_renommer.is_empty() {
        for nd in p.noeuds.iter_mut() {
            if !matches!(nd.genre, Genre::Debut | Genre::Vide) || local(&nd.nom) != "Override" {
                continue;
            }
            if let Some(a) = nd.attrs.iter_mut().find(|(k, _)| k == "PartName") {
                if let Some(nouveau) = c.types_a_renommer.get(&decoder_pourcent(&a.1).to_lowercase()) {
                    a.1 = encoder_pourcent(nouveau);
                    nd.modifie = true;
                    change = true;
                }
            }
        }
    }
    if !c.rids_a_retirer.is_empty() {
        let mut pile: Vec<usize> = Vec::new();
        for (i, nd) in p.noeuds.iter().enumerate() {
            match nd.genre {
                Genre::Fin => {
                    pile.pop();
                }
                Genre::Debut | Genre::Vide => {
                    let vise = nd.attrs.iter().any(|(k, v)| p.prefixes_r.contains(prefixe(k)) && c.rids_a_retirer.contains(v));
                    if vise {
                        let cible = if CONTENEURS.contains(&local(&nd.nom)) {
                            i
                        } else {
                            // le conteneur le plus proche, sans sortir du run ni du paragraphe
                            pile.iter()
                                .rev()
                                .map(|&j| (j, local(&p.noeuds[j].nom)))
                                .take_while(|(_, l)| !matches!(*l, "r" | "p" | "body" | "tc"))
                                .find(|(_, l)| CONTENEURS.contains(l))
                                .map_or(i, |(j, _)| j)
                        };
                        plages.push((cible, fin_de(&p.noeuds, cible)));
                    }
                    if nd.genre == Genre::Debut {
                        pile.push(i);
                    }
                }
                _ => {}
            }
        }
    }
    for (a, b) in plages {
        p.noeuds[a..=b].iter_mut().for_each(|x| x.supprime = true);
        change = true;
    }
    // Un segment dont tous les nœuds de texte sont retirés ne doit plus être cherché ni réécrit.
    let vivant =
        |noeuds: &[Noeud], s: &Segment| s.textes.clone().any(|j| !noeuds[j].supprime) || s.textes.is_empty() && s.porteur.is_some_and(|j| !noeuds[j].supprime);

    // 4. Valeurs, paragraphe par paragraphe. D'abord tout le document, puis les valeurs limitées à une zone.
    let segs_de = |suffixe: &str| -> HashSet<usize> {
        p.zones
            .iter()
            .filter(|z| z.suffixe == suffixe)
            .flat_map(|z| z.morceaux.iter())
            .flat_map(|m| m.cibles.iter())
            .filter_map(|c| if let Cible::Seg { seg } = c { Some(*seg) } else { None })
            .collect()
    };
    let attrs_de = |suffixe: &str| -> HashSet<(usize, usize)> {
        p.zones
            .iter()
            .filter(|z| z.suffixe == suffixe)
            .flat_map(|z| z.morceaux.iter())
            .flat_map(|m| m.cibles.iter())
            .filter_map(|c| {
                if let Cible::Attr { noeud, attr, .. } = c {
                    Some((*noeud, *attr))
                } else {
                    None
                }
            })
            .collect()
    };
    let mut moteurs: Vec<(&Moteur, Option<HashSet<usize>>, Option<HashSet<(usize, usize)>>)> = vec![(c.global, None, None)];
    for (suffixe, m) in &c.restreints {
        moteurs.push((m, Some(segs_de(suffixe)), Some(attrs_de(suffixe))));
    }
    for (m, filtre, _) in &moteurs {
        if m.est_vide() {
            continue;
        }
        let garde = |i: usize| filtre.as_ref().map_or(true, |f| f.contains(&i)) && vivant(&p.noeuds, &segs[i]);
        for para in &p.st.paras {
            let vis: Vec<(Morceau, Option<usize>)> = para
                .vis
                .iter()
                .copied()
                .zip(para.vis_noeuds.iter().copied())
                .filter(|x| match x.0 {
                    Morceau::T(i) => garde(i),
                    Morceau::V(_) => x.1.map_or(true, |j| !p.noeuds[j].supprime),
                })
                .collect();
            let a_rev = vis.iter().any(|x| matches!(x.0, Morceau::T(i) if segs[i].suppr || segs[i].ins));
            if a_rev {
                // vue finale (sans le texte supprimé), puis vue d'origine (sans le texte inséré)
                let finale: Vec<_> = vis.iter().copied().filter(|x| !matches!(x.0, Morceau::T(i) if segs[i].suppr)).collect();
                passe.passer(m, &finale, false, etat);
                let origine: Vec<_> = vis.iter().copied().filter(|x| !matches!(x.0, Morceau::T(i) if segs[i].ins)).collect();
                passe.passer(m, &origine, false, etat);
            }
            passe.passer(m, &vis, false, etat);
            let instr: Vec<_> = para
                .instr
                .iter()
                .filter(|x| matches!(x, Morceau::T(i) if garde(*i)))
                .map(|x| (*x, None))
                .collect();
            passe.passer(m, &instr, false, etat);
        }
        for &k in &p.st.isoles {
            if garde(k) && !PARENTS_TECHNIQUES.contains(&segs[k].parent.as_str()) && !PARENTS_BINAIRES.contains(&segs[k].parent.as_str()) {
                passe.passer(m, &[(Morceau::T(k), None)], true, etat);
            }
        }
    }

    // 5. Propriétés toujours personnelles : remplacées même si la valeur n'est pas dans la demande.
    if base.genre == GenreZone::Propriete {
        for &k in &p.st.isoles {
            if !vivant(&p.noeuds, &segs[k]) || c.global.que_des_jetons(&passe.textes[k]) {
                continue;
            }
            let nouveau = match segs[k].parent.as_str() {
                "creator" | "lastModifiedBy" | "Manager" => Some((etat.auteur(&segs[k].texte), Categorie::Auteur)),
                "Company" => Some((etat.organisation(&segs[k].texte), Categorie::Societe)),
                _ => None,
            };
            if let Some((x, categorie)) = nouveau {
                etat.noter_brut(&id_zone(&nom, base.suffixe), base.genre, &nom, Some(categorie), x.parse().ok(), &x);
                passe.textes[k] = x;
                passe.touches[k] = true;
                etat.champs_personnels += 1;
            }
        }
    }

    // 6. Écriture des segments touchés : le premier nœud de texte reçoit tout le texte.
    let Passe {
        textes, touches, a_retirer, ..
    } = passe;
    for j in a_retirer {
        p.noeuds[j].supprime = true;
        change = true;
    }
    for (k, s) in segs.iter().enumerate() {
        if !touches[k] {
            continue;
        }
        change = true;
        let mut pose = false;
        for j in s.textes.clone() {
            if p.noeuds[j].genre != Genre::Texte || p.noeuds[j].supprime {
                continue;
            }
            if pose {
                p.noeuds[j].supprime = true;
            } else {
                p.noeuds[j].texte = textes[k].clone();
                p.noeuds[j].modifie = true;
                pose = true;
            }
        }
        if let Some(porteur) = s.porteur {
            if p.est_w(&p.noeuds[porteur].nom) && !p.noeuds[porteur].attrs.iter().any(|(k, _)| k == "xml:space") {
                p.noeuds[porteur].attrs.push(("xml:space".into(), "preserve".into()));
                p.noeuds[porteur].modifie = true;
            }
        }
    }

    // 7. Attributs : toute valeur d'attribut non technique est cherchée.
    for i in 0..p.noeuds.len() {
        if p.noeuds[i].supprime || !matches!(p.noeuds[i].genre, Genre::Debut | Genre::Vide) {
            continue;
        }
        let externe = p.noeuds[i].attrs.iter().any(|(k, v)| k == "TargetMode" && v == "External");
        let element = local(&p.noeuds[i].nom).to_string();
        for idx in 0..p.noeuds[i].attrs.len() {
            let (cle, val) = p.noeuds[i].attrs[idx].clone();
            let l = local(&cle);
            if cle.starts_with("xmlns") || ATTRS_TECHNIQUES.contains(&l) || l.starts_with("rsid") || val.is_empty() {
                continue;
            }
            if val.chars().all(|ch| ch.is_ascii_digit())
                && !matches!(element.as_str(), "alias" | "tag" | "default" | "listItem" | "text" | "result" | "Relationship")
            {
                continue;
            }
            let cible = rels && cle == "Target";
            // zone de l'attribut ; vide si l'attribut n'est dans aucune zone
            let suffixe = if cible {
                Some(S_LIENS)
            } else {
                suffixe_attr(&element, l, &val, rels, externe, false)
            };
            let (zone_attr, genre_attr) = match suffixe {
                Some(s) => (id_zone(&nom, s), genre_de_suffixe(base, s)),
                None => (String::new(), GenreZone::Structure),
            };
            let mut courant = val.clone();
            let mut auteur_connu = false;
            for (m, _, filtre) in &moteurs {
                if m.est_vide() || filtre.as_ref().is_some_and(|f| !f.contains(&(i, idx))) {
                    continue;
                }
                if cible && !externe {
                    if caviarder_chaine(m, &decoder_pourcent(&courant), false).is_some() {
                        etat.avertissements.push(format!(
                            "{nom} : la cible d'un lien interne ressemble à une valeur de la demande. Elle n'est pas modifiée : vérifiez le nom de la partie visée."
                        ));
                    }
                    continue;
                }
                let mut reencoder = false;
                if cible && courant.contains('%') {
                    let dec = decoder_pourcent(&courant);
                    if caviarder_chaine(m, &dec, true).is_some() {
                        courant = dec;
                        reencoder = true;
                    }
                }
                if let Some((x, vs)) = caviarder_chaine(m, &courant, cible) {
                    for v in vs {
                        etat.noter(&zone_attr, genre_attr, &nom, &m.valeurs[v]);
                    }
                    courant = if reencoder { encoder_pourcent(&x) } else { x };
                    auteur_connu = true;
                }
            }
            match l {
                "author" | "userId" | "lastModifiedBy" if !c.global.que_des_jetons(&courant) => {
                    courant = etat.auteur(&val);
                    etat.noter_brut(
                        &id_zone(&nom, S_AUTEURS),
                        GenreZone::AuteurRevision,
                        &nom,
                        Some(Categorie::Auteur),
                        courant.parse().ok(),
                        &courant,
                    );
                    etat.champs_personnels += 1;
                }
                "initials" if !auteur_connu => {
                    courant = etat.initiales(&val);
                    etat.champs_personnels += 1;
                }
                _ => {}
            }
            if courant != val {
                p.noeuds[i].attrs[idx].1 = courant;
                p.noeuds[i].modifie = true;
                change = true;
            }
        }
    }

    // 8. Attributs rsid : retirés.
    for nd in p.noeuds.iter_mut() {
        if nd.supprime || !matches!(nd.genre, Genre::Debut | Genre::Vide) {
            continue;
        }
        let avant = nd.attrs.len();
        nd.attrs.retain(|(k, _)| !local(k).starts_with("rsid"));
        if nd.attrs.len() != avant {
            etat.rsid_retires += avant - nd.attrs.len();
            nd.modifie = true;
            change = true;
        }
    }

    // 9. Révisions : acceptées APRÈS le caviardage. Sinon « Gaspard » + « Rivoire » (supprimé) laisse « Gaspard » seul.
    if c.revisions == ModeRevisions::Accepter && word {
        change |= accepter_revisions(&mut p, etat);
    }
    Ok(if change { Some(ecrire(&p.noeuds, src)) } else { None })
}

/// Accepte les révisions : le texte supprimé part, le texte inséré devient du texte normal,
/// les marques (auteur, date) partent.
fn accepter_revisions(p: &mut PartieLue, etat: &mut Etat) -> bool {
    let mut change = false;
    let n = p.noeuds.len();
    let mut i = 0;
    while i < n {
        if p.noeuds[i].supprime || !matches!(p.noeuds[i].genre, Genre::Debut | Genre::Vide) || !p.est_w(&p.noeuds[i].nom) {
            i += 1;
            continue;
        }
        let l = local(&p.noeuds[i].nom).to_string();
        let l = l.as_str();
        let vide = p.noeuds[i].genre == Genre::Vide;
        if REV_SUPPR.contains(&l) || (vide && REV_BORNES.contains(&l)) || (vide && REV_DEBALLE.contains(&l)) {
            let f = fin_de(&p.noeuds, i);
            p.noeuds[i..=f].iter_mut().for_each(|x| x.supprime = true);
            etat.revisions_retirees += 1;
            change = true;
            i = f + 1;
            continue;
        }
        if REV_DEBALLE.contains(&l) {
            let f = fin_de(&p.noeuds, i);
            p.noeuds[i].supprime = true;
            p.noeuds[f].supprime = true;
            etat.revisions_retirees += 1;
            change = true;
        }
        i += 1;
    }
    change
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motifs::tests::{moteur, valeurs_de_test};
    use noyau::ValeurACaviarder;

    const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

    fn consignes(m: &Moteur) -> Consignes<'_> {
        Consignes {
            global: m,
            restreints: vec![],
            detections: vec![],
            revisions: ModeRevisions::Accepter,
            rids_a_retirer: HashSet::new(),
            relations_a_retirer: HashSet::new(),
            types_a_retirer: HashSet::new(),
            internes_a_retirer: vec![],
            cibles_a_reecrire: HashMap::new(),
            types_a_renommer: HashMap::new(),
        }
    }

    fn caviarder(nom: &str, xml: &str, c: &Consignes) -> String {
        let p = lire_partie(nom, xml.as_bytes(), false).unwrap();
        let mut etat = Etat::default();
        match caviarder_partie(p, xml.as_bytes(), c, &mut etat).unwrap() {
            Some(o) => String::from_utf8(o).unwrap(),
            None => xml.to_string(),
        }
    }

    fn zone<'a>(p: &'a PartieLue, suffixe: &str) -> &'a str {
        p.zones.iter().find(|z| z.suffixe == suffixe).map_or("", |z| z.zone.texte.as_str())
    }

    #[test]
    fn zones_d_un_document() {
        let xml = format!(
            r#"<w:document {W}><w:body><w:p><w:r><w:t>Bonjour </w:t></w:r><w:ins w:id="1" w:author="Paul Durand"><w:r><w:t>Camille</w:t></w:r></w:ins><w:del w:id="2" w:author="Paul Durand"><w:r><w:delText>Gaspard</w:delText></w:r></w:del><w:r><w:tab/><w:t>Lefèvre</w:t></w:r></w:p><w:p><w:r><w:fldChar w:fldCharType="begin"/><w:instrText> AUTHOR </w:instrText></w:r><w:r><w:t>ligne 2</w:t></w:r><w:r><w:pict><w:txbxContent><w:p><w:r><w:t>dans la zone</w:t></w:r></w:p></w:txbxContent></w:pict></w:r></w:p></w:body></w:document>"#
        );
        let p = lire_partie("word/document.xml", xml.as_bytes(), true).unwrap();
        assert_eq!(zone(&p, "corps"), "Bonjour Camille Lefèvre\nligne 2");
        assert_eq!(zone(&p, S_INS), "Camille");
        assert_eq!(zone(&p, S_SUPPR), "Gaspard");
        assert_eq!(zone(&p, S_CHAMPS), " AUTHOR ");
        assert_eq!(zone(&p, S_TXBX), "dans la zone");
        assert_eq!(zone(&p, S_AUTEURS), "Paul Durand");
        let z = p.zones.iter().find(|z| z.suffixe == S_AUTEURS).unwrap();
        assert_eq!(z.morceaux[0].cibles.len(), 2);
        assert_eq!(z.zone.id.as_str(), "word/document.xml#auteurs");
        assert_eq!(z.zone.genre, GenreZone::AuteurRevision);
        for z in &p.zones {
            assert!(z.zone.verifier().is_ok());
        }
    }

    #[test]
    fn valeur_coupee_entre_runs_et_revisions_acceptees() {
        let m = moteur();
        let xml = format!(
            r#"<w:document {W}><w:body><w:p w:rsidR="00AB12CD"><w:r><w:rPr><w:b/></w:rPr><w:t>Dossier de Cam</w:t></w:r><w:r><w:t>ille LEF</w:t></w:r><w:ins w:id="1" w:author="Bertrand Colin" w:date="2026-01-01T00:00:00Z"><w:r><w:t>ÈVRE</w:t></w:r></w:ins><w:del w:id="2" w:author="Zoé Martin"><w:r><w:delText> et Colin</w:delText></w:r></w:del><w:r><w:t> validé.</w:t></w:r></w:p></w:body></w:document>"#
        );
        let accepte = caviarder("word/document.xml", &xml, &consignes(&m));
        assert_eq!(
            accepte,
            format!(
                r#"<w:document {W}><w:body><w:p><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Dossier de [NOM_1]</w:t></w:r><w:r><w:t xml:space="preserve"></w:t></w:r><w:r><w:t xml:space="preserve"></w:t></w:r><w:r><w:t> validé.</w:t></w:r></w:p></w:body></w:document>"#
            )
        );
        let mut c = consignes(&m);
        c.revisions = ModeRevisions::Garder;
        let garde = caviarder("word/document.xml", &xml, &c);
        assert!(garde.contains(r#"w:author="[NOM_2]""#), "{garde}");
        assert!(garde.contains(r#"w:author="[AUTEUR_1]""#), "{garde}");
        assert!(garde.contains(r#"<w:delText xml:space="preserve"> et [NOM_2]</w:delText>"#), "{garde}");
        assert!(!garde.contains("rsid") && !garde.contains("Colin") && !garde.contains("Martin"));
    }

    #[test]
    fn valeur_a_cheval_sur_une_suppression() {
        // vue d'origine : « Camille Lefèvre » ; vue finale : « Camille » seul. Tout doit partir.
        let m = moteur();
        let xml = format!(
            r#"<w:document {W}><w:body><w:p><w:r><w:t>Camille </w:t></w:r><w:del w:id="2" w:author="x"><w:r><w:delText>Lefèvre</w:delText></w:r></w:del></w:p></w:body></w:document>"#
        );
        let s = caviarder("word/document.xml", &xml, &consignes(&m));
        assert!(s.contains("[NOM_1]") && !s.contains("Camille") && !s.contains("Lef"), "{s}");
    }

    #[test]
    fn tabulation_avalee_et_prefixe_inhabituel() {
        let m = moteur();
        let xml = r#"<x:document xmlns:x="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><x:body><x:p><x:r><x:t>NIR 2 91 03 44</x:t><x:tab/><x:t>109 087 62.</x:t></x:r><x:del x:id="1" x:author="a"><x:r><x:delText>Colin</x:delText></x:r></x:del></x:p></x:body></x:document>"#;
        let s = caviarder("word/document.xml", xml, &consignes(&m));
        assert_eq!(
            s,
            r#"<x:document xmlns:x="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><x:body><x:p><x:r><x:t xml:space="preserve">NIR [NIR_1]</x:t><x:t xml:space="preserve">.</x:t></x:r></x:p></x:body></x:document>"#
        );
    }

    #[test]
    fn detection_par_position() {
        let vide: Vec<&ValeurACaviarder> = vec![];
        let m = Moteur::nouveau(&vide);
        let xml = format!(
            r#"<w:document {W}><w:body><w:p><w:r><w:t>M. Jean Du</w:t></w:r><w:r><w:br/><w:t>pont habite ici.</w:t></w:r></w:p><w:p><w:r><w:t>Dupont reste.</w:t></w:r></w:p></w:body></w:document>"#
        );
        let p = lire_partie("word/document.xml", xml.as_bytes(), true).unwrap();
        let texte = zone(&p, "corps").to_string();
        assert_eq!(texte, "M. Jean Du pont habite ici.\nDupont reste.");
        let debut = texte.find("Jean").unwrap();
        let fin = texte.find(" habite").unwrap();
        let mut c = consignes(&m);
        c.detections.push(EditionDetection {
            suffixe: "corps".into(),
            debut,
            fin,
            attendu: "Jean Du pont".into(),
            valeur: ValeurMoteur::nouvelle(Categorie::Nom, Some(Jeton::nouveau(Categorie::Nom, 7))),
        });
        let mut etat = Etat::default();
        let s = String::from_utf8(caviarder_partie(p, xml.as_bytes(), &c, &mut etat).unwrap().unwrap()).unwrap();
        assert_eq!(
            s,
            format!(
                r#"<w:document {W}><w:body><w:p><w:r><w:t xml:space="preserve">M. [NOM_7]</w:t></w:r><w:r><w:t xml:space="preserve"> habite ici.</w:t></w:r></w:p><w:p><w:r><w:t>Dupont reste.</w:t></w:r></w:p></w:body></w:document>"#
            )
        );
        let faits = etat.remplacements_faits();
        assert_eq!((faits.len(), faits[0].nombre, faits[0].genre), (1, 1, GenreZone::Corps));
        // texte annoncé faux : erreur
        let p = lire_partie("word/document.xml", xml.as_bytes(), true).unwrap();
        c.detections[0].attendu = "autre".into();
        assert!(matches!(
            caviarder_partie(p, xml.as_bytes(), &c, &mut Etat::default()),
            Err(Erreur::PositionInvalide { .. })
        ));
    }

    #[test]
    fn proprietes_toujours_personnelles() {
        let m = moteur();
        let xml = r#"<cp:coreProperties xmlns:cp="a" xmlns:dc="b"><dc:creator>Camille Lefèvre</dc:creator><cp:lastModifiedBy>Zoé Martin</cp:lastModifiedBy><dc:title>Contrat</dc:title></cp:coreProperties>"#;
        let p = lire_partie("docProps/core.xml", xml.as_bytes(), false).unwrap();
        assert_eq!(
            zone(&p, "proprietes"),
            "creator : Camille Lefèvre\nlastModifiedBy : Zoé Martin\ntitle : Contrat"
        );
        assert_eq!(p.zones[0].zone.genre, GenreZone::Propriete);
        let s = caviarder("docProps/core.xml", xml, &consignes(&m));
        assert_eq!(
            s,
            r#"<cp:coreProperties xmlns:cp="a" xmlns:dc="b"><dc:creator>[NOM_1]</dc:creator><cp:lastModifiedBy>[AUTEUR_1]</cp:lastModifiedBy><dc:title>Contrat</dc:title></cp:coreProperties>"#
        );
    }

    #[test]
    fn liens_et_attributs_numeriques() {
        let m = moteur();
        let rels = r#"<Relationships xmlns="r"><Relationship Id="rId1" Type="t/hyperlink" Target="mailto:camille.lefevre%40exemple.fr" TargetMode="External"/><Relationship Id="rId2" Type="t/image" Target="media/image1.png"/></Relationships>"#;
        let p = lire_partie("word/_rels/document.xml.rels", rels.as_bytes(), false).unwrap();
        assert_eq!(zone(&p, S_LIENS), "mailto:camille.lefevre@exemple.fr");
        let s = caviarder("word/_rels/document.xml.rels", rels, &consignes(&m));
        assert!(s.contains(r#"Target="mailto:EMAIL_1""#), "{s}");
        assert!(s.contains(r#"Target="media/image1.png""#));
        // un identifiant technique égal à une valeur n'est pas modifié : le fichier resterait hors schéma
        let xml =
            format!(r#"<w:document {W}><w:body><w:p><w:bookmarkStart w:id="813479268" w:name="Lefèvre"/><w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>"#);
        let s = caviarder("word/document.xml", &xml, &consignes(&m));
        assert!(s.contains(r#"w:id="813479268""#) && s.contains(r#"w:name="[NOM_1]""#), "{s}");
    }

    #[test]
    fn valeur_limitee_a_une_zone() {
        let v = valeurs_de_test();
        let vide: Vec<&ValeurACaviarder> = vec![];
        let global = Moteur::nouveau(&vide);
        let restreint = Moteur::nouveau(&[&v[1]]);
        let xml = format!(
            r#"<w:document {W}><w:body><w:p><w:r><w:t>Colin dans le corps</w:t></w:r><w:del w:id="1" w:author="a"><w:r><w:delText>Colin supprimé</w:delText></w:r></w:del></w:p></w:body></w:document>"#
        );
        let mut c = consignes(&global);
        c.revisions = ModeRevisions::Garder;
        c.restreints.push((S_SUPPR.to_string(), &restreint));
        let s = caviarder("word/document.xml", &xml, &c);
        assert!(s.contains("Colin dans le corps") && s.contains("[NOM_2] supprimé"), "{s}");
    }

    #[test]
    fn retrait_de_l_element_qui_affiche_une_partie() {
        let vide: Vec<&ValeurACaviarder> = vec![];
        let m = Moteur::nouveau(&vide);
        let xml = format!(
            r#"<w:document {W} xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:altChunk r:id="rId9"/><w:p><w:r><w:object><v:shape><v:imagedata r:id="rId7"/></v:shape><o:OLEObject r:id="rId8"/></w:object></w:r><w:r><w:t>reste</w:t></w:r></w:p></w:body></w:document>"#
        );
        let mut c = consignes(&m);
        c.rids_a_retirer = ["rId9".to_string(), "rId8".to_string()].into_iter().collect();
        let s = caviarder("word/document.xml", &xml, &c);
        assert!(!s.contains("altChunk") && !s.contains("OLEObject") && !s.contains("w:object"), "{s}");
        assert!(s.contains("<w:r></w:r><w:r><w:t>reste</w:t></w:r>"), "{s}");
        let rels = r#"<Relationships><Relationship Id="rId8" Type="t/oleObject" Target="embeddings/o.bin"/><Relationship Id="rId1" Type="t/styles" Target="styles.xml"/></Relationships>"#;
        let mut c = consignes(&m);
        c.relations_a_retirer = ["rId8".to_string()].into_iter().collect();
        assert_eq!(
            caviarder("word/_rels/document.xml.rels", rels, &c),
            r#"<Relationships><Relationship Id="rId1" Type="t/styles" Target="styles.xml"/></Relationships>"#
        );
    }

    #[test]
    fn svg_en_traces_non_lu_puis_retire() {
        let m = moteur();
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg"><rect width="9" height="9"/><g><path d="M0 0L5 5"/><path d="M1 1L5 5"/></g></svg>"#;
        let p = lire_partie("word/media/image3.svg", svg.as_bytes(), false).unwrap();
        assert_eq!(p.non_lus.iter().map(|n| n.suffixe).collect::<Vec<_>>(), [S_TRACES_SVG]);
        let mut c = consignes(&m);
        c.internes_a_retirer.push(S_TRACES_SVG.to_string());
        let s = caviarder("word/media/image3.svg", svg, &c);
        assert!(!s.contains("path") && s.contains("<rect"), "{s}");
        // Un cadre seul ne bloque pas. Le même élément hors d'un SVG non plus.
        let cadre = r#"<svg xmlns="http://www.w3.org/2000/svg"><rect width="9" height="9"/></svg>"#;
        assert!(lire_partie("word/media/image3.svg", cadre.as_bytes(), false).unwrap().non_lus.is_empty());
    }

    #[test]
    fn svg_et_donnees_binaires() {
        let m = moteur();
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg"><text x="1"><tspan>Camille</tspan><tspan dy="12">Lefèvre</tspan></text><image href="data:image/png;base64,AAAA"/></svg>"#;
        let p = lire_partie("word/media/image2.svg", svg.as_bytes(), false).unwrap();
        assert_eq!(zone(&p, S_TXBX), "CamilleLefèvre");
        assert_eq!(p.non_lus.len(), 1);
        assert_eq!(p.non_lus[0].suffixe, S_IMAGE_SVG);
        let mut c = consignes(&m);
        c.internes_a_retirer.push(S_IMAGE_SVG.to_string());
        let s = caviarder("word/media/image2.svg", svg, &c);
        assert_eq!(
            s,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><text x="1"><tspan>[NOM_1]</tspan><tspan dy="12"></tspan></text></svg>"#
        );
        let xml = format!(r#"<w:document {W}><w:body><w:p><w:r><w:fldChar><w:fldData>AAECAw==</w:fldData></w:fldChar></w:r></w:p></w:body></w:document>"#);
        let p = lire_partie("word/document.xml", xml.as_bytes(), true).unwrap();
        assert_eq!(p.non_lus[0].suffixe, S_BINAIRE);
        assert!(p.zones.is_empty());
    }

    #[test]
    fn partie_sans_changement_recopiee() {
        let m = moteur();
        let xml = format!(r#"<w:document {W}><w:body><w:p><w:r><w:t>Rien à retirer, ni M. Nicolin.</w:t></w:r></w:p></w:body></w:document>"#);
        let p = lire_partie("word/document.xml", xml.as_bytes(), true).unwrap();
        assert!(caviarder_partie(p, xml.as_bytes(), &consignes(&m), &mut Etat::default()).unwrap().is_none());
    }

    #[test]
    fn editions_fusionnees() {
        let e = fusionner_editions(vec![
            (5, 9, None),
            (5, 9, Some("[A]".into())),
            (0, 3, Some("[B]".into())),
            (2, 4, Some("[C]".into())),
        ]);
        assert_eq!(e, vec![(0, 4, Some("[B]".into())), (5, 9, None)]);
        let mut t = "Jean Dupont".to_string();
        appliquer_editions(&mut t, vec![(0, 4, Some("[N]".into())), (4, 11, None)]).unwrap();
        assert_eq!(t, "[N]");
    }
}
