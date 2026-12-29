//! Sortie du caviardage, résultat du contrôle, rapport d'un document et décision d'export.

use crate::demande::{ActionSurZone, ActionZone};
use crate::detection::Detection;
use crate::jeton::Jeton;
use crate::zone::{EtatLecture, GenreZone, IdZone, OrigineTexte, Zone};
use crate::{Categorie, Erreur, Resultat};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Format d'un document traité.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormatDocument {
    Pdf,
    Docx,
}

impl FormatDocument {
    /// Format d'après l'extension du fichier (`.pdf`, `.docx`, sans tenir compte de la casse).
    pub fn depuis_chemin(chemin: &Path) -> Resultat<FormatDocument> {
        let ext = chemin.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
        match ext.as_deref() {
            Some("pdf") => Ok(FormatDocument::Pdf),
            Some("docx") => Ok(FormatDocument::Docx),
            _ => Err(Erreur::FormatNonPrisEnCharge {
                detail: format!("« {} » n'est ni un .pdf ni un .docx", chemin.display()),
            }),
        }
    }

    /// Format d'après les premiers octets : `%PDF-` dans les 1024 premiers octets, ou archive ZIP.
    /// Une archive ZIP n'est pas forcément un DOCX : la crate `docx` le vérifie.
    pub fn depuis_octets(octets: &[u8]) -> Option<FormatDocument> {
        let tete = &octets[..octets.len().min(1024)];
        if tete.windows(5).any(|f| f == b"%PDF-") {
            Some(FormatDocument::Pdf)
        } else if octets.starts_with(b"PK\x03\x04") {
            Some(FormatDocument::Docx)
        } else {
            None
        }
    }

    pub fn extension(&self) -> &'static str {
        match self {
            FormatDocument::Pdf => "pdf",
            FormatDocument::Docx => "docx",
        }
    }
}

/// Un remplacement fait par le caviardage, pour le rapport. Ne contient aucune valeur.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RemplacementFait {
    pub zone: Option<IdZone>,
    pub genre: GenreZone,
    /// Partie du paquet DOCX ou objet du PDF.
    pub partie: Option<String>,
    pub categorie: Option<Categorie>,
    pub jeton: Option<Jeton>,
    /// Nombre d'occurrences retirées à cet endroit.
    pub nombre: usize,
}

/// Ce que la crate `pdf` ou `docx` rend après le caviardage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SortieCaviardage {
    /// Le fichier de sortie complet. Non sérialisé.
    #[serde(skip)]
    pub octets: Vec<u8>,
    pub remplacements: Vec<RemplacementFait>,
    /// Actions de l'utilisateur réellement appliquées (zone retirée ou couverte).
    pub actions_appliquees: Vec<ActionSurZone>,
    /// Parties retirées d'office (miniature, métadonnées, anciennes révisions...).
    pub parties_retirees: Vec<String>,
    /// Parties recopiées sans avoir été lues. Chacune doit aussi être une zone non lue de l'extraction.
    pub parties_non_traitees: Vec<String>,
    /// Messages pour l'utilisateur (signature devenue invalide, PDF/A perdu, image remplacée par un pavé...).
    pub avertissements: Vec<String>,
}

impl SortieCaviardage {
    pub fn nouvelle(octets: Vec<u8>) -> SortieCaviardage {
        SortieCaviardage {
            octets,
            remplacements: Vec::new(),
            actions_appliquees: Vec::new(),
            parties_retirees: Vec::new(),
            parties_non_traitees: Vec::new(),
            avertissements: Vec::new(),
        }
    }

    /// Nombre total d'occurrences retirées.
    pub fn total_remplacements(&self) -> usize {
        self.remplacements.iter().map(|r| r.nombre).sum()
    }
}

/// Lecture du contrôle de sortie qui a trouvé une fuite.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LectureControle {
    /// Fouille des octets du fichier de sortie.
    Octets,
    /// Rendu de la sortie, puis OCR.
    RenduOcr,
}

/// Une valeur encore lisible dans le fichier de sortie.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fuite {
    pub categorie: Option<Categorie>,
    /// La valeur cherchée. Donnée personnelle en clair : voir [`RapportDocument::sans_valeurs`].
    pub valeur: String,
    pub lecture: LectureControle,
    /// Où elle a été trouvée : partie du paquet, objet PDF, page.
    pub emplacement: String,
    /// Vrai si la correspondance est approchée (lecture OCR avec erreurs) : l'utilisateur tranche.
    pub approchee: bool,
}

/// Une partie du fichier de sortie que le contrôle n'a pas pu lire.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartieNonLue {
    pub partie: String,
    pub raison: String,
}

/// Résultat du contrôle de sortie.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResultatControle {
    pub fuites: Vec<Fuite>,
    /// Inventaire : toute partie non lue bloque l'export.
    pub parties_non_lues: Vec<PartieNonLue>,
    /// Nombre de pages rendues puis relues par l'OCR.
    pub pages_relues: u32,
    /// Nombre d'images relues par l'OCR.
    pub images_relues: u32,
    /// Vrai si la lecture « rendu puis OCR » a tourné. Faux : l'OCR est absent, le contrôle est incomplet.
    pub rendu_ocr_fait: bool,
}

impl ResultatControle {
    /// Vrai si le contrôle n'a trouvé aucune valeur et a tout lu, y compris par rendu puis OCR.
    pub fn est_propre(&self) -> bool {
        self.fuites.is_empty() && self.parties_non_lues.is_empty() && self.rendu_ocr_fait
    }
}

/// Une zone dans le rapport : comme [`Zone`], sans le texte ni les boîtes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoneRapport {
    pub id: IdZone,
    pub genre: GenreZone,
    pub etat: EtatLecture,
    pub origine: OrigineTexte,
    pub page: Option<u32>,
    pub partie: Option<String>,
    /// Nombre de caractères du texte de la zone.
    pub caracteres: usize,
    pub confiance: Option<f32>,
    /// Action de l'utilisateur appliquée à cette zone. Elle lève le blocage d'une zone non lue.
    pub action: Option<ActionZone>,
}

impl ZoneRapport {
    pub fn depuis_zone(zone: &Zone, action: Option<ActionZone>) -> ZoneRapport {
        ZoneRapport {
            id: zone.id.clone(),
            genre: zone.genre,
            etat: zone.etat.clone(),
            origine: zone.origine,
            page: zone.page,
            partie: zone.partie.clone(),
            caracteres: zone.texte.chars().count(),
            confiance: zone.confiance,
            action,
        }
    }

    /// Vrai si la zone bloque l'export : elle n'est pas lue, et aucune action ne l'a retirée ni couverte.
    pub fn bloque(&self) -> bool {
        !self.etat.est_lue() && self.action.is_none()
    }
}

/// Une raison de bloquer l'export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "motif", rename_all = "snake_case")]
pub enum RaisonBlocage {
    /// Une zone n'a pas pu être lue, et l'utilisateur ne l'a ni retirée ni couverte.
    ZoneNonLue { zone: IdZone, genre: GenreZone, etat: EtatLecture },
    /// Le contrôle de sortie a trouvé une valeur dans le fichier écrit.
    Fuite {
        categorie: Option<Categorie>,
        lecture: LectureControle,
        emplacement: String,
        approchee: bool,
    },
    /// Le contrôle de sortie n'a pas pu lire une partie du fichier écrit.
    PartieNonControlee { partie: String, raison: String },
    /// Le contrôle de sortie n'a pas tourné, ou sa lecture par rendu puis OCR n'a pas tourné.
    ControleIncomplet,
}

impl RaisonBlocage {
    /// Message en français simple pour l'utilisateur. Ne contient aucune donnée personnelle.
    pub fn message(&self) -> String {
        match self {
            RaisonBlocage::ZoneNonLue { zone, genre, etat } => {
                format!(
                    "Zone {} ({}) : {}. Raison : {}. Retirez la zone ou couvrez-la.",
                    zone,
                    genre.libelle(),
                    etat.libelle(),
                    etat.raison().unwrap_or("inconnue")
                )
            }
            RaisonBlocage::Fuite {
                categorie,
                lecture,
                emplacement,
                approchee,
            } => {
                let c = categorie.map_or("valeur", |c| c.etiquette());
                let l = match lecture {
                    LectureControle::Octets => "dans les octets",
                    LectureControle::RenduOcr => "à la relecture de l'image",
                };
                let a = if *approchee { " (lecture approchée, à vérifier)" } else { "" };
                format!("Une donnée {c} est encore lisible {l} : {emplacement}{a}.")
            }
            RaisonBlocage::PartieNonControlee { partie, raison } => format!("Le contrôle n'a pas pu lire « {partie} » : {raison}."),
            RaisonBlocage::ControleIncomplet => "Le contrôle de sortie est incomplet.".to_string(),
        }
    }
}

/// Décision d'export d'un document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum DecisionExport {
    /// Le document peut être exporté. Il passe à l'état « fait ».
    Autorise,
    /// Le document passe à l'état « bloqué ». Aucun fichier n'est exporté.
    Bloque { raisons: Vec<RaisonBlocage> },
}

impl DecisionExport {
    pub fn est_autorise(&self) -> bool {
        matches!(self, DecisionExport::Autorise)
    }

    pub fn raisons(&self) -> &[RaisonBlocage] {
        match self {
            DecisionExport::Autorise => &[],
            DecisionExport::Bloque { raisons } => raisons,
        }
    }
}

/// Applique la règle de blocage.
///
/// L'export est autorisé si, et seulement si :
/// 1. chaque zone est `lue`, ou a reçu une action de l'utilisateur (retirée ou couverte) ;
/// 2. le contrôle de sortie a tourné en entier (octets, rendu puis OCR, inventaire) ;
/// 3. le contrôle n'a trouvé aucune valeur ;
/// 4. le contrôle a pu lire toutes les parties du fichier écrit.
///
/// `controle` vaut `None` quand le contrôle n'a pas tourné : l'export est alors bloqué.
pub fn decider_export(zones: &[ZoneRapport], controle: Option<&ResultatControle>) -> DecisionExport {
    let mut raisons: Vec<RaisonBlocage> = zones
        .iter()
        .filter(|z| z.bloque())
        .map(|z| RaisonBlocage::ZoneNonLue {
            zone: z.id.clone(),
            genre: z.genre,
            etat: z.etat.clone(),
        })
        .collect();
    match controle {
        None => raisons.push(RaisonBlocage::ControleIncomplet),
        Some(c) => {
            if !c.rendu_ocr_fait {
                raisons.push(RaisonBlocage::ControleIncomplet);
            }
            for f in &c.fuites {
                raisons.push(RaisonBlocage::Fuite {
                    categorie: f.categorie,
                    lecture: f.lecture,
                    emplacement: f.emplacement.clone(),
                    approchee: f.approchee,
                });
            }
            for p in &c.parties_non_lues {
                raisons.push(RaisonBlocage::PartieNonControlee {
                    partie: p.partie.clone(),
                    raison: p.raison.clone(),
                });
            }
        }
    }
    if raisons.is_empty() {
        DecisionExport::Autorise
    } else {
        DecisionExport::Bloque { raisons }
    }
}

/// Bilan du traitement d'un document.
///
/// ATTENTION : `detections` et `controle.fuites` contiennent des données personnelles en clair.
/// Avant d'écrire le rapport sur le disque, appeler [`RapportDocument::sans_valeurs`] (risque 17).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RapportDocument {
    /// Chemin du fichier d'entrée.
    pub entree: String,
    /// Chemin du fichier exporté. `None` si l'export est bloqué ou n'a pas encore eu lieu.
    pub sortie: Option<String>,
    pub format: FormatDocument,
    pub zones: Vec<ZoneRapport>,
    pub detections: Vec<Detection>,
    /// Numéros que l'outil n'a PAS retirés, mais que l'utilisateur doit regarder (par exemple un
    /// numéro de sécurité sociale dont la clé est fausse). Ils ne bloquent pas l'export.
    #[serde(default)]
    pub a_verifier: Vec<Detection>,
    /// Identifiants des zones qui bloquent l'export.
    pub zones_non_lues: Vec<IdZone>,
    pub remplacements: Vec<RemplacementFait>,
    pub parties_retirees: Vec<String>,
    pub controle: Option<ResultatControle>,
    pub avertissements: Vec<String>,
    pub decision: DecisionExport,
}

impl RapportDocument {
    /// Construit le rapport et calcule la décision d'export.
    ///
    /// - `zones` : les zones de l'extraction du fichier d'entrée.
    /// - `caviardage` : la sortie de la crate de format. `None` si le caviardage n'a pas eu lieu.
    /// - `controle` : le résultat du contrôle de sortie. `None` s'il n'a pas tourné.
    pub fn construire(
        entree: impl Into<String>,
        format: FormatDocument,
        zones: &[Zone],
        detections: Vec<Detection>,
        caviardage: Option<&SortieCaviardage>,
        controle: Option<ResultatControle>,
    ) -> RapportDocument {
        let action_de = |id: &IdZone| {
            caviardage
                .and_then(|c| c.actions_appliquees.iter().rev().find(|a| &a.zone == id))
                .map(|a| a.action)
        };
        let zones: Vec<ZoneRapport> = zones.iter().map(|z| ZoneRapport::depuis_zone(z, action_de(&z.id))).collect();
        let decision = decider_export(&zones, controle.as_ref());
        RapportDocument {
            entree: entree.into(),
            sortie: None,
            format,
            zones_non_lues: zones.iter().filter(|z| z.bloque()).map(|z| z.id.clone()).collect(),
            zones,
            detections,
            a_verifier: Vec::new(),
            remplacements: caviardage.map(|c| c.remplacements.clone()).unwrap_or_default(),
            parties_retirees: caviardage.map(|c| c.parties_retirees.clone()).unwrap_or_default(),
            controle,
            avertissements: caviardage.map(|c| c.avertissements.clone()).unwrap_or_default(),
            decision,
        }
    }

    pub fn est_bloque(&self) -> bool {
        !self.decision.est_autorise()
    }

    /// Copie du rapport sans donnée personnelle : la valeur de chaque détection et de chaque fuite est vidée.
    /// Les positions, les catégories et les emplacements restent.
    pub fn sans_valeurs(&self) -> RapportDocument {
        let mut r = self.clone();
        for d in &mut r.detections {
            d.valeur.clear();
        }
        for d in &mut r.a_verifier {
            d.valeur.clear();
        }
        if let Some(c) = &mut r.controle {
            for f in &mut c.fuites {
                f.valeur.clear();
            }
        }
        r
    }

    /// Nombre de détections par catégorie, triées par catégorie.
    pub fn detections_par_categorie(&self) -> Vec<(Categorie, usize)> {
        let mut m = std::collections::BTreeMap::new();
        for d in &self.detections {
            *m.entry(d.categorie).or_insert(0usize) += 1;
        }
        m.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detection::Source;

    fn controle_propre() -> ResultatControle {
        ResultatControle {
            rendu_ocr_fait: true,
            pages_relues: 2,
            ..Default::default()
        }
    }

    fn zones() -> Vec<Zone> {
        vec![
            Zone::lue("corps", GenreZone::Corps, "Jean Dupont"),
            Zone::non_prise_en_charge("word/embeddings/c.xlsx", GenreZone::ObjetIncorpore, "classeur incorporé"),
            Zone::illisible("page:2", GenreZone::Scan, "orientation non trouvée"),
        ]
    }

    fn rapports(z: &[Zone]) -> Vec<ZoneRapport> {
        z.iter().map(|z| ZoneRapport::depuis_zone(z, None)).collect()
    }

    #[test]
    fn tout_lu_et_controle_propre_autorise() {
        let z = rapports(&zones()[..1]);
        assert_eq!(decider_export(&z, Some(&controle_propre())), DecisionExport::Autorise);
    }

    #[test]
    fn une_zone_non_lue_bloque() {
        let d = decider_export(&rapports(&zones()), Some(&controle_propre()));
        assert_eq!(d.raisons().len(), 2);
        assert!(matches!(
            &d.raisons()[0],
            RaisonBlocage::ZoneNonLue {
                genre: GenreZone::ObjetIncorpore,
                ..
            }
        ));
        assert!(matches!(&d.raisons()[1], RaisonBlocage::ZoneNonLue { genre: GenreZone::Scan, .. }));
        assert!(d.raisons()[0].message().contains("non prise en charge"));
        assert!(d.raisons()[1].message().contains("orientation non trouvée"));
    }

    #[test]
    fn une_action_de_l_utilisateur_leve_le_blocage() {
        let mut z = rapports(&zones());
        z[1].action = Some(ActionZone::Retirer);
        z[2].action = Some(ActionZone::Couvrir);
        assert!(decider_export(&z, Some(&controle_propre())).est_autorise());
        // une seule action ne suffit pas
        z[2].action = None;
        assert_eq!(decider_export(&z, Some(&controle_propre())).raisons().len(), 1);
    }

    #[test]
    fn sans_controle_complet_l_export_est_bloque() {
        let z = rapports(&zones()[..1]);
        assert_eq!(decider_export(&z, None).raisons(), &[RaisonBlocage::ControleIncomplet]);
        let sans_ocr = ResultatControle {
            rendu_ocr_fait: false,
            ..Default::default()
        };
        assert_eq!(decider_export(&z, Some(&sans_ocr)).raisons(), &[RaisonBlocage::ControleIncomplet]);
    }

    #[test]
    fn une_fuite_ou_une_partie_non_lue_bloque() {
        let z = rapports(&zones()[..1]);
        let mut c = controle_propre();
        c.fuites.push(Fuite {
            categorie: Some(Categorie::Nom),
            valeur: "Jean Dupont".into(),
            lecture: LectureControle::RenduOcr,
            emplacement: "page 1".into(),
            approchee: true,
        });
        c.parties_non_lues.push(PartieNonLue {
            partie: "word/afchunk.htm".into(),
            raison: "partie HTML".into(),
        });
        assert!(!c.est_propre());
        let d = decider_export(&z, Some(&c));
        assert_eq!(d.raisons().len(), 2);
        let m = d.raisons()[0].message();
        assert!(m.contains("NOM") && m.contains("page 1") && !m.contains("Dupont"), "{m}");
    }

    #[test]
    fn rapport_complet() {
        let z = zones();
        let det = Detection::dans_zone(&z[0], 0, 11, Categorie::Nom, Source::Modele, 0.9, "m").unwrap();
        let mut sortie = SortieCaviardage::nouvelle(vec![1, 2, 3]);
        sortie.actions_appliquees.push(ActionSurZone {
            zone: z[1].id.clone(),
            action: ActionZone::Retirer,
        });
        sortie.remplacements.push(RemplacementFait {
            zone: Some(z[0].id.clone()),
            genre: GenreZone::Corps,
            partie: None,
            categorie: Some(Categorie::Nom),
            jeton: Some(Jeton::nouveau(Categorie::Nom, 1)),
            nombre: 2,
        });
        sortie.avertissements.push("signature invalide".into());
        assert_eq!(sortie.total_remplacements(), 2);
        let mut c = controle_propre();
        c.fuites.push(Fuite {
            categorie: Some(Categorie::Nom),
            valeur: "Jean Dupont".into(),
            lecture: LectureControle::Octets,
            emplacement: "objet 4".into(),
            approchee: false,
        });
        let r = RapportDocument::construire("/d/a.pdf", FormatDocument::Pdf, &z, vec![det], Some(&sortie), Some(c));
        assert!(r.est_bloque());
        // la zone retirée ne bloque plus ; le scan illisible bloque encore ; la fuite bloque
        assert_eq!(r.zones_non_lues, vec![IdZone::from("page:2")]);
        assert_eq!(r.decision.raisons().len(), 2);
        assert_eq!(r.zones[0].caracteres, 11);
        assert_eq!(r.zones[1].action, Some(ActionZone::Retirer));
        assert_eq!(r.detections_par_categorie(), vec![(Categorie::Nom, 1)]);
        // aucune donnée personnelle après nettoyage
        let propre = serde_json::to_string(&r.sans_valeurs()).unwrap();
        assert!(!propre.contains("Dupont"), "{propre}");
        assert!(serde_json::to_string(&r).unwrap().contains("Dupont"));
        // aller-retour JSON
        let s = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<RapportDocument>(&s).unwrap(), r);
        assert!(s.contains(r#""decision":"bloque""#));
        // les octets du fichier ne vont pas dans le JSON
        assert!(!serde_json::to_string(&sortie).unwrap().contains("octets"));
    }

    #[test]
    fn sans_caviardage_ni_controle() {
        let z = zones();
        let r = RapportDocument::construire("a.docx", FormatDocument::Docx, &z[..1], vec![], None, None);
        assert!(r.est_bloque());
        assert!(r.zones_non_lues.is_empty());
        assert_eq!(r.sortie, None);
    }

    #[test]
    fn format() {
        assert_eq!(FormatDocument::depuis_chemin(Path::new("/a/B.PDF")).unwrap(), FormatDocument::Pdf);
        assert_eq!(FormatDocument::depuis_chemin(Path::new("c.docx")).unwrap(), FormatDocument::Docx);
        assert!(matches!(
            FormatDocument::depuis_chemin(Path::new("c.doc")),
            Err(Erreur::FormatNonPrisEnCharge { .. })
        ));
        assert!(FormatDocument::depuis_chemin(Path::new("sans-extension")).is_err());
        assert_eq!(FormatDocument::depuis_octets(b"%PDF-1.7\n"), Some(FormatDocument::Pdf));
        assert_eq!(FormatDocument::depuis_octets(b"PK\x03\x04reste"), Some(FormatDocument::Docx));
        assert_eq!(FormatDocument::depuis_octets(b"bonjour"), None);
        assert_eq!(FormatDocument::depuis_octets(b""), None);
        assert_eq!(FormatDocument::Docx.extension(), "docx");
    }
}
