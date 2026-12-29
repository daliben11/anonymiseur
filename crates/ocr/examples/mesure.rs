//! Mesure de la crate `ocr` sur une image.
//!
//! ```text
//! cargo run --release -p ocr --features tesseract --example mesure -- IMAGE \
//!     [--verite verite.json --fichier NOM [--emplacement scan|image]] \
//!     [--sortie image-noircie.png] [--repetitions 5] [--mots] \
//!     [--sans-orientation] [--sans-redressement]
//! ```
//!
//! Sorties :
//! 1. la lecture : orientation, pente, mots, confiance, jugement, temps ;
//! 2. par donnée : lecture exacte, approchée ou manquée (forme principale, sans tolérance) ;
//! 3. la recherche : données trouvées, règle, distance ;
//! 4. avec `--sortie` : l'image noircie est écrite, puis RELUE par le même moteur.
//!    Cette relecture partage Tesseract avec la lecture : elle ne remplace pas le juge.

use noyau::verite::lire_verite;
use noyau::ValeurACaviarder;
use ocr::{chercher_valeurs, juger_lecture_avec_image, mesurer_lecture, noircir, LecteurOcr, OptionsOcr, Tesseract};
use std::collections::BTreeSet;
use std::time::Instant;

fn main() {
    if let Err(e) = lancer() {
        eprintln!("erreur : {e}");
        std::process::exit(1);
    }
}

fn lancer() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut chemin: Option<String> = None;
    let mut opts = std::collections::BTreeMap::new();
    let mut drapeaux = BTreeSet::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--mots" | "--sans-orientation" | "--sans-redressement" => {
                drapeaux.insert(args[i].clone());
            }
            a if a.starts_with("--") => {
                let v = args.get(i + 1).ok_or(format!("valeur absente après {a}"))?;
                opts.insert(a.to_string(), v.clone());
                i += 1;
            }
            a => chemin = Some(a.to_string()),
        }
        i += 1;
    }
    let chemin = chemin.ok_or("usage : mesure IMAGE [--verite F --fichier NOM] [--sortie F.png]")?;
    let image = image::open(&chemin)?;
    let options = OptionsOcr {
        chercher_orientation: !drapeaux.contains("--sans-orientation"),
        redresser: !drapeaux.contains("--sans-redressement"),
        ..OptionsOcr::default()
    };

    let t0 = Instant::now();
    let lecteur = Tesseract::nouveau(options.clone())?;
    let init_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let repetitions: usize = opts.get("--repetitions").map(|s| s.parse()).transpose()?.unwrap_or(1).max(1);
    let mut temps = Vec::new();
    let mut lecture = None;
    for _ in 0..repetitions {
        let t = Instant::now();
        lecture = Some(lecteur.lire(&image)?);
        temps.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let lecture = lecture.unwrap();
    temps.sort_by(|a, b| a.total_cmp(b));

    println!("image : {chemin} ({} x {})", image.width(), image.height());
    println!("moteur : {} ; init {init_ms:.0} ms ; lecture médiane {:.0} ms sur {repetitions} passe(s)", lecteur.nom(), temps[temps.len() / 2]);
    println!(
        "lecture : orientation {}° ; pente corrigée {:.1}° ; {} mots ; confiance moyenne {}",
        lecture.orientation.degres(),
        lecture.inclinaison_degres,
        lecture.mots.len(),
        lecture.confiance_moyenne().map_or("-".to_string(), |c| format!("{c:.1}"))
    );
    match juger_lecture_avec_image(&lecture, &image, &options) {
        Ok(()) => println!("jugement : lecture acceptée"),
        Err(raison) => println!("jugement : LECTURE REFUSÉE ({raison})"),
    }
    if drapeaux.contains("--mots") {
        for (i, m) in lecture.mots.iter().enumerate() {
            let b = m.quad.englobante();
            println!("  mot {i}\tbloc {}\tligne {}\t{:.0},{:.0} {:.0}x{:.0}\tconf {:.0}\t{}", m.bloc, m.ligne, b.x, b.y, b.largeur, b.hauteur, m.confiance.unwrap_or(-1.0), m.texte);
        }
    }

    let Some(verite) = opts.get("--verite") else { return Ok(()) };
    let fichier = opts.get("--fichier").ok_or("--fichier absent")?;
    let mut v = lire_verite(&std::fs::read_to_string(verite)?, fichier)?;
    if let Some(e) = opts.get("--emplacement") {
        v.donnees.retain(|d| &d.emplacement == e);
        v.leurres.retain(|l| &l.emplacement == e);
    }
    let valeurs: Vec<ValeurACaviarder> = v.donnees.iter().map(|d| ValeurACaviarder::nouvelle(d.categorie(), d.valeur.clone()).avec_variantes(d.variantes.iter().cloned())).collect();

    // --- lecture de chaque donnée
    println!("\nid\tcatégorie\tlecture\terreurs\tlongueur\tattendu\tlu");
    let (mut exactes, mut approchees) = (0, 0);
    for d in &v.donnees {
        let m = mesurer_lecture(&lecture, &d.valeur);
        let (etat, dist, lon, lu) = match &m {
            Some(m) if m.distance == 0 => ("exacte", m.distance, m.longueur, m.lu.clone()),
            Some(m) if m.distance <= m.tolerance => ("approchée", m.distance, m.longueur, m.lu.clone()),
            Some(m) => ("manquée", m.distance, m.longueur, m.lu.clone()),
            None => ("manquée", 0, 0, String::new()),
        };
        match etat {
            "exacte" => exactes += 1,
            "approchée" => approchees += 1,
            _ => {}
        }
        println!("{}\t{}\t{etat}\t{dist}\t{lon}\t{}\t{lu}", d.id, d.categorie, d.valeur);
    }
    println!(
        "TOTAL lecture : {} données ; exactes {exactes} ; approchées {approchees} ; manquées {}",
        v.donnees.len(),
        v.donnees.len() - exactes - approchees
    );

    // --- recherche
    let correspondances = chercher_valeurs(&lecture, &valeurs);
    let trouvees: BTreeSet<usize> = correspondances.iter().filter_map(|c| c.valeur).collect();
    println!("\nrecherche : {} correspondance(s) ; {} donnée(s) trouvée(s) sur {}", correspondances.len(), trouvees.len(), valeurs.len());
    for c in &correspondances {
        let texte: Vec<&str> = c.mots.iter().map(|i| lecture.mots[*i].texte.as_str()).collect();
        println!(
            "  {}\t{:?}\tdistance {}\t{} boîte(s)\t{}",
            c.valeur.map_or("-".to_string(), |i| v.donnees[i].id.clone()),
            c.regle,
            c.distance,
            c.boites.len(),
            texte.join(" ")
        );
    }
    for (i, d) in v.donnees.iter().enumerate() {
        if !trouvees.contains(&i) {
            println!("  NON TROUVÉE : {} {}", d.id, d.valeur);
        }
    }

    // --- image noircie, puis relecture
    let Some(sortie) = opts.get("--sortie") else { return Ok(()) };
    let mut noircie = image.clone();
    for c in &correspondances {
        noircir(&mut noircie, &c.boites);
    }
    noircie.save(sortie)?;
    // Relecture de contrôle : toutes les lectures du moteur, chacune fouillée à part.
    let relectures = lecteur.lire_toutes(&noircie)?;
    println!("\nimage noircie : {sortie}");
    let mut ids: BTreeSet<String> = BTreeSet::new();
    let mut suites = 0;
    for (n, relecture) in relectures.iter().enumerate() {
        let restes = chercher_valeurs(relecture, &valeurs);
        ids.extend(restes.iter().filter_map(|c| c.valeur).map(|i| v.donnees[i].id.clone()));
        suites += restes.iter().filter(|c| c.valeur.is_none()).count();
        println!("  relecture {} : orientation {}° ; {} mots ; {} correspondance(s)", n + 1, relecture.orientation.degres(), relecture.mots.len(), restes.len());
        for c in &restes {
            let texte: Vec<&str> = c.mots.iter().map(|i| relecture.mots[*i].texte.as_str()).collect();
            println!("  RESTE {}\t{:?}\tdistance {}\t{}", c.valeur.map_or("-".to_string(), |i| v.donnees[i].id.clone()), c.regle, c.distance, texte.join(" "));
        }
    }
    println!(
        "relecture (même moteur, {} lectures) : {} donnée(s) encore trouvée(s) {:?} ; {} suite(s) de chiffres",
        relectures.len(),
        ids.len(),
        ids,
        suites
    );
    let mut leurres_abimes = 0;
    for l in &v.leurres {
        let avant = mesurer_lecture(&lecture, &l.valeur).map(|m| m.distance);
        let apres = relectures.iter().filter_map(|r| mesurer_lecture(r, &l.valeur)).map(|m| m.distance).min();
        let etat = match (avant, apres) {
            (Some(0), Some(0)) => "gardé",
            (Some(0), _) => {
                leurres_abimes += 1;
                "NOIRCI OU ABÎMÉ"
            }
            _ => "non lu avant",
        };
        println!("  leurre {} « {} » : {etat} (erreurs avant {avant:?}, après {apres:?})", l.id, l.valeur);
    }
    println!("leurres noircis ou abîmés : {leurres_abimes} sur {}", v.leurres.len());
    Ok(())
}
