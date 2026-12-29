//! Tests de la crate `pdf` sur des PDF fabriqués ici avec lopdf, puis sur le corpus du laboratoire
//! quand il est présent.

use image::{DynamicImage, GrayImage};
use lopdf::content::Content;
use lopdf::{dictionary, Dictionary, Document, Object, Stream};
use noyau::{
    ActionSurZone, ActionZone, Boite, Categorie, DemandeCaviardage, Detection, Erreur, EtatLecture, GenreZone, IdZone, LectureImage, MotLu, Orientation,
    OrigineTexte, PaveDemande, Repere, Resultat, Source, TableJetons, ValeurACaviarder, Zone,
};
use pdf::{caviarder, extraire_zones, nombre_de_pages, rendre_page, LecteurOcr};
use std::path::PathBuf;

// ------------------------------------------------------------------------------------------------
// Fabrique de PDF
// ------------------------------------------------------------------------------------------------

struct Fabrique {
    doc: Document,
    pages_id: lopdf::ObjectId,
    police: lopdf::ObjectId,
    pages: Vec<Object>,
}

impl Fabrique {
    fn nouvelle() -> Fabrique {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let police = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding",
        });
        Fabrique {
            doc,
            pages_id,
            police,
            pages: Vec::new(),
        }
    }

    /// Ajoute une page A4. `extra` : entrées en plus dans les ressources `/XObject` et `/Font`.
    fn page(&mut self, contenu: &str, xobjets: Dictionary, polices: Dictionary) -> lopdf::ObjectId {
        let contenu_id = self.doc.add_object(Stream::new(dictionary! {}, contenu.as_bytes().to_vec()));
        let mut fonts = polices;
        fonts.set("F1", self.police);
        let id = self.doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => self.pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            "Contents" => contenu_id,
            "Resources" => dictionary! { "Font" => fonts, "XObject" => xobjets },
        });
        self.pages.push(id.into());
        id
    }

    fn finir(mut self, auteur: Option<&str>) -> Vec<u8> {
        let n = self.pages.len() as i64;
        self.doc.objects.insert(
            self.pages_id,
            Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => self.pages, "Count" => n }),
        );
        let catalogue = self.doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => self.pages_id });
        self.doc.trailer.set("Root", catalogue);
        if let Some(a) = auteur {
            let info = self
                .doc
                .add_object(dictionary! { "Author" => Object::string_literal(a), "Title" => Object::string_literal("Essai") });
            self.doc.trailer.set("Info", info);
        }
        self.doc.trailer.set(
            "ID",
            vec![Object::string_literal("identifiant-origine"), Object::string_literal("identifiant-origine")],
        );
        let mut out = Vec::new();
        self.doc.save_to(&mut out).unwrap();
        out
    }
}

const TEXTE: &str = "BT /F1 12 Tf 72 720 Td (Mme Jeanne Durand habite ici.) Tj 0 -14 Td (Tel 06 11 22 33 44, voir Durandal.) Tj ET";

fn pdf_texte() -> Vec<u8> {
    let mut f = Fabrique::nouvelle();
    f.page(TEXTE, dictionary! {}, dictionary! {});
    f.finir(Some("Jeanne Durand"))
}

fn zone<'a>(zones: &'a [Zone], id: &str) -> &'a Zone {
    zones
        .iter()
        .find(|z| z.id.as_str() == id)
        .unwrap_or_else(|| panic!("zone {id} absente ; zones : {:?}", zones.iter().map(|z| z.id.as_str()).collect::<Vec<_>>()))
}

fn demande_valeurs(valeurs: &[(&str, Categorie)]) -> DemandeCaviardage {
    let mut table = TableJetons::nouvelle();
    DemandeCaviardage::depuis_valeurs(valeurs.iter().map(|(v, c)| ValeurACaviarder::nouvelle(*c, *v)).collect(), &mut table)
}

fn contient_octets(tas: &[u8], aiguille: &[u8]) -> bool {
    tas.windows(aiguille.len()).any(|f| f == aiguille)
}

// ------------------------------------------------------------------------------------------------
// Faux lecteur OCR : des mots fixes ; un mot noirci n'est plus lu.
// ------------------------------------------------------------------------------------------------

struct FauxLecteur {
    mots: Vec<(&'static str, Boite)>,
}

impl LecteurOcr for FauxLecteur {
    fn nom(&self) -> &str {
        "faux lecteur"
    }
    fn lire(&self, image: &DynamicImage) -> Resultat<LectureImage> {
        let gris = image.to_luma8();
        let mut mots = Vec::new();
        for (t, b) in &self.mots {
            let (x, y) = ((b.x + b.largeur / 2.0) as u32, (b.y + b.hauteur / 2.0) as u32);
            if x < gris.width() && y < gris.height() && gris.get_pixel(x, y).0[0] > 60 {
                mots.push(MotLu {
                    texte: t.to_string(),
                    quad: (*b).into(),
                    confiance: Some(95.0),
                    bloc: 0,
                    ligne: 0,
                });
            }
        }
        Ok(LectureImage {
            largeur: image.width(),
            hauteur: image.height(),
            mots,
            orientation: Orientation::Deg0,
            inclinaison_degres: 0.0,
        })
    }
}

struct LecteurEnPanne;

impl LecteurOcr for LecteurEnPanne {
    fn nom(&self) -> &str {
        "lecteur en panne"
    }
    fn lire(&self, _: &DynamicImage) -> Resultat<LectureImage> {
        Err(Erreur::ocr("moteur absent"))
    }
}

// ------------------------------------------------------------------------------------------------
// Texte
// ------------------------------------------------------------------------------------------------

#[test]
fn extraction_du_texte_avec_boites() {
    let octets = pdf_texte();
    assert_eq!(nombre_de_pages(&octets).unwrap(), 1);
    let zones = extraire_zones(&octets, None).unwrap();
    let info = zone(&zones, "info");
    assert_eq!(info.genre, GenreZone::Metadonnee);
    assert!(info.texte.contains("Author : Jeanne Durand"));
    let corps = zone(&zones, "page:1/corps");
    assert_eq!(corps.genre, GenreZone::Corps);
    assert_eq!(corps.etat, EtatLecture::Lue);
    assert_eq!(corps.origine, OrigineTexte::Natif);
    assert_eq!(corps.page, Some(1));
    assert_eq!(corps.texte, "Mme Jeanne Durand habite ici.\nTel 06 11 22 33 44, voir Durandal.");
    // une boîte par mot
    assert_eq!(corps.boites.len(), 13);
    let b = &corps.boites[1];
    assert_eq!(&corps.texte[b.debut..b.fin], "Jeanne");
    assert_eq!(b.repere, Repere::PointsPdf);
    let e = b.quad.englobante();
    // « Mme » puis un espace en Helvetica 12 : (833 + 833 + 556 + 278) / 1000 × 12 = 30 points après 72
    assert!((e.x - 102.0).abs() < 0.01, "x = {}", e.x);
    assert!(e.y < 720.0 && e.y_max() > 720.0, "la ligne de base est dans la boîte");
    assert!(e.largeur > 30.0 && e.largeur < 40.0);
    for z in &zones {
        z.verifier().unwrap();
    }
}

#[test]
fn caviardage_par_valeur() {
    let octets = pdf_texte();
    let demande = demande_valeurs(&[("Jeanne Durand", Categorie::Nom), ("06 11 22 33 44", Categorie::Tel)]);
    let sortie = caviarder(&octets, &demande, None).unwrap();
    assert!(!contient_octets(&sortie.octets, b"Jeanne"));
    assert!(!contient_octets(&sortie.octets, b"identifiant-origine"), "l'ancien /ID est parti");
    let zones = extraire_zones(&sortie.octets, None).unwrap();
    assert!(zones.iter().all(|z| z.id.as_str() != "info"), "/Info est retiré");
    let corps = zone(&zones, "page:1/corps");
    assert!(!corps.texte.contains("Jeanne") && !corps.texte.contains("Durand "), "texte : {}", corps.texte);
    assert!(!corps.texte.contains("06 11"));
    // le texte voisin et le leurre restent
    assert!(corps.texte.contains("Mme") && corps.texte.contains("habite ici."));
    assert!(corps.texte.contains("Durandal"), "un nom ne part pas au milieu d'un mot : {}", corps.texte);
    // comptes : 1 nom et 1 téléphone dans le corps, 1 nom dans /Info
    let nombre = |z: &str, c: Categorie| {
        sortie
            .remplacements
            .iter()
            .filter(|r| r.zone.as_ref().map(|i| i.as_str()) == Some(z) && r.categorie == Some(c))
            .map(|r| r.nombre)
            .sum::<usize>()
    };
    assert_eq!(nombre("page:1/corps", Categorie::Nom), 1);
    assert_eq!(nombre("page:1/corps", Categorie::Tel), 1);
    assert_eq!(nombre("info", Categorie::Nom), 1);
    assert!(sortie.remplacements.iter().all(|r| r.jeton.is_some()));
    assert!(sortie.parties_retirees.iter().any(|p| p.contains("/Info")));
    assert!(sortie.parties_non_traitees.is_empty());
    // la sortie a un nouvel /ID et un seul %%EOF
    let doc = Document::load_mem(&sortie.octets).unwrap();
    assert!(doc.trailer.get(b"ID").is_ok());
    assert!(doc.trailer.get(b"Info").is_err());
    assert_eq!(sortie.octets.windows(5).filter(|f| f == b"%%EOF").count(), 1);
    // même demande, même sortie
    assert_eq!(caviarder(&octets, &demande, None).unwrap().octets, sortie.octets);
}

#[test]
fn la_place_du_texte_voisin_ne_change_pas() {
    let octets = pdf_texte();
    let avant = extraire_zones(&octets, None).unwrap();
    let sortie = caviarder(&octets, &demande_valeurs(&[("Jeanne Durand", Categorie::Nom)]), None).unwrap();
    let apres = extraire_zones(&sortie.octets, None).unwrap();
    let place = |zones: &[Zone], mot: &str| {
        let z = zone(zones, "page:1/corps");
        let b = z
            .boites
            .iter()
            .find(|b| &z.texte[b.debut..b.fin] == mot)
            .unwrap_or_else(|| panic!("mot {mot} absent de : {}", z.texte));
        b.quad.englobante()
    };
    for mot in ["habite", "ici.", "Tel"] {
        let (a, b) = (place(&avant, mot), place(&apres, mot));
        assert!((a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01, "{mot} a bougé : {a:?} -> {b:?}");
    }
}

#[test]
fn caviardage_par_detection_placee() {
    let octets = pdf_texte();
    let zones = extraire_zones(&octets, None).unwrap();
    let corps = zone(&zones, "page:1/corps");
    let debut = corps.texte.find("06 11 22 33 44").unwrap();
    let d = Detection::dans_zone(corps, debut, debut + 14, Categorie::Tel, Source::Manuelle, 1.0, "test").unwrap();
    let demande = DemandeCaviardage {
        detections: vec![d.clone()],
        ..Default::default()
    };
    let sortie = caviarder(&octets, &demande, None).unwrap();
    let apres = extraire_zones(&sortie.octets, None).unwrap();
    let t = &zone(&apres, "page:1/corps").texte;
    assert!(!t.contains("06") && !t.contains("44"), "texte : {t}");
    assert!(t.contains("Jeanne Durand") && t.contains("Tel") && t.contains("voir Durandal."));
    assert_eq!(sortie.total_remplacements(), 1);
    // position fausse : erreur, pas de caviardage à côté
    let mut faux = d.clone();
    faux.debut += 1;
    faux.fin += 1;
    let demande = DemandeCaviardage {
        detections: vec![faux],
        ..Default::default()
    };
    assert!(matches!(caviarder(&octets, &demande, None), Err(Erreur::PositionInvalide { .. })));
}

#[test]
fn demande_sur_une_zone_inconnue() {
    let octets = pdf_texte();
    let mut demande = DemandeCaviardage::default();
    demande.actions.push(ActionSurZone {
        zone: IdZone::from("page:9/corps"),
        action: ActionZone::Couvrir,
    });
    assert!(matches!(caviarder(&octets, &demande, None), Err(Erreur::DemandeInvalide { .. })));
    let mut demande = DemandeCaviardage::default();
    demande.paves.push(PaveDemande {
        zone: None,
        page: Some(4),
        repere: Repere::PointsPdf,
        boite: Boite::nouvelle(0.0, 0.0, 10.0, 10.0),
    });
    assert!(matches!(caviarder(&octets, &demande, None), Err(Erreur::DemandeInvalide { .. })));
}

#[test]
fn un_pave_en_points_retire_le_texte_qu_il_couvre() {
    let octets = pdf_texte();
    let zones = extraire_zones(&octets, None).unwrap();
    let corps = zone(&zones, "page:1/corps");
    let b = corps
        .boites
        .iter()
        .find(|b| &corps.texte[b.debut..b.fin] == "habite")
        .unwrap()
        .quad
        .englobante();
    let mut demande = DemandeCaviardage::default();
    demande.paves.push(PaveDemande {
        zone: None,
        page: Some(1),
        repere: Repere::PointsPdf,
        boite: b,
    });
    let sortie = caviarder(&octets, &demande, None).unwrap();
    let t = zone(&extraire_zones(&sortie.octets, None).unwrap(), "page:1/corps").texte.clone();
    assert!(!t.contains("habite"), "texte : {t}");
    assert!(t.contains("Jeanne Durand") && t.contains("ici."));
}

#[test]
fn tout_en_image_sans_ocr_sur_une_page_de_texte() {
    let octets = pdf_texte();
    let mut demande = demande_valeurs(&[("Jeanne Durand", Categorie::Nom)]);
    demande.options.tout_en_image = true;
    demande.options.dpi = 100;
    let sortie = caviarder(&octets, &demande, None).unwrap();
    // la page comprise n'a pas d'image : ses pavés suffisent, rien n'est « non traité »
    assert!(sortie.parties_non_traitees.is_empty(), "{:?}", sortie.parties_non_traitees);
    assert!(sortie.avertissements.iter().any(|a| a.contains("remplacée par son image")));
    let zones = extraire_zones(&sortie.octets, None).unwrap();
    assert!(zone(&zones, "page:1/corps").texte.is_empty());
    assert!(zones.iter().any(|z| z.genre == GenreZone::Scan), "la page est devenue une image pleine page");
    // le pavé est noir à la place du nom, le reste de la ligne est clair
    let avant = extraire_zones(&octets, None).unwrap();
    let corps = zone(&avant, "page:1/corps");
    let b = corps
        .boites
        .iter()
        .find(|b| &corps.texte[b.debut..b.fin] == "Jeanne")
        .unwrap()
        .quad
        .englobante();
    let img = rendre_page(&sortie.octets, 1, 72.0).unwrap().to_luma8();
    let (x, y) = ((b.x + b.largeur / 2.0) as u32, (842.0 - (b.y + b.hauteur / 2.0)) as u32);
    assert!(img.get_pixel(x, y).0[0] < 40, "le nom est sous un pavé noir");
    assert!(img.get_pixel(300, 400).0[0] > 200, "le fond reste clair");
}

// ------------------------------------------------------------------------------------------------
// Annotations, champs, structure
// ------------------------------------------------------------------------------------------------

fn pdf_avec_annotations() -> Vec<u8> {
    let mut f = Fabrique::nouvelle();
    let page = f.page(TEXTE, dictionary! {}, dictionary! {});
    let note = f.doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "FreeText", "Rect" => vec![100.into(), 500.into(), 300.into(), 540.into()],
        "Contents" => Object::string_literal("Rappeler Jeanne Durand jeudi"), "T" => Object::string_literal("Dr Paul Rivet"),
    });
    let lien = f.doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![100.into(), 300.into(), 200.into(), 320.into()],
        "A" => dictionary! { "S" => "URI", "URI" => Object::string_literal("https://exemple.fr/aide") },
    });
    let champ = f.doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "Rect" => vec![100.into(), 200.into(), 300.into(), 220.into()],
        "T" => Object::string_literal("personne_confiance"), "V" => Object::string_literal("Jeanne Durand"),
    });
    f.doc
        .get_dictionary_mut(page)
        .unwrap()
        .set("Annots", vec![note.into(), lien.into(), champ.into()]);
    let signet = f.doc.add_object(dictionary! { "Title" => Object::string_literal("Dossier de Jeanne Durand") });
    let plan = f
        .doc
        .add_object(dictionary! { "Type" => "Outlines", "First" => signet, "Last" => signet, "Count" => 1 });
    let n = f.pages.len() as i64;
    f.doc.objects.insert(
        f.pages_id,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => f.pages.clone(), "Count" => n }),
    );
    let formulaire = dictionary! { "Fields" => vec![champ.into()] };
    let catalogue = f
        .doc
        .add_object(dictionary! { "Type" => "Catalog", "Pages" => f.pages_id, "Outlines" => plan, "AcroForm" => formulaire });
    f.doc.trailer.set("Root", catalogue);
    let mut out = Vec::new();
    f.doc.save_to(&mut out).unwrap();
    out
}

#[test]
fn annotations_champs_et_structure() {
    let octets = pdf_avec_annotations();
    let zones = extraire_zones(&octets, None).unwrap();
    let note = zone(&zones, "page:1/annot:1");
    assert_eq!(note.genre, GenreZone::Annotation);
    assert!(note.texte.contains("Rappeler Jeanne Durand jeudi") && note.texte.contains("Dr Paul Rivet"));
    assert_eq!(note.boites.len(), 1);
    assert_eq!(note.boites[0].quad.englobante(), Boite::nouvelle(100.0, 500.0, 200.0, 40.0));
    assert!(zone(&zones, "page:1/annot:2").texte.contains("https://exemple.fr/aide"));
    let champ = zone(&zones, "page:1/champ:3");
    assert_eq!(champ.genre, GenreZone::Champ);
    assert!(champ.texte.contains("Jeanne Durand") && champ.texte.contains("personne_confiance"));
    let structure = zone(&zones, "structure");
    assert_eq!(structure.genre, GenreZone::Structure);
    assert!(structure.texte.contains("Dossier de Jeanne Durand"));

    let sortie = caviarder(&octets, &demande_valeurs(&[("Jeanne Durand", Categorie::Nom)]), None).unwrap();
    assert!(!contient_octets(&sortie.octets, b"Jeanne"));
    let apres = extraire_zones(&sortie.octets, None).unwrap();
    // la note et le champ partent, le lien reste
    let ids: Vec<&str> = apres.iter().map(|z| z.id.as_str()).collect();
    assert!(ids.contains(&"page:1/annot:1"), "le lien est maintenant la première annotation : {ids:?}");
    assert!(zone(&apres, "page:1/annot:1").texte.contains("https://exemple.fr/aide"));
    assert!(!ids.iter().any(|i| i.contains("champ")), "{ids:?}");
    assert!(apres.iter().all(|z| !z.texte.contains("Jeanne")));
    let doc = Document::load_mem(&sortie.octets).unwrap();
    assert!(doc.catalog().unwrap().get(b"AcroForm").is_err(), "le formulaire vide est retiré");
    let genres: Vec<GenreZone> = sortie.remplacements.iter().map(|r| r.genre).collect();
    for g in [GenreZone::Corps, GenreZone::Annotation, GenreZone::Champ, GenreZone::Structure] {
        assert!(genres.contains(&g), "aucun remplacement compté pour {g:?} : {genres:?}");
    }
}

#[test]
fn une_detection_dans_une_annotation_la_retire() {
    let octets = pdf_avec_annotations();
    let zones = extraire_zones(&octets, None).unwrap();
    let note = zone(&zones, "page:1/annot:1");
    let debut = note.texte.find("Dr Paul Rivet").unwrap();
    let d = Detection::dans_zone(note, debut, debut + 13, Categorie::Nom, Source::Modele, 0.9, "test").unwrap();
    let demande = DemandeCaviardage {
        detections: vec![d],
        ..Default::default()
    };
    let sortie = caviarder(&octets, &demande, None).unwrap();
    assert!(!contient_octets(&sortie.octets, b"Paul Rivet"));
    assert!(!contient_octets(&sortie.octets, b"Rappeler"));
    // le corps n'est pas visé : il reste
    let apres = extraire_zones(&sortie.octets, None).unwrap();
    assert!(zone(&apres, "page:1/corps").texte.contains("Jeanne Durand"));
}

// ------------------------------------------------------------------------------------------------
// Fichiers refusés
// ------------------------------------------------------------------------------------------------

#[test]
fn fichier_qui_n_est_pas_un_pdf() {
    assert!(matches!(
        extraire_zones(b"PK\x03\x04 ceci est un zip", None),
        Err(Erreur::DocumentIllisible { .. })
    ));
    assert!(matches!(
        caviarder(b"bonjour", &DemandeCaviardage::default(), None),
        Err(Erreur::DocumentIllisible { .. })
    ));
    assert!(matches!(nombre_de_pages(b"%PDF-1.4\nrien"), Err(Erreur::DocumentIllisible { .. })));
}

#[test]
fn pdf_chiffre_refuse() {
    let mut f = Fabrique::nouvelle();
    f.page(TEXTE, dictionary! {}, dictionary! {});
    let chiffrement = f.doc.add_object(dictionary! {
        "Filter" => "Standard", "V" => 1, "R" => 2, "P" => -44,
        "O" => Object::string_literal(vec![7u8; 32]), "U" => Object::string_literal(vec![9u8; 32]),
    });
    f.doc.trailer.set("Encrypt", chiffrement);
    let octets = f.finir(None);
    assert_eq!(extraire_zones(&octets, None), Err(Erreur::DocumentChiffre));
    assert!(matches!(caviarder(&octets, &DemandeCaviardage::default(), None), Err(Erreur::DocumentChiffre)));
    assert_eq!(rendre_page(&octets, 1, 72.0).err(), Some(Erreur::DocumentChiffre));
}

// ------------------------------------------------------------------------------------------------
// Page non comprise
// ------------------------------------------------------------------------------------------------

fn pdf_police_sans_table() -> Vec<u8> {
    let mut f = Fabrique::nouvelle();
    let descendante = f.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "Mystere",
        "CIDSystemInfo" => dictionary! { "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Identity"), "Supplement" => 0 },
        "DW" => 600,
    });
    let composite = f.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "Mystere", "Encoding" => "Identity-H", "DescendantFonts" => vec![descendante.into()],
    });
    let mut polices = Dictionary::new();
    polices.set("F2", composite);
    f.page("BT /F2 12 Tf 72 720 Td <004A00650061006E> Tj ET", dictionary! {}, polices);
    f.finir(None)
}

#[test]
fn page_non_comprise_sans_ocr_est_illisible() {
    let octets = pdf_police_sans_table();
    let zones = extraire_zones(&octets, None).unwrap();
    let corps = zone(&zones, "page:1/corps");
    assert!(corps.texte.is_empty());
    match &corps.etat {
        EtatLecture::Illisible { raison } => {
            assert!(
                raison.contains("page non comprise") && raison.contains("ToUnicode") && raison.contains("OCR absent"),
                "raison : {raison}"
            )
        }
        autre => panic!("état attendu : illisible ; reçu : {autre:?}"),
    }
    // OCR en panne : illisible aussi, avec la raison
    let zones = extraire_zones(&octets, Some(&LecteurEnPanne)).unwrap();
    assert!(matches!(&zone(&zones, "page:1/corps").etat, EtatLecture::Illisible { raison } if raison.contains("moteur absent")));
    // caviardage sans OCR : la page devient une image, et le rapport dit qu'elle n'est pas relue
    let sortie = caviarder(&octets, &demande_valeurs(&[("Jeanne Durand", Categorie::Nom)]), None).unwrap();
    assert_eq!(sortie.parties_non_traitees.len(), 1);
    assert!(sortie.parties_non_traitees[0].contains("page 1") && sortie.parties_non_traitees[0].contains("OCR absent"));
    assert!(!contient_octets(&sortie.octets, b"Mystere"), "la police non comprise n'est plus dans la sortie");
    // l'utilisateur couvre la page : plus rien de non traité
    let mut demande = DemandeCaviardage::default();
    demande.actions.push(ActionSurZone {
        zone: IdZone::from("page:1/corps"),
        action: ActionZone::Couvrir,
    });
    let sortie = caviarder(&octets, &demande, None).unwrap();
    assert!(sortie.parties_non_traitees.is_empty());
    assert_eq!(sortie.actions_appliquees, demande.actions);
    let img = rendre_page(&sortie.octets, 1, 36.0).unwrap().to_luma8();
    assert!(img.get_pixel(100, 200).0[0] < 40, "la page est couverte");
}

#[test]
fn page_non_comprise_lue_par_l_ocr() {
    let octets = pdf_police_sans_table();
    // boîtes en pixels du rendu à 200 dpi : la page fait 1652 × 2338 pixels
    let lecteur = FauxLecteur {
        mots: vec![
            ("Jeanne", Boite::nouvelle(200.0, 300.0, 180.0, 40.0)),
            ("Durand", Boite::nouvelle(400.0, 300.0, 180.0, 40.0)),
            ("ici", Boite::nouvelle(600.0, 300.0, 60.0, 40.0)),
        ],
    };
    let zones = extraire_zones(&octets, Some(&lecteur)).unwrap();
    let corps = zone(&zones, "page:1/corps");
    assert_eq!(corps.etat, EtatLecture::Lue);
    assert_eq!(corps.origine, OrigineTexte::Ocr);
    assert_eq!(corps.texte, "Jeanne Durand ici");
    assert_eq!(corps.confiance, Some(95.0));
    // boîtes ramenées en points : 200 px à 200 dpi = 72 points ; y compté du bas
    let b = corps.boites[0].quad.englobante();
    assert_eq!(corps.boites[0].repere, Repere::PointsPdf);
    assert!((b.x - 72.0).abs() < 0.5 && (b.largeur - 64.8).abs() < 0.5, "{b:?}");
    assert!((b.y_max() - (842.0 - 108.0)).abs() < 1.0, "{b:?}");

    let sortie = caviarder(&octets, &demande_valeurs(&[("Jeanne Durand", Categorie::Nom)]), Some(&lecteur)).unwrap();
    assert!(sortie.parties_non_traitees.is_empty());
    assert_eq!(sortie.total_remplacements(), 1);
    let img = rendre_page(&sortie.octets, 1, 200.0).unwrap().to_luma8();
    assert!(
        img.get_pixel(290, 320).0[0] < 40 && img.get_pixel(490, 320).0[0] < 40,
        "les deux mots du nom sont noircis"
    );
    assert!(img.get_pixel(630, 320).0[0] > 200, "le mot voisin reste");
}

// ------------------------------------------------------------------------------------------------
// Images
// ------------------------------------------------------------------------------------------------

/// Une page avec une image grise claire de 400 × 200 pixels, dessinée sur 200 × 100 points.
fn pdf_avec_image() -> Vec<u8> {
    let mut f = Fabrique::nouvelle();
    let image = f.doc.add_object(Stream::new(
        dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 400, "Height" => 200, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 },
        vec![230u8; 400 * 200],
    ));
    let mut xobjets = Dictionary::new();
    xobjets.set("Im1", image);
    f.page(&format!("{TEXTE} q 200 0 0 100 100 400 cm /Im1 Do Q"), xobjets, dictionary! {});
    f.finir(None)
}

fn image_de_sortie(octets: &[u8]) -> GrayImage {
    let doc = Document::load_mem(octets).unwrap();
    let flux = doc
        .objects
        .values()
        .find_map(|o| match o {
            Object::Stream(s) if s.dict.get(b"Subtype").ok().and_then(|t| t.as_name().ok()) == Some(b"Image") => Some(s.clone()),
            _ => None,
        })
        .expect("la sortie garde une image");
    if flux.dict.get(b"Filter").ok().and_then(|f| f.as_name().ok()) == Some(b"DCTDecode") {
        image::load_from_memory_with_format(&flux.content, image::ImageFormat::Jpeg).unwrap().to_luma8()
    } else {
        let w = flux.dict.get(b"Width").unwrap().as_i64().unwrap() as u32;
        let h = flux.dict.get(b"Height").unwrap().as_i64().unwrap() as u32;
        GrayImage::from_raw(w, h, flux.decompressed_content().unwrap_or(flux.content.clone())).unwrap()
    }
}

fn mots_de_l_image() -> FauxLecteur {
    FauxLecteur {
        mots: vec![
            ("Jeanne", Boite::nouvelle(20.0, 50.0, 100.0, 30.0)),
            ("Durand", Boite::nouvelle(130.0, 50.0, 100.0, 30.0)),
            ("ici", Boite::nouvelle(250.0, 50.0, 40.0, 30.0)),
        ],
    }
}

#[test]
fn image_sans_ocr_est_illisible() {
    let octets = pdf_avec_image();
    let zones = extraire_zones(&octets, None).unwrap();
    let image = zones.iter().find(|z| z.genre == GenreZone::Image).expect("zone image");
    assert!(image.id.as_str().starts_with("page:1/image:"));
    assert!(matches!(&image.etat, EtatLecture::Illisible { raison } if raison.contains("OCR absent")));
    assert_eq!(zone(&zones, "page:1/corps").etat, EtatLecture::Lue);
    // sans OCR, le caviardage dit que l'image n'est pas lue
    let sortie = caviarder(&octets, &DemandeCaviardage::default(), None).unwrap();
    assert_eq!(sortie.parties_non_traitees.len(), 1);
    // l'utilisateur couvre l'image : elle devient un pavé d'un pixel noir
    let mut demande = DemandeCaviardage::default();
    demande.actions.push(ActionSurZone {
        zone: image.id.clone(),
        action: ActionZone::Couvrir,
    });
    let sortie = caviarder(&octets, &demande, None).unwrap();
    assert!(sortie.parties_non_traitees.is_empty());
    assert_eq!(sortie.actions_appliquees, demande.actions);
    let img = image_de_sortie(&sortie.octets);
    assert_eq!((img.width(), img.height(), img.get_pixel(0, 0).0[0]), (1, 1, 0));
    // l'utilisateur retire l'image : elle n'est plus dessinée
    demande.actions[0].action = ActionZone::Retirer;
    let sortie = caviarder(&octets, &demande, None).unwrap();
    let apres = extraire_zones(&sortie.octets, None).unwrap();
    assert!(apres.iter().all(|z| z.genre != GenreZone::Image));
    assert!(zone(&apres, "page:1/corps").texte.contains("Jeanne Durand"));
}

#[test]
fn image_lue_puis_noircie() {
    let octets = pdf_avec_image();
    let lecteur = mots_de_l_image();
    let zones = extraire_zones(&octets, Some(&lecteur)).unwrap();
    let image = zones.iter().find(|z| z.genre == GenreZone::Image).unwrap();
    assert_eq!(image.etat, EtatLecture::Lue);
    assert_eq!(image.origine, OrigineTexte::Ocr);
    assert_eq!(image.texte, "Jeanne Durand ici");
    assert_eq!(image.boites[0].repere, Repere::Pixels);
    assert_eq!(image.boites[0].page, Some(1));

    // valeur cherchée dans cette image seulement : le texte de la page reste
    let mut demande = DemandeCaviardage::default();
    demande.remplacements.push(noyau::RemplacementDemande {
        valeur: ValeurACaviarder::nouvelle(Categorie::Nom, "Jeanne Durand"),
        portee: noyau::PorteeValeur::Zones(vec![image.id.clone()]),
    });
    let sortie = caviarder(&octets, &demande, Some(&lecteur)).unwrap();
    assert!(sortie.parties_non_traitees.is_empty());
    let img = image_de_sortie(&sortie.octets);
    assert_eq!((img.width(), img.height()), (400, 200));
    assert!(
        img.get_pixel(70, 65).0[0] < 40 && img.get_pixel(180, 65).0[0] < 40,
        "le nom est noirci dans les pixels"
    );
    assert!(img.get_pixel(270, 65).0[0] > 200, "le mot voisin reste");
    assert!(img.get_pixel(350, 150).0[0] > 200);
    let apres = extraire_zones(&sortie.octets, Some(&lecteur)).unwrap();
    assert_eq!(apres.iter().find(|z| z.genre == GenreZone::Image).unwrap().texte, "ici");
    assert!(zone(&apres, "page:1/corps").texte.contains("Jeanne Durand"));
    assert_eq!(sortie.remplacements.len(), 1);
    assert_eq!((sortie.remplacements[0].genre, sortie.remplacements[0].nombre), (GenreZone::Image, 1));
}

#[test]
fn detection_placee_dans_une_image_et_pave_en_pixels() {
    let octets = pdf_avec_image();
    let lecteur = mots_de_l_image();
    let zones = extraire_zones(&octets, Some(&lecteur)).unwrap();
    let image = zones.iter().find(|z| z.genre == GenreZone::Image).unwrap();
    // « ici » : 3 lettres, placé par sa position
    let debut = image.texte.find("ici").unwrap();
    let d = Detection::dans_zone(image, debut, debut + 3, Categorie::Autre, Source::Manuelle, 1.0, "test").unwrap();
    let mut demande = DemandeCaviardage {
        detections: vec![d],
        ..Default::default()
    };
    demande.paves.push(PaveDemande {
        zone: Some(image.id.clone()),
        page: None,
        repere: Repere::Pixels,
        boite: Boite::nouvelle(300.0, 120.0, 60.0, 40.0),
    });
    let sortie = caviarder(&octets, &demande, Some(&lecteur)).unwrap();
    let img = image_de_sortie(&sortie.octets);
    assert!(img.get_pixel(270, 65).0[0] < 40, "le mot placé est noirci");
    assert!(img.get_pixel(330, 140).0[0] < 40, "le pavé demandé est noir");
    assert!(img.get_pixel(70, 65).0[0] > 200, "le reste de l'image est gardé");
}

#[test]
fn le_texte_caviarde_au_dessus_d_une_image_noircit_aussi_ses_pixels() {
    // scan avec couche de texte : le texte est écrit par-dessus l'image
    let mut f = Fabrique::nouvelle();
    let image = f.doc.add_object(Stream::new(
        dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 595, "Height" => 842, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 },
        vec![230u8; 595 * 842],
    ));
    let mut xobjets = Dictionary::new();
    xobjets.set("Im1", image);
    f.page(&format!("q 595 0 0 842 0 0 cm /Im1 Do Q {TEXTE}"), xobjets, dictionary! {});
    let octets = f.finir(None);
    let avant = extraire_zones(&octets, None).unwrap();
    assert!(avant.iter().any(|z| z.genre == GenreZone::Scan), "une image pleine page est un scan");
    let corps = zone(&avant, "page:1/corps");
    let b = corps
        .boites
        .iter()
        .find(|b| &corps.texte[b.debut..b.fin] == "Jeanne")
        .unwrap()
        .quad
        .englobante();
    let sortie = caviarder(&octets, &demande_valeurs(&[("Jeanne Durand", Categorie::Nom)]), None).unwrap();
    let img = image_de_sortie(&sortie.octets);
    let (x, y) = ((b.x + b.largeur / 2.0) as u32, (842.0 - (b.y + b.hauteur / 2.0)) as u32);
    assert!(img.get_pixel(x, y).0[0] < 40, "les pixels sous le nom sont noirs");
    assert!(img.get_pixel(300, 600).0[0] > 200);
}

#[test]
fn image_de_format_non_gere_rend_la_page_non_comprise() {
    let mut f = Fabrique::nouvelle();
    let image = f.doc.add_object(Stream::new(
        dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 400, "Height" => 200, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 1, "Filter" => "CCITTFaxDecode" },
        vec![0u8; 64],
    ));
    let mut xobjets = Dictionary::new();
    xobjets.set("Im1", image);
    f.page(&format!("{TEXTE} q 200 0 0 100 100 400 cm /Im1 Do Q"), xobjets, dictionary! {});
    let octets = f.finir(None);
    let zones = extraire_zones(&octets, None).unwrap();
    assert!(
        matches!(&zone(&zones, "page:1/corps").etat, EtatLecture::Illisible { raison } if raison.contains("format non géré") && raison.contains("CCITTFaxDecode"))
    );
}

// ------------------------------------------------------------------------------------------------
// Rendu
// ------------------------------------------------------------------------------------------------

#[test]
fn rendu_d_une_page() {
    let octets = pdf_texte();
    let img = rendre_page(&octets, 1, 72.0).unwrap();
    assert_eq!((img.width(), img.height()), (595, 842));
    let gris = img.to_luma8();
    assert!(gris.pixels().any(|p| p.0[0] < 100), "le texte est dessiné");
    assert!(gris.get_pixel(5, 5).0[0] > 250, "le fond est blanc");
    assert!(matches!(rendre_page(&octets, 2, 72.0), Err(Erreur::DemandeInvalide { .. })));
    assert!(matches!(rendre_page(&octets, 0, 72.0), Err(Erreur::DemandeInvalide { .. })));
    assert!(matches!(rendre_page(&octets, 1, 0.0), Err(Erreur::DemandeInvalide { .. })));
}

// ------------------------------------------------------------------------------------------------
// Révisions
// ------------------------------------------------------------------------------------------------

#[test]
fn une_ancienne_revision_ne_reste_pas_dans_la_sortie() {
    // révision 1 : un objet orphelin qui porte un nom ; le fichier réécrit ne le garde pas
    let mut f = Fabrique::nouvelle();
    f.page(TEXTE, dictionary! {}, dictionary! {});
    f.doc.add_object(Stream::new(
        dictionary! {},
        Content { operations: vec![] }
            .encode()
            .unwrap()
            .into_iter()
            .chain(b"% Ancien texte : Octave Brisson".iter().copied())
            .collect(),
    ));
    let octets = f.finir(None);
    assert!(contient_octets(&octets, b"Octave Brisson"));
    let sortie = caviarder(&octets, &DemandeCaviardage::default(), None).unwrap();
    assert!(!contient_octets(&sortie.octets, b"Octave Brisson"));
}

// ------------------------------------------------------------------------------------------------
// Corpus du laboratoire (sauté s'il est absent)
// ------------------------------------------------------------------------------------------------

fn labo() -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../anonymiseur-lab");
    p.join("corpus/verite.json").exists().then_some(p)
}

/// Lettres et chiffres en minuscules, sans accents.
fn compact(s: &str) -> String {
    noyau::texte::plier(s).chars().filter(|c| c.is_alphanumeric()).collect()
}

#[test]
fn corpus_pdf_texte_avec_la_liste_de_la_verite() {
    let Some(labo) = labo() else {
        eprintln!("corpus absent : test sauté");
        return;
    };
    let json = std::fs::read_to_string(labo.join("corpus/verite.json")).unwrap();
    for (nom, pages) in [("facture.pdf", 1), ("jugement.pdf", 2), ("dossier-medical.pdf", 1)] {
        let octets = std::fs::read(labo.join("corpus").join(nom)).unwrap();
        assert_eq!(nombre_de_pages(&octets).unwrap(), pages);
        let verite = noyau::verite::lire_verite(&json, nom).unwrap();
        let avant = extraire_zones(&octets, None).unwrap();
        assert!(avant.iter().all(|z| z.est_lue()), "{nom} : toutes les zones sont lues");
        let tout_avant: String = avant.iter().map(|z| compact(&z.texte)).collect::<Vec<_>>().join("|");
        // chaque donnée de la vérité est dans le texte extrait, sous sa forme principale ou sous une variante
        for d in &verite.donnees {
            let present = std::iter::once(&d.valeur).chain(&d.variantes).any(|f| tout_avant.contains(&compact(f)));
            assert!(present, "{nom} : « {} » absent du texte extrait", d.valeur);
        }
        let mut table = TableJetons::nouvelle();
        let demande = DemandeCaviardage::depuis_valeurs(verite.valeurs(), &mut table);
        let sortie = caviarder(&octets, &demande, None).unwrap();
        assert!(sortie.parties_non_traitees.is_empty(), "{nom} : {:?}", sortie.parties_non_traitees);
        let apres = extraire_zones(&sortie.octets, None).unwrap();
        assert!(
            apres
                .iter()
                .all(|z| !matches!(z.genre, GenreZone::Metadonnee | GenreZone::Annotation | GenreZone::Champ)),
            "{nom} : métadonnées, annotations et champs retirés"
        );
        let tout_apres: String = apres.iter().map(|z| compact(&z.texte)).collect::<Vec<_>>().join("|");
        for d in &verite.donnees {
            for forme in std::iter::once(&d.valeur).chain(&d.variantes) {
                assert!(!tout_apres.contains(&compact(forme)), "{nom} : « {forme} » reste dans la sortie");
            }
        }
        for l in &verite.leurres {
            assert!(tout_apres.contains(&compact(&l.valeur)), "{nom} : le leurre « {} » a disparu", l.valeur);
        }
    }
}

#[test]
fn corpus_scan_avec_tesseract() {
    let Some(labo) = labo() else {
        eprintln!("corpus absent : test sauté");
        return;
    };
    // Lecteur du produit. Sans la fonction Cargo `tesseract` de la crate `ocr`, le test est sauté.
    let lecteur = match ocr::Tesseract::nouveau(ocr::OptionsOcr::default()) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("test sauté : {e}");
            return;
        }
    };
    let json = std::fs::read_to_string(labo.join("corpus/verite.json")).unwrap();
    let nom = "bulletin-paie-scan.pdf";
    let octets = std::fs::read(labo.join("corpus").join(nom)).unwrap();
    let verite = noyau::verite::lire_verite(&json, nom).unwrap();
    let avant = extraire_zones(&octets, Some(&lecteur)).unwrap();
    let scan = avant.iter().find(|z| z.genre == GenreZone::Scan).expect("zone scan");
    assert_eq!(scan.etat, EtatLecture::Lue);
    assert!(scan.confiance.unwrap() > 60.0);
    let lu = compact(&scan.texte);
    for d in &verite.donnees {
        assert!(lu.contains(&compact(&d.valeur)), "« {} » n'est pas lu sur le scan", d.valeur);
    }
    let mut table = TableJetons::nouvelle();
    let demande = DemandeCaviardage::depuis_valeurs(verite.valeurs(), &mut table);
    let sortie = caviarder(&octets, &demande, Some(&lecteur)).unwrap();
    assert!(sortie.parties_non_traitees.is_empty());
    let apres = extraire_zones(&sortie.octets, Some(&lecteur)).unwrap();
    let relu = compact(&apres.iter().find(|z| z.genre == GenreZone::Scan).expect("zone scan").texte);
    for d in &verite.donnees {
        assert!(!relu.contains(&compact(&d.valeur)), "« {} » reste lisible sur le scan", d.valeur);
    }
    for l in &verite.leurres {
        assert!(relu.contains(&compact(&l.valeur)), "le leurre « {} » a disparu du scan", l.valeur);
    }
    // sans OCR : la zone est illisible, jamais « lue et vide »
    let sans = extraire_zones(&octets, None).unwrap();
    assert!(matches!(
        &sans.iter().find(|z| z.genre == GenreZone::Scan).unwrap().etat,
        EtatLecture::Illisible { .. }
    ));
}

#[test]
fn une_lecture_ocr_peu_sure_n_est_pas_un_succes() {
    /// Lit des mots avec une confiance basse, comme sur une page tournée.
    struct LecteurPerdu;
    impl LecteurOcr for LecteurPerdu {
        fn nom(&self) -> &str {
            "lecteur perdu"
        }
        fn lire(&self, image: &DynamicImage) -> Resultat<LectureImage> {
            Ok(LectureImage {
                largeur: image.width(),
                hauteur: image.height(),
                mots: vec![MotLu {
                    texte: "|||".into(),
                    quad: Boite::nouvelle(10.0, 10.0, 30.0, 10.0).into(),
                    confiance: Some(21.0),
                    bloc: 0,
                    ligne: 0,
                }],
                orientation: Orientation::Deg0,
                inclinaison_degres: 0.0,
            })
        }
    }
    let octets = pdf_avec_image();
    let zones = extraire_zones(&octets, Some(&LecteurPerdu)).unwrap();
    let image = zones.iter().find(|z| z.genre == GenreZone::Image).unwrap();
    assert!(
        matches!(&image.etat, EtatLecture::Illisible { raison } if raison.contains("peu sûre")),
        "{:?}",
        image.etat
    );
    assert!(image.texte.is_empty());
    let sortie = caviarder(&octets, &demande_valeurs(&[("Jeanne Durand", Categorie::Nom)]), Some(&LecteurPerdu)).unwrap();
    assert_eq!(sortie.parties_non_traitees.len(), 1, "{:?}", sortie.parties_non_traitees);
    assert!(sortie.parties_non_traitees[0].contains("peu sûre"));
}

// ------------------------------------------------------------------------------------------------
// Rectangle dessiné par l'utilisateur
// ------------------------------------------------------------------------------------------------

fn demande_rectangle(page: u32, x: f64, y: f64, l: f64, h: f64) -> DemandeCaviardage {
    let mut d = DemandeCaviardage::default();
    d.paves.push(PaveDemande {
        zone: None,
        page: Some(page),
        repere: Repere::PointsPdf,
        boite: Boite::nouvelle(x, y, l, h),
    });
    d
}

/// Part de pixels noirs d'une zone de la page 1, en points depuis le bas à gauche (page A4 droite).
fn part_noire(octets: &[u8], x: f64, y: f64, l: f64, h: f64) -> f64 {
    let img = rendre_page(octets, 1, 72.0).unwrap().to_luma8();
    let (mut noirs, mut total) = (0u32, 0u32);
    for py in (842.0 - y - h) as u32..(842.0 - y) as u32 {
        for px in x as u32..(x + l) as u32 {
            total += 1;
            noirs += (img.get_pixel(px, py).0[0] < 60) as u32;
        }
    }
    noirs as f64 / total as f64
}

/// Tous les flux de contenu du fichier, décompressés.
fn contenus(octets: &[u8]) -> String {
    let doc = Document::load_mem(octets).unwrap();
    doc.objects
        .values()
        .filter_map(|o| o.as_stream().ok())
        .map(|s| String::from_utf8_lossy(&s.decompressed_content().unwrap_or_else(|_| s.content.clone())).to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

const SIGNATURE: &str = " q 1.5 w 317 207 m 340 260 360 190 391.5 233 c 410 250 l 430 215 l 455 241 l S Q";

#[test]
fn un_rectangle_sur_une_signature_en_traces_la_retire_du_fichier() {
    let mut f = Fabrique::nouvelle();
    f.page(&format!("{TEXTE}{SIGNATURE}"), dictionary! {}, dictionary! {});
    let octets = f.finir(None);
    assert!(contenus(&octets).contains("391.5"));
    let sortie = caviarder(&octets, &demande_rectangle(1, 300.0, 180.0, 180.0, 90.0), None).unwrap();
    assert!(!contenus(&sortie.octets).contains("391.5"), "le tracé n'est plus sous le noir");
    assert!(part_noire(&sortie.octets, 303.0, 183.0, 174.0, 84.0) > 0.999);
    assert!(sortie.parties_non_traitees.is_empty(), "{:?}", sortie.parties_non_traitees);
    assert!(sortie.avertissements.iter().any(|a| a.contains("un rectangle couvre un dessin")));
}

#[test]
fn un_rectangle_loin_des_dessins_garde_le_texte_de_la_page() {
    // cadre, lignes de tableau et signature hors du rectangle
    let mut f = Fabrique::nouvelle();
    f.page(&format!("{TEXTE}{SIGNATURE} 50 50 495 742 re S 60 500 m 500 500 l S"), dictionary! {}, dictionary! {});
    let octets = f.finir(None);
    let sortie = caviarder(&octets, &demande_rectangle(1, 100.0, 480.0, 60.0, 40.0), None).unwrap();
    assert!(zone(&extraire_zones(&sortie.octets, None).unwrap(), "page:1/corps").texte.contains("habite ici"));
    assert!(part_noire(&sortie.octets, 103.0, 483.0, 54.0, 34.0) > 0.999);
}

#[test]
fn un_rectangle_retire_l_annotation_dessinee_par_dessus() {
    let mut f = Fabrique::nouvelle();
    let aspect = f.doc.add_object(Stream::new(
        dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 100.into(), 40.into()] },
        b"1 0 0 rg 0 0 100 40 re f 12.75 7 m 80 30 l 90 5 l S".to_vec(),
    ));
    let annot = f.doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Stamp", "Rect" => vec![300.into(), 200.into(), 400.into(), 240.into()],
        "F" => 4, "AP" => dictionary! { "N" => aspect },
    });
    let page = f.page(TEXTE, dictionary! {}, dictionary! {});
    f.doc.get_dictionary_mut(page).unwrap().set("Annots", vec![annot.into()]);
    let octets = f.finir(None);
    let sortie = caviarder(&octets, &demande_rectangle(1, 320.0, 190.0, 100.0, 60.0), None).unwrap();
    assert!(!contenus(&sortie.octets).contains("12.75"));
    assert!(part_noire(&sortie.octets, 323.0, 193.0, 94.0, 54.0) > 0.999);
    assert!(sortie.parties_non_traitees.is_empty());
    assert!(zone(&extraire_zones(&sortie.octets, None).unwrap(), "page:1/corps").texte.contains("habite ici"));
}

#[test]
fn un_rectangle_sur_une_page_tournee_et_rognee_est_a_sa_place() {
    for tour in [90, 180, 270] {
        let mut f = Fabrique::nouvelle();
        let page = f.page(&format!("{TEXTE}{SIGNATURE}"), dictionary! {}, dictionary! {});
        let d = f.doc.get_dictionary_mut(page).unwrap();
        d.set("Rotate", tour);
        d.set("CropBox", vec![40.into(), 30.into(), 555.into(), 800.into()]);
        let octets = f.finir(None);
        // un sur la signature (page rendue en image), un sur le texte (réécriture fine)
        for (x, y, l, h) in [(300.0, 180.0, 180.0, 90.0), (70.0, 715.0, 90.0, 18.0)] {
            let sortie = caviarder(&octets, &demande_rectangle(1, x, y, l, h), None).unwrap();
            assert!(sortie.parties_non_traitees.is_empty(), "rotation {tour} : {:?}", sortie.parties_non_traitees);
        }
    }
}

#[test]
fn un_rectangle_retire_les_lettres_a_moitie_couvertes_et_les_miniatures() {
    let mut f = Fabrique::nouvelle();
    let miniature = f.doc.add_object(Stream::new(
        dictionary! { "Width" => 1, "Height" => 1, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 },
        b"miniature-secrete".to_vec(),
    ));
    let page = f.page("BT /F1 40 Tf 100 400 Td (AMW) Tj ET", dictionary! {}, dictionary! {});
    f.doc.get_dictionary_mut(page).unwrap().set("Thumb", miniature);
    let octets = f.finir(None);
    // « M » va de 126,7 à 160 : le rectangle en couvre 30 %, sans son centre
    let sortie = caviarder(&octets, &demande_rectangle(1, 150.0, 390.0, 9.0, 50.0), None).unwrap();
    let t = zone(&extraire_zones(&sortie.octets, None).unwrap(), "page:1/corps").texte.clone();
    assert!(t.contains('A') && t.contains('W') && !t.contains('M'), "texte : {t}");
    assert!(!contenus(&sortie.octets).contains("miniature-secrete"));
}
