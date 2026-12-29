//! Le paquet ZIP d'un DOCX : lecture de toutes les parties, relations, genre de chaque partie, écriture.
//!
//! Règle : l'inventaire couvre TOUTES les parties. Une partie que l'outil ne sait pas lire reçoit
//! la sorte [`Sorte::NonLue`]. Elle devient une zone `NonPriseEnCharge`, jamais un succès muet.

use crate::partie::decoder_pourcent;
use crate::xmlmod::{analyser, local, Genre};
use noyau::{Erreur, GenreZone, Resultat};
use std::collections::HashSet;
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Taille maximale d'une partie décompressée. Au-delà, le fichier est refusé (archive piégée).
const TAILLE_MAX_PARTIE: u64 = 512 * 1024 * 1024;
/// Taille maximale de toutes les parties décompressées.
const TAILLE_MAX_TOTALE: u64 = 2 * 1024 * 1024 * 1024;

const EXT_XML: [&str; 4] = ["xml", "rels", "vml", "svg"];
const EXT_IMAGE: [&str; 7] = ["png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff"];
const EXT_VECTEUR: [&str; 4] = ["emf", "wmf", "emz", "wmz"];
const EXT_IMAGE_NON_LUE: [&str; 12] = ["webp", "wdp", "jxr", "ico", "pict", "pct", "eps", "heic", "avif", "jp2", "jfif", "dib"];
const EXT_POLICE: [&str; 4] = ["odttf", "ttf", "otf", "fntdata"];
const EXT_CLASSEUR: [&str; 5] = ["xlsx", "xlsm", "xlsb", "xls", "ods"];
const EXT_DOCUMENT: [&str; 12] = ["docx", "docm", "doc", "pptx", "ppt", "pdf", "rtf", "htm", "html", "mht", "mhtml", "txt"];

/// Une partie du paquet.
pub(crate) struct Entree {
    /// Rang dans l'archive d'origine.
    pub index: usize,
    pub nom: String,
    pub donnees: Vec<u8>,
}

/// Une relation lue dans une partie `.rels`.
#[derive(Clone, Debug)]
pub(crate) struct Relation {
    /// Nom de la partie `.rels`.
    pub rels: String,
    /// Partie qui porte la relation, en minuscules. Vide pour le paquet lui-même.
    pub source: String,
    pub id: String,
    /// Type de la relation, en minuscules.
    pub genre: String,
    /// Partie visée, en minuscules, sans barre de tête. Pour une cible externe : la cible telle quelle.
    pub cible: String,
    /// Partie visée, avec sa casse d'origine. Pour une cible externe : la cible telle quelle.
    pub cible_brute: String,
    pub externe: bool,
}

/// Ce que l'outil sait faire d'une partie.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Sorte {
    /// XML : lu en entier (texte et attributs).
    Xml,
    /// Image matricielle : lue par l'OCR.
    Image,
    /// Miniature de la première page : toujours retirée de la sortie.
    Miniature,
    /// Partie que l'outil ne sait pas lire.
    NonLue { genre: GenreZone, raison: String },
}

pub(crate) struct Paquet {
    pub entrees: Vec<Entree>,
    pub relations: Vec<Relation>,
    /// Noms de partie déclarés dans `[Content_Types].xml` (`Override`), sans barre de tête, casse d'origine.
    pub types_declares: Vec<String>,
    /// Nom du document principal, en minuscules.
    principal: String,
}

fn extension(bas: &str) -> &str {
    let court = bas.rsplit('/').next().unwrap_or("");
    match court.rfind('.') {
        Some(p) => &court[p + 1..],
        None => "",
    }
}

/// Partie qui porte les relations d'une partie `.rels` : `word/_rels/document.xml.rels` donne `word/document.xml`.
/// La chaîne vide désigne le paquet. `None` si le nom n'est pas celui d'une partie de relations.
pub(crate) fn source_de_rels(nom: &str) -> Option<String> {
    let bas = nom.to_lowercase();
    let sans = bas.strip_suffix(".rels")?;
    let (dossier, court) = match sans.rfind('/') {
        Some(p) => (&sans[..p], &sans[p + 1..]),
        None => ("", sans),
    };
    let parent = if dossier == "_rels" { "" } else { dossier.strip_suffix("/_rels")? };
    Some(if parent.is_empty() { court.to_string() } else { format!("{parent}/{court}") })
}

/// Nom de la partie visée par une cible de relation, en minuscules.
#[cfg(test)]
pub(crate) fn resoudre(source: &str, cible: &str) -> String {
    resoudre_brut(source, cible).to_lowercase()
}

/// Nom de la partie visée par une cible de relation, avec la casse de la cible.
pub(crate) fn resoudre_brut(source: &str, cible: &str) -> String {
    let cible = decoder_pourcent(cible).replace('\\', "/");
    let complet = match cible.strip_prefix('/') {
        Some(absolu) => absolu.to_string(),
        None => match source.rfind('/') {
            Some(p) => format!("{}/{}", &source[..p], cible),
            None => cible,
        },
    };
    let mut morceaux: Vec<&str> = Vec::new();
    for m in complet.split('/') {
        match m {
            "" | "." => {}
            ".." => {
                morceaux.pop();
            }
            x => morceaux.push(x),
        }
    }
    morceaux.join("/")
}

/// Dossiers habituels d'un paquet Word.
const DOSSIERS_ORDINAIRES: [&str; 22] = [
    "_rels",
    "word",
    "docprops",
    "customxml",
    "media",
    "embeddings",
    "theme",
    "fonts",
    "glossary",
    "charts",
    "diagrams",
    "drawings",
    "activex",
    "ink",
    "printersettings",
    "_xmlsignatures",
    "webextensions",
    "customui",
    "usercustomization",
    "package",
    "services",
    "metadata",
];
/// Noms habituels d'une partie d'un paquet Word, sans numéro ni extension.
const NOMS_ORDINAIRES: [&str; 52] = [
    "",
    "[content_types]",
    "document",
    "styles",
    "styleswitheffects",
    "settings",
    "websettings",
    "fonttable",
    "numbering",
    "footnotes",
    "endnotes",
    "comments",
    "commentsextended",
    "commentsids",
    "commentsextensible",
    "people",
    "header",
    "footer",
    "theme",
    "themeoverride",
    "image",
    "item",
    "itemprops",
    "app",
    "core",
    "custom",
    "thumbnail",
    "oleobject",
    "chart",
    "chartex",
    "style",
    "colors",
    "drawing",
    "data",
    "layout",
    "quickstyle",
    "font",
    "vbaproject",
    "vbadata",
    "activex",
    "printersettings",
    "sig",
    "origin",
    "webextension",
    "taskpanes",
    "customui",
    "afchunk",
    "hdphoto",
    "media",
    "ink",
    "bibliography",
    "glossary",
];

/// Vrai si le nom d'une partie est un nom que Word donne lui-même (`word/media/image3.png`).
/// Un nom ordinaire ne porte pas de donnée : il n'est pas montré à la détection.
pub(crate) fn nom_ordinaire(nom: &str) -> bool {
    let bas = nom.to_lowercase();
    let mut segments: Vec<&str> = bas.split('/').collect();
    let Some(court) = segments.pop() else { return false };
    if !segments.iter().all(|d| DOSSIERS_ORDINAIRES.contains(d)) {
        return false;
    }
    let court = court.strip_suffix(".rels").unwrap_or(court);
    let (tige, ext) = match court.rfind('.') {
        Some(p) => (&court[..p], &court[p + 1..]),
        None => (court, ""),
    };
    if ext.len() > 8 || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let sans_numero = tige.trim_end_matches(|c: char| c.is_ascii_digit());
    // un long numéro peut être une donnée (téléphone, matricule)
    tige.len() - sans_numero.len() <= 4 && NOMS_ORDINAIRES.contains(&sans_numero)
}

impl Paquet {
    /// Lit toutes les parties. Erreur si le fichier n'est pas un DOCX lisible.
    pub(crate) fn lire(octets: &[u8]) -> Resultat<Paquet> {
        if octets.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
            return Err(Erreur::illisible(
                "ce fichier n'est pas une archive ZIP. Il est protégé par un mot de passe, ou c'est un ancien fichier .doc",
            ));
        }
        let mut z = ZipArchive::new(Cursor::new(octets)).map_err(|e| Erreur::illisible(format!("archive ZIP illisible : {e}")))?;
        let mut entrees = Vec::new();
        let mut vus = HashSet::new();
        let mut total: u64 = 0;
        for i in 0..z.len() {
            let mut f = z.by_index(i).map_err(|e| Erreur::illisible(format!("partie {i} de l'archive : {e}")))?;
            let nom = f.name().map_err(|e| Erreur::illisible(format!("nom de partie illisible : {e}")))?.to_string();
            if nom.ends_with('/') {
                continue;
            }
            if !vus.insert(nom.to_lowercase()) {
                return Err(Erreur::illisible(format!("deux parties portent le même nom : « {nom} »")));
            }
            let mut d = Vec::new();
            let lu = (&mut f)
                .take(TAILLE_MAX_PARTIE + 1)
                .read_to_end(&mut d)
                .map_err(|e| Erreur::illisible(format!("{nom} : {e}")))?;
            total += lu as u64;
            if lu as u64 > TAILLE_MAX_PARTIE || total > TAILLE_MAX_TOTALE {
                return Err(Erreur::illisible(format!("{nom} : partie trop grande une fois décompressée")));
            }
            entrees.push(Entree { index: i, nom, donnees: d });
        }
        let mut relations = Vec::new();
        for e in &entrees {
            let Some(source) = source_de_rels(&e.nom) else { continue };
            // Une partie de relations mal formée devient une zone illisible à l'inventaire.
            let Ok(noeuds) = analyser(&e.donnees) else { continue };
            for nd in &noeuds {
                if !matches!(nd.genre, Genre::Debut | Genre::Vide) || local(&nd.nom) != "Relationship" {
                    continue;
                }
                let attr = |k: &str| nd.attrs.iter().find(|(c, _)| c == k).map(|(_, v)| v.clone()).unwrap_or_default();
                let externe = attr("TargetMode") == "External";
                let cible = attr("Target");
                let cible_brute = if externe { cible.clone() } else { resoudre_brut(&source, &cible) };
                relations.push(Relation {
                    rels: e.nom.clone(),
                    source: source.clone(),
                    id: attr("Id"),
                    genre: attr("Type").to_lowercase(),
                    cible: if externe { cible } else { cible_brute.to_lowercase() },
                    cible_brute,
                    externe,
                });
            }
        }
        let existe = |nom: &str| entrees.iter().any(|e| e.nom.to_lowercase() == nom);
        let principal = relations
            .iter()
            .find(|r| r.source.is_empty() && !r.externe && r.genre.ends_with("/officedocument") && existe(&r.cible))
            .map(|r| r.cible.clone())
            .or_else(|| existe("word/document.xml").then(|| "word/document.xml".to_string()))
            .ok_or_else(|| Erreur::illisible("l'archive n'a pas de partie word/document.xml : ce n'est pas un DOCX"))?;
        let mut types_declares = Vec::new();
        if let Some(e) = entrees.iter().find(|e| e.nom.to_lowercase() == "[content_types].xml") {
            if let Ok(noeuds) = analyser(&e.donnees) {
                for nd in noeuds.iter().filter(|nd| matches!(nd.genre, Genre::Debut | Genre::Vide) && local(&nd.nom) == "Override") {
                    if let Some((_, v)) = nd.attrs.iter().find(|(c, _)| c == "PartName") {
                        types_declares.push(decoder_pourcent(v).trim_start_matches('/').to_string());
                    }
                }
            }
        }
        Ok(Paquet {
            entrees,
            relations,
            types_declares,
            principal,
        })
    }

    pub(crate) fn est_principal(&self, nom: &str) -> bool {
        nom.to_lowercase() == self.principal
    }

    /// Relations internes qui visent une partie.
    pub(crate) fn relations_vers<'a>(&'a self, bas: &'a str) -> impl Iterator<Item = &'a Relation> + 'a {
        self.relations.iter().filter(move |r| !r.externe && r.cible == bas)
    }

    /// Dit ce que l'outil sait faire d'une partie.
    pub(crate) fn sorte(&self, nom: &str) -> Sorte {
        let bas = nom.to_lowercase();
        let ext = extension(&bas);
        let vise_par = |fin: &str| self.relations_vers(&bas).any(|r| r.genre.ends_with(fin));
        let non_lue = |genre, raison: &str| Sorte::NonLue {
            genre,
            raison: raison.to_string(),
        };
        if bas.starts_with("docprops/thumbnail") || vise_par("/thumbnail") {
            return Sorte::Miniature;
        }
        if vise_par("/afchunk") {
            return non_lue(GenreZone::ObjetIncorpore, "partie altChunk (document importé) : non lue");
        }
        let incorpore = vise_par("/oleobject") || vise_par("/package") || bas.contains("/embeddings/");
        if incorpore || EXT_CLASSEUR.contains(&ext) || EXT_DOCUMENT.contains(&ext) || ext == "bin" {
            let raison = if EXT_CLASSEUR.contains(&ext) {
                "classeur incorporé : non lu"
            } else if EXT_DOCUMENT.contains(&ext) {
                "document incorporé : non lu"
            } else if ext == "bin" {
                "objet OLE ou binaire incorporé : non lu"
            } else {
                "objet incorporé : non lu"
            };
            return non_lue(GenreZone::ObjetIncorpore, raison);
        }
        if EXT_XML.contains(&ext) {
            Sorte::Xml
        } else if EXT_IMAGE.contains(&ext) {
            Sorte::Image
        } else if EXT_VECTEUR.contains(&ext) {
            non_lue(GenreZone::Image, "image EMF ou WMF : format non lu")
        } else if EXT_IMAGE_NON_LUE.contains(&ext) {
            non_lue(GenreZone::Image, "image d'un format non lu")
        } else if EXT_POLICE.contains(&ext) {
            non_lue(GenreZone::Autre, "police incorporée : non lue")
        } else {
            non_lue(GenreZone::Autre, "partie de genre inconnu : non lue")
        }
    }
}

/// Sort d'une partie dans le fichier de sortie.
pub(crate) enum Sortie {
    /// Recopiée telle quelle, sans décompression.
    Copier,
    Remplacer(Vec<u8>),
    Retirer,
}

/// Écrit le paquet de sortie. `plan` : le sort de chaque partie, par rang dans l'archive d'origine.
/// `nouveau_nom` : le nom de sortie d'une partie renommée.
///
/// Une entrée de dossier (nom qui finit par `/`) n'est pas recopiée : un paquet n'en a pas besoin,
/// et son nom pourrait porter une donnée.
pub(crate) fn ecrire(octets: &[u8], mut plan: impl FnMut(usize) -> Sortie, nouveau_nom: impl Fn(usize) -> Option<String>) -> Resultat<Vec<u8>> {
    let err = |e: &dyn std::fmt::Display| Erreur::interne(format!("écriture de l'archive : {e}"));
    let mut archive = ZipArchive::new(Cursor::new(octets)).map_err(|e| Erreur::illisible(format!("archive ZIP illisible : {e}")))?;
    let mut ecrivain = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for i in 0..archive.len() {
        let ancien = {
            let f = archive.by_index_raw(i).map_err(|e| err(&e))?;
            let n = f.name().map_err(|e| err(&e))?.to_string();
            n
        };
        if ancien.ends_with('/') {
            continue;
        }
        let renomme = nouveau_nom(i);
        match plan(i) {
            Sortie::Retirer => {}
            Sortie::Copier => {
                let f = archive.by_index_raw(i).map_err(|e| err(&e))?;
                match &renomme {
                    Some(n) => ecrivain.raw_copy_file_rename(f, n.as_str()).map_err(|e| err(&e))?,
                    None => ecrivain.raw_copy_file(f).map_err(|e| err(&e))?,
                }
            }
            Sortie::Remplacer(d) => {
                let nom = renomme.unwrap_or(ancien);
                ecrivain.start_file(nom.as_str(), options).map_err(|e| err(&e))?;
                ecrivain.write_all(&d).map_err(|e| err(&e))?;
            }
        }
    }
    Ok(ecrivain.finish().map_err(|e| err(&e))?.into_inner())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Fabrique une archive de test.
    pub(crate) fn archive(parties: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (nom, d) in parties {
            z.start_file(*nom, options).unwrap();
            z.write_all(d).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    #[test]
    fn relations_et_noms() {
        assert_eq!(source_de_rels("word/_rels/document.xml.rels").as_deref(), Some("word/document.xml"));
        assert_eq!(source_de_rels("_rels/.rels").as_deref(), Some(""));
        assert_eq!(source_de_rels("customXml/_rels/item1.xml.rels").as_deref(), Some("customxml/item1.xml"));
        assert_eq!(source_de_rels("word/document.xml"), None);
        assert_eq!(resoudre("word/document.xml", "media/Image%201.PNG"), "word/media/image 1.png");
        assert_eq!(resoudre("word/document.xml", "../customXml/item1.xml"), "customxml/item1.xml");
        assert_eq!(resoudre("word/charts/chart1.xml", "/word/embeddings/c.xlsx"), "word/embeddings/c.xlsx");
        assert_eq!(resoudre("", "word/document.xml"), "word/document.xml");
    }

    #[test]
    fn sortes_des_parties() {
        let rels = br#"<Relationships><Relationship Id="rId1" Type="http://x/relationships/aFChunk" Target="import1.xml"/><Relationship Id="rId2" Type="http://x/relationships/image" Target="media/image1.png"/></Relationships>"#;
        let racine = br#"<Relationships><Relationship Id="rId1" Type="http://x/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://x/relationships/metadata/thumbnail" Target="vignette.emf"/></Relationships>"#;
        let a = archive(&[
            ("_rels/.rels", racine),
            ("word/document.xml", b"<a/>"),
            ("word/_rels/document.xml.rels", rels),
            ("word/import1.xml", b"<html/>"),
            ("word/media/image1.png", b"x"),
            ("word/media/image2.emf", b"x"),
            ("word/embeddings/Microsoft_Excel_Sheet1.xlsx", b"x"),
            ("word/embeddings/oleObject1.bin", b"x"),
            ("word/fonts/font1.odttf", b"x"),
            ("customXml/item1.dat", b"x"),
            ("vignette.emf", b"x"),
        ]);
        let p = Paquet::lire(&a).unwrap();
        assert!(p.est_principal("word/document.xml"));
        assert_eq!(p.sorte("word/document.xml"), Sorte::Xml);
        assert_eq!(p.sorte("word/media/image1.png"), Sorte::Image);
        assert_eq!(p.sorte("vignette.emf"), Sorte::Miniature);
        let non_lue = |nom: &str| match p.sorte(nom) {
            Sorte::NonLue { genre, .. } => Some(genre),
            _ => None,
        };
        // une partie altChunk est non lue même si son nom finit par .xml
        assert_eq!(non_lue("word/import1.xml"), Some(GenreZone::ObjetIncorpore));
        assert_eq!(non_lue("word/media/image2.emf"), Some(GenreZone::Image));
        assert_eq!(non_lue("word/embeddings/Microsoft_Excel_Sheet1.xlsx"), Some(GenreZone::ObjetIncorpore));
        assert_eq!(non_lue("word/embeddings/oleObject1.bin"), Some(GenreZone::ObjetIncorpore));
        assert_eq!(non_lue("word/fonts/font1.odttf"), Some(GenreZone::Autre));
        assert_eq!(non_lue("customXml/item1.dat"), Some(GenreZone::Autre));
    }

    #[test]
    fn fichiers_refuses() {
        assert!(matches!(Paquet::lire(b"pas un zip"), Err(Erreur::DocumentIllisible { .. })));
        assert!(matches!(Paquet::lire(&[0xD0, 0xCF, 0x11, 0xE0, 0, 0]), Err(Erreur::DocumentIllisible { .. })));
        let sans_document = archive(&[("autre.xml", b"<a/>")]);
        assert!(matches!(Paquet::lire(&sans_document), Err(Erreur::DocumentIllisible { .. })));
    }

    #[test]
    fn noms_ordinaires() {
        for nom in [
            "[Content_Types].xml",
            "_rels/.rels",
            "word/document.xml",
            "word/_rels/document.xml.rels",
            "word/media/image12.png",
            "word/header3.xml",
            "customXml/itemProps1.xml",
            "docProps/core.xml",
            "word/theme/theme1.xml",
            "word/embeddings/oleObject1.bin",
        ] {
            assert!(nom_ordinaire(nom), "{nom}");
        }
        for nom in [
            "word/media/photo_camille_lefevre.png",
            "word/media/image0612345678.png",
            "dossier_lefevre/item1.xml",
            "word/embeddings/Microsoft_Excel_Sheet1.xlsx",
            "word/_rels/lefevre.xml.rels",
            "word/document.x m l",
        ] {
            assert!(!nom_ordinaire(nom), "{nom}");
        }
    }

    #[test]
    fn ecriture_avec_renommage_et_sans_dossier() {
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        z.add_directory("dossier_lefevre/", options).unwrap();
        for (nom, d) in [("word/document.xml", "<a/>"), ("word/lefevre.xml", "<b/>"), ("word/c.xml", "<c/>")] {
            z.start_file(nom, options).unwrap();
            z.write_all(d.as_bytes()).unwrap();
        }
        let a = z.finish().unwrap().into_inner();
        let s = ecrire(
            &a,
            |i| if i == 3 { Sortie::Remplacer(b"<neuf/>".to_vec()) } else { Sortie::Copier },
            |i| match i {
                2 => Some("word/partie1.xml".to_string()),
                3 => Some("word/partie2.xml".to_string()),
                _ => None,
            },
        )
        .unwrap();
        let p = Paquet::lire(&s).unwrap();
        let noms: Vec<(&str, &[u8])> = p.entrees.iter().map(|e| (e.nom.as_str(), e.donnees.as_slice())).collect();
        assert_eq!(
            noms,
            vec![
                ("word/document.xml", b"<a/>".as_slice()),
                ("word/partie1.xml", b"<b/>".as_slice()),
                ("word/partie2.xml", b"<neuf/>".as_slice())
            ]
        );
        assert!(!s.windows(7).any(|w| w == b"lefevre"));
    }

    #[test]
    fn ecriture_selon_le_plan() {
        let a = archive(&[("word/document.xml", b"<a/>"), ("b.txt", b"bbb"), ("c.txt", b"ccc")]);
        let s = ecrire(
            &a,
            |i| match i {
                0 => Sortie::Copier,
                1 => Sortie::Remplacer(b"neuf".to_vec()),
                _ => Sortie::Retirer,
            },
            |_| None,
        )
        .unwrap();
        let p = Paquet::lire(&s).unwrap();
        let noms: Vec<(&str, &[u8])> = p.entrees.iter().map(|e| (e.nom.as_str(), e.donnees.as_slice())).collect();
        assert_eq!(noms, vec![("word/document.xml", b"<a/>".as_slice()), ("b.txt", b"neuf".as_slice())]);
    }
}
