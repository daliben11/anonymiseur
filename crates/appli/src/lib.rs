//! Appli de bureau de l'anonymiseur.
//!
//! - [`coeur`] : file de documents, réglages, tâches de fond, export. Sans fenêtre : il se teste seul.
//! - `main.rs` : fenêtre Tauri, commandes, dialogues, dépôt natif de fichiers.

pub mod coeur;

/// Nom du dossier du modèle par défaut (le même que `detection::DOSSIER_MODELE_PAR_DEFAUT`).
pub const DOSSIER_MODELE: &str = "eu-pii-anonimization-multilang";
