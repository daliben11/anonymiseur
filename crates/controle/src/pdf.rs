//! Contrôle d'un PDF : fouille des octets, rendu des pages, inventaire.
//!
//! Deux chemins de lecture, qui ne passent ni par `lopdf` ni par la crate `pdf` :
//! 1. les octets bruts du fichier, découpés en objets (`N G obj ... endobj`), avec décompression
//!    des flux par `flate2`. Ce chemin voit aussi les objets que la table du fichier ne liste plus
//!    (ancienne révision) ;
//! 2. les flux décodés par `hayro-syntax` (tous les filtres : LZW, ASCII85, prédicteurs, flux
//!    d'objets).
//!
//! Dans la syntaxe PDF, un texte est une chaîne `( )`, une chaîne hexadécimale `< >` ou un nom
//! `/Nom`. La fouille recolle les chaînes (opérateurs `Tj` et `TJ`), les décode (octal, UTF-16,
//! UTF-8) et y cherche les valeurs.
//!
//! Limite : un texte écrit avec une police à codage propre (codes de glyphes sans rapport avec
//! les caractères) n'est pas lisible dans les octets. La lecture « rendu puis OCR » le couvre.

use crate::octets::{classer, decoder_hexa_marque, est_binaire, fouiller, trouver, trouver_dernier, utf16, Sorte, TAILLE_MAX_DECODEE};
use crate::recherche::{Chercheur, Niveau, TextePlie};
use hayro::hayro_syntax::object::Object;
use hayro::hayro_syntax::Pdf;
use noyau::PartieNonLue;
use std::collections::HashSet;
use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Un morceau du fichier à fouiller.
pub(crate) struct Unite {
    pub emplacement: String,
    pub sorte: Sorte,
    pub octets: Vec<u8>,
}

pub(crate) struct AnalysePdf {
    pub unites: Vec<Unite>,
    pub non_lues: Vec<PartieNonLue>,
}

fn sans_blancs(octets: &[u8]) -> Vec<u8> {
    octets.iter().copied().filter(|o| !o.is_ascii_whitespace()).collect()
}

fn contient(tas: &[u8], aiguille: &[u8]) -> bool {
    trouver(tas, aiguille, 0).is_some()
}

/// Genre d'un objet d'après son dictionnaire (octets sans blancs), pour dire où est une fuite.
fn genre_objet(d: &[u8], flux: bool) -> &'static str {
    if contient(d, b"/Type/Metadata") {
        "métadonnées XMP"
    } else if contient(d, b"/Type/EmbeddedFile") || contient(d, b"/Type/Filespec") || contient(d, b"/EF<<") {
        "pièce jointe"
    } else if contient(d, b"/Subtype/Widget") || contient(d, b"/FT/") {
        "champ de formulaire"
    } else if contient(d, b"/Type/Annot") || (contient(d, b"/Rect[") && contient(d, b"/Subtype/")) {
        "annotation"
    } else if contient(d, b"/Type/ObjStm") {
        "flux d'objets"
    } else if contient(d, b"/Subtype/Image") {
        "image"
    } else if contient(d, b"/Subtype/Form") {
        "contenu d'un formulaire graphique"
    } else if contient(d, b"/Type/Outlines") || (contient(d, b"/Title") && contient(d, b"/Parent") && !contient(d, b"/Type/")) {
        "signet"
    } else if !contient(d, b"/Type/") && [&b"/Author"[..], b"/Creator", b"/Producer", b"/Title", b"/Subject", b"/Keywords"].iter().any(|c| contient(d, c)) {
        "informations du document (/Info)"
    } else if contient(d, b"/Type/Page") && !contient(d, b"/Type/Pages") {
        "dictionnaire de page"
    } else if contient(d, b"/Type/Font") || contient(d, b"/FontName") {
        "police"
    } else if flux {
        "flux de contenu"
    } else {
        "dictionnaire"
    }
}

fn est_image(d: &[u8]) -> bool {
    contient(d, b"/Subtype/Image")
}

fn filtres_d_image(d: &[u8]) -> bool {
    [&b"/DCTDecode"[..], b"/JPXDecode", b"/CCITTFaxDecode", b"/JBIG2Decode"].iter().any(|f| contient(d, f))
}

fn empreinte(octets: &[u8]) -> (usize, u64) {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &o in octets {
        h ^= o as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (octets.len(), h)
}

/// Décompresse un flux zlib. `None` si ce n'en est pas un. Le second champ dit si la sortie a été coupée.
fn decompresser(octets: &[u8]) -> Option<(Vec<u8>, bool)> {
    if octets.len() < 2 || octets[0] & 0x0F != 8 || (u16::from(octets[0]) * 256 + u16::from(octets[1])) % 31 != 0 {
        return None;
    }
    let mut sortie = Vec::new();
    let lu = flate2::read::ZlibDecoder::new(octets).take(TAILLE_MAX_DECODEE as u64 + 1).read_to_end(&mut sortie);
    match lu {
        Ok(_) if !sortie.is_empty() => {
            let coupe = sortie.len() > TAILLE_MAX_DECODEE;
            sortie.truncate(TAILLE_MAX_DECODEE);
            Some((sortie, coupe))
        }
        // Un flux abîmé à la fin : ce qui a été décompressé est fouillé quand même.
        Err(_) if sortie.len() >= 64 => Some((sortie, false)),
        _ => None,
    }
}

/// Sorte d'un contenu de flux décodé.
fn sorte_flux(octets: &[u8]) -> Sorte {
    match classer(octets) {
        Sorte::Xml => Sorte::Xml,
        Sorte::Binaire => Sorte::Binaire,
        _ => Sorte::Syntaxe,
    }
}

/// Place de l'en-tête `N G obj` dans un segment : (début de l'en-tête, fin de l'en-tête, numéro).
fn entete_objet(segment: &[u8]) -> Option<(usize, usize, u32)> {
    let mut depart = 0;
    while let Some(p) = trouver(segment, b"obj", depart) {
        depart = p + 3;
        // « obj » doit suivre « N G » et ne pas finir un autre mot
        let mut i = p;
        let recule_blancs = |i: &mut usize| {
            let avant = *i;
            while *i > 0 && segment[*i - 1].is_ascii_whitespace() {
                *i -= 1;
            }
            *i < avant
        };
        let recule_chiffres = |i: &mut usize| {
            let avant = *i;
            while *i > 0 && segment[*i - 1].is_ascii_digit() {
                *i -= 1;
            }
            *i < avant
        };
        if !recule_blancs(&mut i) || !recule_chiffres(&mut i) || !recule_blancs(&mut i) {
            continue;
        }
        let fin_numero = i;
        if !recule_chiffres(&mut i) {
            continue;
        }
        if i > 0 && !segment[i - 1].is_ascii_whitespace() {
            continue;
        }
        let numero = std::str::from_utf8(&segment[i..fin_numero]).ok().and_then(|s| s.parse::<u32>().ok());
        if let Some(n) = numero {
            return Some((i, p + 3, n));
        }
    }
    None
}

/// Coupe le corps d'un objet en dictionnaire et en contenu de flux.
fn couper_flux(corps: &[u8]) -> (&[u8], Option<&[u8]>) {
    let mut depart = 0;
    while let Some(p) = trouver(corps, b"stream", depart) {
        depart = p + 6;
        if p >= 3 && &corps[p - 3..p] == b"end" {
            continue;
        }
        let apres = &corps[p + 6..];
        let saut = if apres.starts_with(b"\r\n") {
            2
        } else if apres.starts_with(b"\n") || apres.starts_with(b"\r") {
            1
        } else {
            continue;
        };
        let debut = p + 6 + saut;
        let fin = trouver_dernier(&corps[debut..], b"endstream").map_or(corps.len(), |f| debut + f);
        let mut contenu = &corps[debut..fin];
        while let Some((dernier, reste)) = contenu.split_last() {
            if matches!(dernier, b'\r' | b'\n') {
                contenu = reste;
            } else {
                break;
            }
        }
        return (&corps[..p], Some(contenu));
    }
    (corps, None)
}

/// Lit le fichier par ses deux chemins et rend les morceaux à fouiller.
pub(crate) fn analyser(octets: &[u8]) -> AnalysePdf {
    let mut unites: Vec<Unite> = Vec::new();
    let mut non_lues: Vec<PartieNonLue> = Vec::new();
    let mut vus: HashSet<(usize, u64)> = HashSet::new();
    let mut decodes: HashSet<u32> = HashSet::new();
    let mut echecs: HashSet<u32> = HashSet::new();
    let mut pousser = |unites: &mut Vec<Unite>, emplacement: String, sorte: Sorte, donnees: Vec<u8>| {
        if !donnees.is_empty() && vus.insert(empreinte(&donnees)) {
            unites.push(Unite {
                emplacement,
                sorte,
                octets: donnees,
            });
        }
    };

    // ---- chemin 2 d'abord : les flux décodés par hayro-syntax (les libellés sont plus précis)
    let ouvert = catch_unwind(AssertUnwindSafe(|| {
        let pdf = Pdf::new(octets.to_vec()).map_err(|e| e.to_string())?;
        let mut flux: Vec<(u32, &'static str, Option<Vec<u8>>)> = Vec::new();
        for objet in pdf.objects() {
            let Object::Stream(s) = objet else { continue };
            let numero = s.obj_id().obj_number;
            let d = sans_blancs(s.dict().data());
            if est_image(&d) {
                continue;
            }
            let genre = genre_objet(&d, true);
            flux.push((numero, genre, s.decoded().ok().map(|c| c.into_owned())));
        }
        Ok::<_, String>((flux, pdf.pages().len()))
    }));
    match ouvert {
        Ok(Ok((flux, pages))) => {
            for (numero, genre, donnees) in flux {
                match donnees {
                    Some(d) => {
                        decodes.insert(numero);
                        let sorte = sorte_flux(&d);
                        pousser(&mut unites, format!("objet {numero} ({genre}), flux décodé"), sorte, d);
                    }
                    None => {
                        echecs.insert(numero);
                    }
                }
            }
            if pages == 0 {
                non_lues.push(PartieNonLue {
                    partie: "document".to_string(),
                    raison: "le contrôle ne trouve aucune page dans le PDF".to_string(),
                });
            }
        }
        Ok(Err(e)) => non_lues.push(PartieNonLue {
            partie: "document".to_string(),
            raison: format!("le contrôle n'a pas pu ouvrir le PDF ({e})"),
        }),
        Err(_) => non_lues.push(PartieNonLue {
            partie: "document".to_string(),
            raison: "le contrôle n'a pas pu lire la structure du PDF (arrêt du lecteur)".to_string(),
        }),
    }

    // ---- chemin 1 : les octets bruts, objet par objet
    let mut hors_objets: Vec<u8> = Vec::new();
    let mut depart = 0;
    loop {
        let fin = trouver(octets, b"endobj", depart);
        let segment = &octets[depart..fin.unwrap_or(octets.len())];
        match entete_objet(segment) {
            None => hors_objets.extend_from_slice(segment),
            Some((debut_entete, fin_entete, numero)) => {
                hors_objets.extend_from_slice(&segment[..debut_entete]);
                hors_objets.push(b'\n');
                let (dico, contenu) = couper_flux(&segment[fin_entete..]);
                let d = sans_blancs(dico);
                let genre = genre_objet(&d, contenu.is_some());
                if genre == "pièce jointe" {
                    non_lues.push(PartieNonLue {
                        partie: format!("objet {numero}"),
                        raison: "pièce jointe du PDF : son contenu n'est pas lu".to_string(),
                    });
                }
                pousser(&mut unites, format!("objet {numero} ({genre})"), Sorte::Syntaxe, dico.to_vec());
                if let Some(contenu) = contenu.filter(|c| !c.is_empty()) {
                    if est_image(&d) {
                        // pixels : lus par le rendu de la page, pas par la fouille des octets
                    } else if let Some((clair, coupe)) = decompresser(contenu) {
                        if coupe {
                            non_lues.push(PartieNonLue {
                                partie: format!("objet {numero}"),
                                raison: "flux trop grand une fois décompressé : lu en partie".to_string(),
                            });
                        }
                        let sorte = sorte_flux(&clair);
                        pousser(&mut unites, format!("objet {numero} ({genre}), flux décompressé"), sorte, clair);
                    } else if decodes.contains(&numero) {
                        // déjà fouillé par le chemin 2
                    } else if !contient(&d, b"/Filter") || !est_binaire(contenu) {
                        let sorte = sorte_flux(contenu);
                        pousser(&mut unites, format!("objet {numero} ({genre}), flux"), sorte, contenu.to_vec());
                    } else if !filtres_d_image(&d) || echecs.contains(&numero) {
                        non_lues.push(PartieNonLue {
                            partie: format!("objet {numero}"),
                            raison: "flux que le contrôle n'a pas pu décoder".to_string(),
                        });
                    }
                }
            }
        }
        match fin {
            Some(f) => depart = f + 6,
            None => break,
        }
    }
    if contient(&sans_blancs(&hors_objets), b"/Encrypt") {
        non_lues.push(PartieNonLue {
            partie: "document".to_string(),
            raison: "PDF chiffré : les chaînes du fichier ne sont pas lisibles dans les octets".to_string(),
        });
    }
    pousser(
        &mut unites,
        "hors des objets (en-tête, table des objets, fin de fichier)".to_string(),
        Sorte::Syntaxe,
        hors_objets,
    );
    non_lues.dedup();
    AnalysePdf { unites, non_lues }
}

// ---------------------------------------------------------------------------------------------
// Syntaxe PDF : chaînes et noms
// ---------------------------------------------------------------------------------------------

/// Une chaîne PDF lue : ses octets, si elle est hexadécimale, et le rang de son groupe
/// (les chaînes d'un même tableau `[ ]` forment un groupe : opérateur `TJ`).
struct Chaine {
    octets: Vec<u8>,
    hexa: bool,
    groupe: usize,
}

/// Lit les chaînes `( )` et `< >` et les noms `/Nom` d'octets en syntaxe PDF.
fn chaines_et_noms(d: &[u8]) -> (Vec<Chaine>, Vec<u8>) {
    let mut chaines: Vec<Chaine> = Vec::new();
    let mut noms: Vec<u8> = Vec::new();
    let n = d.len();
    let (mut i, mut groupe, mut tableaux) = (0usize, 0usize, 0usize);
    while i < n {
        match d[i] {
            b'%' => {
                // commentaire jusqu'à la fin de la ligne
                while i < n && d[i] != b'\n' && d[i] != b'\r' {
                    i += 1;
                }
            }
            b'[' => {
                tableaux += 1;
                if tableaux == 1 {
                    groupe += 1;
                }
                i += 1;
            }
            b']' => {
                tableaux = tableaux.saturating_sub(1);
                if tableaux == 0 {
                    groupe += 1;
                }
                i += 1;
            }
            b'(' => {
                let mut s: Vec<u8> = Vec::new();
                let mut profondeur = 1;
                i += 1;
                while i < n && profondeur > 0 {
                    let c = d[i];
                    if c == b'\\' && i + 1 < n {
                        let e = d[i + 1];
                        if (b'0'..=b'7').contains(&e) {
                            let (mut j, mut v) = (i + 1, 0u32);
                            while j < n && j < i + 4 && (b'0'..=b'7').contains(&d[j]) {
                                v = v * 8 + u32::from(d[j] - b'0');
                                j += 1;
                            }
                            s.push((v & 0xFF) as u8);
                            i = j;
                            continue;
                        }
                        match e {
                            b'n' => s.push(b'\n'),
                            b'r' => s.push(b'\r'),
                            b't' => s.push(b'\t'),
                            b'b' => s.push(8),
                            b'f' => s.push(12),
                            // une barre oblique avant une fin de ligne : la chaîne continue
                            b'\r' => {
                                if i + 2 < n && d[i + 2] == b'\n' {
                                    i += 1;
                                }
                            }
                            b'\n' => {}
                            autre => s.push(autre),
                        }
                        i += 2;
                        continue;
                    }
                    if c == b'(' {
                        profondeur += 1;
                    } else if c == b')' {
                        profondeur -= 1;
                        if profondeur == 0 {
                            i += 1;
                            break;
                        }
                    }
                    s.push(c);
                    i += 1;
                }
                chaines.push(Chaine {
                    octets: s,
                    hexa: false,
                    groupe: if tableaux > 0 { groupe } else { usize::MAX },
                });
            }
            b'<' if i + 1 < n && d[i + 1] != b'<' => {
                let fin = d[i + 1..].iter().position(|o| *o == b'>').map(|p| i + 1 + p);
                let Some(fin) = fin else { break };
                let chiffres: Vec<u8> = d[i + 1..fin].iter().copied().filter(|o| !o.is_ascii_whitespace()).collect();
                if !chiffres.is_empty() && chiffres.iter().all(u8::is_ascii_hexdigit) {
                    let mut s: Vec<u8> = chiffres
                        .chunks(2)
                        .map(|p| {
                            let a = (p[0] as char).to_digit(16).unwrap_or(0) as u8;
                            let b = p.get(1).and_then(|x| (*x as char).to_digit(16)).unwrap_or(0) as u8;
                            a * 16 + b
                        })
                        .collect();
                    s.shrink_to_fit();
                    chaines.push(Chaine {
                        octets: s,
                        hexa: true,
                        groupe: if tableaux > 0 { groupe } else { usize::MAX },
                    });
                }
                i = fin + 1;
            }
            b'<' => i += 2,
            b'/' => {
                let debut = i + 1;
                let mut j = debut;
                while j < n && !d[j].is_ascii_whitespace() && !matches!(d[j], b'/' | b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'%') {
                    j += 1;
                }
                let brut = &d[debut..j];
                match decoder_hexa_marque(brut, b'#') {
                    Some(dec) => noms.extend_from_slice(&dec),
                    None => noms.extend_from_slice(brut),
                }
                noms.push(b'\n');
                i = j.max(i + 1);
            }
            _ => i += 1,
        }
    }
    (chaines, noms)
}

/// Texte d'une chaîne PDF : UTF-16 ou UTF-8 si elle porte la marque, sinon Latin-1.
fn texte_chaine(octets: &[u8]) -> String {
    if octets.starts_with(&[0xFE, 0xFF]) {
        utf16(&octets[2..], true)
    } else if octets.starts_with(&[0xFF, 0xFE]) {
        utf16(&octets[2..], false)
    } else if let Some(reste) = octets.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(reste).into_owned()
    } else {
        octets.iter().map(|&o| o as char).collect()
    }
}

/// Fouille d'octets en syntaxe PDF : chaînes recollées, noms, puis texte brut (formes à lettres).
pub(crate) fn fouiller_syntaxe(chercheur: &Chercheur, octets: &[u8], trouvees: &mut [bool]) {
    let (chaines, noms) = chaines_et_noms(octets);
    if !chaines.is_empty() {
        // Deux recollages : les morceaux d'un même tableau TJ sont collés ; les autres sont
        // séparés (première forme) ou collés aussi (seconde forme).
        let mut separe = String::new();
        let mut colle = String::new();
        let mut utf8 = String::new();
        let mut hexa: Vec<u8> = Vec::new();
        let mut precedent: Option<usize> = None;
        let mut hors_latin = false;
        for c in &chaines {
            let meme_groupe = c.groupe != usize::MAX && precedent == Some(c.groupe);
            if !meme_groupe {
                separe.push('\n');
                utf8.push('\n');
            }
            let t = texte_chaine(&c.octets);
            separe.push_str(&t);
            colle.push_str(&t);
            match std::str::from_utf8(&c.octets) {
                Ok(s) if !s.is_ascii() => {
                    hors_latin = true;
                    utf8.push_str(s);
                }
                _ => utf8.push_str(&t),
            }
            if c.hexa && !c.octets.starts_with(&[0xFE, 0xFF]) {
                hexa.extend_from_slice(&c.octets);
            }
            precedent = Some(c.groupe);
        }
        for texte in [&separe, &colle] {
            chercheur.chercher(&TextePlie::nouveau(texte), Niveau::Texte, trouvees);
        }
        if hors_latin {
            chercheur.chercher(&TextePlie::nouveau(&utf8), Niveau::Texte, trouvees);
        }
        if separe.contains('%') {
            if let Some(d) = decoder_hexa_marque(separe.as_bytes(), b'%') {
                chercheur.chercher(&TextePlie::nouveau(&String::from_utf8_lossy(&d)), Niveau::Texte, trouvees);
            }
        }
        if hexa.len() >= 4 {
            // codes sur 2 octets d'une police composite, quand ils valent les caractères
            chercheur.chercher(&TextePlie::nouveau(&utf16(&hexa, true)), Niveau::Texte, trouvees);
        }
    }
    if !noms.is_empty() {
        chercheur.chercher(&TextePlie::nouveau(&String::from_utf8_lossy(&noms)), Niveau::Texte, trouvees);
        chercheur.chercher(&TextePlie::latin1(&noms), Niveau::Texte, trouvees);
    }
    chercheur.chercher(&TextePlie::latin1(octets), Niveau::Syntaxe, trouvees);
    if octets.iter().any(|o| *o >= 0x80) {
        chercheur.chercher(&TextePlie::nouveau(&String::from_utf8_lossy(octets)), Niveau::Syntaxe, trouvees);
    }
}

/// Fouille toutes les unités. Rend, pour chaque unité qui porte une valeur, les rangs trouvés.
pub(crate) fn fouiller_unites(chercheur: &Chercheur, unites: &[Unite]) -> Vec<(String, Vec<usize>)> {
    let mut sortie = Vec::new();
    for u in unites {
        let mut trouvees = vec![false; chercheur.nombre_valeurs()];
        // Un flux XMP peut porter du base64 : il est fouillé comme le reste.
        let incorpores = fouiller(chercheur, &u.octets, u.sorte, &mut trouvees);
        for inc in incorpores {
            let sorte = classer(&inc.octets);
            fouiller(chercheur, &inc.octets, sorte, &mut trouvees);
        }
        let rangs: Vec<usize> = trouvees.iter().enumerate().filter(|(_, t)| **t).map(|(i, _)| i).collect();
        if !rangs.is_empty() {
            sortie.push((u.emplacement.clone(), rangs));
        }
    }
    sortie
}

// ---------------------------------------------------------------------------------------------
// Rendu
// ---------------------------------------------------------------------------------------------

/// Résolution du rendu de contrôle.
pub(crate) const DPI_CONTROLE: f32 = 200.0;

/// Rend chaque page et la passe à `voir`. Une page non rendue va dans `non_lues`.
/// Rend le nombre de pages rendues.
pub(crate) fn rendre_pages(octets: &[u8], non_lues: &mut Vec<PartieNonLue>, mut voir: impl FnMut(u32, &image::DynamicImage)) -> u32 {
    use hayro::hayro_interpret::InterpreterSettings;
    use hayro::vello_cpu::color::palette::css::WHITE;
    use hayro::{render, PixmapSettings, RenderCache, RenderSettings};

    let pdf = match catch_unwind(AssertUnwindSafe(|| Pdf::new(octets.to_vec()))) {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => {
            non_lues.push(PartieNonLue {
                partie: "document".to_string(),
                raison: format!("le PDF n'a pas pu être ouvert pour le rendu ({e})"),
            });
            return 0;
        }
        Err(_) => {
            non_lues.push(PartieNonLue {
                partie: "document".to_string(),
                raison: "le PDF n'a pas pu être ouvert pour le rendu (arrêt du lecteur)".to_string(),
            });
            return 0;
        }
    };
    let echelle = DPI_CONTROLE / 72.0;
    let mut rendues = 0;
    let nombre = pdf.pages().len();
    for rang in 0..nombre {
        let numero = rang as u32 + 1;
        let image = catch_unwind(AssertUnwindSafe(|| {
            let page = &pdf.pages()[rang];
            let (l, h) = page.render_dimensions();
            if l * echelle >= 65_535.0 || h * echelle >= 65_535.0 || l * echelle < 1.0 || h * echelle < 1.0 {
                return Err("taille de page hors limites".to_string());
            }
            let cache = RenderCache::new();
            let pm = render(
                page,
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
            let rvb: Vec<u8> = pm.data_as_u8_slice().chunks_exact(4).flat_map(|px| [px[0], px[1], px[2]]).collect();
            image::RgbImage::from_raw(w, h, rvb)
                .map(image::DynamicImage::ImageRgb8)
                .ok_or_else(|| "taille de rendu incohérente".to_string())
        }));
        match image {
            Ok(Ok(img)) => {
                rendues += 1;
                voir(numero, &img);
            }
            Ok(Err(e)) => non_lues.push(PartieNonLue {
                partie: format!("page {numero}"),
                raison: format!("la page n'a pas pu être rendue en image ({e})"),
            }),
            Err(_) => non_lues.push(PartieNonLue {
                partie: format!("page {numero}"),
                raison: "la page n'a pas pu être rendue en image (arrêt du moteur de rendu)".to_string(),
            }),
        }
    }
    rendues
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyau::{Categorie, ValeurACaviarder};

    fn chercheur(v: &[&str]) -> Chercheur {
        let valeurs: Vec<ValeurACaviarder> = v.iter().map(|s| ValeurACaviarder::nouvelle(Categorie::Autre, *s)).collect();
        Chercheur::nouveau(&valeurs)
    }

    fn trouve(c: &Chercheur, octets: &[u8]) -> Vec<usize> {
        let mut t = vec![false; c.nombre_valeurs()];
        fouiller_syntaxe(c, octets, &mut t);
        t.iter().enumerate().filter(|(_, x)| **x).map(|(i, _)| i).collect()
    }

    #[test]
    fn chaines_recollees() {
        let c = chercheur(&["Barnabé Quintrec", "06 13 57 24 68", "38000"]);
        // TJ avec crénage, octal, chaîne coupée
        assert_eq!(trouve(&c, b"BT /F1 12 Tf [(Bar) -20 (nab\\351 Qui) 15 (ntrec)] TJ ET"), vec![0]);
        // deux Tj qui se suivent
        assert_eq!(trouve(&c, b"(06 13 57) Tj (24 68) Tj"), vec![1]);
        // hexadécimal, UTF-16 avec marque
        assert_eq!(trouve(&c, b"<FEFF004200610072006E0061006200E9> Tj < 20 5175696E74726563> Tj"), vec![0]);
        // codes sur 2 octets sans marque
        assert_eq!(trouve(&c, b"<004200610072006E0061006200E9002000510075> Tj <0069006E0074007200650063> Tj"), vec![0]);
        // les opérandes ne font pas une valeur
        assert!(trouve(&c, b"1 0 0 1 38 0 0 0 cm 0 6 13 57 24 68 re f").is_empty());
        // parenthèses imbriquées et échappées
        assert_eq!(trouve(&c, b"(M. \\(Barnab\\351\\) (Quintrec)) Tj"), vec![0]);
    }

    #[test]
    fn noms_et_adresses() {
        let c = chercheur(&["Barnabé Quintrec", "barnabe.quintrec@secret-essai.example"]);
        assert_eq!(trouve(&c, b"<< /Barnab#C3#A9_Quintrec 12 0 R >>"), vec![0]);
        // l'adresse porte aussi le nom
        assert_eq!(trouve(&c, b"<< /URI (mailto:barnabe%2Equintrec%40secret-essai.example) >>"), vec![0, 1]);
        assert_eq!(trouve(&c, b"<< /Author (\xFE\xFF\x00B\x00a\x00r\x00n\x00a\x00b\x00\xE9\x00 \x00Q\x00u\x00i\x00n\x00t\x00r\x00e\x00c) >>"), vec![0]);
    }

    #[test]
    fn decoupe_en_objets() {
        let mut clair = Vec::new();
        {
            use std::io::Write;
            let mut e = flate2::write::ZlibEncoder::new(&mut clair, flate2::Compression::default());
            e.write_all(b"BT (Zephyrine Valcourt) Tj ET").unwrap();
            e.finish().unwrap();
        }
        let mut pdf = b"%PDF-1.4\n1 0 obj\n<< /Author (Barnabe Quintrec) >>\nendobj\n2 0 obj\n<< /Length 9 /Filter /FlateDecode >>\nstream\n".to_vec();
        pdf.extend_from_slice(&clair);
        pdf.extend_from_slice(b"\nendstream\nendobj\ntrailer << /Info 1 0 R >>\n%%EOF");
        let a = analyser(&pdf);
        let c = chercheur(&["Barnabé Quintrec", "Zéphyrine Valcourt"]);
        let f = fouiller_unites(&c, &a.unites);
        assert!(f.iter().any(|(e, r)| e.contains("objet 1 (informations du document") && r == &vec![0]), "{f:?}");
        assert!(f.iter().any(|(e, r)| e.contains("objet 2") && e.contains("décompressé") && r == &vec![1]), "{f:?}");
        // ce fichier n'a ni table ni page : l'inventaire le dit
        assert!(!a.non_lues.is_empty());
    }

    #[test]
    fn entete_et_flux() {
        assert_eq!(entete_objet(b"\n12 0 obj\n<< >>"), Some((1, 9, 12)));
        assert_eq!(entete_objet(b"xref\n0 3\ntrailer"), None);
        assert_eq!(entete_objet(b"endobj"), None);
        let (d, f) = couper_flux(b"<< /Length 3 >>\nstream\r\nabc\r\nendstream\n");
        assert_eq!(d, b"<< /Length 3 >>\n");
        assert_eq!(f, Some(&b"abc"[..]));
        assert_eq!(couper_flux(b"<< /A (stream) >>").1, None);
    }

    #[test]
    fn genres() {
        assert_eq!(genre_objet(b"<</Type/Metadata/Subtype/XML>>", true), "métadonnées XMP");
        assert_eq!(genre_objet(b"<</Author(x)/Title(y)>>", false), "informations du document (/Info)");
        assert_eq!(genre_objet(b"<</Type/Annot/Subtype/Text/Contents(x)>>", false), "annotation");
        assert_eq!(genre_objet(b"<</FT/Tx/T(nom)/V(x)>>", false), "champ de formulaire");
        assert_eq!(genre_objet(b"<</Length12>>", true), "flux de contenu");
    }
}
