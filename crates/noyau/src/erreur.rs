//! Erreurs communes. Les messages sont en français simple : l'utilisateur peut les lire.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Résultat d'une opération du workspace.
pub type Resultat<T> = Result<T, Erreur>;

/// Erreur d'une opération.
///
/// Une erreur arrête le traitement du document.
/// Une zone que l'outil ne sait pas lire n'est PAS une erreur : c'est un [`crate::EtatLecture`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "genre", rename_all = "snake_case")]
pub enum Erreur {
    /// Lecture ou écriture d'un fichier.
    Fichier { chemin: String, detail: String },
    /// Le fichier n'est ni un PDF ni un DOCX.
    FormatNonPrisEnCharge { detail: String },
    /// Le document est protégé par un mot de passe.
    DocumentChiffre,
    /// Le document est abîmé ou sa structure est inconnue.
    DocumentIllisible { detail: String },
    /// Une position ne tombe pas dans le texte, ou coupe un caractère.
    PositionInvalide { detail: String },
    /// Une demande de caviardage est incohérente (zone inconnue, boîte hors page...).
    DemandeInvalide { detail: String },
    /// L'OCR est absent ou a échoué.
    Ocr { detail: String },
    /// Le modèle de détection est absent, illisible ou donne un résultat faux au test de fumée.
    Modele { detail: String },
    /// Données d'entrée illisibles (JSON, table de valeurs).
    Donnees { detail: String },
    /// Le fichier de sortie existe déjà, ou l'export est bloqué.
    Export { detail: String },
    /// Défaut de l'outil.
    Interne { detail: String },
}

impl Erreur {
    /// Erreur de fichier à partir d'une erreur du système.
    pub fn fichier(chemin: impl AsRef<std::path::Path>, e: impl fmt::Display) -> Erreur {
        Erreur::Fichier {
            chemin: chemin.as_ref().display().to_string(),
            detail: e.to_string(),
        }
    }
    pub fn illisible(detail: impl fmt::Display) -> Erreur {
        Erreur::DocumentIllisible { detail: detail.to_string() }
    }
    pub fn position(detail: impl fmt::Display) -> Erreur {
        Erreur::PositionInvalide { detail: detail.to_string() }
    }
    pub fn demande(detail: impl fmt::Display) -> Erreur {
        Erreur::DemandeInvalide { detail: detail.to_string() }
    }
    pub fn ocr(detail: impl fmt::Display) -> Erreur {
        Erreur::Ocr { detail: detail.to_string() }
    }
    pub fn modele(detail: impl fmt::Display) -> Erreur {
        Erreur::Modele { detail: detail.to_string() }
    }
    pub fn donnees(detail: impl fmt::Display) -> Erreur {
        Erreur::Donnees { detail: detail.to_string() }
    }
    pub fn export(detail: impl fmt::Display) -> Erreur {
        Erreur::Export { detail: detail.to_string() }
    }
    pub fn interne(detail: impl fmt::Display) -> Erreur {
        Erreur::Interne { detail: detail.to_string() }
    }
}

impl fmt::Display for Erreur {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Erreur::Fichier { chemin, detail } => write!(f, "Fichier « {chemin} » : {detail}"),
            Erreur::FormatNonPrisEnCharge { detail } => write!(f, "Format non pris en charge : {detail}"),
            Erreur::DocumentChiffre => write!(f, "Le document est protégé par un mot de passe. L'outil ne le traite pas."),
            Erreur::DocumentIllisible { detail } => write!(f, "Le document est illisible : {detail}"),
            Erreur::PositionInvalide { detail } => write!(f, "Position invalide : {detail}"),
            Erreur::DemandeInvalide { detail } => write!(f, "Demande de caviardage invalide : {detail}"),
            Erreur::Ocr { detail } => write!(f, "Lecture d'image (OCR) : {detail}"),
            Erreur::Modele { detail } => write!(f, "Modèle de détection : {detail}"),
            Erreur::Donnees { detail } => write!(f, "Données illisibles : {detail}"),
            Erreur::Export { detail } => write!(f, "Export : {detail}"),
            Erreur::Interne { detail } => write!(f, "Défaut de l'outil : {detail}"),
        }
    }
}

impl std::error::Error for Erreur {}

impl From<serde_json::Error> for Erreur {
    fn from(e: serde_json::Error) -> Erreur {
        Erreur::donnees(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_en_francais() {
        let e = Erreur::fichier("/tmp/a.pdf", "introuvable");
        assert_eq!(e.to_string(), "Fichier « /tmp/a.pdf » : introuvable");
        assert!(Erreur::DocumentChiffre.to_string().contains("mot de passe"));
    }

    #[test]
    fn aller_retour_json() {
        let e = Erreur::ocr("page 2");
        let s = serde_json::to_string(&e).unwrap();
        assert_eq!(s, r#"{"genre":"ocr","detail":"page 2"}"#);
        assert_eq!(serde_json::from_str::<Erreur>(&s).unwrap(), e);
    }

    #[test]
    fn depuis_serde_json() {
        let e: Erreur = serde_json::from_str::<u32>("x").unwrap_err().into();
        assert!(matches!(e, Erreur::Donnees { .. }));
    }
}
