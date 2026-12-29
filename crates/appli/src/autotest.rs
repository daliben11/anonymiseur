//! Autotest : pilote la vraie interface dans la vraie fenêtre, sans geste humain.
//!
//! Ce module n'existe que si la fonction Cargo `autotest` est active. Il n'est jamais dans le build livré.
//! Le script `autotest/autotest.js` est injecté par la fenêtre : il n'est pas dans `ui/`.
//!
//! Variables : `ANONYMISEUR_AUTOTEST_ENTREE` (dossier), `ANONYMISEUR_AUTOTEST_SORTIE` (dossier),
//! `ANONYMISEUR_AUTOTEST_SONDE` (adresse HTTP locale, facultative).

use std::path::PathBuf;
use std::time::Duration;

use appli::coeur::BilanAjout;
use serde::Serialize;
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::{App, AppHandle, Manager, State, WebviewWindowBuilder, Wry};

use crate::Appli;

#[derive(Clone, Serialize)]
pub struct Config {
    #[serde(skip)]
    entree: PathBuf,
    #[serde(skip)]
    sortie: PathBuf,
    sonde: Option<String>,
    /// Nombre de tours du mode endurance (`ANONYMISEUR_AUTOTEST_TOURS`). Absent : parcours complet.
    tours: Option<u32>,
}

pub fn preparer<'a>(app: &'a App, fenetre: WebviewWindowBuilder<'a, Wry, App>) -> Result<WebviewWindowBuilder<'a, Wry, App>, Box<dyn std::error::Error>> {
    let dossier = |nom: &str| std::env::var_os(nom).map(PathBuf::from).ok_or(format!("{nom} manque"));
    app.manage(Config {
        entree: dossier("ANONYMISEUR_AUTOTEST_ENTREE")?,
        sortie: dossier("ANONYMISEUR_AUTOTEST_SORTIE")?,
        sonde: std::env::var("ANONYMISEUR_AUTOTEST_SONDE").ok(),
        tours: std::env::var("ANONYMISEUR_AUTOTEST_TOURS").ok().and_then(|t| t.parse().ok()),
    });
    app.add_capability(include_str!("../capabilities-autotest/autotest.json"))?;
    // WebKit ralentit une fenêtre cachée : la fenêtre de test ne prend pas le premier plan, donc on l'interdit.
    Ok(fenetre.focused(false).background_throttling(BackgroundThrottlingPolicy::Disabled).initialization_script(include_str!("../autotest/autotest.js")))
}

#[tauri::command]
pub fn autotest_config(config: State<'_, Config>) -> Config {
    config.inner().clone()
}

/// Passe par `Coeur::ingerer`, la même fonction que le dépôt natif.
#[tauri::command]
pub async fn autotest_ingerer(appli: State<'_, Appli>, config: State<'_, Config>) -> Result<BilanAjout, String> {
    Ok(appli.coeur.ingerer(vec![config.entree.clone()], "autotest"))
}

/// Remplace le dialogue du dossier de sortie.
#[tauri::command]
pub fn autotest_dossier_sortie(appli: State<'_, Appli>, config: State<'_, Config>) -> Result<(), String> {
    let d = config.sortie.join("exports");
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    appli.coeur.fixer_dossier_sortie(d);
    Ok(())
}

/// Prend une image de la fenêtre (`image`), ou écrit le rapport puis ferme l'appli (`rapport`).
#[tauri::command]
pub async fn autotest_rapport(app: AppHandle, config: State<'_, Config>, etape: Option<String>, image: Option<String>, rapport: Option<serde_json::Value>) -> Result<(), String> {
    std::fs::create_dir_all(&config.sortie).map_err(|e| e.to_string())?;
    if let Some(e) = etape {
        eprintln!("[autotest] {e}");
    }
    if let Some(nom) = image {
        capturer(&app, config.sortie.join(format!("{nom}.tiff")));
        std::thread::sleep(Duration::from_millis(700));
    }
    if let Some(rapport) = rapport {
        let texte = serde_json::to_string_pretty(&rapport).map_err(|e| e.to_string())?;
        std::fs::write(config.sortie.join("autotest-rapport.json"), texte).map_err(|e| e.to_string())?;
        app.exit(0);
    }
    Ok(())
}

/// Image de la page telle que WKWebView la dessine (pas une capture de l'écran).
#[cfg(target_os = "macos")]
fn capturer(app: &AppHandle, cible: PathBuf) {
    use objc2_app_kit::NSImage;
    use objc2_foundation::NSError;
    use objc2_web_kit::WKWebView;
    let Some(fenetre) = app.get_webview_window("main") else { return };
    let _ = fenetre.with_webview(move |wv| unsafe {
        let vue: &WKWebView = &*(wv.inner() as *const WKWebView);
        let bloc = block2::RcBlock::new(move |image: *mut NSImage, _erreur: *mut NSError| {
            if let Some(tiff) = image.as_ref().and_then(|i| i.TIFFRepresentation()) {
                let _ = std::fs::write(&cible, tiff.to_vec());
            }
        });
        vue.takeSnapshotWithConfiguration_completionHandler(None, &bloc);
    });
}

#[cfg(not(target_os = "macos"))]
fn capturer(_app: &AppHandle, _cible: PathBuf) {}
