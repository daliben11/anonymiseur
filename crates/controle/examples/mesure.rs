//! Mesure du contrôle de sortie sur des fichiers, avec les valeurs d'une vérité terrain.
//!
//! ```sh
//! cargo run --release -p controle --features tesseract --example mesure -- <verite.json> <fichier ou dossier>... [--cle NOM] [--sans-ocr]
//! ```
//!
//! - La clé d'un fichier dans la vérité est son nom, sans `.anonymise` ni suffixe `-2`.
//!   `--cle NOM` force la clé pour tous les fichiers donnés.
//! - Pour chaque donnée de la vérité, la mesure dit si le contrôle retrouve sa valeur, et si une
//!   fuite est à l'endroit que la vérité annonce.
//! - Code de retour : 0. Cet outil mesure, il ne décide pas.

use noyau::{FormatDocument, Fuite, LectureControle, ResultatControle};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

fn echec(message: impl std::fmt::Display) -> ! {
    eprintln!("erreur : {message}");
    std::process::exit(1)
}

/// Vrai si la fuite est à l'endroit que la vérité annonce pour la donnée.
fn au_bon_endroit(format: FormatDocument, emplacement: &str, f: &Fuite) -> bool {
    let e = f.emplacement.as_str();
    let octets = f.lecture == LectureControle::Octets;
    match format {
        FormatDocument::Pdf => match emplacement {
            "metadonnee_pdf" => octets && (e.contains("/Info") || e.contains("XMP")),
            "annotation" => octets && e.contains("annotation"),
            "champ_formulaire" => octets && e.contains("champ de formulaire"),
            // texte ou image d'une page : vu au rendu, ou dans un flux de contenu
            _ => !octets || e.contains("flux de contenu") || e.contains("formulaire graphique"),
        },
        FormatDocument::Docx => match emplacement {
            "image" => !octets,
            "en-tete" => octets && e.contains("word/header"),
            "pied" => octets && e.contains("word/footer"),
            "note" => octets && (e.contains("footnotes") || e.contains("endnotes")),
            "commentaire" => octets && e.contains("comments"),
            "propriete" => octets && e.contains("docProps/"),
            "lien" => octets && (e.contains(".rels") || e.contains("word/document.xml")),
            "auteur_revision" => octets && (e.contains("word/document.xml") || e.contains("comments") || e.contains("people")),
            _ => octets && e.contains("word/document.xml"),
        },
    }
}

fn cle_de(chemin: &Path) -> String {
    let nom = chemin.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    let (base, ext) = match nom.rfind('.') {
        Some(p) => (&nom[..p], &nom[p..]),
        None => (nom.as_str(), ""),
    };
    let base = base.strip_suffix(".anonymise").unwrap_or(base);
    // suffixe « -2 », « -3 » d'une sortie qui n'écrase rien
    let base = match base.rfind('-') {
        Some(p) if p > 0 && base[p + 1..].chars().all(|c| c.is_ascii_digit()) && !base[p + 1..].is_empty() && base[p + 1..].len() <= 2 => &base[..p],
        _ => base,
    };
    format!("{base}{ext}")
}

fn lister(chemin: &Path, sortie: &mut Vec<PathBuf>) {
    if chemin.is_dir() {
        let mut enfants: Vec<PathBuf> = std::fs::read_dir(chemin)
            .unwrap_or_else(|e| echec(format!("{} : {e}", chemin.display())))
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        enfants.sort();
        for e in enfants {
            if e.is_file() {
                lister(&e, sortie);
            }
        }
    } else if FormatDocument::depuis_chemin(chemin).is_ok() {
        sortie.push(chemin.to_path_buf());
    }
}

#[derive(Default)]
struct Compte {
    total: usize,
    retrouvees: usize,
    au_bon_endroit: usize,
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let sans_ocr = args.iter().any(|a| a == "--sans-ocr");
    args.retain(|a| a != "--sans-ocr");
    let mut cle_forcee: Option<String> = None;
    if let Some(p) = args.iter().position(|a| a == "--cle") {
        if p + 1 >= args.len() {
            echec("--cle demande un nom");
        }
        cle_forcee = Some(args[p + 1].clone());
        args.drain(p..=p + 1);
    }
    if args.len() < 2 {
        eprintln!("usage : mesure <verite.json> <fichier ou dossier>... [--cle NOM] [--sans-ocr]");
        std::process::exit(2);
    }
    let verite = std::fs::read_to_string(&args[0]).unwrap_or_else(|e| echec(format!("{} : {e}", args[0])));
    let mut fichiers = Vec::new();
    for a in &args[1..] {
        lister(Path::new(a), &mut fichiers);
    }
    let lecteur = if sans_ocr {
        None
    } else {
        Some(ocr::Tesseract::nouveau(ocr::OptionsOcr::default()).unwrap_or_else(|e| echec(e)))
    };
    let lecteur_dyn: Option<&dyn controle::LecteurOcr> = lecteur.as_ref().map(|l| l as &dyn controle::LecteurOcr);

    let mut par_zone: BTreeMap<String, Compte> = BTreeMap::new();
    let (mut total_donnees, mut total_retrouvees, mut total_fuites, mut total_non_lues) = (0usize, 0usize, 0usize, 0usize);
    let mut fichiers_mesures = 0usize;
    for chemin in &fichiers {
        let cle = cle_forcee.clone().unwrap_or_else(|| cle_de(chemin));
        let nom = chemin.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        let v = match noyau::verite::lire_verite(&verite, &cle) {
            Ok(v) => v,
            Err(_) => {
                println!("== {nom} : absent de la vérité (clé « {cle} »), non mesuré");
                continue;
            }
        };
        let format = FormatDocument::depuis_chemin(chemin).unwrap_or_else(|e| echec(e));
        let octets = std::fs::read(chemin).unwrap_or_else(|e| echec(format!("{} : {e}", chemin.display())));
        let valeurs = v.valeurs();
        fichiers_mesures += 1;

        // les trois lectures, chronométrées à part
        let t0 = Instant::now();
        let fuites_octets = controle::fouiller_octets(&octets, format, &valeurs);
        let d_octets = t0.elapsed().as_secs_f64();
        let t1 = Instant::now();
        let inventaire = controle::inventorier(&octets, format);
        let d_inventaire = t1.elapsed().as_secs_f64();
        let t2 = Instant::now();
        let relecture = lecteur_dyn.map(|l| controle::relire_par_rendu(&octets, format, &valeurs, l));
        let d_rendu = t2.elapsed().as_secs_f64();
        // le contrôle entier, comme le moteur l'appelle
        let t3 = Instant::now();
        let resultat: ResultatControle = match controle::controler(&octets, format, &valeurs, lecteur_dyn) {
            Ok(r) => r,
            Err(e) => {
                println!("== {nom} : ERREUR du contrôle : {e}");
                continue;
            }
        };
        let d_total = t3.elapsed().as_secs_f64();
        let n_octets = fuites_octets.as_ref().map(|f| f.len()).unwrap_or(0);
        let n_rendu = relecture.as_ref().and_then(|r| r.as_ref().ok()).map(|r| r.fuites.len()).unwrap_or(0);
        let n_inventaire = inventaire.as_ref().map(|i| i.len()).unwrap_or(0);
        println!(
            "== {nom} ({} octets, clé « {cle} », {} valeurs) : {} fuite(s) [octets {n_octets}, rendu {n_rendu}], {} partie(s) non lue(s) [inventaire {n_inventaire}], {} page(s) relue(s), {} image(s) relue(s), propre : {}",
            octets.len(),
            valeurs.len(),
            resultat.fuites.len(),
            resultat.parties_non_lues.len(),
            resultat.pages_relues,
            resultat.images_relues,
            if resultat.est_propre() { "oui" } else { "non" },
        );
        println!("   temps : contrôle entier {d_total:.2} s (octets {d_octets:.3} s, inventaire {d_inventaire:.3} s, rendu puis OCR {d_rendu:.2} s)");
        for p in &resultat.parties_non_lues {
            println!("   NON LUE : {} : {}", p.partie, p.raison);
        }
        let mut par_emplacement: BTreeMap<(String, bool, bool), Vec<&str>> = BTreeMap::new();
        for f in &resultat.fuites {
            par_emplacement
                .entry((f.emplacement.clone(), f.lecture == LectureControle::RenduOcr, f.approchee))
                .or_default()
                .push(f.valeur.as_str());
        }
        for ((ou, rendu, approchee), vals) in &par_emplacement {
            println!(
                "   FUITE [{}{}] {ou} : {} valeur(s) : {}",
                if *rendu { "rendu OCR" } else { "octets" },
                if *approchee { ", approchée" } else { "" },
                vals.len(),
                vals.join(" | ")
            );
        }
        total_fuites += resultat.fuites.len();
        total_non_lues += resultat.parties_non_lues.len();
        let mut manquantes = Vec::new();
        for d in &v.donnees {
            let compte = par_zone.entry(d.emplacement.clone()).or_default();
            compte.total += 1;
            total_donnees += 1;
            let siennes: Vec<&Fuite> = resultat.fuites.iter().filter(|f| f.valeur == d.valeur).collect();
            if !siennes.is_empty() {
                compte.retrouvees += 1;
                total_retrouvees += 1;
            } else {
                manquantes.push(format!("{} ({}, {})", d.valeur, d.categorie, d.emplacement));
            }
            if siennes.iter().any(|f| au_bon_endroit(format, &d.emplacement, f)) {
                compte.au_bon_endroit += 1;
            }
        }
        println!(
            "   données de la vérité : {} retrouvée(s) sur {}{}",
            v.donnees.len() - manquantes.len(),
            v.donnees.len(),
            if manquantes.is_empty() { String::new() } else { format!(" ; non retrouvées : {}", manquantes.join(" | ")) }
        );
    }
    println!();
    println!("TOTAL : {fichiers_mesures} fichier(s), {total_retrouvees} donnée(s) retrouvée(s) sur {total_donnees}, {total_fuites} fuite(s), {total_non_lues} partie(s) non lue(s)");
    println!("Par emplacement de la vérité : retrouvées / total (dont une fuite à l'endroit annoncé)");
    for (zone, c) in &par_zone {
        println!("   {zone:<20} {:>3} / {:<3} ({})", c.retrouvees, c.total, c.au_bon_endroit);
    }
}
