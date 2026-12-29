//! Outil de mesure : détecte les données personnelles de fichiers texte.
//!
//! Usage :
//!   cargo run -p detection [--features modele] --release --example detecter -- [options] <texte.txt>...
//!
//! Options :
//!   --mode cles|regles|fusion|modele
//!                               cles : règles validées seules ; regles : avec les règles de contexte (défaut) ;
//!                               fusion : règles et modèle (demande --dossier-modele et la fonction Cargo `modele`) ;
//!                               modele : propositions brutes du modèle, sans règle, sans fusion, sans filtre (diagnostic)
//!   --profil P                  masquage (défaut) ou anonymisation_stricte
//!   --cocher CAT                coche une catégorie (étiquette : NOM, REF, DATE, MONTANT...). Répétable.
//!   --decocher CAT              décoche une catégorie. Répétable.
//!   --caviarder TERME           ajoute un terme à caviarder. Répétable.
//!   --garder TERME              ajoute un terme à garder. Répétable.
//!   --ocr                       tous les textes viennent de l'OCR (sinon : seuls les canaux dont le nom finit par « ocr »)
//!   --dossier-modele DIR        dossier du modèle (tokenizer.json, config.json, onnx/model_quantized.onnx)
//!   --dossier-listes DIR        dossier de listes qui remplacent les listes incluses
//!   --seuil X                   score minimal d'une détection du modèle (défaut 0.5)
//!   --fils N                    fils de calcul du modèle (défaut 4)
//!   --sans-propagation          pas de propagation
//!   --par-canal                 chaque bloc « ===== [canal] ===== » du fichier est une zone à part
//!   --sortie-json DIR           écrit <fichier>.json dans DIR (sinon JSON sur la sortie standard)
//!   --sortie-caviardee DIR      écrit dans DIR le texte où chaque détection est remplacée par [CATEGORIE]
//!
//! Sortie : liste JSON {zone, debut, fin, categorie, valeur, source, score, detail}.
//! Avec --sortie-json, les numéros « à vérifier » (non caviardés) vont dans DIR/a_verifier/<fichier>.json.
//! `debut` et `fin` sont des octets dans le FICHIER, même avec --par-canal.
//! Les temps sont écrits sur la sortie d'erreur.

use detection::{charger_modele, Detecteur, ModeleNer, OptionsDetection, OptionsModele};
use noyau::{Categorie, ChoixCategories, Detection, GenreZone, Profil, Zone};
use std::path::PathBuf;
use std::time::Instant;

fn main() {
    if let Err(e) = lancer() {
        eprintln!("erreur : {e}");
        std::process::exit(1);
    }
}

/// Découpe un fichier en zones : (décalage dans le fichier, nom du canal, texte).
fn canaux(texte: &str) -> Vec<(usize, String, &str)> {
    let mut bornes: Vec<(usize, usize, String)> = Vec::new(); // (début de la ligne titre, fin de la ligne titre, nom)
    let mut pos = 0;
    for ligne in texte.split_inclusive('\n') {
        let l = ligne.trim();
        if let Some(nom) = l.strip_prefix("===== [").and_then(|r| r.strip_suffix("] =====")) {
            bornes.push((pos, pos + ligne.len(), nom.to_string()));
        }
        pos += ligne.len();
    }
    if bornes.is_empty() {
        return vec![(0, "texte".to_string(), texte)];
    }
    let mut out = Vec::new();
    if bornes[0].0 > 0 {
        out.push((0, "debut".to_string(), &texte[..bornes[0].0]));
    }
    for (i, (_, fin_titre, nom)) in bornes.iter().enumerate() {
        let fin = bornes.get(i + 1).map_or(texte.len(), |b| b.0);
        out.push((*fin_titre, nom.clone(), &texte[*fin_titre..fin]));
    }
    out
}

fn caviarder(texte: &str, detections: &[Detection]) -> String {
    let mut out = String::with_capacity(texte.len());
    let mut pos = 0;
    for d in detections {
        if d.debut < pos {
            continue;
        }
        out.push_str(&texte[pos..d.debut]);
        out.push_str(&format!("[{}]", d.categorie.etiquette()));
        pos = d.fin;
    }
    out.push_str(&texte[pos..]);
    out
}

fn lancer() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut fichiers: Vec<PathBuf> = Vec::new();
    let (mut mode, mut dossier_modele) = ("regles".to_string(), None::<PathBuf>);
    let mut options = OptionsDetection::default();
    let mut fils = 4usize;
    let mut par_canal = false;
    let mut tout_ocr = false;
    let (mut a_cocher, mut a_decocher): (Vec<Categorie>, Vec<Categorie>) = (Vec::new(), Vec::new());
    let (mut sortie_json, mut sortie_cav) = (None::<PathBuf>, None::<PathBuf>);
    let mut i = 0;
    let valeur = |i: &mut usize| -> Result<String, String> {
        *i += 1;
        args.get(*i).cloned().ok_or_else(|| format!("valeur absente après {}", args[*i - 1]))
    };
    while i < args.len() {
        match args[i].as_str() {
            "--mode" => mode = valeur(&mut i)?,
            "--dossier-modele" => dossier_modele = Some(valeur(&mut i)?.into()),
            "--dossier-listes" => options.dossier_listes = Some(valeur(&mut i)?.into()),
            "--seuil" => options.seuil_modele = valeur(&mut i)?.parse().map_err(|_| "seuil invalide")?,
            "--fils" => fils = valeur(&mut i)?.parse().map_err(|_| "fils invalide")?,
            "--sortie-json" => sortie_json = Some(valeur(&mut i)?.into()),
            "--sortie-caviardee" => sortie_cav = Some(valeur(&mut i)?.into()),
            "--sans-propagation" => options.propagation = false,
            "--par-canal" => par_canal = true,
            "--ocr" => tout_ocr = true,
            "--profil" => options.categories = ChoixCategories::depuis_profil(valeur(&mut i)?.parse::<Profil>().map_err(|e| e.to_string())?),
            "--cocher" => a_cocher.push(valeur(&mut i)?.parse::<Categorie>().map_err(|e| e.to_string())?),
            "--decocher" => a_decocher.push(valeur(&mut i)?.parse::<Categorie>().map_err(|e| e.to_string())?),
            "--caviarder" => {
                let t = valeur(&mut i)?;
                options.termes.ajouter_a_caviarder(&t);
            }
            "--garder" => {
                let t = valeur(&mut i)?;
                options.termes.ajouter_a_garder(&t);
            }
            a if a.starts_with("--") => return Err(format!("option inconnue : {a}")),
            a => fichiers.push(a.into()),
        }
        i += 1;
    }
    if fichiers.is_empty() {
        return Err("usage : detecter [--mode cles|regles|fusion] [--dossier-modele DIR] <texte.txt>...".into());
    }
    for c in a_cocher {
        options.categories.cocher(c);
    }
    for c in a_decocher {
        options.categories.decocher(c);
    }
    let t0 = Instant::now();
    let mut modele_brut: Option<Box<dyn ModeleNer>> = None;
    let detecteur = match mode.as_str() {
        "cles" => {
            options.regles_de_contexte = false;
            Detecteur::regles_seules(options)
        }
        "regles" => Detecteur::regles_seules(options),
        "fusion" => {
            let dossier = dossier_modele.ok_or("--dossier-modele est obligatoire en mode fusion")?;
            let modele = charger_modele(&dossier, &OptionsModele { fils, test_de_fumee: true }).map_err(|e| e.to_string())?;
            eprintln!("modèle {} chargé et testé en {} ms", modele.nom(), t0.elapsed().as_millis());
            Detecteur::avec_modele(modele, options)
        }
        "modele" => {
            let dossier = dossier_modele.ok_or("--dossier-modele est obligatoire en mode modele")?;
            modele_brut = Some(charger_modele(&dossier, &OptionsModele { fils, test_de_fumee: true }).map_err(|e| e.to_string())?);
            Detecteur::regles_seules(options)
        }
        autre => return Err(format!("mode inconnu : {autre}")),
    };
    for d in [&sortie_json, &sortie_cav].into_iter().flatten() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    if let Some(d) = &sortie_json {
        std::fs::create_dir_all(d.join("a_verifier")).map_err(|e| e.to_string())?;
    }
    for f in &fichiers {
        let texte = std::fs::read_to_string(f).map_err(|e| format!("{} : {e}", f.display()))?;
        let t = Instant::now();
        let morceaux = if par_canal { canaux(&texte) } else { vec![(0, "texte".to_string(), texte.as_str())] };
        let zones: Vec<Zone> = morceaux
            .iter()
            .enumerate()
            .map(|(i, (_, nom, t))| {
                let z = Zone::lue(format!("{i:02}-{nom}"), GenreZone::Corps, *t);
                if tout_ocr || nom.ends_with("ocr") {
                    z.avec_ocr(None)
                } else {
                    z
                }
            })
            .collect();
        let (mut detections, mut a_verifier) = match &modele_brut {
            Some(m) => {
                let mut v = Vec::new();
                for z in &zones {
                    v.extend(m.detecter(&z.id, &z.texte).map_err(|e| e.to_string())?);
                }
                (v, Vec::new())
            }
            None => {
                let r = detecteur.analyser_zones(&zones).map_err(|e| e.to_string())?;
                (r.detections, r.a_verifier)
            }
        };
        // positions dans le fichier
        for d in detections.iter_mut().chain(a_verifier.iter_mut()) {
            let rang = zones.iter().position(|z| z.id == d.zone).ok_or("zone inconnue")?;
            d.debut += morceaux[rang].0;
            d.fin += morceaux[rang].0;
        }
        detections.sort_by_key(|d| d.debut);
        a_verifier.sort_by_key(|d| d.debut);
        for d in &detections {
            if texte.get(d.debut..d.fin) != Some(d.valeur.as_str()) {
                return Err(format!("position fausse : {d:?}"));
            }
        }
        let nom = f.file_name().and_then(|s| s.to_str()).unwrap_or("texte.txt");
        eprintln!(
            "{nom} : {} octets, {} zone(s), {} détections, {} à vérifier, {:.1} ms",
            texte.len(),
            zones.len(),
            detections.len(),
            a_verifier.len(),
            t.elapsed().as_secs_f64() * 1000.0
        );
        if let Some(d) = &sortie_json {
            let json = serde_json::to_string_pretty(&a_verifier).map_err(|e| e.to_string())?;
            std::fs::write(d.join("a_verifier").join(format!("{nom}.json")), json).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(&detections).map_err(|e| e.to_string())?;
        match &sortie_json {
            Some(d) => std::fs::write(d.join(format!("{nom}.json")), json).map_err(|e| e.to_string())?,
            None => println!("{json}"),
        }
        if let Some(d) = &sortie_cav {
            std::fs::write(d.join(nom), caviarder(&texte, &detections)).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
