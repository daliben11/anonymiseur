//! Tests du moteur : tri, export sans écrasement, règle de blocage.
//! Les tests de corpus sautent si le laboratoire `anonymiseur-lab` est absent.

use moteur::{Detecteur, Moteur, OptionsDetection};
use noyau::{ActionSurZone, ActionZone, DecisionExport, FormatDocument, GenreZone, OptionsCaviardage, RaisonBlocage, RapportDocument, ResultatControle, Zone};
use std::path::{Path, PathBuf};

fn dossier_temporaire(nom: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("anonymiseur-test-{nom}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn labo() -> Option<PathBuf> {
    let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../anonymiseur-lab");
    d.join("corpus-pieges/originaux").is_dir().then_some(d)
}

fn moteur_regles_sans_ocr() -> Moteur {
    Moteur::nouveau(Detecteur::regles_seules(OptionsDetection::default()), None, OptionsCaviardage::default())
}

#[test]
fn tri_des_chemins() {
    let d = dossier_temporaire("tri");
    std::fs::create_dir_all(d.join("sous/plus")).unwrap();
    std::fs::create_dir_all(d.join("sortie")).unwrap();
    for f in [
        "b.DOCX",
        "a.pdf",
        "c.txt",
        ".cache.pdf",
        "~$b.docx",
        "sous/plus/d.pdf",
        "sortie/a.pdf",
        "a.anonymise.pdf",
        "b.Anonymise-2.DOCX",
    ] {
        std::fs::write(d.join(f), b"x").unwrap();
    }
    let tri = moteur::trier(&[d.clone(), d.join("a.pdf")], &[d.join("sortie")]).unwrap();
    let noms: Vec<String> = tri.retenus.iter().map(|p| p.strip_prefix(&d).unwrap().display().to_string()).collect();
    assert_eq!(noms, vec!["a.pdf", "b.DOCX", "sous/plus/d.pdf"]);
    // c.txt : autre format ; a.pdf donné deux fois : doublon ; 2 sorties de l'outil
    assert_eq!(tri.ignores.len(), 4);
    assert_eq!(tri.ignores.iter().filter(|(p, r)| moteur::est_une_sortie(p) && r.contains("sortie de l'outil")).count(), 2);
    // une sortie donnée seule n'est pas reprise non plus
    let seul = moteur::trier(&[d.join("a.anonymise.pdf")], &[]).unwrap();
    assert!(seul.retenus.is_empty() && seul.ignores.len() == 1);
    assert!(tri.ignores.iter().any(|(p, r)| p.ends_with("c.txt") && r.contains("format")));
    assert!(tri.ignores.iter().any(|(p, r)| p.ends_with("a.pdf") && r.contains("doublon")));
    assert!(moteur::trier(&[d.join("absent.pdf")], &[]).is_err());
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn ecriture_sans_ecrasement() {
    let d = dossier_temporaire("ecriture");
    let a = moteur::ecrire_sans_ecraser(&d, "doc.pdf", b"un").unwrap();
    let b = moteur::ecrire_sans_ecraser(&d, "doc.pdf", b"deux").unwrap();
    let c = moteur::ecrire_sans_ecraser(&d, "doc.pdf", b"trois").unwrap();
    assert_eq!(
        (
            a.file_name().unwrap().to_str(),
            b.file_name().unwrap().to_str(),
            c.file_name().unwrap().to_str()
        ),
        (Some("doc.pdf"), Some("doc-2.pdf"), Some("doc-3.pdf"))
    );
    assert_eq!(std::fs::read(&a).unwrap(), b"un");
    assert_eq!(std::fs::read(&b).unwrap(), b"deux");
    std::fs::remove_dir_all(&d).unwrap();
}

fn document(zones: &[Zone], controle: Option<ResultatControle>) -> moteur::DocumentTraite {
    moteur::DocumentTraite {
        rapport: RapportDocument::construire("entree/doc.docx", FormatDocument::Docx, zones, vec![], None, controle),
        octets: b"sortie".to_vec(),
        table: Default::default(),
        durees: Default::default(),
    }
}

fn controle_propre() -> ResultatControle {
    ResultatControle {
        rendu_ocr_fait: true,
        ..Default::default()
    }
}

#[test]
fn un_document_bloque_n_est_pas_ecrit() {
    let d = dossier_temporaire("blocage");
    let sortie = d.join("sortie");
    // 1. zone non lue
    let zones = vec![
        Zone::lue("corps", GenreZone::Corps, "texte"),
        Zone::non_prise_en_charge("word/embeddings/c.xlsx", GenreZone::ObjetIncorpore, "classeur"),
    ];
    let mut doc = document(&zones, Some(controle_propre()));
    assert!(doc.rapport.est_bloque());
    assert!(matches!(moteur::exporter(&mut doc, &sortie), Err(noyau::Erreur::Export { .. })));
    // 2. contrôle absent
    let mut doc = document(&zones[..1], None);
    assert!(moteur::exporter(&mut doc, &sortie).is_err());
    // 3. le contrôle retrouve une valeur
    let mut c = controle_propre();
    c.fuites.push(noyau::Fuite {
        categorie: None,
        valeur: "x".into(),
        lecture: noyau::LectureControle::Octets,
        emplacement: "corps".into(),
        approchee: false,
    });
    let mut doc = document(&zones[..1], Some(c));
    assert!(moteur::exporter(&mut doc, &sortie).is_err());
    assert!(!sortie.exists(), "aucun fichier ni dossier n'est créé pour un document bloqué");
    // 4. tout est lu et propre : le fichier est écrit, puis un second export ne l'écrase pas
    let mut doc = document(&zones[..1], Some(controle_propre()));
    let p1 = moteur::exporter(&mut doc, &sortie).unwrap();
    let p2 = moteur::exporter(&mut doc, &sortie).unwrap();
    assert_eq!(p1.file_name().unwrap(), "doc.anonymise.docx");
    assert_eq!(p2.file_name().unwrap(), "doc.anonymise-2.docx");
    assert_eq!(doc.rapport.sortie.as_deref(), Some(p2.to_str().unwrap()));
    std::fs::remove_dir_all(&d).unwrap();
}

/// Critère de l'étape 4 : le classeur incorporé et l'altChunk donnent « bloqué ».
#[test]
fn pieges_classeur_et_altchunk_bloques() {
    let Some(labo) = labo() else {
        eprintln!("laboratoire absent : test sauté");
        return;
    };
    let moteur = moteur_regles_sans_ocr();
    for (nom, attendues) in [("classeur-incorpore.docx", 1usize), ("altchunk-html.docx", 2)] {
        let chemin = labo.join("corpus-pieges/originaux").join(nom);
        let analyse = moteur.analyser(&chemin).unwrap();
        let incorpores: Vec<&Zone> = analyse.zones_non_lues().filter(|z| z.genre == GenreZone::ObjetIncorpore).collect();
        assert_eq!(incorpores.len(), attendues, "{nom}");
        let mut doc = moteur.traiter_analyse(&analyse, &[]).unwrap();
        let DecisionExport::Bloque { raisons } = &doc.rapport.decision else {
            panic!("{nom} doit être bloqué")
        };
        for z in &incorpores {
            assert!(
                raisons.iter().any(|r| matches!(r, RaisonBlocage::ZoneNonLue { zone, .. } if zone == &z.id)),
                "{nom} : {}",
                z.id
            );
        }
        let d = dossier_temporaire("pieges");
        assert!(moteur::exporter(&mut doc, &d.join("s")).is_err());
        assert!(!d.join("s").exists());
        // L'utilisateur retire chaque objet incorporé : ces zones ne bloquent plus, et elles ne sont plus dans la sortie.
        let actions: Vec<ActionSurZone> = incorpores
            .iter()
            .map(|z| ActionSurZone {
                zone: z.id.clone(),
                action: ActionZone::Retirer,
            })
            .collect();
        let doc = moteur.traiter_analyse(&analyse, &actions).unwrap();
        assert!(!doc.rapport.decision.raisons().iter().any(|r| matches!(
            r,
            RaisonBlocage::ZoneNonLue {
                genre: GenreZone::ObjetIncorpore,
                ..
            }
        )));
        let apres = docx::extraire_zones(&doc.octets, None).unwrap();
        assert!(apres.iter().all(|z| z.genre != GenreZone::ObjetIncorpore), "{nom}");
        // Sans OCR, les images restent des zones illisibles : le document reste bloqué pour cette raison.
        if analyse.zones.iter().any(|z| z.genre == GenreZone::Image) {
            assert!(doc.rapport.est_bloque());
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}

/// Le contrôle de sortie doit voir les valeurs d'un fichier non traité (témoin).
#[test]
fn le_controle_voit_les_valeurs_d_un_original() {
    let Some(labo) = labo() else {
        eprintln!("laboratoire absent : test sauté");
        return;
    };
    let json = std::fs::read_to_string(labo.join("corpus/verite.json")).unwrap();
    let ocr = moteur::lecteur_ocr_du_produit().ok();
    for nom in ["contrat-travail.docx", "courrier-rh.docx", "dossier-medical.pdf", "facture.pdf", "jugement.pdf"] {
        let octets = std::fs::read(labo.join("corpus").join(nom)).unwrap();
        let valeurs = noyau::verite::lire_valeurs(&json, nom).unwrap();
        let format = FormatDocument::depuis_chemin(Path::new(nom)).unwrap();
        let c = controle::controler(&octets, format, &valeurs, ocr.as_deref()).unwrap();
        let vues: std::collections::HashSet<&str> = c.fuites.iter().map(|f| f.valeur.as_str()).collect();
        eprintln!("contrôle sur l'original {nom} : {} valeur(s) distincte(s) vue(s) sur {}", vues.len(), valeurs.len());
        assert!(!vues.is_empty(), "{nom}");
        assert_eq!(c.rendu_ocr_fait, ocr.is_some());
    }
}

#[test]
fn noms_de_sortie() {
    assert_eq!(moteur::nom_de_sortie("facture.pdf"), "facture.anonymise.pdf");
    assert_eq!(moteur::nom_de_sortie("Contrat de travail.DOCX"), "Contrat de travail.anonymise.DOCX");
    assert_eq!(moteur::nom_de_sortie("a.b.c.docx"), "a.b.c.anonymise.docx");
    assert_eq!(moteur::nom_de_sortie("sans-extension"), "sans-extension.anonymise");
    for oui in ["facture.anonymise.pdf", "d/x.ANONYMISE.docx", "facture.anonymise-2.pdf", "a.anonymise-17.docx"] {
        assert!(moteur::est_une_sortie(Path::new(oui)), "{oui}");
    }
    for non in ["facture.pdf", "anonymise.pdf", "facture-anonymise.pdf", "facture.anonymise-b.pdf", "facture.anonymise.v2.pdf", "note-2.pdf"] {
        assert!(!moteur::est_une_sortie(Path::new(non)), "{non}");
    }
}

/// Faux lecteur OCR : ne lit aucun mot. Suffit pour un document sans image.
struct OcrVide;

impl moteur::LecteurOcr for OcrVide {
    fn nom(&self) -> &str {
        "ocr vide (test)"
    }
    fn lire(&self, image: &ocr::DynamicImage) -> noyau::Resultat<noyau::LectureImage> {
        Ok(noyau::LectureImage {
            largeur: image.width(),
            hauteur: image.height(),
            mots: Vec::new(),
            orientation: Default::default(),
            inclinaison_degres: 0.0,
        })
    }
    fn juger(&self, _l: &noyau::LectureImage, _i: &ocr::DynamicImage, _p: bool) -> Result<(), String> {
        Ok(())
    }
}

/// Un DOCX minimal d'un paragraphe par ligne de `lignes`.
fn docx_minimal(lignes: &[&str]) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    let mut partie = |nom: &str, contenu: &str| {
        z.start_file(nom, o).unwrap();
        z.write_all(contenu.as_bytes()).unwrap();
    };
    partie(
        "[Content_Types].xml",
        r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/></Types>"#,
    );
    partie(
        "_rels/.rels",
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#,
    );
    partie(
        "docProps/core.xml",
        r#"<?xml version="1.0" encoding="UTF-8"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Lettre de suivi</dc:title></cp:coreProperties>"#,
    );
    let paragraphes: String = lignes.iter().map(|l| format!("<w:p><w:r><w:t xml:space=\"preserve\">{l}</w:t></w:r></w:p>")).collect();
    partie(
        "word/document.xml",
        &format!(r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{paragraphes}</w:body></w:document>"#),
    );
    z.finish().unwrap().into_inner()
}

fn texte_de(octets: &[u8]) -> String {
    docx::extraire_zones(octets, None).unwrap().iter().map(|z| z.texte.clone()).collect::<Vec<_>>().join("\n")
}

const LIGNES: [&str; 4] = [
    "Madame Camille Durand, téléphone 06 12 34 56 78, a signé le contrat n° 2026-0457 le 14 mars 2026.",
    "Le montant est de 1 250,00 euros. Le projet Atlas reste en cours.",
    "Contact : camille.durand@exemple.fr. Madame Camille Durand confirme.",
    "Le chauffage est de la marque Zephyrine.",
];

fn moteur_de_test() -> Moteur {
    Moteur::nouveau(Detecteur::regles_seules(OptionsDetection::default()), Some(Box::new(OcrVide)), OptionsCaviardage::default())
}

/// API en deux temps : analyser, revoir (décocher, ajouter), produire, exporter.
#[test]
fn api_en_deux_temps() {
    use moteur::{Reglages, Selection};
    use noyau::Categorie;
    let d = dossier_temporaire("deux-temps");
    let chemin = d.join("lettre.docx");
    std::fs::write(&chemin, docx_minimal(&LIGNES)).unwrap();
    let moteur = moteur_de_test();

    // TEMPS 1 : profil Masquage par défaut. La référence est prise, la date et le montant non.
    let analyse = moteur.analyser(&chemin).unwrap();
    let categories: Vec<Categorie> = analyse.detections.iter().map(|x| x.categorie).collect();
    for c in [Categorie::Nom, Categorie::Tel, Categorie::Email, Categorie::Reference] {
        assert!(categories.contains(&c), "{c} attendu dans {categories:?}");
    }
    assert!(!categories.contains(&Categorie::Date) && !categories.contains(&Categorie::Montant));
    // la vue JSON porte les positions UTF-16 et la clé de regroupement
    let vue = analyse.vue();
    assert_eq!(vue.detections.len(), analyse.detections.len());
    let v = vue.detections.iter().find(|v| v.detection.categorie == Categorie::Tel).unwrap();
    let zone = analyse.zone(&v.detection.zone).unwrap();
    let utf16: Vec<u16> = zone.texte.encode_utf16().collect();
    assert_eq!(String::from_utf16(&utf16[v.debut_utf16..v.fin_utf16]).unwrap(), v.detection.valeur);
    assert!(v.cle.starts_with("TEL:"));
    let json = serde_json::to_string(&vue).unwrap();
    assert!(json.contains("debut_utf16") && json.contains("\"libelle\""));
    // l'analyse elle-même se sérialise, sans les octets du fichier
    let relue: moteur::Analyse = serde_json::from_str(&serde_json::to_string(&analyse).unwrap()).unwrap();
    assert!(relue.octets.is_empty() && relue.detections == analyse.detections);

    // REVUE : l'utilisateur décoche le téléphone, ajoute « Zephyrine » à sa position et « projet Atlas » partout.
    let mut selection = Selection::tout(&analyse);
    let tel = analyse.detections.iter().find(|x| x.categorie == Categorie::Tel).unwrap();
    assert_eq!(selection.decocher_valeur(tel.categorie, &tel.valeur), 1);
    let z = analyse.zones.iter().find(|z| z.texte.contains("Zephyrine")).unwrap();
    let debut = z.texte.find("Zephyrine").unwrap();
    let manuelle = analyse.detection_manuelle(&z.id, debut, debut + "Zephyrine".len(), Categorie::Autre).unwrap();
    assert!(selection.ajouter_detection(manuelle.clone()));
    assert!(!selection.ajouter_detection(manuelle), "pas deux fois");
    assert!(selection.ajouter_valeur("projet Atlas", Categorie::Autre));
    assert!(analyse.detection_manuelle(&z.id, 0, 99_999, Categorie::Autre).is_err());
    // la sélection passe par le JSON, comme entre l'interface et le moteur
    let selection: Selection = serde_json::from_str(&serde_json::to_string(&selection).unwrap()).unwrap();

    // TEMPS 2 : à partir du fichier, puis à partir de l'analyse gardée : même sortie.
    let mut doc = moteur.produire(&chemin, &selection, &Reglages::default()).unwrap();
    let doc2 = moteur.produire_analyse(&analyse, &selection, &Reglages::default()).unwrap();
    assert_eq!(texte_de(&doc.octets), texte_de(&doc2.octets));
    let apres = texte_de(&doc.octets);
    for retire in ["Camille", "Durand", "2026-0457", "camille.durand", "Zephyrine", "projet Atlas"] {
        assert!(!apres.contains(retire), "« {retire} » doit être retiré : {apres}");
    }
    for garde in ["06 12 34 56 78", "14 mars 2026", "1 250,00"] {
        assert!(apres.contains(garde), "« {garde} » doit rester : {apres}");
    }
    // le contrôle a tourné, il est propre : l'export est autorisé
    let c = doc.rapport.controle.as_ref().unwrap();
    assert!(c.rendu_ocr_fait && c.fuites.is_empty(), "{c:?}");
    assert!(!doc.rapport.est_bloque(), "{:?}", doc.rapport.decision);
    let ecrit = moteur::exporter(&mut doc, &d).unwrap();
    assert_eq!(ecrit.file_name().unwrap(), "lettre.anonymise.docx");
    assert!(chemin.exists());
    // un second tri du dossier ne reprend pas la sortie
    let tri = moteur::trier(&[d.clone()], &[]).unwrap();
    assert_eq!(tri.retenus, vec![chemin.clone()]);

    // une détection qui ne retrouve pas son texte est refusée
    let mut fausse = Selection::tout(&analyse);
    fausse.detections[0].debut += 1;
    assert!(moteur.produire(&chemin, &fausse, &Reglages::default()).is_err());
    std::fs::remove_dir_all(&d).unwrap();
}

/// Profil strict, catégories décochées, termes à caviarder et à garder.
#[test]
fn profils_categories_et_termes() {
    use moteur::{Profil, Reglages};
    use noyau::Categorie;
    let d = dossier_temporaire("profils");
    let chemin = d.join("lettre.docx");
    std::fs::write(&chemin, docx_minimal(&LIGNES)).unwrap();
    let moteur = moteur_de_test();
    let sortie = |r: &Reglages| {
        let a = moteur.analyser_avec(&chemin, r).unwrap();
        let doc = moteur.produire_analyse(&a, &moteur::Selection::tout(&a), r).unwrap();
        assert!(!doc.rapport.est_bloque(), "{:?}", doc.rapport.decision);
        texte_de(&doc.octets)
    };
    // strict : la date et le montant partent aussi
    let strict = sortie(&Reglages::pour_profil(Profil::AnonymisationStricte));
    assert!(!strict.contains("14 mars 2026") && !strict.contains("1 250,00"), "{strict}");
    // références décochées : le numéro de contrat reste
    let mut r = Reglages::default();
    r.categories.decocher(Categorie::Reference);
    let sans_ref = sortie(&r);
    assert!(sans_ref.contains("2026-0457") && !sans_ref.contains("06 12 34 56 78"), "{sans_ref}");
    // terme à caviarder et terme à garder
    let mut r = Reglages::default();
    r.termes.ajouter_a_caviarder("Zephyrine");
    r.termes.ajouter_a_garder("06 12 34 56 78");
    let t = sortie(&r);
    assert!(!t.contains("Zephyrine") && t.contains("06 12 34 56 78"), "{t}");
    // redétecter sans relire le fichier
    let a = moteur.analyser(&chemin).unwrap();
    let b = moteur.redetecter(&a, &Reglages::pour_profil(Profil::AnonymisationStricte)).unwrap();
    assert!(b.detections.len() > a.detections.len());
    std::fs::remove_dir_all(&d).unwrap();
}

/// Une valeur que le caviardage laisse dans le fichier est vue par le contrôle : l'export est bloqué.
#[test]
fn une_fuite_vue_par_le_controle_bloque() {
    use noyau::{DemandeCaviardage, RaisonBlocage, TableJetons};
    let d = dossier_temporaire("fuite");
    let chemin = d.join("lettre.docx");
    std::fs::write(&chemin, docx_minimal(&LIGNES)).unwrap();
    let moteur = moteur_de_test();
    let analyse = moteur.analyser(&chemin).unwrap();
    // Demande vide : rien n'est retiré. Le contrôle reçoit pourtant une valeur à chercher.
    let valeurs = vec![noyau::ValeurACaviarder::nouvelle(noyau::Categorie::Nom, "Camille Durand")];
    let c = controle::controler(&analyse.octets, FormatDocument::Docx, &valeurs, Some(&OcrVide)).unwrap();
    assert!(!c.fuites.is_empty());
    // Par le moteur : une demande dont la valeur ne peut pas être retirée du texte (portée sur une zone sans cette valeur).
    let mut table = TableJetons::nouvelle();
    let mut demande = DemandeCaviardage::depuis_valeurs(valeurs, &mut table);
    let autre = analyse.zones.iter().find(|z| !z.texte.contains("Camille")).map(|z| z.id.clone());
    if let Some(autre) = autre {
        demande.remplacements[0].portee = noyau::PorteeValeur::Zones(vec![autre]);
        let mut doc = moteur.caviarder(&analyse, &demande, table).unwrap();
        assert!(doc.rapport.est_bloque());
        assert!(doc.rapport.decision.raisons().iter().any(|r| matches!(r, RaisonBlocage::Fuite { .. })));
        assert!(moteur::exporter(&mut doc, &d.join("s")).is_err());
        assert!(!d.join("s").exists());
    } else {
        panic!("le document de test doit avoir une zone sans la valeur (propriétés)");
    }
    std::fs::remove_dir_all(&d).unwrap();
}
