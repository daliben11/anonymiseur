//! Ligne de commande de l'anonymiseur.
//!
//! `anonymiseur <fichier ou dossier>... --sortie <dossier>`
//!
//! Règles :
//! - Un dossier est parcouru en profondeur. Seuls les `.pdf` et les `.docx` sont traités.
//! - L'original n'est jamais modifié. Une sortie existante n'est jamais écrasée (suffixe `-2`).
//! - Un document bloqué n'est PAS écrit. Son rapport dit pourquoi.
//! - Le rapport JSON de chaque document ne contient aucune donnée personnelle.
//! - Code de retour non nul si un document au moins est bloqué ou en erreur.

use moteur::{Detecteur, LecteurOcr, Moteur, OptionsDetection, OptionsModele, Reglages};
use noyau::{
    ActionSurZone, ActionZone, Categorie, ChoixCategories, Erreur, IdZone, ModeImages, ModeRevisions, OptionsCaviardage, Profil, RapportDocument, Resultat,
    TermesUtilisateur, ValeurACaviarder,
};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Tous les documents sont exportés.
pub const CODE_FAIT: i32 = 0;
/// Erreur de lecture, d'écriture ou de l'outil.
pub const CODE_ERREUR: i32 = 1;
/// Arguments incorrects.
pub const CODE_USAGE: i32 = 2;
/// Au moins un document est bloqué : il n'est pas exporté.
pub const CODE_BLOQUE: i32 = 3;

/// Nom du dossier des rapports, dans le dossier de sortie.
pub const DOSSIER_RAPPORTS: &str = "rapports";

const AIDE: &str = "\
Usage : anonymiseur <fichier ou dossier>... --sortie <dossier> [options]

L'outil retire les données personnelles des fichiers PDF et DOCX. Il travaille sur cette machine.
Il ne trouve pas tout : une personne doit relire chaque document de sortie.

Sortie : « facture.pdf » devient « facture.anonymise.pdf » dans le dossier de sortie.
Rien n'est écrasé : si le nom existe, l'outil écrit « facture.anonymise-2.pdf ».
Un fichier nommé « *.anonymise.* » n'est jamais repris en entrée.

Ce que l'outil retire :
  --profil masquage|strict  masquage (défaut) : données personnelles directes et références
                            (numéros de facture, de commande, de dossier, de contrat, de client).
                            strict : en plus, les dates et les montants.
  --categories <liste>      Coche seulement ces catégories, à la place du profil. Exemple : NOM,TEL,EMAIL.
  --avec-categorie <liste>  Coche ces catégories en plus.
  --sans-categorie <liste>  Décoche ces catégories. Exemple : --sans-categorie REF,SOCIETE.
  --ajouter <terme>         Terme à caviarder partout, en plus de la détection. Option répétable.
  --garder <terme>          Terme à garder lisible, même si la détection le propose. Option répétable.
  --termes <fichier>        Fichier de termes. Une ligne « [caviarder] » ou « [garder] » ouvre une liste,
                            puis un terme par ligne. Une ligne qui commence par # est ignorée.

Options :
  --sortie <dossier>        Dossier des fichiers de sortie (obligatoire). Il peut être le dossier d'entrée.
  --regles-seules           Détection par les règles seules, sans modèle.
  --modele <dossier>        Dossier du modèle de détection (ONNX). Défaut : modeles/eu-pii-anonimization-multilang.
  --retirer-zone <zone>     Lève le blocage d'une zone non lue : la zone est retirée de la sortie.
  --couvrir-zone <zone>     Lève le blocage d'une zone non lue : la zone est couverte d'un pavé.
                            <zone> : l'identifiant donné dans le résumé. Pour un seul fichier : « fichier.docx::zone ».
  --images ocr|pave         ocr : noircir les mots trouvés dans une image (défaut). pave : remplacer toute image.
  --revisions accepter|garder   DOCX : accepter les révisions après le caviardage (défaut), ou les garder.
  --tout-en-image           PDF : remplacer chaque page par son image caviardée.
  --sans-ocr                Ne lit aucune image et ne relit pas la sortie. L'export est alors toujours bloqué.
  --valeurs <fichier.json>  Remplace la détection par une liste de valeurs (format de verite.json). Pour les mesures.
  --table-jetons <dossier>  Écrit la table jeton -> valeur dans ce dossier. ATTENTION : données personnelles en clair.
  --zones                   Liste les zones de chaque fichier et leur état. N'écrit aucune sortie.
  --liste-categories        Affiche les catégories et les profils.
  --aide                    Affiche ce texte.

Contrôle : après le caviardage, l'outil relit le fichier écrit (octets, puis image de chaque page).
S'il retrouve une valeur retirée, ou s'il ne peut pas lire une partie, le document est bloqué.

Codes de retour : 0 = tous les documents sont exportés ; 1 = erreur, ou aucun document à traiter ;
2 = arguments incorrects ; 3 = un document au moins est bloqué (il n'est pas écrit).";

/// Texte de `--liste-categories` : chaque catégorie, son libellé, et les profils qui la cochent.
fn texte_des_categories() -> String {
    let mut t = String::from("Catégories (étiquette, libellé, profils qui la cochent) :\n");
    for c in Categorie::TOUTES {
        let profils: Vec<&str> = Profil::TOUS
            .iter()
            .filter(|p| p.categories().contains(&c))
            .map(|p| if *p == Profil::Masquage { "masquage" } else { "strict" })
            .collect();
        t.push_str(&format!("  {:<16} {:<44} {}\n", c.etiquette(), c.libelle(), profils.join(", ")));
    }
    t.push_str("Profil par défaut : masquage.");
    t
}

/// Lit `masquage`, `strict` et les noms longs du profil strict.
fn lire_profil(s: &str) -> Result<Profil, String> {
    match s.to_lowercase().replace('-', "_").as_str() {
        "masquage" => Ok(Profil::Masquage),
        "strict" | "stricte" | "anonymisation_stricte" => Ok(Profil::AnonymisationStricte),
        autre => Err(format!("--profil : « {autre} » n'est ni « masquage » ni « strict »")),
    }
}

/// Lit une liste d'étiquettes de catégories séparées par des virgules. La casse ne compte pas.
fn lire_categories(option: &str, liste: &str) -> Result<Vec<Categorie>, String> {
    let mut out = Vec::new();
    for mot in liste.split(',').map(|m| m.trim()).filter(|m| !m.is_empty()) {
        let etiquette = mot.to_uppercase().replace('-', "_");
        let c = etiquette.parse::<Categorie>().map_err(|_| {
            format!(
                "{option} : catégorie inconnue « {mot} ». Catégories : {}",
                Categorie::TOUTES.iter().map(|c| c.etiquette()).collect::<Vec<_>>().join(", ")
            )
        })?;
        out.push(c);
    }
    if out.is_empty() {
        return Err(format!("{option} demande au moins une catégorie"));
    }
    Ok(out)
}

/// Lit un fichier de termes.
///
/// Format texte : une ligne `[caviarder]` ou `[garder]` ouvre une liste ; puis un terme par ligne.
/// Une ligne vide ou qui commence par `#` est ignorée. Un terme placé avant toute liste est une erreur :
/// l'outil ne devine pas si le terme est à caviarder ou à garder.
/// Format JSON accepté aussi : `{"a_caviarder":["..."],"a_garder":["..."]}`.
fn lire_fichier_termes(texte: &str) -> Result<TermesUtilisateur, String> {
    let texte = texte.trim_start_matches('\u{feff}');
    if texte.trim_start().starts_with('{') {
        return serde_json::from_str::<TermesUtilisateur>(texte).map_err(|e| format!("JSON incorrect ({e})"));
    }
    let mut termes = TermesUtilisateur::default();
    let mut liste: Option<bool> = None; // Some(true) : à caviarder
    for (n, ligne) in texte.lines().enumerate() {
        let l = ligne.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        match l.to_lowercase().as_str() {
            "[caviarder]" => liste = Some(true),
            "[garder]" => liste = Some(false),
            _ if l.starts_with('[') && l.ends_with(']') => return Err(format!("ligne {} : liste inconnue {l}. Listes : [caviarder] et [garder]", n + 1)),
            _ => match liste {
                Some(true) => {
                    termes.ajouter_a_caviarder(l);
                }
                Some(false) => {
                    termes.ajouter_a_garder(l);
                }
                None => return Err(format!("ligne {} : le terme est avant toute liste. Écrivez d'abord [caviarder] ou [garder]", n + 1)),
            },
        }
    }
    Ok(termes)
}

#[derive(Debug, Default)]
struct Arguments {
    entrees: Vec<PathBuf>,
    sortie: Option<PathBuf>,
    regles_seules: bool,
    modele: Option<PathBuf>,
    /// (fichier facultatif, zone, action)
    actions: Vec<(Option<String>, IdZone, ActionZone)>,
    options: OptionsCaviardage,
    sans_ocr: bool,
    valeurs: Option<PathBuf>,
    table_jetons: Option<PathBuf>,
    zones: bool,
    aide: bool,
    liste_categories: bool,
    profil: Profil,
    /// `--categories` : liste exacte, à la place du profil.
    categories: Option<Vec<Categorie>>,
    avec_categories: Vec<Categorie>,
    sans_categories: Vec<Categorie>,
    a_caviarder: Vec<String>,
    a_garder: Vec<String>,
    fichiers_termes: Vec<PathBuf>,
}

impl Arguments {
    /// Catégories cochées : profil, puis `--categories`, puis `--avec-categorie`, puis `--sans-categorie`.
    fn choix_categories(&self) -> ChoixCategories {
        let mut choix = match &self.categories {
            Some(liste) => liste.iter().copied().collect(),
            None => ChoixCategories::depuis_profil(self.profil),
        };
        for c in &self.avec_categories {
            choix.cocher(*c);
        }
        for c in &self.sans_categories {
            choix.decocher(*c);
        }
        choix
    }

    /// Termes des options `--ajouter`, `--garder` et `--termes`.
    fn termes(&self) -> Result<TermesUtilisateur, String> {
        let mut termes = TermesUtilisateur::default();
        for f in &self.fichiers_termes {
            let texte = std::fs::read_to_string(f).map_err(|e| format!("--termes : {}", Erreur::fichier(f, e)))?;
            let lus = lire_fichier_termes(&texte).map_err(|e| format!("--termes « {} » : {e}", f.display()))?;
            for t in &lus.a_caviarder {
                termes.ajouter_a_caviarder(t);
            }
            for t in &lus.a_garder {
                termes.ajouter_a_garder(t);
            }
        }
        for t in &self.a_caviarder {
            termes.ajouter_a_caviarder(t);
        }
        for t in &self.a_garder {
            termes.ajouter_a_garder(t);
        }
        Ok(termes)
    }
}

fn lire_arguments(arguments: &[String]) -> Result<Arguments, String> {
    let mut a = Arguments::default();
    let mut i = 0;
    while i < arguments.len() {
        let arg = arguments[i].as_str();
        let mut valeur = |nom: &str| -> Result<String, String> {
            i += 1;
            arguments.get(i).cloned().ok_or_else(|| format!("l'option {nom} demande une valeur"))
        };
        match arg {
            "--aide" | "--help" | "-h" => a.aide = true,
            "--sortie" => a.sortie = Some(PathBuf::from(valeur(arg)?)),
            "--regles-seules" => a.regles_seules = true,
            "--modele" => a.modele = Some(PathBuf::from(valeur(arg)?)),
            "--retirer-zone" | "--couvrir-zone" => {
                let action = if arg == "--retirer-zone" { ActionZone::Retirer } else { ActionZone::Couvrir };
                let v = valeur(arg)?;
                let (fichier, zone) = match v.split_once("::") {
                    Some((f, z)) => (Some(f.to_string()), z.to_string()),
                    None => (None, v),
                };
                if zone.is_empty() {
                    return Err(format!("l'option {arg} demande un identifiant de zone"));
                }
                a.actions.push((fichier, IdZone::from(zone), action));
            }
            "--images" => {
                a.options.images = match valeur(arg)?.as_str() {
                    "ocr" => ModeImages::Ocr,
                    "pave" => ModeImages::Pave,
                    autre => return Err(format!("--images : « {autre} » n'est ni « ocr » ni « pave »")),
                }
            }
            "--revisions" => {
                a.options.revisions = match valeur(arg)?.as_str() {
                    "accepter" => ModeRevisions::Accepter,
                    "garder" => ModeRevisions::Garder,
                    autre => return Err(format!("--revisions : « {autre} » n'est ni « accepter » ni « garder »")),
                }
            }
            "--tout-en-image" => a.options.tout_en_image = true,
            "--sans-ocr" => a.sans_ocr = true,
            "--valeurs" => a.valeurs = Some(PathBuf::from(valeur(arg)?)),
            "--table-jetons" => a.table_jetons = Some(PathBuf::from(valeur(arg)?)),
            "--zones" => a.zones = true,
            "--liste-categories" => a.liste_categories = true,
            "--profil" => a.profil = lire_profil(&valeur(arg)?)?,
            "--categories" => a.categories = Some(lire_categories(arg, &valeur(arg)?)?),
            "--avec-categorie" => a.avec_categories.extend(lire_categories(arg, &valeur(arg)?)?),
            "--sans-categorie" => a.sans_categories.extend(lire_categories(arg, &valeur(arg)?)?),
            "--ajouter" | "--garder" => {
                let terme = valeur(arg)?.trim().to_string();
                if terme.is_empty() {
                    return Err(format!("l'option {arg} demande un terme non vide"));
                }
                if arg == "--ajouter" {
                    a.a_caviarder.push(terme);
                } else {
                    a.a_garder.push(terme);
                }
            }
            "--termes" => a.fichiers_termes.push(PathBuf::from(valeur(arg)?)),
            autre if autre.starts_with("--") => return Err(format!("option inconnue : {autre}")),
            _ => a.entrees.push(PathBuf::from(arg)),
        }
        i += 1;
    }
    if a.aide || a.liste_categories {
        return Ok(a);
    }
    if a.entrees.is_empty() {
        return Err("donnez au moins un fichier ou un dossier".to_string());
    }
    if a.sortie.is_none() && !a.zones {
        return Err("l'option --sortie <dossier> est obligatoire".to_string());
    }
    if a.regles_seules && a.modele.is_some() {
        return Err("--regles-seules et --modele ne vont pas ensemble".to_string());
    }
    Ok(a)
}

/// Message quand le modèle manque ou ne se charge pas. Il propose `--regles-seules`.
fn message_modele_absent(detail: &str) -> String {
    format!(
        "Le modèle de détection est absent ou ne se charge pas.\n  Détail : {detail}\n\
         Sans modèle, l'outil ne trouve ni les noms sans civilité ni les sociétés.\n\
         Deux solutions :\n  1. donnez le dossier du modèle : --modele <dossier> ;\n  2. travaillez sans modèle : ajoutez --regles-seules."
    )
}

/// Dossier du modèle : celui de `--modele`, sinon le modèle par défaut dans `modeles/`
/// du dossier courant, puis à côté du programme.
fn dossier_du_modele(demande: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(d) = demande {
        if !d.is_dir() {
            return Err(format!("le dossier « {} » n'existe pas", d.display()));
        }
        return Ok(d.to_path_buf());
    }
    let nom = Path::new("modeles").join(detection_dossier_par_defaut());
    let mut candidats = vec![nom.clone()];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            candidats.push(d.join(&nom));
        }
    }
    candidats
        .iter()
        .find(|c| c.is_dir())
        .cloned()
        .ok_or_else(|| format!("dossier « {} » introuvable, ni dans le dossier courant ni à côté du programme", nom.display()))
}

fn detection_dossier_par_defaut() -> &'static str {
    "eu-pii-anonimization-multilang"
}

/// État d'un document à la fin du traitement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Etat {
    Fait,
    Bloque,
    Erreur,
}

impl Etat {
    fn nom(&self) -> &'static str {
        match self {
            Etat::Fait => "fait",
            Etat::Bloque => "bloque",
            Etat::Erreur => "erreur",
        }
    }
}

/// Chemin d'un fichier d'entrée par rapport à l'entrée donnée (dossier ou fichier).
/// Sert à refaire l'arborescence dans le dossier de sortie.
fn chemin_relatif(fichier: &Path, entrees: &[PathBuf]) -> PathBuf {
    for e in entrees {
        if e.is_dir() {
            if let Ok(r) = fichier.strip_prefix(e) {
                return r.to_path_buf();
            }
        }
    }
    fichier.file_name().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("document"))
}

/// Actions de la ligne de commande qui visent ce fichier et une zone qu'il possède.
fn actions_pour(fichier: &Path, zones: &[noyau::Zone], demandees: &[(Option<String>, IdZone, ActionZone)]) -> Vec<ActionSurZone> {
    let nom = fichier.file_name().and_then(|n| n.to_str()).unwrap_or("");
    demandees
        .iter()
        .filter(|(f, z, _)| f.as_deref().map_or(true, |f| f == nom || Path::new(f) == fichier) && zones.iter().any(|x| &x.id == z))
        .map(|(_, z, a)| ActionSurZone { zone: z.clone(), action: *a })
        .collect()
}

struct Contexte<'a> {
    moteur: &'a Moteur,
    mode: &'a str,
    reglages: &'a Reglages,
    args: &'a Arguments,
    json_valeurs: Option<String>,
    /// Zones des actions réellement demandées à un document.
    actions_servies: std::cell::RefCell<Vec<IdZone>>,
}

/// Rapport écrit sur le disque. Aucune donnée personnelle.
fn json_du_rapport(
    ctx: &Contexte,
    entree: &Path,
    etat: Etat,
    rapport: Option<&RapportDocument>,
    erreur: Option<&Erreur>,
    secondes: f64,
    durees: Option<moteur::Durees>,
) -> serde_json::Value {
    serde_json::json!({
        "outil": format!("anonymiseur {}", env!("CARGO_PKG_VERSION")),
        "mode": ctx.mode,
        "profil": ctx.reglages.categories.profil().map(|p| p.etiquette()),
        "categories": ctx.reglages.categories.cochees(),
        // Les termes sont des données de l'utilisateur : seul leur nombre est écrit.
        "termes": { "a_caviarder": ctx.reglages.termes.a_caviarder.len(), "a_garder": ctx.reglages.termes.a_garder.len() },
        "durees": durees,
        "modele": ctx.moteur.detecteur().nom_du_modele(),
        "ocr": ctx.moteur.nom_ocr(),
        "entree": entree.display().to_string(),
        "etat": etat.nom(),
        "erreur": erreur.map(|e| e.to_string()),
        "secondes": (secondes * 1000.0).round() / 1000.0,
        "rapport": rapport.map(|r| r.sans_valeurs()),
    })
}

struct Bilan {
    etat: Etat,
    lignes: Vec<String>,
    /// Le PDF était abîmé : la lecture l'a réparé.
    repare: bool,
    /// Nombre de numéros à vérifier.
    a_verifier: usize,
}

/// « NOM 5, TEL 2 » : le nombre de détections par catégorie.
fn detail_des_detections(rapport: &RapportDocument) -> String {
    let par: Vec<String> = rapport
        .detections_par_categorie()
        .iter()
        .map(|(c, n)| format!("{} {n}", c.etiquette()))
        .collect();
    if par.is_empty() {
        String::new()
    } else {
        format!(" : {}", par.join(", "))
    }
}

fn traiter_un(ctx: &Contexte, fichier: &Path, sortie: &Path) -> Bilan {
    let debut = Instant::now();
    let relatif = chemin_relatif(fichier, &ctx.args.entrees);
    let dossier = sortie.join(relatif.parent().unwrap_or(Path::new("")));
    let resultat: Resultat<moteur::DocumentTraite> = (|| {
        let nom = fichier.file_name().and_then(|n| n.to_str()).unwrap_or("");
        match &ctx.json_valeurs {
            Some(json) => {
                let valeurs: Vec<ValeurACaviarder> = noyau::verite::lire_valeurs(json, nom)?;
                // les zones servent seulement à choisir les actions de ce fichier
                let analyse = ctx.moteur.analyser(fichier)?;
                let actions = actions_pour(fichier, &analyse.zones, &ctx.args.actions);
                ctx.actions_servies.borrow_mut().extend(actions.iter().map(|a| a.zone.clone()));
                ctx.moteur.traiter_avec_valeurs(fichier, valeurs, &actions)
            }
            None => {
                let analyse = ctx.moteur.analyser(fichier)?;
                let actions = actions_pour(fichier, &analyse.zones, &ctx.args.actions);
                ctx.actions_servies.borrow_mut().extend(actions.iter().map(|a| a.zone.clone()));
                ctx.moteur.traiter_analyse(&analyse, &actions)
            }
        }
    })();
    let mut lignes = Vec::new();
    let durees = resultat.as_ref().ok().map(|d| d.durees);
    let (etat, rapport, erreur, table) = match resultat {
        Err(e) => {
            lignes.push(format!("ERREUR   {} : {e}", fichier.display()));
            (Etat::Erreur, None, Some(e), None)
        }
        Ok(mut doc) => {
            let n = doc.rapport.detections.len();
            if doc.rapport.est_bloque() {
                lignes.push(format!(
                    "BLOQUÉ   {} : aucun fichier écrit ({n} détection(s){})",
                    fichier.display(),
                    detail_des_detections(&doc.rapport)
                ));
                let mut vues: Vec<String> = Vec::new();
                for r in doc.rapport.decision.raisons() {
                    let m = r.message();
                    if !vues.contains(&m) {
                        vues.push(m);
                    }
                }
                let total = vues.len();
                for m in vues.iter().take(12) {
                    lignes.push(format!("           - {m}"));
                }
                if total > 12 {
                    lignes.push(format!("           - et {} autre(s) raison(s) : voir le rapport", total - 12));
                }
                (Etat::Bloque, Some(doc.rapport), None, Some(doc.table))
            } else {
                match moteur::exporter(&mut doc, &dossier) {
                    Ok(chemin) => {
                        lignes.push(format!(
                            "FAIT     {} -> {} ({n} détection(s){})",
                            fichier.display(),
                            chemin.display(),
                            detail_des_detections(&doc.rapport)
                        ));
                        (Etat::Fait, Some(doc.rapport), None, Some(doc.table))
                    }
                    Err(e) => {
                        lignes.push(format!("ERREUR   {} : {e}", fichier.display()));
                        (Etat::Erreur, Some(doc.rapport), Some(e), None)
                    }
                }
            }
        }
    };
    if let Some(r) = &rapport {
        for a in r
            .avertissements
            .iter()
            .filter(|a| {
                a.starts_with("Image «")
                    || a.contains("pavé")
                    || a.contains("signature")
                    || a.starts_with(moteur::AVERTISSEMENT_PDF_ABIME)
                    || a.starts_with(moteur::AVERTISSEMENT_A_VERIFIER)
                    || a.contains("nom neutre")
            })
        {
            lignes.push(format!("           ! {a}"));
        }
    }
    // Rapport JSON, sans valeur. Écrit pour chaque document, bloqué ou non.
    let repare = rapport
        .as_ref()
        .is_some_and(|r| r.avertissements.iter().any(|a| a.starts_with(moteur::AVERTISSEMENT_PDF_ABIME)));
    let a_verifier = rapport.as_ref().map_or(0, |r| r.a_verifier.len());
    if let Some(d) = durees {
        lignes.push(format!(
            "           temps : {:.2} s (lecture {:.2}, détection {:.2}, caviardage {:.2}, contrôle {:.2})",
            d.total(),
            d.extraction,
            d.detection,
            d.caviardage,
            d.controle
        ));
    }
    let json = json_du_rapport(ctx, fichier, etat, rapport.as_ref(), erreur.as_ref(), debut.elapsed().as_secs_f64(), durees);
    let dossier_rapports = sortie.join(DOSSIER_RAPPORTS).join(relatif.parent().unwrap_or(Path::new("")));
    let nom_rapport = format!("{}.rapport.json", relatif.file_name().and_then(|n| n.to_str()).unwrap_or("document"));
    let ecrit = std::fs::create_dir_all(&dossier_rapports)
        .map_err(|e| Erreur::fichier(&dossier_rapports, e))
        .and_then(|_| serde_json::to_vec_pretty(&json).map_err(Erreur::from))
        .and_then(|octets| moteur::ecrire_sans_ecraser(&dossier_rapports, &nom_rapport, &octets));
    let mut etat = etat;
    match ecrit {
        Ok(p) => lignes.push(format!("           rapport : {}", p.display())),
        Err(e) => {
            lignes.push(format!("           ERREUR : rapport non écrit ({e})"));
            if etat == Etat::Fait {
                etat = Etat::Erreur;
            }
        }
    }
    // Table jeton -> valeur : seulement sur demande, hors du dossier de sortie.
    if let (Some(dossier_table), Some(table)) = (&ctx.args.table_jetons, table) {
        let nom_table = format!("{}.jetons.json", relatif.file_name().and_then(|n| n.to_str()).unwrap_or("document"));
        let ecrit = std::fs::create_dir_all(dossier_table)
            .map_err(|e| Erreur::fichier(dossier_table, e))
            .and_then(|_| serde_json::to_vec_pretty(&table).map_err(Erreur::from))
            .and_then(|octets| moteur::ecrire_sans_ecraser(dossier_table, &nom_table, &octets));
        match ecrit {
            Ok(p) => lignes.push(format!("           table des jetons (DONNÉES PERSONNELLES EN CLAIR) : {}", p.display())),
            Err(e) => lignes.push(format!("           ERREUR : table des jetons non écrite ({e})")),
        }
    }
    Bilan {
        etat,
        lignes,
        repare,
        a_verifier,
    }
}

fn lister_zones(moteur: &Moteur, fichiers: &[PathBuf]) -> i32 {
    let mut code = CODE_FAIT;
    for f in fichiers {
        println!("{}", f.display());
        match moteur.analyser(f) {
            Err(e) => {
                println!("  ERREUR : {e}");
                code = CODE_ERREUR;
            }
            Ok(a) => {
                for z in &a.zones {
                    let raison = z.etat.raison().map(|r| format!(" : {r}")).unwrap_or_default();
                    println!("  {:<48} {:<24} {}{}", z.id.as_str(), z.genre.libelle(), z.etat.libelle(), raison);
                }
                if a.zones_non_lues().next().is_some() {
                    code = CODE_BLOQUE;
                }
            }
        }
    }
    code
}

/// Dossiers que le tri ne lit pas, pour un dossier de sortie donné (défaut M7).
///
/// - Le dossier des rapports, toujours.
/// - Le dossier de sortie, sauf s'il est lui-même un dossier d'entrée : dans ce cas, les sorties
///   sont écrites à côté des originaux, et leur nom en `.anonymise.` suffit à les écarter.
fn dossiers_exclus(entrees: &[PathBuf], sortie: &Path) -> Vec<PathBuf> {
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let s = canon(sortie);
    let mut exclus = vec![sortie.join(DOSSIER_RAPPORTS)];
    if !entrees.iter().any(|e| e.is_dir() && canon(e) == s) {
        exclus.push(sortie.to_path_buf());
    }
    exclus
}

/// Lance la commande. `arguments` ne contient pas le nom du programme.
/// Écrit le résumé en français sur la sortie standard et rend le code de retour.
pub fn executer(arguments: &[String]) -> i32 {
    let args = match lire_arguments(arguments) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Erreur : {e}.\n\n{AIDE}");
            return CODE_USAGE;
        }
    };
    if args.aide {
        println!("{AIDE}");
        return CODE_FAIT;
    }
    if args.liste_categories {
        println!("{}", texte_des_categories());
        return CODE_FAIT;
    }
    let termes = match args.termes() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("Erreur : {e}.");
            return CODE_USAGE;
        }
    };
    let reglages = Reglages {
        categories: args.choix_categories(),
        termes,
        caviardage: args.options.clone(),
    };
    if reglages.categories.is_empty() && reglages.termes.a_caviarder.is_empty() && args.valeurs.is_none() && !args.zones {
        eprintln!("Erreur : aucune catégorie n'est cochée et aucun terme n'est à caviarder. L'outil ne retirerait rien.");
        return CODE_USAGE;
    }
    let sortie = args.sortie.clone().unwrap_or_default();
    if !args.zones {
        let canon = |p: &Path| p.canonicalize().ok();
        if sortie.is_file() {
            eprintln!("Erreur : --sortie « {} » est un fichier. Donnez un dossier.", sortie.display());
            return CODE_USAGE;
        }
        if let Some(t) = &args.table_jetons {
            let dans_sortie = match (canon(t), canon(&sortie)) {
                (Some(t), Some(s)) => t.starts_with(s),
                _ => t.starts_with(&sortie),
            };
            if dans_sortie {
                eprintln!("Erreur : la table des jetons contient les données en clair. Son dossier doit être hors du dossier de sortie.");
                return CODE_USAGE;
            }
        }
    }
    let exclus: Vec<PathBuf> = if args.zones { Vec::new() } else { dossiers_exclus(&args.entrees, &sortie) };
    let tri = match moteur::trier(&args.entrees, &exclus) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("Erreur : {e}");
            return CODE_ERREUR;
        }
    };

    let json_valeurs = match &args.valeurs {
        None => None,
        Some(p) => match std::fs::read_to_string(p) {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("Erreur : {}", Erreur::fichier(p, e));
                return CODE_ERREUR;
            }
        },
    };
    let options_detection = OptionsDetection {
        categories: reglages.categories.clone(),
        termes: reglages.termes.clone(),
        ..OptionsDetection::default()
    };
    let (detecteur, mode) = if json_valeurs.is_some() {
        (Detecteur::regles_seules(options_detection), "valeurs")
    } else if args.regles_seules {
        (Detecteur::regles_seules(options_detection), "regles_seules")
    } else {
        let charge = dossier_du_modele(args.modele.as_deref()).and_then(|d| detection_charger(&d, options_detection).map_err(|e| e.to_string()));
        match charge {
            Ok(d) => (d, "fusion"),
            Err(e) => {
                eprintln!("Erreur : {}", message_modele_absent(&e));
                return CODE_ERREUR;
            }
        }
    };
    let ocr: Option<Box<dyn LecteurOcr>> = if args.sans_ocr {
        None
    } else {
        match moteur::lecteur_ocr_du_produit() {
            Ok(o) => Some(o),
            Err(e) => {
                eprintln!("Erreur : {e}\nPour travailler sans OCR, ajoutez --sans-ocr : l'export sera alors toujours bloqué.");
                return CODE_ERREUR;
            }
        }
    };
    let moteur = Moteur::avec_reglages(detecteur, ocr, reglages.clone());
    let nom_profil = match reglages.categories.profil() {
        Some(p) => p.libelle().to_string(),
        None => format!("choix personnel ({} catégorie(s))", reglages.categories.len()),
    };
    eprintln!(
        "Mode : {mode}. Profil : {nom_profil}. Modèle : {}. OCR : {}.",
        moteur.detecteur().nom_du_modele().unwrap_or("aucun"),
        moteur.nom_ocr().unwrap_or("aucun")
    );
    if !reglages.termes.est_vide() {
        eprintln!(
            "Termes : {} à caviarder, {} à garder.",
            reglages.termes.a_caviarder.len(),
            reglages.termes.a_garder.len()
        );
    }

    if args.zones {
        return lister_zones(&moteur, &tri.retenus);
    }

    let ctx = Contexte {
        moteur: &moteur,
        mode,
        reglages: &reglages,
        args: &args,
        json_valeurs,
        actions_servies: Default::default(),
    };
    let (mut faits, mut bloques, mut erreurs) = (0usize, 0usize, 0usize);
    let (mut repares, mut a_verifier) = (0usize, 0usize);
    for f in &tri.retenus {
        let bilan = traiter_un(&ctx, f, &sortie);
        for l in &bilan.lignes {
            println!("{l}");
        }
        match bilan.etat {
            Etat::Fait => faits += 1,
            Etat::Bloque => bloques += 1,
            Etat::Erreur => erreurs += 1,
        }
        repares += usize::from(bilan.repare);
        a_verifier += bilan.a_verifier;
    }
    for (fichier, zone, _) in &args.actions {
        let servie = ctx.actions_servies.borrow().iter().any(|z| z == zone);
        if !servie {
            let ou = fichier.as_deref().map(|f| format!(" dans « {f} »")).unwrap_or_default();
            println!("ATTENTION : la zone « {zone} » n'existe{ou} dans aucun document traité. L'action n'a rien fait.");
        }
    }
    let (sorties, autres): (Vec<_>, Vec<_>) = tri.ignores.iter().partition(|(p, _)| moteur::est_une_sortie(p));
    for (p, raison) in &autres {
        println!("IGNORÉ   {} : {raison}", p.display());
    }
    if sorties.len() > 3 {
        println!("IGNORÉ   {} fichier(s) déjà produits par l'outil (nom en .anonymise.) : jamais repris en entrée", sorties.len());
    } else {
        for (p, raison) in &sorties {
            println!("IGNORÉ   {} : {raison}", p.display());
        }
    }
    println!();
    println!(
        "Résumé : {} document(s). {faits} exporté(s), {bloques} bloqué(s), {erreurs} en erreur, {} fichier(s) ignoré(s).",
        tri.retenus.len(),
        tri.ignores.len()
    );
    if repares > 0 {
        println!("ATTENTION : {repares} PDF abîmé(s), réparé(s) à la lecture. Une partie du texte est peut-être perdue : comparez chaque sortie avec l'original.");
    }
    if a_verifier > 0 {
        println!("À VÉRIFIER : {a_verifier} numéro(s) ressemblent à un numéro de sécurité sociale, mais leur clé est fausse. L'outil ne les a PAS retirés. Leur place est dans le rapport (a_verifier).");
    }
    if bloques > 0 {
        println!("Un document bloqué n'est pas écrit. Pour lever le blocage d'une zone : --retirer-zone <zone> ou --couvrir-zone <zone>.");
    }
    if faits > 0 {
        println!("Relisez chaque document exporté : l'outil ne trouve pas toutes les données personnelles.");
    }
    if tri.retenus.is_empty() {
        println!("Aucun document à traiter : donnez un fichier .pdf ou .docx qui n'est pas déjà une sortie de l'outil.");
        return CODE_ERREUR;
    }
    if bloques > 0 {
        CODE_BLOQUE
    } else if erreurs > 0 {
        CODE_ERREUR
    } else {
        CODE_FAIT
    }
}

/// Charge le modèle. Pas de repli muet vers les règles seules : l'utilisateur doit le demander.
fn detection_charger(dossier: &Path, options: OptionsDetection) -> Resultat<Detecteur> {
    match Detecteur::depuis_dossier(dossier, &OptionsModele::default(), options) {
        (d, None) => Ok(d),
        (_, Some(e)) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Result<Arguments, String> {
        lire_arguments(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn arguments_de_base() {
        let a = args(&["dossier", "a.pdf", "--sortie", "out", "--regles-seules"]).unwrap();
        assert_eq!(a.entrees.len(), 2);
        assert_eq!(a.sortie, Some(PathBuf::from("out")));
        assert!(a.regles_seules && a.modele.is_none());
        let a = args(&[
            "a.pdf",
            "--sortie",
            "out",
            "--modele",
            "m",
            "--images",
            "pave",
            "--revisions",
            "garder",
            "--tout-en-image",
        ])
        .unwrap();
        assert_eq!(a.modele, Some(PathBuf::from("m")));
        assert_eq!(
            (a.options.images, a.options.revisions, a.options.tout_en_image),
            (ModeImages::Pave, ModeRevisions::Garder, true)
        );
    }

    #[test]
    fn arguments_refuses() {
        assert!(args(&["a.pdf"]).is_err()); // pas de --sortie
        assert!(args(&["--sortie", "out"]).is_err()); // pas d'entrée
        assert!(args(&["a.pdf", "--sortie"]).is_err());
        assert!(args(&["a.pdf", "--sortie", "o", "--truc"]).is_err());
        assert!(args(&["a.pdf", "--sortie", "o", "--images", "flou"]).is_err());
        assert!(args(&["a.pdf", "--sortie", "o", "--regles-seules", "--modele", "m"]).is_err());
        assert!(args(&["a.pdf", "--zones"]).is_ok());
        assert_eq!(executer(&["a.pdf".to_string()]), CODE_USAGE);
    }

    #[test]
    fn actions_par_zone() {
        let a = args(&[
            "d",
            "--sortie",
            "o",
            "--retirer-zone",
            "word/embeddings/c.xlsx",
            "--couvrir-zone",
            "b.docx::word/media/image1.png",
        ])
        .unwrap();
        assert_eq!(a.actions.len(), 2);
        assert_eq!(a.actions[0], (None, IdZone::from("word/embeddings/c.xlsx"), ActionZone::Retirer));
        assert_eq!(a.actions[1].0.as_deref(), Some("b.docx"));
        let zones = vec![noyau::Zone::non_prise_en_charge(
            "word/embeddings/c.xlsx",
            noyau::GenreZone::ObjetIncorpore,
            "classeur",
        )];
        // la première action vise une zone du fichier ; la seconde vise un autre fichier
        let pour_a = actions_pour(Path::new("x/a.docx"), &zones, &a.actions);
        assert_eq!(pour_a.len(), 1);
        assert_eq!(pour_a[0].action, ActionZone::Retirer);
        // une zone absente du fichier n'est pas demandée à la crate de format
        assert!(actions_pour(Path::new("x/a.docx"), &[], &a.actions).is_empty());
    }

    #[test]
    fn chemins_relatifs() {
        let d = std::env::temp_dir();
        let entrees = vec![d.clone()];
        assert_eq!(chemin_relatif(&d.join("a/b.pdf"), &entrees), PathBuf::from("a/b.pdf"));
        assert_eq!(chemin_relatif(Path::new("/ailleurs/c.docx"), &entrees), PathBuf::from("c.docx"));
    }

    #[test]
    fn profil_et_categories() {
        let a = args(&["a.pdf", "--sortie", "o"]).unwrap();
        assert_eq!(a.choix_categories().profil(), Some(Profil::Masquage));
        assert!(a.choix_categories().est_cochee(Categorie::Reference));
        assert!(!a.choix_categories().est_cochee(Categorie::Date));
        let a = args(&["a.pdf", "--sortie", "o", "--profil", "strict"]).unwrap();
        assert_eq!(a.choix_categories().profil(), Some(Profil::AnonymisationStricte));
        assert!(a.choix_categories().est_cochee(Categorie::Montant));
        let a = args(&["a.pdf", "--sortie", "o", "--sans-categorie", "ref,SOCIETE"]).unwrap();
        let c = a.choix_categories();
        assert!(!c.est_cochee(Categorie::Reference) && !c.est_cochee(Categorie::Societe) && c.est_cochee(Categorie::Nom));
        let a = args(&["a.pdf", "--sortie", "o", "--categories", "NOM,TEL", "--avec-categorie", "date"]).unwrap();
        assert_eq!(a.choix_categories().cochees(), vec![Categorie::Tel, Categorie::Nom, Categorie::Date]);
        assert!(args(&["a.pdf", "--sortie", "o", "--profil", "leger"]).is_err());
        assert!(args(&["a.pdf", "--sortie", "o", "--categories", "NOM,TRUC"]).is_err());
        assert!(args(&["a.pdf", "--sortie", "o", "--sans-categorie", ","]).is_err());
        assert!(texte_des_categories().contains("REF"));
    }

    #[test]
    fn termes_de_la_ligne_et_du_fichier() {
        let a = args(&["a.pdf", "--sortie", "o", "--ajouter", "Projet Atlas", "--ajouter", "X-42", "--garder", "Saunier Duval"]).unwrap();
        let t = a.termes().unwrap();
        assert_eq!(t.a_caviarder, vec!["Projet Atlas", "X-42"]);
        assert_eq!(t.a_garder, vec!["Saunier Duval"]);
        assert!(args(&["a.pdf", "--sortie", "o", "--ajouter", "  "]).is_err());
        let t = lire_fichier_termes("# commentaire\n[caviarder]\nProjet Atlas\n\n[garder]\nSaunier Duval\nAgence nationale de l'habitat\n").unwrap();
        assert_eq!(t.a_caviarder, vec!["Projet Atlas"]);
        assert_eq!(t.a_garder.len(), 2);
        assert!(lire_fichier_termes("Projet Atlas\n").is_err(), "un terme hors liste est refusé");
        assert!(lire_fichier_termes("[autre]\nx\n").is_err());
        let t = lire_fichier_termes(r#"{"a_garder":["Saunier Duval"]}"#).unwrap();
        assert_eq!((t.a_caviarder.len(), t.a_garder.len()), (0, 1));
        assert_eq!(executer(&["a.pdf".into(), "--sortie".into(), "o".into(), "--termes".into(), "/absent/termes.txt".into()]), CODE_USAGE);
    }

    #[test]
    fn dossiers_exclus_du_tri() {
        let d = std::env::temp_dir().join(format!("anonymiseur-cli-exclus-{}", std::process::id()));
        std::fs::create_dir_all(d.join("sous")).unwrap();
        // sortie dans le dossier d'entrée : elle est exclue en entier
        let e = dossiers_exclus(&[d.clone()], &d.join("sous"));
        assert!(e.contains(&d.join("sous")) && e.contains(&d.join("sous").join(DOSSIER_RAPPORTS)));
        // sortie égale au dossier d'entrée : seuls les rapports sont exclus
        let e = dossiers_exclus(&[d.clone()], &d);
        assert_eq!(e, vec![d.join(DOSSIER_RAPPORTS)]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn message_du_modele_absent() {
        let m = message_modele_absent("dossier introuvable");
        assert!(m.contains("--regles-seules") && m.contains("--modele"));
        assert!(dossier_du_modele(Some(Path::new("/absent/modele"))).is_err());
    }
}
