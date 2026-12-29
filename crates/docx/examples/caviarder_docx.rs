//! Exemple de mesure : caviarde un DOCX avec une liste de valeurs.
//!
//! ```text
//! caviarder_docx <entrée.docx> <valeurs.json> <sortie.docx> [options]
//! caviarder_docx --extraire <fichier.docx> [options OCR]      -> JSON des zones (texte compris)
//!
//! --revisions accepter|garder   défaut : accepter
//! --images ocr|pave             défaut : ocr
//! --par-positions               passe aussi par des détections à position (trouvées dans le texte des zones)
//! --retirer-non-lues            demande l'action « retirer » sur chaque zone non lue
//! --sans-ocr                    n'injecte aucun lecteur OCR
//! --tessdata DOSSIER  --langue fra  --tesseract CHEMIN  --psm 3
//! --fichier NOM                 clé de verite.json (défaut : nom du fichier d'entrée)
//! --rapport F.json              rapport SANS valeur en clair
//! ```
//!
//! `valeurs.json` : la vérité terrain du corpus, ou un tableau de chaînes.
//! Codes de retour : 0 = écrit, toutes les zones lues ; 3 = écrit, mais une zone non lue reste (export à bloquer) ;
//! 2 = une forme d'une valeur reste dans le texte des zones de la sortie (recherche grossière, sans bornes de mot :
//! elle signale aussi un mot commun qui contient un nom) ; 1 = erreur.
//!
//! L'OCR est le lecteur du produit : `ocr::Tesseract` (fonction Cargo `tesseract` de la crate `ocr`).
//! Sans cette fonction, lancer avec `--sans-ocr`. Les options `--tessdata`, `--langue`, `--tesseract`
//! et `--psm` sont lues et ignorées.

use docx::LecteurOcr;
use noyau::texte::cle_valeur;
use noyau::{
    ActionSurZone, ActionZone, DemandeCaviardage, Detection, Erreur, ModeImages, ModeRevisions, Resultat, Source, TableJetons, ValeurACaviarder, Zone,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;

struct Args {
    libres: Vec<String>,
    opts: BTreeMap<String, String>,
}

const DRAPEAUX: [&str; 4] = ["extraire", "sans-ocr", "retirer-non-lues", "par-positions"];

fn lire_args() -> Args {
    let mut a = Args {
        libres: vec![],
        opts: BTreeMap::new(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        if let Some(k) = x.strip_prefix("--") {
            let v = if DRAPEAUX.contains(&k) {
                String::new()
            } else {
                it.next().unwrap_or_default()
            };
            a.opts.insert(k.to_string(), v);
        } else {
            a.libres.push(x);
        }
    }
    a
}

fn resume_zones(zones: &[Zone]) -> Vec<serde_json::Value> {
    zones
        .iter()
        .map(|z| json!({"id": z.id, "genre": z.genre, "etat": z.etat, "origine": z.origine, "caracteres": z.texte.chars().count(), "confiance": z.confiance}))
        .collect()
}

/// Cherche chaque forme de chaque valeur dans le texte des zones, par égalité exacte : pour l'essai des positions.
fn detections_par_positions(zones: &[Zone], valeurs: &[ValeurACaviarder]) -> Vec<Detection> {
    let mut v = Vec::new();
    for z in zones.iter().filter(|z| z.est_lue()) {
        for valeur in valeurs {
            for forme in valeur.formes().filter(|f| f.chars().count() >= 4) {
                for (debut, _) in z.texte.match_indices(forme) {
                    if let Ok(d) = Detection::dans_zone(z, debut, debut + forme.len(), valeur.categorie, Source::Manuelle, 1.0, "essai") {
                        v.push(d);
                    }
                }
            }
        }
    }
    v
}

fn executer() -> Resultat<i32> {
    let a = lire_args();
    let tesseract = if a.opts.contains_key("sans-ocr") {
        None
    } else {
        Some(ocr::Tesseract::nouveau(ocr::OptionsOcr::default())?)
    };
    let ocr: Option<&dyn LecteurOcr> = tesseract.as_ref().map(|t| t as &dyn LecteurOcr);

    if a.opts.contains_key("extraire") {
        let f = a
            .libres
            .first()
            .ok_or_else(|| Erreur::donnees("usage : caviarder_docx --extraire <fichier.docx>"))?;
        let zones = docx::extraire_zones(&std::fs::read(f).map_err(|e| Erreur::fichier(f, e))?, ocr)?;
        println!("{}", serde_json::to_string_pretty(&zones)?);
        return Ok(0);
    }
    if a.libres.len() != 3 {
        return Err(Erreur::donnees(
            "usage : caviarder_docx <entrée.docx> <valeurs.json> <sortie.docx> [options] (voir l'en-tête de l'exemple)",
        ));
    }
    let (entree, liste, chemin_sortie) = (&a.libres[0], &a.libres[1], &a.libres[2]);
    let cle = a
        .opts
        .get("fichier")
        .cloned()
        .unwrap_or_else(|| Path::new(entree).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    let valeurs = noyau::verite::lire_valeurs(&std::fs::read_to_string(liste).map_err(|e| Erreur::fichier(liste, e))?, &cle)?;
    let octets = std::fs::read(entree).map_err(|e| Erreur::fichier(entree, e))?;

    let debut = std::time::Instant::now();
    let zones_avant = docx::extraire_zones(&octets, ocr)?;
    let ms_extraction = debut.elapsed().as_millis();

    let mut table = TableJetons::nouvelle();
    let mut demande = DemandeCaviardage::depuis_valeurs(valeurs.clone(), &mut table);
    if a.opts.contains_key("par-positions") {
        demande.detections = detections_par_positions(&zones_avant, &valeurs);
    }
    demande.options.revisions = match a.opts.get("revisions").map(String::as_str) {
        Some("garder") => ModeRevisions::Garder,
        Some("accepter") | None => ModeRevisions::Accepter,
        Some(x) => return Err(Erreur::donnees(format!("--revisions {x} : accepter ou garder"))),
    };
    demande.options.images = match a.opts.get("images").map(String::as_str) {
        Some("pave") => ModeImages::Pave,
        Some("ocr") | None => ModeImages::Ocr,
        Some(x) => return Err(Erreur::donnees(format!("--images {x} : ocr ou pave"))),
    };
    if a.opts.contains_key("retirer-non-lues") {
        for z in zones_avant.iter().filter(|z| !z.est_lue()) {
            demande.actions.push(ActionSurZone {
                zone: z.id.clone(),
                action: ActionZone::Retirer,
            });
        }
    }
    let debut = std::time::Instant::now();
    let sortie = docx::caviarder(&octets, &demande, ocr)?;
    let ms_caviardage = debut.elapsed().as_millis();
    std::fs::write(chemin_sortie, &sortie.octets).map_err(|e| Erreur::fichier(chemin_sortie, e))?;

    // Relecture de la sortie par la même extraction : ce n'est PAS un contrôle indépendant (voir la crate `controle`).
    let zones_apres = docx::extraire_zones(&sortie.octets, ocr)?;
    let mut restes: Vec<serde_json::Value> = Vec::new();
    for z in &zones_apres {
        let cle_zone = cle_valeur(&z.texte);
        for v in &valeurs {
            if v.formes().any(|f| cle_valeur(f).chars().count() >= 6 && cle_zone.contains(&cle_valeur(f))) {
                restes.push(json!({"zone": z.id, "categorie": v.categorie}));
            }
        }
    }
    let non_lues: Vec<&Zone> = zones_apres.iter().filter(|z| !z.est_lue()).collect();
    let rapport = json!({
        "entree": entree, "sortie": chemin_sortie,
        "ocr": ocr.map(|o| o.nom().to_string()),
        "lecteur_ocr": tesseract.as_ref().map(|t| t.nom().to_string()),
        "options": demande.options,
        "valeurs_demandees": valeurs.len(),
        "detections_a_position": demande.detections.len(),
        "duree_ms": {"extraction": ms_extraction, "caviardage": ms_caviardage},
        "zones_avant": resume_zones(&zones_avant),
        "caviardage": sortie,
        "zones_apres": resume_zones(&zones_apres),
        "zones_non_lues_apres": non_lues.iter().map(|z| json!({"id": z.id, "genre": z.genre, "etat": z.etat})).collect::<Vec<_>>(),
        "restes_dans_le_texte_des_zones": restes,
    });
    if let Some(f) = a.opts.get("rapport") {
        std::fs::write(f, serde_json::to_string_pretty(&rapport)?).map_err(|e| Erreur::fichier(f, e))?;
    }
    eprintln!(
        "{chemin_sortie} : {} zone(s) avant, {} remplacement(s), {} partie(s) retirée(s), {} partie(s) non traitée(s), {} zone(s) non lue(s) après, {} reste(s), extraction {ms_extraction} ms, caviardage {ms_caviardage} ms",
        zones_avant.len(),
        sortie.total_remplacements(),
        sortie.parties_retirees.len(),
        sortie.parties_non_traitees.len(),
        non_lues.len(),
        restes.len(),
    );
    for z in &non_lues {
        eprintln!("  ZONE NON LUE : {} ({}) : {}", z.id, z.etat.libelle(), z.etat.raison().unwrap_or(""));
    }
    for m in &sortie.avertissements {
        eprintln!("  AVERTISSEMENT : {m}");
    }
    Ok(if !non_lues.is_empty() {
        3
    } else if !restes.is_empty() {
        2
    } else {
        0
    })
}

fn main() {
    match executer() {
        Ok(c) => std::process::exit(c),
        Err(e) => {
            eprintln!("erreur : {e}");
            std::process::exit(1);
        }
    }
}
