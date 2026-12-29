//! Tests du cœur de l'appli, sans fenêtre et sans modèle (règles seules), sur le corpus du laboratoire.
//! Si le laboratoire est absent, le test le dit et s'arrête.

use appli::coeur::{Coeur, DocVue, EtatDoc, EtatMoteur};
use noyau::ActionZone;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const DELAI: Duration = Duration::from_secs(90);

fn dossier(nom: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("anonymiseur-coeur-{nom}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

fn labo() -> Option<PathBuf> {
    let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../anonymiseur-lab");
    let present = d.join("corpus/facture.pdf").is_file();
    if !present {
        eprintln!("laboratoire absent : test non exécuté");
    }
    present.then_some(d)
}

fn coeur(temp: &Path) -> Coeur {
    let c = Coeur::nouveau(Arc::new(|_| {}), temp.to_path_buf());
    c.demarrer(vec![temp.join("modele-absent")]);
    c
}

fn doc(c: &Coeur, nom: &str) -> DocVue {
    c.docs().into_iter().find(|d| d.nom == nom).unwrap()
}

#[test]
fn sans_modele_rien_n_est_analyse_avant_l_accord() {
    let Some(labo) = labo() else { return };
    let temp = dossier("modele");
    let c = coeur(&temp);
    assert!(matches!(c.attendre_moteur(DELAI), EtatMoteur::ModeleAbsent { .. }));
    c.ingerer(vec![labo.join("corpus/facture.pdf")], "test");
    assert!(!c.attendre_repos(Duration::from_millis(400)), "aucune analyse sans accord");
    assert_eq!(doc(&c, "facture.pdf").etat, EtatDoc::EnAttente);
    c.continuer_sans_modele();
    assert!(c.attendre_repos(DELAI));
    assert_eq!(doc(&c, "facture.pdf").etat, EtatDoc::ARelire);
    c.arreter();
    assert!(!temp.exists(), "les aperçus sont effacés à la fermeture");
}

#[test]
fn export_sans_ecrasement_et_original_intact() {
    let Some(labo) = labo() else { return };
    let (temp, entree, sortie) = (dossier("exp-temp"), dossier("exp-entree"), dossier("exp-sortie"));
    std::fs::create_dir_all(entree.join("sous")).unwrap();
    let original = entree.join("sous/facture.pdf");
    std::fs::copy(labo.join("corpus/facture.pdf"), &original).unwrap();
    let avant = std::fs::read(&original).unwrap();
    std::fs::create_dir_all(sortie.join("sous")).unwrap();
    std::fs::write(sortie.join("sous/facture.anonymise.pdf"), b"deja la").unwrap();

    let c = coeur(&temp);
    c.continuer_sans_modele();
    c.ingerer(vec![entree.clone()], "test");
    assert!(c.attendre_repos(DELAI));
    let id = doc(&c, "facture.pdf").id;
    assert!(c.exporter(&[id]).is_err(), "pas d'export sans dossier de sortie");
    c.fixer_dossier_sortie(sortie.clone());
    assert_eq!(c.exporter(&[]), Ok(1));
    assert!(c.attendre_repos(DELAI));
    // L'arborescence est gardée, le fichier déjà présent aussi.
    assert_eq!(c.fichier_exporte(id), Some(sortie.join("sous/facture.anonymise-2.pdf")));
    assert_eq!(std::fs::read(sortie.join("sous/facture.anonymise.pdf")).unwrap(), b"deja la");
    assert!(sortie.join("rapports/sous/facture.pdf.rapport.json").is_file());
    // La vue « après » montrait exactement le fichier exporté.
    assert_eq!(c.octets_apercu(id).unwrap().1, std::fs::read(sortie.join("sous/facture.anonymise-2.pdf")).unwrap());
    assert_eq!(c.exporter(&[]), Ok(0), "un second clic ne crée pas de copie");
    assert_eq!(std::fs::read(&original).unwrap(), avant);

    // Un choix changé après l'export remet le document à relire.
    let cle = c.detail(id).unwrap().analyse.unwrap().detections[0].cle.clone();
    c.choisir_valeur(id, &cle, false).unwrap();
    assert!(c.attendre_repos(DELAI));
    assert_eq!(doc(&c, "facture.pdf").etat, EtatDoc::ARelire);
    c.arreter();
}

#[test]
fn un_document_bloque_ne_va_jamais_sur_le_disque() {
    let Some(labo) = labo() else { return };
    let (temp, sortie) = (dossier("bloc-temp"), dossier("bloc-sortie"));
    let c = coeur(&temp);
    c.continuer_sans_modele();
    c.ingerer(vec![labo.join("corpus-pieges/originaux/classeur-incorpore.docx")], "test");
    assert!(c.attendre_repos(DELAI));
    let d = doc(&c, "classeur-incorpore.docx");
    assert_eq!(d.etat, EtatDoc::Bloque);
    assert_eq!(c.fichier_apercu(d.id), None);
    c.fixer_dossier_sortie(sortie.clone());
    assert_eq!(c.exporter(&[d.id]), Ok(0));
    assert_eq!(std::fs::read_dir(&sortie).unwrap().count(), 0);

    let raisons = c.detail(d.id).unwrap().produit.unwrap().raisons;
    let zone = raisons.iter().find_map(|r| r.zone.clone()).unwrap();
    c.agir_sur_zone(d.id, &zone, Some(ActionZone::Retirer)).unwrap();
    assert!(c.attendre_repos(DELAI));
    assert_eq!(doc(&c, "classeur-incorpore.docx").etat, EtatDoc::ARelire);
    // Annuler l'action remet le blocage, et efface l'aperçu du disque.
    let apercu = c.fichier_apercu(d.id).unwrap();
    c.agir_sur_zone(d.id, &zone, None).unwrap();
    assert!(c.attendre_repos(DELAI));
    assert_eq!(doc(&c, "classeur-incorpore.docx").etat, EtatDoc::Bloque);
    assert!(!apercu.exists());
    c.arreter();
}

#[test]
fn le_document_affiche_passe_en_premier() {
    let Some(labo) = labo() else { return };
    let temp = dossier("priorite");
    let ordre = Arc::new(std::sync::Mutex::new(Vec::new()));
    let journal = ordre.clone();
    let c = Coeur::nouveau(
        Arc::new(move |e| {
            if let appli::coeur::Evenement::Document(d) = e {
                if d.etat == EtatDoc::Analyse {
                    journal.lock().unwrap().push(d.nom);
                }
            }
        }),
        temp.clone(),
    );
    c.demarrer(vec![]);
    c.ingerer(["contrat-travail.docx", "courrier-rh.docx", "facture.pdf"].map(|n| labo.join("corpus").join(n)).to_vec(), "test");
    c.prioriser(doc(&c, "facture.pdf").id);
    c.continuer_sans_modele();
    assert!(c.attendre_repos(DELAI));
    assert_eq!(*ordre.lock().unwrap(), ["facture.pdf", "contrat-travail.docx", "courrier-rh.docx"]);
    c.arreter();
}

/// Un export qui attend ne part jamais avec d'anciens réglages (défaut MN1 de la contre-vérification 2).
#[test]
fn un_reglage_annule_les_exports_en_attente() {
    let Some(labo) = labo() else { return };
    let (temp, sortie) = (dossier("annule-temp"), dossier("annule-sortie"));
    let c = coeur(&temp);
    c.continuer_sans_modele();
    c.ingerer(["bulletin-paie-scan.pdf", "jugement.pdf", "facture.pdf"].map(|n| labo.join("corpus").join(n)).to_vec(), "test");
    assert!(c.attendre_repos(DELAI));
    c.fixer_dossier_sortie(sortie.clone());
    // Une tâche longue occupe le fil : l'export de la facture attend derrière elle.
    c.ajouter_terme("boulangerie", None).unwrap();
    let id = doc(&c, "facture.pdf").id;
    assert_eq!(c.exporter(&[id]), Ok(1));
    c.regler_profil(moteur::Profil::AnonymisationStricte, None);
    assert!(c.attendre_repos(DELAI));
    let d = doc(&c, "facture.pdf");
    assert_eq!(d.etat, EtatDoc::ARelire);
    assert!(d.message.unwrap().contains("Export annulé"));
    assert_eq!(std::fs::read_dir(&sortie).unwrap().count(), 0);
    // Le nouvel export porte les nouveaux réglages.
    assert_eq!(c.exporter(&[id]), Ok(1));
    assert!(c.attendre_repos(DELAI));
    let detail = c.detail(id).unwrap();
    assert!(detail.analyse.unwrap().detections.iter().any(|x| x.detection.categorie == noyau::Categorie::Montant));
    assert_eq!(std::fs::read(c.fichier_exporte(id).unwrap()).unwrap(), c.octets_apercu(id).unwrap().1);
    c.arreter();
}

/// Un numéro « à vérifier » coché reste coché quand un réglage change (défaut GN6).
#[test]
fn un_numero_a_verifier_reste_retenu() {
    use std::io::Write;
    let temp = dossier("nir");
    let chemin = temp.join("note.docx");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&chemin).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    for (nom, contenu) in [
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#),
        ("_rels/.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#),
        ("word/document.xml", r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Numéro de sécurité sociale : 1 87 06 31 555 142 77, le 14 mars 2026.</w:t></w:r></w:p></w:body></w:document>"#),
    ] {
        z.start_file(nom, o).unwrap();
        z.write_all(contenu.as_bytes()).unwrap();
    }
    z.finish().unwrap();

    let c = coeur(&temp.join("appli"));
    c.continuer_sans_modele();
    c.ingerer(vec![chemin], "test");
    assert!(c.attendre_repos(DELAI));
    assert_eq!(c.detail(1).unwrap().analyse.unwrap().a_verifier.len(), 1);
    c.retenir_a_verifier(1, 0, true).unwrap();
    c.regler_profil(moteur::Profil::AnonymisationStricte, Some(1));
    assert!(c.attendre_repos(DELAI));
    let d = c.detail(1).unwrap();
    assert_eq!(d.verifier_retenus, [0]);
    assert!(d.produit.unwrap().remplacements >= 2, "le numéro et la date");
    c.arreter();
}

#[test]
fn les_boites_d_un_scan_sont_sur_la_page() {
    let Some(labo) = labo() else { return };
    let temp = dossier("scan");
    let c = coeur(&temp);
    c.continuer_sans_modele();
    c.ingerer(vec![labo.join("corpus/bulletin-paie-scan.pdf")], "test");
    assert!(c.attendre_repos(DELAI));
    let analyse = c.detail(1).unwrap().analyse.unwrap();
    assert!(!analyse.detections.is_empty());
    for d in &analyse.detections {
        for b in &d.boites {
            assert_eq!(b.repere, noyau::Repere::PointsPdf);
            let e = &b.englobante;
            assert!(e.x >= 0.0 && e.y >= 0.0 && e.x_max() < 700.0 && e.y_max() < 900.0, "boîte hors de la page : {e:?}");
        }
    }
    c.arreter();
}
