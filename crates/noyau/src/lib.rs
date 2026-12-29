//! Noyau : types communs de l'anonymiseur.
//!
//! Toutes les crates du workspace parlent avec ces types.
//!
//! - [`Zone`] : un endroit du fichier qui porte du texte, avec son état de lecture.
//! - [`Detection`] : une donnée personnelle trouvée dans une zone.
//! - [`DemandeCaviardage`] : ce que le moteur demande à `pdf` ou à `docx`.
//! - [`SortieCaviardage`] : ce que `pdf` ou `docx` rend.
//! - [`ResultatControle`] : ce que `controle` rend.
//! - [`Profil`], [`ChoixCategories`], [`TermesUtilisateur`] : ce que l'utilisateur choisit de caviarder.
//! - [`RapportDocument`] : le bilan d'un document, avec la décision d'export.
//!
//! Règles communes :
//! - Une position de texte est un indice d'OCTET dans le texte UTF-8 de la zone.
//!   Le module [`positions`] convertit vers les unités UTF-16 (pour l'interface web).
//! - Un numéro de page commence à 1.
//! - Aucun fichier n'est exporté si une zone n'a pas pu être lue : voir [`decider_export`].

pub mod categorie;
pub mod demande;
pub mod detection;
pub mod erreur;
pub mod geometrie;
pub mod jeton;
pub mod lecture;
pub mod positions;
pub mod profil;
pub mod rapport;
pub mod texte;
pub mod verite;
pub mod zone;

pub use categorie::Categorie;
pub use demande::{
    ActionSurZone, ActionZone, DemandeCaviardage, ModeImages, ModeRevisions, OptionsCaviardage, PaveDemande, PorteeValeur, RemplacementDemande,
    ValeurACaviarder,
};
pub use detection::{retirer_chevauchements, Detection, Source};
pub use erreur::{Erreur, Resultat};
pub use geometrie::{Boite, Point, Quad, Repere};
pub use jeton::{EntreeJeton, Jeton, TableJetons};
pub use lecture::{LectureImage, MotLu, Orientation};
pub use profil::{ChoixCategories, Profil, TermesUtilisateur};
pub use positions::{octet_vers_utf16, utf16_vers_octet, Intervalle, IntervalleUtf16};
pub use rapport::{
    decider_export, DecisionExport, FormatDocument, Fuite, LectureControle, PartieNonLue, RaisonBlocage, RapportDocument, RemplacementFait, ResultatControle,
    SortieCaviardage, ZoneRapport,
};
pub use zone::{BoiteTexte, EtatLecture, GenreZone, IdZone, OrigineTexte, Zone};
