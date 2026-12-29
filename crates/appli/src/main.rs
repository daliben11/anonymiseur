// Appli de bureau de l'anonymiseur : fenêtre, commandes, dialogues, dépôt natif de fichiers.
// Le travail est dans `appli::coeur` (file, réglages, tâches de fond) et dans la crate `moteur`.
//
// Règles de sécurité :
//   - l'interface web ne fournit JAMAIS de chemin. Glisser-déposer : les chemins arrivent par
//     l'événement natif, côté Rust. Import et export : le dialogue s'ouvre côté Rust ;
//   - toutes les commandes prennent un identifiant de document ;
//   - aucun plugin réseau, fs, shell ni opener. Le plugin de dialogue n'est pas accordé à l'interface ;
//   - la fenêtre ne quitte jamais les pages embarquées dans le binaire.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::Arc;

use appli::coeur::{BilanAjout, Coeur, DocDetail, Evenement, General, Passage};
use moteur::{MotVue, Profil};
use noyau::{ActionZone, Boite, Categorie};
use tauri::{AppHandle, DragDropEvent, Emitter, Manager, State, WindowEvent};
use tauri_plugin_dialog::DialogExt;

#[cfg(feature = "autotest")]
mod autotest;

struct Appli {
    coeur: Coeur,
}

// ---------------------------------------------------------------- commandes : file

#[tauri::command]
fn etat_general(appli: State<'_, Appli>) -> General {
    appli.coeur.general()
}

#[tauri::command]
async fn importer_fichiers(app: AppHandle, appli: State<'_, Appli>) -> Result<Option<BilanAjout>, String> {
    let choix = app
        .dialog()
        .file()
        .set_title("Choisir des fichiers")
        .add_filter("PDF et DOCX", &["pdf", "docx"])
        .blocking_pick_files();
    let Some(choix) = choix else { return Ok(None) };
    let chemins: Vec<PathBuf> = choix.into_iter().filter_map(|c| c.into_path().ok()).collect();
    Ok(Some(appli.coeur.ingerer(chemins, "fichiers")))
}

#[tauri::command]
async fn importer_dossier(app: AppHandle, appli: State<'_, Appli>) -> Result<Option<BilanAjout>, String> {
    let choix = app.dialog().file().set_title("Importer un dossier").blocking_pick_folder();
    let Some(choix) = choix else { return Ok(None) };
    let dossier = choix.into_path().map_err(|e| e.to_string())?;
    Ok(Some(appli.coeur.ingerer(vec![dossier], "dossier")))
}

#[tauri::command]
fn retirer_document(appli: State<'_, Appli>, id: u32) {
    appli.coeur.retirer(id);
}

#[tauri::command]
fn vider_file(appli: State<'_, Appli>) {
    appli.coeur.vider();
}

#[tauri::command]
fn continuer_sans_modele(appli: State<'_, Appli>) {
    appli.coeur.continuer_sans_modele();
}

// ---------------------------------------------------------------- commandes : un document

#[tauri::command]
fn document(appli: State<'_, Appli>, id: u32) -> Result<DocDetail, String> {
    // Le document affiché passe devant le reste de la file.
    appli.coeur.prioriser(id);
    appli.coeur.detail(id)
}

/// Octets de l'original, pour la vue « avant ». Lecture seule.
#[tauri::command]
async fn lire_original(appli: State<'_, Appli>, id: u32) -> Result<tauri::ipc::Response, String> {
    appli.coeur.octets_original(id).map(tauri::ipc::Response::new)
}

/// Octets du fichier produit par le moteur, pour la vue « après ».
#[tauri::command]
async fn lire_apercu(appli: State<'_, Appli>, id: u32) -> Result<tauri::ipc::Response, String> {
    appli.coeur.octets_apercu(id).map(|(_, octets)| tauri::ipc::Response::new(octets))
}

#[tauri::command]
fn choisir_valeur(appli: State<'_, Appli>, id: u32, cle: String, cochee: bool) -> Result<(), String> {
    appli.coeur.choisir_valeur(id, &cle, cochee)
}

#[tauri::command]
fn tout_cocher(appli: State<'_, Appli>, id: u32, cochee: bool) -> Result<(), String> {
    appli.coeur.tout_cocher(id, cochee)
}

#[tauri::command]
fn retenir_a_verifier(appli: State<'_, Appli>, id: u32, rang: usize, retenu: bool) -> Result<(), String> {
    appli.coeur.retenir_a_verifier(id, rang, retenu)
}

/// Places des mots d'un PDF, pour la sélection à la souris. Le texte n'est pas envoyé.
#[tauri::command]
async fn mots(appli: State<'_, Appli>, id: u32) -> Result<Vec<MotVue>, String> {
    appli.coeur.mots(id)
}

#[tauri::command]
fn ajouter_passages(appli: State<'_, Appli>, id: u32, passages: Vec<Passage>) -> Result<(), String> {
    appli.coeur.ajouter_passages(id, &passages)
}

#[tauri::command]
fn ajouter_texte(appli: State<'_, Appli>, id: u32, texte: String) -> Result<(), String> {
    appli.coeur.ajouter_texte(id, &texte)
}

#[tauri::command]
fn retirer_ajout(appli: State<'_, Appli>, id: u32, cle: String) -> Result<(), String> {
    appli.coeur.retirer_ajout(id, &cle)
}

#[tauri::command]
fn ajouter_rectangle(appli: State<'_, Appli>, id: u32, page: u32, boite: Boite) -> Result<(), String> {
    appli.coeur.ajouter_rectangle(id, page, boite)
}

#[tauri::command]
fn retirer_rectangle(appli: State<'_, Appli>, id: u32, numero: u32) -> Result<(), String> {
    appli.coeur.retirer_rectangle(id, numero)
}

#[tauri::command]
fn agir_sur_zone(appli: State<'_, Appli>, id: u32, zone: String, action: Option<ActionZone>) -> Result<(), String> {
    appli.coeur.agir_sur_zone(id, &zone, action)
}

// ---------------------------------------------------------------- commandes : réglages

#[tauri::command]
fn regler_profil(appli: State<'_, Appli>, profil: Profil, affiche: Option<u32>) {
    appli.coeur.regler_profil(profil, affiche);
}

#[tauri::command]
fn regler_categorie(appli: State<'_, Appli>, categorie: Categorie, cochee: bool, affiche: Option<u32>) {
    appli.coeur.regler_categorie(categorie, cochee, affiche);
}

#[tauri::command]
fn ajouter_terme(appli: State<'_, Appli>, terme: String, affiche: Option<u32>) -> Result<(), String> {
    appli.coeur.ajouter_terme(&terme, affiche)
}

#[tauri::command]
fn garder_terme(appli: State<'_, Appli>, terme: String, affiche: Option<u32>) -> Result<(), String> {
    appli.coeur.garder_terme(&terme, affiche)
}

#[tauri::command]
fn retirer_terme(appli: State<'_, Appli>, terme: String, affiche: Option<u32>) {
    appli.coeur.retirer_terme(&terme, affiche);
}

// ---------------------------------------------------------------- commandes : export

/// Ouvre le dialogue du dossier de sortie, côté Rust. Rend vrai si un dossier est choisi.
#[tauri::command]
async fn choisir_dossier_sortie(app: AppHandle, appli: State<'_, Appli>) -> Result<bool, String> {
    let choix = app.dialog().file().set_title("Choisir le dossier de sortie").blocking_pick_folder();
    let Some(choix) = choix else { return Ok(false) };
    appli.coeur.fixer_dossier_sortie(choix.into_path().map_err(|e| e.to_string())?);
    Ok(true)
}

/// Exporte des documents vers le dossier de sortie. `ids` vide : tous les documents « à relire ».
/// Si aucun dossier n'est choisi, le dialogue s'ouvre d'abord. Rend le nombre de documents posés,
/// ou `None` si l'utilisateur annule le dialogue.
#[tauri::command]
async fn exporter(app: AppHandle, appli: State<'_, Appli>, ids: Vec<u32>) -> Result<Option<usize>, String> {
    if appli.coeur.dossier_sortie().is_none() {
        let choix = app.dialog().file().set_title("Choisir le dossier de sortie").blocking_pick_folder();
        let Some(choix) = choix else { return Ok(None) };
        appli.coeur.fixer_dossier_sortie(choix.into_path().map_err(|e| e.to_string())?);
    }
    appli.coeur.exporter(&ids).map(Some)
}

// ---------------------------------------------------------------- démarrage

/// Dossiers où l'appli cherche le modèle, dans l'ordre.
/// 1. `ANONYMISEUR_MODELE` : chemin donné par l'utilisateur.
/// 2. Ressources de l'appli : `Anonymiseur.app/Contents/Resources/modeles/<nom>`. C'est le cas du bundle livré.
/// 3. Dossier `modeles/<nom>` à côté du binaire.
/// 4. Build de développement seulement : `modeles/<nom>` du dépôt.
fn candidats_modele(app: &tauri::App) -> Vec<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    if let Some(v) = std::env::var_os("ANONYMISEUR_MODELE") {
        c.push(PathBuf::from(v));
    }
    if let Ok(r) = app.path().resource_dir() {
        c.push(r.join("modeles").join(appli::DOSSIER_MODELE));
    }
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        c.push(d.join("modeles").join(appli::DOSSIER_MODELE));
    }
    #[cfg(debug_assertions)]
    c.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modeles").join(appli::DOSSIER_MODELE));
    c.dedup();
    c
}

const PREFIXE_TEMPORAIRE: &str = "anonymiseur-appli-";

/// Efface les aperçus d'un lancement arrêté brutalement : le processus de ce numéro n'existe plus.
#[cfg(unix)]
fn effacer_restes() {
    let Ok(entrees) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for e in entrees.flatten() {
        let nom = e.file_name();
        let Some(pid) = nom.to_str().and_then(|n| n.strip_prefix(PREFIXE_TEMPORAIRE)).and_then(|p| p.parse::<u32>().ok()) else { continue };
        // `ps -p` rend 1 si le processus n'existe pas. Dans le doute (autre erreur), on garde le dossier.
        let absent = std::process::Command::new("/bin/ps")
            .args(["-p", &pid.to_string()])
            .output()
            .is_ok_and(|s| s.status.code() == Some(1));
        if absent && e.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Dossier temporaire de ce lancement : il reçoit les aperçus. Lisible par l'utilisateur seul.
fn dossier_temporaire() -> PathBuf {
    #[cfg(unix)]
    effacer_restes();
    let d = std::env::temp_dir().join(format!("{PREFIXE_TEMPORAIRE}{}", std::process::id()));
    let _ = std::fs::create_dir_all(&d);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    }
    d
}

macro_rules! commandes {
    ($($de_plus:path),*) => {
        tauri::generate_handler![
            etat_general,
            importer_fichiers,
            importer_dossier,
            document,
            lire_original,
            lire_apercu,
            choisir_valeur,
            tout_cocher,
            retenir_a_verifier,
            mots,
            ajouter_passages,
            ajouter_texte,
            retirer_ajout,
            ajouter_rectangle,
            retirer_rectangle,
            agir_sur_zone,
            regler_profil,
            regler_categorie,
            ajouter_terme,
            garder_terme,
            retirer_terme,
            choisir_dossier_sortie,
            exporter,
            retirer_document,
            vider_file,
            continuer_sans_modele
            $(, $de_plus)*
        ]
    };
}

fn main() {
    let constructeur = tauri::Builder::default().plugin(tauri_plugin_dialog::init());
    #[cfg(not(feature = "autotest"))]
    let constructeur = constructeur.invoke_handler(commandes![]);
    #[cfg(feature = "autotest")]
    let constructeur = constructeur.invoke_handler(commandes![
        autotest::autotest_config,
        autotest::autotest_ingerer,
        autotest::autotest_dossier_sortie,
        autotest::autotest_rapport
    ]);

    let appli = constructeur
        .setup(|app| {
            let poignee = app.handle().clone();
            let diffuseur = Arc::new(move |e: Evenement| {
                let _ = match e {
                    Evenement::Document(vue) => poignee.emit("etat-document", vue),
                    Evenement::File(bilan) => poignee.emit("file-modifiee", bilan),
                    Evenement::General => poignee.emit("etat-general", ()),
                };
            });
            let coeur = Coeur::nouveau(diffuseur, dossier_temporaire());
            coeur.demarrer(candidats_modele(app));
            app.manage(Appli { coeur });

            let fenetre = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
                .title("Anonymiseur")
                .inner_size(1440.0, 900.0)
                .min_inner_size(1080.0, 640.0)
                // La fenêtre ne quitte jamais les pages embarquées dans le binaire.
                .on_navigation(|url| {
                    let locale = url.scheme() == "tauri" || (matches!(url.scheme(), "http" | "https") && url.host_str() == Some("tauri.localhost"));
                    if !locale {
                        eprintln!("[appli] navigation refusée : {url}");
                    }
                    locale
                });
            #[cfg(feature = "autotest")]
            let fenetre = autotest::preparer(app, fenetre)?;
            fenetre.build()?;
            Ok(())
        })
        // Glisser-déposer natif : fichiers et dossiers. Les chemins restent côté Rust.
        .on_window_event(|fenetre, evenement| {
            if let WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = evenement {
                let coeur = fenetre.app_handle().state::<Appli>().coeur.clone();
                let chemins = paths.clone();
                std::thread::spawn(move || {
                    coeur.ingerer(chemins, "depot");
                });
            }
        })
        .build(tauri::generate_context!())
        .expect("erreur au lancement de l'appli");

    appli.run(|poignee, evenement| {
        if let tauri::RunEvent::Exit = evenement {
            // Arrête le fil de travail et efface le dossier temporaire (aperçus).
            poignee.state::<Appli>().coeur.arreter();
        }
    });
}
