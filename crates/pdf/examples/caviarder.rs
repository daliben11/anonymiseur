//! Exemple de mesure de la crate `pdf` : entrée, valeurs JSON, sortie.
//!
//! ```text
//! caviarder <entrée.pdf> <valeurs.json> <sortie.pdf> [options]
//! caviarder --zones <entrée.pdf> [zones.json] [options]
//! caviarder --rendu <entrée.pdf> <page> <dpi> <sortie.png>
//! ```
//!
//! `valeurs.json` : la vérité terrain (`verite.json`, le nom du fichier d'entrée choisit la liste)
//! ou un tableau de chaînes.
//!
//! Options :
//! - `--tessdata DIR`, `--langue fra`, `--psm 3,6,11` : réglages du binaire tesseract ;
//! - `--sans-ocr` : aucune lecture d'image ;
//! - `--raster` : chaque page devient son image caviardée ;
//! - `--dpi N` : résolution du rendu (200 par défaut) ;
//! - `--par-detections` : cherche chaque valeur dans le texte des zones, puis demande le retrait
//!   par positions seulement (essai du chemin « détections ») ;
//! - `--rapport F.json` : écrit le rapport.
//!
//! L'OCR est le lecteur du produit : `ocr::Tesseract` (fonction Cargo `tesseract` de la crate `ocr`).
//! Sans cette fonction, lancer avec `--sans-ocr`. Les options `--tessdata`, `--langue` et `--psm`
//! sont lues et ignorées : elles servaient à l'ancien lecteur par le binaire `tesseract`.

use noyau::{Categorie, DemandeCaviardage, Detection, Source, TableJetons, ValeurACaviarder, Zone};
use pdf::LecteurOcr;
use std::path::{Path, PathBuf};
use std::time::Instant;

fn usage() -> ! {
    eprintln!("usage : caviarder <entrée.pdf> <valeurs.json> <sortie.pdf> [--tessdata DIR] [--langue fra] [--psm 3] [--sans-ocr] [--raster] [--dpi 200] [--par-detections] [--rapport F.json]");
    eprintln!("        caviarder --zones <entrée.pdf> [zones.json] [--tessdata DIR] [--sans-ocr]");
    eprintln!("        caviarder --rendu <entrée.pdf> <page> <dpi> <sortie.png>");
    std::process::exit(2)
}

fn echec(message: impl std::fmt::Display) -> ! {
    eprintln!("erreur : {message}");
    std::process::exit(1)
}

/// Détections par recherche exacte de chaque forme dans le texte des zones lues.
fn detections_exactes(zones: &[Zone], valeurs: &[ValeurACaviarder]) -> Vec<Detection> {
    let mut out = Vec::new();
    for z in zones.iter().filter(|z| z.est_lue()) {
        for v in valeurs {
            for forme in v.formes() {
                let mut depart = 0;
                while let Some(i) = z.texte[depart..].find(forme) {
                    let debut = depart + i;
                    if let Ok(d) = Detection::dans_zone(z, debut, debut + forme.len(), v.categorie, Source::Manuelle, 1.0, "recherche exacte") {
                        out.push(d);
                    }
                    depart = debut + forme.len().max(1);
                }
            }
        }
    }
    noyau::retirer_chevauchements(out)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--rendu") {
        if args.len() != 5 {
            usage();
        }
        let octets = std::fs::read(&args[1]).unwrap_or_else(|e| echec(format!("{} : {e}", args[1])));
        let page: u32 = args[2].parse().unwrap_or_else(|_| usage());
        let dpi: f32 = args[3].parse().unwrap_or_else(|_| usage());
        let img = pdf::rendre_page(&octets, page, dpi).unwrap_or_else(|e| echec(e));
        img.save(&args[4]).unwrap_or_else(|e| echec(format!("{} : {e}", args[4])));
        println!("{} : {} × {} pixels", args[4], img.width(), img.height());
        return;
    }
    let mut pos: Vec<String> = Vec::new();
    let (mut tessdata, mut langue, mut psm) = (None::<PathBuf>, "fra".to_string(), vec![3u32]);
    let (mut sans_ocr, mut raster, mut zones_seules, mut par_detections) = (false, false, false, false);
    let mut dpi: Option<u32> = None;
    let mut rapport: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let suivant = |i: &mut usize| -> String {
            *i += 1;
            args.get(*i).cloned().unwrap_or_else(|| usage())
        };
        match args[i].as_str() {
            "--zones" => zones_seules = true,
            "--sans-ocr" => sans_ocr = true,
            "--raster" => raster = true,
            "--par-detections" => par_detections = true,
            "--tessdata" => tessdata = Some(PathBuf::from(suivant(&mut i))),
            "--langue" => langue = suivant(&mut i),
            "--psm" => psm = suivant(&mut i).split(',').filter_map(|s| s.trim().parse().ok()).collect(),
            "--dpi" => dpi = suivant(&mut i).parse().ok(),
            "--rapport" => rapport = Some(suivant(&mut i)),
            _ => pos.push(args[i].clone()),
        }
        i += 1;
    }
    let _ = (&tessdata, &langue, &psm);
    let lecteur: Option<ocr::Tesseract> = if sans_ocr {
        None
    } else {
        match ocr::Tesseract::nouveau(ocr::OptionsOcr::default()) {
            Ok(l) => Some(l),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
    };
    let ocr: Option<&dyn LecteurOcr> = lecteur.as_ref().map(|l| l as &dyn LecteurOcr);

    if zones_seules {
        if pos.is_empty() || pos.len() > 2 {
            usage();
        }
        let octets = std::fs::read(&pos[0]).unwrap_or_else(|e| echec(format!("{} : {e}", pos[0])));
        let t = Instant::now();
        let zones = pdf::extraire_zones(&octets, ocr).unwrap_or_else(|e| echec(e));
        let duree = t.elapsed().as_secs_f64();
        for z in &zones {
            println!(
                "{:<22} {:<12} {:<20} page {:<3} {:>6} car. {:>4} boîtes  {}",
                z.id.as_str(),
                format!("{:?}", z.genre),
                z.etat.libelle(),
                z.page.map_or("-".to_string(), |p| p.to_string()),
                z.texte.chars().count(),
                z.boites.len(),
                z.etat.raison().unwrap_or("")
            );
        }
        println!("{} zone(s), {duree:.2} s", zones.len());
        if let Some(f) = pos.get(1) {
            std::fs::write(f, serde_json::to_string_pretty(&zones).unwrap()).unwrap_or_else(|e| echec(format!("{f} : {e}")));
        }
        return;
    }

    if pos.len() != 3 {
        usage();
    }
    let octets = std::fs::read(&pos[0]).unwrap_or_else(|e| echec(format!("{} : {e}", pos[0])));
    let json = std::fs::read_to_string(&pos[1]).unwrap_or_else(|e| echec(format!("{} : {e}", pos[1])));
    let nom = Path::new(&pos[0]).file_name().and_then(|s| s.to_str()).unwrap_or("");
    let valeurs = noyau::verite::lire_valeurs(&json, nom).unwrap_or_else(|e| echec(e));
    let nb_valeurs = valeurs.len();
    let mut table = TableJetons::nouvelle();
    let t = Instant::now();
    let mut demande = if par_detections {
        let zones = pdf::extraire_zones(&octets, ocr).unwrap_or_else(|e| echec(e));
        let detections = detections_exactes(&zones, &valeurs);
        DemandeCaviardage {
            detections,
            ..Default::default()
        }
    } else {
        DemandeCaviardage::depuis_valeurs(valeurs, &mut table)
    };
    demande.options.tout_en_image = raster;
    if let Some(d) = dpi {
        demande.options.dpi = d;
    }
    let sortie = pdf::caviarder(&octets, &demande, ocr).unwrap_or_else(|e| echec(e));
    let duree = t.elapsed().as_secs_f64();
    std::fs::write(&pos[2], &sortie.octets).unwrap_or_else(|e| echec(format!("{} : {e}", pos[2])));
    let par_categorie = |c: Option<Categorie>| c.map_or("-".to_string(), |c| c.etiquette().to_string());
    let v = serde_json::json!({
        "entree": pos[0],
        "sortie": pos[2],
        "valeurs": nb_valeurs,
        "detections": demande.detections.len(),
        "ocr": lecteur.as_ref().map(|l| l.nom().to_string()),
        "duree_s": (duree * 1000.0).round() / 1000.0,
        "octets": sortie.octets.len(),
        "total_remplacements": sortie.total_remplacements(),
        "remplacements": sortie.remplacements.iter().map(|r| serde_json::json!({
            "zone": r.zone, "genre": r.genre, "categorie": par_categorie(r.categorie), "jeton": r.jeton.map(|j| j.to_string()), "nombre": r.nombre,
        })).collect::<Vec<_>>(),
        "actions_appliquees": sortie.actions_appliquees,
        "parties_retirees": sortie.parties_retirees,
        "parties_non_traitees": sortie.parties_non_traitees,
        "avertissements": sortie.avertissements,
    });
    let s = serde_json::to_string_pretty(&v).unwrap();
    if let Some(f) = rapport {
        std::fs::write(&f, &s).unwrap_or_else(|e| echec(format!("{f} : {e}")));
    }
    println!("{s}");
}
