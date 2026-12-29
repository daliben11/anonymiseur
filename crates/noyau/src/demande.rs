//! Demande de caviardage : ce que le moteur demande à la crate `pdf` ou `docx`.

use crate::detection::Detection;
use crate::geometrie::{Boite, Repere};
use crate::jeton::{Jeton, TableJetons};
use crate::texte::cle_valeur;
use crate::zone::IdZone;
use crate::Categorie;
use serde::{Deserialize, Serialize};

/// Une valeur à retirer, avec ses autres écritures.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ValeurACaviarder {
    pub categorie: Categorie,
    pub valeur: String,
    /// Autres écritures à chercher aussi (« M. Dupont », « DUPONT Jean », forme sans espaces...).
    pub variantes: Vec<String>,
    /// Jeton de remplacement. `None` : la crate de format pose un pavé ou un jeton sans rang.
    pub jeton: Option<Jeton>,
}

impl ValeurACaviarder {
    pub fn nouvelle(categorie: Categorie, valeur: impl Into<String>) -> ValeurACaviarder {
        ValeurACaviarder {
            categorie,
            valeur: valeur.into(),
            variantes: Vec::new(),
            jeton: None,
        }
    }

    pub fn avec_variantes(mut self, variantes: impl IntoIterator<Item = impl Into<String>>) -> ValeurACaviarder {
        for v in variantes {
            self.ajouter_variante(&v.into());
        }
        self
    }

    /// Ajoute une forme si elle est nouvelle (comparaison exacte).
    pub fn ajouter_variante(&mut self, forme: &str) {
        if !forme.is_empty() && self.valeur != forme && !self.variantes.iter().any(|v| v == forme) {
            self.variantes.push(forme.to_string());
        }
    }

    /// La valeur puis ses variantes.
    pub fn formes(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.valeur.as_str()).chain(self.variantes.iter().map(|s| s.as_str()))
    }
}

/// Où chercher une valeur.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "portee", content = "zones", rename_all = "snake_case")]
pub enum PorteeValeur {
    /// Dans toutes les zones du document (cas normal : étape « propagation »).
    Document,
    /// Dans ces zones seulement.
    Zones(Vec<IdZone>),
}

/// Une valeur à retirer et sa portée.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RemplacementDemande {
    pub valeur: ValeurACaviarder,
    pub portee: PorteeValeur,
}

impl RemplacementDemande {
    /// Vrai si la valeur doit être cherchée dans cette zone.
    pub fn concerne(&self, zone: &IdZone) -> bool {
        match &self.portee {
            PorteeValeur::Document => true,
            PorteeValeur::Zones(z) => z.contains(zone),
        }
    }
}

/// Un pavé demandé à un endroit précis, sans recherche de texte (ajout manuel sur une page ou sur une image).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaveDemande {
    /// Zone visée (image, scan), si le pavé vise une zone.
    pub zone: Option<IdZone>,
    /// Page (à partir de 1) pour un PDF.
    pub page: Option<u32>,
    pub repere: Repere,
    pub boite: Boite,
}

/// Action de l'utilisateur qui lève le blocage d'une zone non lue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionZone {
    /// Retirer la zone du fichier de sortie (objet incorporé, image, annotation).
    Retirer,
    /// Couvrir toute la zone d'un pavé (image ou page remplacée par un pavé neutre).
    Couvrir,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionSurZone {
    pub zone: IdZone,
    pub action: ActionZone,
}

/// Que faire des révisions suivies d'un DOCX.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeRevisions {
    /// Caviarder, puis accepter les révisions (choix par défaut du prototype).
    #[default]
    Accepter,
    /// Caviarder et garder les marques de révision.
    Garder,
}

/// Que faire des images.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeImages {
    /// Lire l'image par OCR et noircir les mots trouvés.
    #[default]
    Ocr,
    /// Remplacer toute image par un pavé neutre.
    Pave,
}

/// Options du caviardage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OptionsCaviardage {
    pub revisions: ModeRevisions,
    pub images: ModeImages,
    /// PDF : remplacer chaque page par son image caviardée (option `--raster` du prototype).
    pub tout_en_image: bool,
    /// Nombre maximal de tours « OCR puis noircir » sur une image avant de la remplacer par un pavé.
    pub tours_ocr_max: u8,
    /// Résolution du rendu d'une page PDF pour l'OCR et le repli image.
    pub dpi: u32,
}

impl Default for OptionsCaviardage {
    fn default() -> OptionsCaviardage {
        OptionsCaviardage {
            revisions: ModeRevisions::Accepter,
            images: ModeImages::Ocr,
            tout_en_image: false,
            tours_ocr_max: 4,
            dpi: 200,
        }
    }
}

/// Tout ce qu'il faut retirer d'un document.
///
/// Trois façons de désigner, qui se cumulent :
/// 1. `remplacements` : des valeurs, cherchées dans le texte de chaque zone de leur portée.
///    C'est la façon principale : elle couvre aussi les zones sans position (métadonnées, propriétés).
/// 2. `detections` : des positions exactes dans le texte d'une zone, telles que la revue les a validées.
/// 3. `paves` : des boîtes sur une page ou une image.
///
/// `actions` lève le blocage des zones non lues.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DemandeCaviardage {
    pub remplacements: Vec<RemplacementDemande>,
    pub detections: Vec<Detection>,
    pub paves: Vec<PaveDemande>,
    pub actions: Vec<ActionSurZone>,
    pub options: OptionsCaviardage,
}

impl DemandeCaviardage {
    /// Demande à partir d'une liste de valeurs (vérité terrain, liste de l'utilisateur).
    /// Chaque valeur est cherchée dans tout le document. Les valeurs sans jeton en reçoivent un.
    pub fn depuis_valeurs(valeurs: Vec<ValeurACaviarder>, table: &mut TableJetons) -> DemandeCaviardage {
        let mut demande = DemandeCaviardage::default();
        for v in valeurs {
            demande.ajouter_valeur(v, table);
        }
        demande
    }

    /// Demande à partir des détections validées.
    ///
    /// Les détections sont gardées avec leur position.
    /// Chaque valeur distincte devient aussi un remplacement sur tout le document, avec son jeton.
    /// Deux écritures de la même valeur partagent le jeton ; la seconde devient une variante.
    pub fn depuis_detections(detections: &[Detection], table: &mut TableJetons) -> DemandeCaviardage {
        let mut demande = DemandeCaviardage::default();
        for d in detections {
            demande.ajouter_valeur(ValeurACaviarder::nouvelle(d.categorie, d.valeur.clone()), table);
        }
        demande.detections = detections.to_vec();
        demande
    }

    /// Ajoute une valeur sur tout le document. Fusionne avec une valeur de même catégorie et de même clé.
    pub fn ajouter_valeur(&mut self, mut valeur: ValeurACaviarder, table: &mut TableJetons) {
        let jeton = match valeur.jeton {
            Some(j) => j,
            None => table.jeton_pour(valeur.categorie, &valeur.valeur),
        };
        valeur.jeton = Some(jeton);
        for v in &valeur.variantes {
            // Un jeton fourni par l'appelant peut être absent de la table : ce n'est pas une erreur ici.
            let _ = table.ajouter_variante(jeton, v);
        }
        let cle = cle_valeur(&valeur.valeur);
        let existant = self.remplacements.iter_mut().find(|r| {
            r.portee == PorteeValeur::Document
                && r.valeur.categorie == valeur.categorie
                && (r.valeur.jeton == Some(jeton) || cle_valeur(&r.valeur.valeur) == cle)
        });
        match existant {
            Some(r) => {
                r.valeur.ajouter_variante(&valeur.valeur);
                for v in &valeur.variantes {
                    r.valeur.ajouter_variante(v);
                }
            }
            None => self.remplacements.push(RemplacementDemande {
                valeur,
                portee: PorteeValeur::Document,
            }),
        }
    }

    /// Les valeurs à chercher dans une zone.
    pub fn valeurs_pour<'a>(&'a self, zone: &'a IdZone) -> impl Iterator<Item = &'a ValeurACaviarder> + 'a {
        self.remplacements.iter().filter(move |r| r.concerne(zone)).map(|r| &r.valeur)
    }

    /// Toutes les valeurs de la demande, quelle que soit leur portée. Pour le contrôle de sortie.
    pub fn toutes_les_valeurs(&self) -> Vec<ValeurACaviarder> {
        self.remplacements.iter().map(|r| r.valeur.clone()).collect()
    }

    /// Les détections qui visent une zone, triées par début.
    pub fn detections_pour(&self, zone: &IdZone) -> Vec<&Detection> {
        let mut v: Vec<&Detection> = self.detections.iter().filter(|d| &d.zone == zone).collect();
        v.sort_by_key(|d| (d.debut, d.fin));
        v
    }

    /// L'action demandée sur une zone, s'il y en a une.
    pub fn action_pour(&self, zone: &IdZone) -> Option<ActionZone> {
        self.actions.iter().rev().find(|a| &a.zone == zone).map(|a| a.action)
    }

    pub fn est_vide(&self) -> bool {
        self.remplacements.is_empty() && self.detections.is_empty() && self.paves.is_empty() && self.actions.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detection::Source;

    fn det(zone: &str, texte: &str, valeur: &str, c: Categorie) -> Detection {
        let d = texte.find(valeur).unwrap();
        Detection::nouvelle(&IdZone::from(zone), texte, d, d + valeur.len(), c, Source::Regle, 1.0, "test").unwrap()
    }

    #[test]
    fn depuis_des_detections() {
        let t1 = "Jean Dupont, tél. 06 12 34 56 78";
        let t2 = "JEAN DUPONT, 0612345678, Hélène Marchetti";
        let dets = vec![
            det("z1", t1, "Jean Dupont", Categorie::Nom),
            det("z1", t1, "06 12 34 56 78", Categorie::Tel),
            det("z2", t2, "JEAN DUPONT", Categorie::Nom),
            det("z2", t2, "0612345678", Categorie::Tel),
            det("z2", t2, "Hélène Marchetti", Categorie::Nom),
        ];
        let mut table = TableJetons::nouvelle();
        let d = DemandeCaviardage::depuis_detections(&dets, &mut table);
        assert_eq!(d.detections.len(), 5);
        assert_eq!(d.remplacements.len(), 3);
        let nom = &d.remplacements[0].valeur;
        assert_eq!(nom.valeur, "Jean Dupont");
        assert_eq!(nom.variantes, vec!["JEAN DUPONT".to_string()]);
        assert_eq!(nom.jeton.unwrap().to_string(), "[NOM_1]");
        assert_eq!(d.remplacements[1].valeur.jeton.unwrap().to_string(), "[TEL_1]");
        assert_eq!(d.remplacements[2].valeur.jeton.unwrap().to_string(), "[NOM_2]");
        assert_eq!(d.detections_pour(&IdZone::from("z2")).len(), 3);
        assert_eq!(d.valeurs_pour(&IdZone::from("zone inconnue")).count(), 3);
        assert_eq!(table.len(), 3);
    }

    #[test]
    fn depuis_des_valeurs() {
        let mut table = TableJetons::nouvelle();
        let d = DemandeCaviardage::depuis_valeurs(
            vec![
                ValeurACaviarder::nouvelle(Categorie::Nom, "Jean Dupont").avec_variantes(["M. Dupont", "M. Dupont", "Jean Dupont"]),
                ValeurACaviarder::nouvelle(Categorie::Iban, "FR76 3000 6000 0112 3456 7890 189"),
            ],
            &mut table,
        );
        assert_eq!(d.remplacements[0].valeur.variantes, vec!["M. Dupont".to_string()]);
        assert_eq!(d.remplacements[0].valeur.formes().collect::<Vec<_>>(), vec!["Jean Dupont", "M. Dupont"]);
        assert_eq!(d.toutes_les_valeurs().len(), 2);
        assert!(d.remplacements.iter().all(|r| r.valeur.jeton.is_some()));
        assert!(!d.est_vide());
        assert!(DemandeCaviardage::default().est_vide());
    }

    #[test]
    fn portee_et_actions() {
        let z1 = IdZone::from("z1");
        let z2 = IdZone::from("z2");
        let mut d = DemandeCaviardage::default();
        d.remplacements.push(RemplacementDemande {
            valeur: ValeurACaviarder::nouvelle(Categorie::Nom, "Rose"),
            portee: PorteeValeur::Zones(vec![z1.clone()]),
        });
        assert_eq!(d.valeurs_pour(&z1).count(), 1);
        assert_eq!(d.valeurs_pour(&z2).count(), 0);
        d.actions.push(ActionSurZone {
            zone: z2.clone(),
            action: ActionZone::Couvrir,
        });
        d.actions.push(ActionSurZone {
            zone: z2.clone(),
            action: ActionZone::Retirer,
        });
        assert_eq!(d.action_pour(&z2), Some(ActionZone::Retirer)); // la dernière gagne
        assert_eq!(d.action_pour(&z1), None);
    }

    #[test]
    fn json_et_valeurs_par_defaut() {
        let o: OptionsCaviardage = serde_json::from_str("{}").unwrap();
        assert_eq!(o, OptionsCaviardage::default());
        assert_eq!(o.tours_ocr_max, 4);
        let o: OptionsCaviardage = serde_json::from_str(r#"{"images":"pave","revisions":"garder"}"#).unwrap();
        assert_eq!((o.images, o.revisions), (ModeImages::Pave, ModeRevisions::Garder));
        let mut table = TableJetons::nouvelle();
        let mut d = DemandeCaviardage::depuis_valeurs(vec![ValeurACaviarder::nouvelle(Categorie::Nom, "Jean")], &mut table);
        d.remplacements[0].portee = PorteeValeur::Zones(vec![IdZone::from("z")]);
        d.paves.push(PaveDemande {
            zone: None,
            page: Some(2),
            repere: Repere::PointsPdf,
            boite: Boite::nouvelle(1.0, 2.0, 3.0, 4.0),
        });
        let s = serde_json::to_string(&d).unwrap();
        assert_eq!(serde_json::from_str::<DemandeCaviardage>(&s).unwrap(), d);
        assert_eq!(serde_json::to_string(&PorteeValeur::Document).unwrap(), r#"{"portee":"document"}"#);
    }
}
