//! Zone : un endroit du fichier qui porte du texte, avec son état de lecture.

use crate::geometrie::{Quad, Repere};
use crate::positions::Intervalle;
use crate::{Erreur, Resultat};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Identifiant d'une zone, stable entre l'extraction et le caviardage d'un même fichier.
///
/// La crate de format choisit la forme. Exemples : `page:2/corps`, `page:1/image:Im3`,
/// `word/document.xml#corps`, `word/embeddings/classeur1.xlsx`.
/// Les autres crates ne lisent pas le contenu de l'identifiant.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IdZone(pub String);

impl IdZone {
    pub fn nouveau(s: impl Into<String>) -> IdZone {
        IdZone(s.into())
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for IdZone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for IdZone {
    fn from(s: &str) -> IdZone {
        IdZone(s.to_string())
    }
}

impl From<String> for IdZone {
    fn from(s: String) -> IdZone {
        IdZone(s)
    }
}

/// Genre d'une zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GenreZone {
    /// Texte principal d'une page PDF ou du document DOCX.
    Corps,
    EnTete,
    Pied,
    /// Note de bas de page ou de fin.
    Note,
    Commentaire,
    /// Texte supprimé par une révision suivie.
    RevisionSupprimee,
    /// Texte inséré par une révision suivie.
    RevisionInseree,
    /// Nom ou initiales de l'auteur d'une révision ou d'un commentaire.
    AuteurRevision,
    /// Propriété d'un DOCX (auteur, société, titre...).
    Propriete,
    /// Cible ou texte d'un lien.
    Lien,
    /// Métadonnées d'un PDF (`/Info`, XMP).
    Metadonnee,
    /// Annotation d'un PDF.
    Annotation,
    /// Champ de formulaire d'un PDF, ou champ d'un DOCX.
    Champ,
    /// Zone de texte flottante, forme, diagramme, formule, titre de graphique.
    ZoneDeTexte,
    /// Signet, plan, étiquette de page, texte de remplacement, arbre de structure.
    Structure,
    /// Image incorporée dans une page ou dans un DOCX.
    Image,
    /// Page entière sans couche de texte.
    Scan,
    /// Objet incorporé : classeur, partie `altChunk`, objet OLE, pièce jointe.
    ObjetIncorpore,
    /// Autre partie du fichier.
    Autre,
}

impl GenreZone {
    pub const TOUS: [GenreZone; 19] = [
        GenreZone::Corps,
        GenreZone::EnTete,
        GenreZone::Pied,
        GenreZone::Note,
        GenreZone::Commentaire,
        GenreZone::RevisionSupprimee,
        GenreZone::RevisionInseree,
        GenreZone::AuteurRevision,
        GenreZone::Propriete,
        GenreZone::Lien,
        GenreZone::Metadonnee,
        GenreZone::Annotation,
        GenreZone::Champ,
        GenreZone::ZoneDeTexte,
        GenreZone::Structure,
        GenreZone::Image,
        GenreZone::Scan,
        GenreZone::ObjetIncorpore,
        GenreZone::Autre,
    ];

    /// Nom de l'emplacement dans `verite.json`, quand il existe.
    pub fn emplacement_verite(&self) -> Option<&'static str> {
        Some(match self {
            GenreZone::Corps => "corps",
            GenreZone::EnTete => "en-tete",
            GenreZone::Pied => "pied",
            GenreZone::Note => "note",
            GenreZone::Commentaire => "commentaire",
            GenreZone::RevisionSupprimee => "revision_supprimee",
            GenreZone::RevisionInseree => "revision_inseree",
            GenreZone::AuteurRevision => "auteur_revision",
            GenreZone::Propriete => "propriete",
            GenreZone::Lien => "lien",
            GenreZone::Metadonnee => "metadonnee_pdf",
            GenreZone::Annotation => "annotation",
            GenreZone::Champ => "champ_formulaire",
            GenreZone::Image => "image",
            GenreZone::Scan => "scan",
            GenreZone::ZoneDeTexte | GenreZone::Structure | GenreZone::ObjetIncorpore | GenreZone::Autre => return None,
        })
    }

    /// Genre à partir d'un emplacement de `verite.json`.
    pub fn depuis_emplacement_verite(s: &str) -> Option<GenreZone> {
        GenreZone::TOUS.iter().copied().find(|g| g.emplacement_verite() == Some(s))
    }

    /// Nom court en français pour l'utilisateur.
    pub fn libelle(&self) -> &'static str {
        match self {
            GenreZone::Corps => "corps du texte",
            GenreZone::EnTete => "en-tête",
            GenreZone::Pied => "pied de page",
            GenreZone::Note => "note",
            GenreZone::Commentaire => "commentaire",
            GenreZone::RevisionSupprimee => "texte supprimé (révision)",
            GenreZone::RevisionInseree => "texte inséré (révision)",
            GenreZone::AuteurRevision => "auteur d'une révision",
            GenreZone::Propriete => "propriété du document",
            GenreZone::Lien => "lien",
            GenreZone::Metadonnee => "métadonnées",
            GenreZone::Annotation => "annotation",
            GenreZone::Champ => "champ",
            GenreZone::ZoneDeTexte => "zone de texte",
            GenreZone::Structure => "structure du document",
            GenreZone::Image => "image",
            GenreZone::Scan => "page scannée",
            GenreZone::ObjetIncorpore => "objet incorporé",
            GenreZone::Autre => "autre partie",
        }
    }
}

/// État de lecture d'une zone. Seul `Lue` permet l'export.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "etat", rename_all = "snake_case")]
pub enum EtatLecture {
    /// L'outil a lu tout le texte de la zone.
    Lue,
    /// L'outil connaît ce genre de zone, mais la lecture a échoué
    /// (OCR en échec, orientation non trouvée, police sans table de caractères...).
    Illisible { raison: String },
    /// L'outil ne sait pas lire ce genre de zone (classeur incorporé, objet OLE, image EMF...).
    NonPriseEnCharge { raison: String },
}

impl EtatLecture {
    pub fn est_lue(&self) -> bool {
        matches!(self, EtatLecture::Lue)
    }

    /// La raison, pour une zone non lue.
    pub fn raison(&self) -> Option<&str> {
        match self {
            EtatLecture::Lue => None,
            EtatLecture::Illisible { raison } | EtatLecture::NonPriseEnCharge { raison } => Some(raison),
        }
    }

    /// Nom de l'état pour l'utilisateur, comme dans ARCHITECTURE.md.
    pub fn libelle(&self) -> &'static str {
        match self {
            EtatLecture::Lue => "lue",
            EtatLecture::Illisible { .. } => "illisible",
            EtatLecture::NonPriseEnCharge { .. } => "non prise en charge",
        }
    }
}

/// D'où vient le texte d'une zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrigineTexte {
    /// Texte présent dans le fichier.
    Natif,
    /// Texte lu par l'OCR. Il peut contenir des erreurs de lecture.
    Ocr,
}

/// Place d'un morceau du texte d'une zone sur une page ou dans une image.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoiteTexte {
    /// Début du morceau, en octets dans le texte de la zone.
    pub debut: usize,
    /// Fin du morceau (exclue), en octets.
    pub fin: usize,
    /// Page (à partir de 1). `None` pour une image d'un DOCX.
    pub page: Option<u32>,
    pub repere: Repere,
    pub quad: Quad,
}

impl BoiteTexte {
    pub fn intervalle(&self) -> Intervalle {
        Intervalle {
            debut: self.debut,
            fin: self.fin,
        }
    }
}

/// Une zone du fichier.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    pub id: IdZone,
    pub genre: GenreZone,
    pub etat: EtatLecture,
    /// Texte de la zone. Vide si la zone n'est pas lue.
    pub texte: String,
    pub origine: OrigineTexte,
    /// Page (à partir de 1) pour un PDF. `None` pour un DOCX ou pour une zone du document entier.
    pub page: Option<u32>,
    /// Partie du paquet pour un DOCX (`word/document.xml`), ou objet du PDF. Pour l'utilisateur et le rapport.
    pub partie: Option<String>,
    /// Places des morceaux de texte, triées par `debut`. Vide si le format ne donne pas de place (DOCX hors image).
    pub boites: Vec<BoiteTexte>,
    /// Image d'un PDF : matrices `[a b c d e f]` qui passent des pixels de l'image aux points de la page.
    /// Une par endroit où l'image est dessinée. Sert à l'affichage : le caviardage garde les pixels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub poses: Vec<[f64; 6]>,
    /// Confiance moyenne de l'OCR, de 0 à 100. `None` pour un texte natif.
    pub confiance: Option<f32>,
}

impl Zone {
    /// Zone lue, texte natif, sans page ni boîte.
    pub fn lue(id: impl Into<IdZone>, genre: GenreZone, texte: impl Into<String>) -> Zone {
        Zone {
            id: id.into(),
            genre,
            etat: EtatLecture::Lue,
            texte: texte.into(),
            origine: OrigineTexte::Natif,
            page: None,
            partie: None,
            boites: Vec::new(),
            poses: Vec::new(),
            confiance: None,
        }
    }

    /// Zone que l'outil connaît mais n'a pas pu lire. Elle bloque l'export.
    pub fn illisible(id: impl Into<IdZone>, genre: GenreZone, raison: impl Into<String>) -> Zone {
        Zone {
            etat: EtatLecture::Illisible { raison: raison.into() },
            ..Zone::lue(id, genre, "")
        }
    }

    /// Zone d'un genre que l'outil ne sait pas lire. Elle bloque l'export.
    pub fn non_prise_en_charge(id: impl Into<IdZone>, genre: GenreZone, raison: impl Into<String>) -> Zone {
        Zone {
            etat: EtatLecture::NonPriseEnCharge { raison: raison.into() },
            ..Zone::lue(id, genre, "")
        }
    }

    pub fn avec_page(mut self, page: u32) -> Zone {
        self.page = Some(page);
        self
    }

    pub fn avec_partie(mut self, partie: impl Into<String>) -> Zone {
        self.partie = Some(partie.into());
        self
    }

    pub fn avec_boites(mut self, mut boites: Vec<BoiteTexte>) -> Zone {
        boites.sort_by_key(|b| (b.debut, b.fin));
        self.boites = boites;
        self
    }

    /// Marque le texte comme lu par l'OCR, avec la confiance moyenne (0 à 100).
    pub fn avec_ocr(mut self, confiance: Option<f32>) -> Zone {
        self.origine = OrigineTexte::Ocr;
        self.confiance = confiance;
        self
    }

    pub fn est_lue(&self) -> bool {
        self.etat.est_lue()
    }

    /// Les boîtes qui touchent l'intervalle `[debut, fin)` du texte.
    pub fn boites_de(&self, debut: usize, fin: usize) -> Vec<&BoiteTexte> {
        let i = Intervalle { debut, fin };
        self.boites.iter().filter(|b| b.intervalle().chevauche(&i)).collect()
    }

    /// Vérifie la cohérence : boîtes dans le texte et sur des frontières de caractère,
    /// pas de texte dans une zone non lue.
    pub fn verifier(&self) -> Resultat<()> {
        if !self.est_lue() && !self.texte.is_empty() {
            return Err(Erreur::interne(format!("la zone {} n'est pas lue mais porte du texte", self.id)));
        }
        for b in &self.boites {
            b.intervalle()
                .verifier(&self.texte)
                .map_err(|e| Erreur::position(format!("zone {} : {e}", self.id)))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometrie::Boite;

    fn boite(debut: usize, fin: usize) -> BoiteTexte {
        BoiteTexte {
            debut,
            fin,
            page: Some(1),
            repere: Repere::PointsPdf,
            quad: Boite::nouvelle(debut as f64, 0.0, (fin - debut) as f64, 10.0).into(),
        }
    }

    #[test]
    fn constructeurs() {
        let z = Zone::lue("page:1/corps", GenreZone::Corps, "Bonjour").avec_page(1).avec_partie("flux 4 0");
        assert!(z.est_lue());
        assert_eq!(z.page, Some(1));
        assert_eq!(z.origine, OrigineTexte::Natif);
        let z = Zone::non_prise_en_charge("word/embeddings/c.xlsx", GenreZone::ObjetIncorpore, "classeur incorporé");
        assert!(!z.est_lue());
        assert_eq!(z.etat.raison(), Some("classeur incorporé"));
        assert_eq!(z.etat.libelle(), "non prise en charge");
        let z = Zone::illisible("page:3", GenreZone::Scan, "orientation non trouvée");
        assert_eq!(z.etat.libelle(), "illisible");
        let z = Zone::lue("i", GenreZone::Image, "x").avec_ocr(Some(91.5));
        assert_eq!(z.origine, OrigineTexte::Ocr);
    }

    #[test]
    fn boites_d_un_intervalle() {
        let z = Zone::lue("z", GenreZone::Corps, "Jean Dupont habite ici").avec_boites(vec![boite(5, 11), boite(0, 4), boite(12, 18)]);
        assert_eq!(z.boites[0].debut, 0); // triées
        let b = z.boites_de(0, 11);
        assert_eq!(b.len(), 2);
        assert_eq!(z.boites_de(11, 12).len(), 0);
        assert!(z.verifier().is_ok());
    }

    #[test]
    fn verification() {
        let z = Zone::lue("z", GenreZone::Corps, "été").avec_boites(vec![boite(0, 1)]);
        assert!(z.verifier().is_err()); // coupe « é »
        let z = Zone::lue("z", GenreZone::Corps, "abc").avec_boites(vec![boite(0, 9)]);
        assert!(z.verifier().is_err());
        let mut z = Zone::illisible("z", GenreZone::Scan, "r");
        z.texte = "x".into();
        assert!(z.verifier().is_err());
    }

    #[test]
    fn json() {
        assert_eq!(serde_json::to_string(&GenreZone::EnTete).unwrap(), r#""en_tete""#);
        assert_eq!(serde_json::to_string(&EtatLecture::Lue).unwrap(), r#"{"etat":"lue"}"#);
        assert_eq!(
            serde_json::to_string(&EtatLecture::NonPriseEnCharge { raison: "OLE".into() }).unwrap(),
            r#"{"etat":"non_prise_en_charge","raison":"OLE"}"#
        );
        let z = Zone::lue("page:1/corps", GenreZone::Corps, "Jean").avec_page(1).avec_boites(vec![boite(0, 4)]);
        let s = serde_json::to_string(&z).unwrap();
        assert!(s.contains(r#""id":"page:1/corps""#));
        assert_eq!(serde_json::from_str::<Zone>(&s).unwrap(), z);
    }

    #[test]
    fn emplacements_de_la_verite() {
        let attendus = [
            "corps",
            "en-tete",
            "pied",
            "note",
            "commentaire",
            "revision_supprimee",
            "revision_inseree",
            "auteur_revision",
            "propriete",
            "lien",
            "image",
            "metadonnee_pdf",
            "annotation",
            "champ_formulaire",
            "scan",
        ];
        for e in attendus {
            let g = GenreZone::depuis_emplacement_verite(e).unwrap_or_else(|| panic!("emplacement {e} sans genre"));
            assert_eq!(g.emplacement_verite(), Some(e));
        }
        assert_eq!(GenreZone::depuis_emplacement_verite("inconnu"), None);
        assert_eq!(GenreZone::ObjetIncorpore.emplacement_verite(), None);
    }
}
