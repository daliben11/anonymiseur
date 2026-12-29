//! Outils de fouille communs : décodages, texte d'un XML sans ses balises, contenus encodés.

use crate::recherche::{Chercheur, Niveau, TextePlie};

/// Taille maximale d'un contenu décodé (flux décompressé, base64). Au-delà, il est coupé et
/// l'appelant le déclare non lu.
pub(crate) const TAILLE_MAX_DECODEE: usize = 256 * 1024 * 1024;

/// Position de `aiguille` dans `tas`, à partir de `depart`.
pub(crate) fn trouver(tas: &[u8], aiguille: &[u8], depart: usize) -> Option<usize> {
    if aiguille.is_empty() || depart > tas.len() || tas.len() - depart < aiguille.len() {
        return None;
    }
    let premier = aiguille[0];
    let mut i = depart;
    let fin = tas.len() - aiguille.len();
    while i <= fin {
        match tas[i..=fin].iter().position(|&o| o == premier) {
            None => return None,
            Some(p) => {
                i += p;
                if &tas[i..i + aiguille.len()] == aiguille {
                    return Some(i);
                }
                i += 1;
            }
        }
    }
    None
}

/// Dernière position de `aiguille` dans `tas`.
pub(crate) fn trouver_dernier(tas: &[u8], aiguille: &[u8]) -> Option<usize> {
    if aiguille.is_empty() || tas.len() < aiguille.len() {
        return None;
    }
    (0..=tas.len() - aiguille.len()).rev().find(|&i| &tas[i..i + aiguille.len()] == aiguille)
}

/// Ce que sont des octets, pour choisir la recherche.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sorte {
    /// XML ou HTML.
    Xml,
    /// Texte sans balises.
    Texte,
    /// Syntaxe PDF : dictionnaires, flux de contenu, flux d'objets.
    Syntaxe,
    Binaire,
}

/// Part d'octets de contrôle au-delà de laquelle des octets sont des données binaires.
const PART_CONTROLE_MAX: f64 = 0.05;

fn commence_par_balise(octets: &[u8]) -> bool {
    let mut o = octets;
    if o.starts_with(&[0xEF, 0xBB, 0xBF]) {
        o = &o[3..];
    }
    let o: Vec<u8> = o.iter().copied().filter(|x| *x != 0).take(64).collect();
    let debut = o.iter().position(|x| !x.is_ascii_whitespace()).unwrap_or(o.len());
    match &o[debut..] {
        [b'<', suivant, ..] => suivant.is_ascii_alphabetic() || matches!(suivant, b'?' | b'!'),
        _ => false,
    }
}

fn a_un_bom_utf16(octets: &[u8]) -> bool {
    octets.starts_with(&[0xFE, 0xFF]) || octets.starts_with(&[0xFF, 0xFE])
}

/// Vrai si les octets ressemblent à des données binaires (beaucoup d'octets de contrôle).
pub(crate) fn est_binaire(octets: &[u8]) -> bool {
    if a_un_bom_utf16(octets) {
        return false;
    }
    let echantillon = &octets[..octets.len().min(64 * 1024)];
    if echantillon.is_empty() {
        return false;
    }
    let controle = echantillon
        .iter()
        .filter(|&&o| o == 0x7F || (o < 0x20 && !matches!(o, b'\t' | b'\n' | b'\r' | 0x0C)))
        .count();
    controle as f64 / echantillon.len() as f64 > PART_CONTROLE_MAX
}

/// Classe des octets d'une partie de DOCX ou d'un contenu décodé.
pub(crate) fn classer(octets: &[u8]) -> Sorte {
    if commence_par_balise(octets) {
        Sorte::Xml
    } else if est_binaire(octets) {
        Sorte::Binaire
    } else {
        Sorte::Texte
    }
}

/// Texte d'octets : UTF-16 s'il y a une marque d'ordre, sinon UTF-8 (octets fautifs remplacés).
pub(crate) fn texte_de(octets: &[u8]) -> String {
    if octets.starts_with(&[0xFE, 0xFF]) {
        return utf16(&octets[2..], true);
    }
    if octets.starts_with(&[0xFF, 0xFE]) {
        return utf16(&octets[2..], false);
    }
    let o = octets.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(octets);
    String::from_utf8_lossy(o).into_owned()
}

pub(crate) fn utf16(octets: &[u8], gros_boutiste: bool) -> String {
    let unites: Vec<u16> = octets
        .chunks_exact(2)
        .map(|p| if gros_boutiste { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) })
        .collect();
    String::from_utf16_lossy(&unites)
}

fn valeur_hexa(o: u8) -> Option<u8> {
    (o as char).to_digit(16).map(|v| v as u8)
}

/// Décode les suites `<marque>hh` (`%` d'une adresse, `#` d'un nom PDF). `None` s'il n'y en a aucune.
pub(crate) fn decoder_hexa_marque(octets: &[u8], marque: u8) -> Option<Vec<u8>> {
    let mut sortie = Vec::with_capacity(octets.len());
    let mut change = false;
    let mut i = 0;
    while i < octets.len() {
        if octets[i] == marque && i + 2 < octets.len() {
            if let (Some(a), Some(b)) = (valeur_hexa(octets[i + 1]), valeur_hexa(octets[i + 2])) {
                sortie.push(a * 16 + b);
                change = true;
                i += 3;
                continue;
            }
        }
        sortie.push(octets[i]);
        i += 1;
    }
    change.then_some(sortie)
}

/// Remplace les entités XML (`&amp;`, `&#233;`, `&#xE9;`...) par leur caractère.
pub(crate) fn decoder_entites(texte: &str) -> String {
    if !texte.contains('&') {
        return texte.to_string();
    }
    let mut sortie = String::with_capacity(texte.len());
    let mut reste = texte;
    while let Some(p) = reste.find('&') {
        sortie.push_str(&reste[..p]);
        let apres = &reste[p + 1..];
        let fin = apres.char_indices().take(12).find(|(_, c)| *c == ';').map(|(i, _)| i);
        let decode = fin.and_then(|f| {
            let nom = &apres[..f];
            let c = match nom {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => {
                    let code = match nom.strip_prefix("#x").or_else(|| nom.strip_prefix("#X")) {
                        Some(h) => u32::from_str_radix(h, 16).ok(),
                        None => nom.strip_prefix('#').and_then(|d| d.parse::<u32>().ok()),
                    };
                    code.and_then(char::from_u32)
                }
            };
            c.map(|c| (c, f))
        });
        match decode {
            Some((c, f)) => {
                sortie.push(c);
                reste = &apres[f + 1..];
            }
            None => {
                sortie.push('&');
                reste = apres;
            }
        }
    }
    sortie.push_str(reste);
    sortie
}

/// Un XML lu sans analyseur strict : le contrôle doit lire aussi un XML mal formé.
pub(crate) struct XmlLu {
    /// Textes recollés : rien entre deux morceaux d'une même ligne, un saut à la fin d'un paragraphe.
    pub recolle: String,
    /// Textes séparés : une espace entre deux morceaux.
    pub separe: String,
    /// Contenus qui peuvent être du base64 : textes et valeurs d'attribut, sans blancs.
    pub candidats_base64: Vec<String>,
}

/// Balises qui finissent une ligne de texte (WordprocessingML, DrawingML, HTML, SVG).
const FINS_DE_LIGNE: [&str; 14] = ["p", "br", "tab", "cr", "tc", "tr", "ptab", "div", "li", "td", "th", "text", "title", "desc"];

fn nom_local(balise: &str) -> &str {
    let b = balise.trim_start_matches('/');
    let fin = b.find(|c: char| c.is_whitespace() || c == '/' || c == '>').unwrap_or(b.len());
    let nom = &b[..fin];
    nom.rsplit(':').next().unwrap_or(nom)
}

fn valeurs_d_attribut(balise: &str, sortie: &mut Vec<String>) {
    let o = balise.as_bytes();
    let mut i = 0;
    while i < o.len() {
        if o[i] == b'=' {
            let mut j = i + 1;
            while j < o.len() && o[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < o.len() && (o[j] == b'"' || o[j] == b'\'') {
                let guillemet = o[j];
                if let Some(f) = o[j + 1..].iter().position(|x| *x == guillemet) {
                    sortie.push(balise[j + 1..j + 1 + f].to_string());
                    i = j + 1 + f;
                }
            }
        }
        i += 1;
    }
}

/// Longueur minimale d'un contenu base64 pour qu'il soit décodé.
const BASE64_MIN: usize = 16;

fn est_car_base64(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'-' | b'_' | b'=')
}

/// Garde un contenu s'il peut être du base64 : après le préfixe `data:...;base64,`, sans blancs,
/// seulement des caractères du base64, 16 au moins.
fn candidat_base64(brut: &str, sortie: &mut Vec<String>) {
    let s = match brut.find("base64,") {
        Some(p) if brut.trim_start().starts_with("data:") => &brut[p + 7..],
        _ => brut,
    };
    let sans_blancs: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if sans_blancs.len() >= BASE64_MIN
        && sans_blancs.bytes().all(est_car_base64)
        && !sans_blancs.bytes().all(|c| c.is_ascii_digit())
        && !sans_blancs.bytes().all(|c| c.is_ascii_hexdigit())
    {
        sortie.push(sans_blancs);
    }
}

pub(crate) fn lire_xml(texte: &str) -> XmlLu {
    let mut x = XmlLu {
        recolle: String::new(),
        separe: String::new(),
        candidats_base64: Vec::new(),
    };
    let mut attributs: Vec<String> = Vec::new();
    let mut reste = texte;
    let pousser_texte = |x: &mut XmlLu, brut: &str| {
        if brut.is_empty() {
            return;
        }
        let t = decoder_entites(brut);
        x.recolle.push_str(&t);
        x.separe.push_str(&t);
        x.separe.push(' ');
        if !t.trim().is_empty() {
            candidat_base64(&t, &mut x.candidats_base64);
        }
    };
    while let Some(p) = reste.find('<') {
        pousser_texte(&mut x, &reste[..p]);
        let apres = &reste[p..];
        if let Some(corps) = apres.strip_prefix("<![CDATA[") {
            let fin = corps.find("]]>").unwrap_or(corps.len());
            x.recolle.push_str(&corps[..fin]);
            x.separe.push_str(&corps[..fin]);
            x.separe.push(' ');
            candidat_base64(&corps[..fin], &mut x.candidats_base64);
            reste = corps.get(fin + 3..).unwrap_or("");
            continue;
        }
        if let Some(corps) = apres.strip_prefix("<!--") {
            // un commentaire XML est du texte pour le contrôle
            let fin = corps.find("-->").unwrap_or(corps.len());
            x.recolle.push('\n');
            x.recolle.push_str(&corps[..fin]);
            x.recolle.push('\n');
            x.separe.push_str(&corps[..fin]);
            x.separe.push(' ');
            reste = corps.get(fin + 3..).unwrap_or("");
            continue;
        }
        let fin = apres.find('>').unwrap_or(apres.len());
        let balise = &apres[1..fin];
        if FINS_DE_LIGNE.contains(&nom_local(balise)) {
            x.recolle.push('\n');
        }
        attributs.clear();
        valeurs_d_attribut(balise, &mut attributs);
        for a in &attributs {
            candidat_base64(&decoder_entites(a), &mut x.candidats_base64);
        }
        reste = apres.get(fin + 1..).unwrap_or("");
    }
    pousser_texte(&mut x, reste);
    x
}

/// Décode du base64 (alphabet courant ou « URL »), remplissage facultatif. `None` si ce n'en est pas.
pub(crate) fn decoder_base64(texte: &str) -> Option<Vec<u8>> {
    let mut sortie = Vec::with_capacity(texte.len() * 3 / 4);
    let (mut tampon, mut bits) = (0u32, 0u32);
    let mut fini = false;
    for c in texte.bytes() {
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
            c if c.is_ascii_whitespace() => continue,
            _ => return None,
        };
        if fini {
            return None;
        }
        tampon = (tampon << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            sortie.push((tampon >> bits) as u8);
            tampon &= (1 << bits) - 1;
        }
    }
    // 6 bits de reste : la longueur n'est pas celle d'un base64
    if bits >= 6 {
        return None;
    }
    Some(sortie)
}

/// Genre d'un contenu d'après ses premiers octets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Magie {
    /// Image matricielle que la crate `image` peut décoder.
    Image,
    /// Conteneur que le contrôle ne sait pas ouvrir. Le texte dit lequel.
    Conteneur(&'static str),
    Autre,
}

pub(crate) fn magie(o: &[u8]) -> Magie {
    if o.starts_with(b"\x89PNG\r\n\x1a\n")
        || o.starts_with(&[0xFF, 0xD8, 0xFF])
        || o.starts_with(b"GIF87a")
        || o.starts_with(b"GIF89a")
        || o.starts_with(b"BM")
        || o.starts_with(b"II*\0")
        || o.starts_with(b"MM\0*")
    {
        Magie::Image
    } else if o.starts_with(b"PK\x03\x04") || o.starts_with(b"PK\x05\x06") {
        Magie::Conteneur("archive incorporée (classeur ou document)")
    } else if o.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        Magie::Conteneur("objet OLE ou ancien document Office")
    } else if o[..o.len().min(1024)].windows(5).any(|f| f == b"%PDF-") {
        Magie::Conteneur("document PDF incorporé")
    } else if o.starts_with(b"{\\rtf") {
        Magie::Conteneur("document RTF")
    } else if (o.len() >= 44 && &o[40..44] == b" EMF") || o.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) || o.starts_with(&[0x01, 0x00, 0x09, 0x00]) {
        Magie::Conteneur("image vectorielle EMF ou WMF")
    } else if o.starts_with(&[0x1F, 0x8B]) {
        Magie::Conteneur("données compressées (gzip)")
    } else {
        Magie::Autre
    }
}

/// Cherche les valeurs dans un texte, sous ses formes utiles (tel quel, entités décodées,
/// adresses décodées).
fn chercher_texte(chercheur: &Chercheur, texte: &str, niveau: Niveau, trouvees: &mut [bool]) {
    chercheur.chercher(&TextePlie::nouveau(texte), niveau, trouvees);
    if texte.contains('%') {
        if let Some(d) = decoder_hexa_marque(texte.as_bytes(), b'%') {
            chercheur.chercher(&TextePlie::nouveau(&String::from_utf8_lossy(&d)), niveau, trouvees);
        }
    }
}

/// Un contenu incorporé trouvé dans un texte (base64 décodé).
pub(crate) struct Incorpore {
    pub octets: Vec<u8>,
}

/// Fouille des octets selon leur sorte. Rend les contenus incorporés trouvés (base64 décodé) :
/// l'appelant les fouille à leur tour et les compte à l'inventaire.
pub(crate) fn fouiller(chercheur: &Chercheur, octets: &[u8], sorte: Sorte, trouvees: &mut [bool]) -> Vec<Incorpore> {
    let mut incorpores = Vec::new();
    match sorte {
        Sorte::Xml => {
            let texte = texte_de(octets);
            // 1. le texte brut, entités décodées : attributs, valeurs, texte d'un seul tenant
            chercher_texte(chercheur, &decoder_entites(&texte), Niveau::Texte, trouvees);
            // 2. le texte sans les balises : une valeur coupée entre plusieurs balises
            let x = lire_xml(&texte);
            chercher_texte(chercheur, &x.recolle, Niveau::Texte, trouvees);
            chercher_texte(chercheur, &x.separe, Niveau::Texte, trouvees);
            // 3. les contenus en base64
            for c in &x.candidats_base64 {
                if let Some(d) = decoder_base64(c) {
                    if d.len() >= 8 {
                        incorpores.push(Incorpore { octets: d });
                    }
                }
            }
        }
        Sorte::Texte => {
            chercher_texte(chercheur, &texte_de(octets), Niveau::Texte, trouvees);
            if octets.iter().any(|o| *o >= 0x80) && !a_un_bom_utf16(octets) {
                chercheur.chercher(&TextePlie::latin1(octets), Niveau::Texte, trouvees);
            }
        }
        Sorte::Syntaxe => crate::pdf::fouiller_syntaxe(chercheur, octets, trouvees),
        Sorte::Binaire => {
            chercheur.chercher(&TextePlie::latin1(octets), Niveau::Binaire, trouvees);
            if octets.contains(&0) {
                for gros_boutiste in [true, false] {
                    for decalage in [0, 1] {
                        if octets.len() > decalage {
                            chercheur.chercher(&TextePlie::nouveau(&utf16(&octets[decalage..], gros_boutiste)), Niveau::Binaire, trouvees);
                        }
                    }
                }
            }
            if octets.iter().any(|o| *o >= 0x80) {
                chercheur.chercher(&TextePlie::nouveau(&String::from_utf8_lossy(octets)), Niveau::Binaire, trouvees);
            }
        }
    }
    incorpores
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64() {
        assert_eq!(decoder_base64("Qm9uam91ciBsZSBtb25kZQ==").unwrap(), b"Bonjour le monde");
        assert_eq!(decoder_base64("Qm9uam91ciBsZSBtb25kZQ").unwrap(), b"Bonjour le monde");
        assert_eq!(decoder_base64("Qm9u\nam91ciBs ZSBtb25kZQ==").unwrap(), b"Bonjour le monde");
        assert!(decoder_base64("pas du base64 !").is_none());
        assert!(decoder_base64("Qm9uam91c").is_none(), "longueur impossible");
    }

    #[test]
    fn entites_et_adresses() {
        assert_eq!(decoder_entites("Barnab&#233; &amp; Z&#xE9;phyrine &inconnu; &"), "Barnabé & Zéphyrine &inconnu; &");
        assert_eq!(decoder_hexa_marque(b"barnabe%2Equintrec%40x", b'%').unwrap(), b"barnabe.quintrec@x");
        assert_eq!(decoder_hexa_marque(b"/Barnab#C3#A9", b'#').unwrap(), "/Barnabé".as_bytes());
        assert!(decoder_hexa_marque(b"100 % sans code", b'%').is_none());
        assert_eq!(decoder_hexa_marque(b"fin%4", b'%'), None);
    }

    #[test]
    fn xml_sans_balises() {
        let x = lire_xml(r#"<w:p><w:r><w:t>Barn</w:t></w:r><w:r><w:t>abé Quin</w:t></w:r><w:r><w:t>trec</w:t></w:r></w:p><w:p><w:r><w:t>Suite</w:t></w:r></w:p><piece href="data:image/png;base64,iVBORw0KGgoAAAANSUhEUg==">UXVpbnRyZWMgQmFybmFiw6k=</piece><![CDATA[brut]]><!-- note -->"#);
        assert!(x.recolle.contains("Barnabé Quintrec\n"), "{}", x.recolle);
        assert!(x.separe.contains("Barn abé Quin trec"));
        assert!(x.recolle.contains("brut") && x.recolle.contains("note"));
        assert_eq!(x.candidats_base64, vec!["iVBORw0KGgoAAAANSUhEUg==", "UXVpbnRyZWMgQmFybmFiw6k="]);
    }

    #[test]
    fn classement() {
        assert_eq!(classer(b"\xEF\xBB\xBF  <?xml version=\"1.0\"?><a/>"), Sorte::Xml);
        assert_eq!(classer(b"<html><body>x</body></html>"), Sorte::Xml);
        assert_eq!(classer(b"<< /Type /Page >>"), Sorte::Texte);
        assert_eq!(classer("Un texte simple, accentué.".as_bytes()), Sorte::Texte);
        assert_eq!(classer(&[0u8, 1, 2, 3, 4, 5, 200, 201, 7, 8]), Sorte::Binaire);
        assert_eq!(magie(b"\x89PNG\r\n\x1a\n...."), Magie::Image);
        assert!(matches!(magie(b"PK\x03\x04...."), Magie::Conteneur(_)));
        assert_eq!(magie(b"bonjour"), Magie::Autre);
    }

    #[test]
    fn recherche_d_octets() {
        assert_eq!(trouver(b"abc endobj def endobj", b"endobj", 0), Some(4));
        assert_eq!(trouver(b"abc endobj def endobj", b"endobj", 5), Some(15));
        assert_eq!(trouver(b"abc", b"abcd", 0), None);
        assert_eq!(trouver_dernier(b"abc endobj def endobj", b"endobj"), Some(15));
    }
}
