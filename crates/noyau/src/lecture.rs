//! Résultat de la lecture d'une image par l'OCR : mots, boîtes, confiance, orientation.

use crate::geometrie::{Quad, Repere};
use crate::zone::BoiteTexte;
use serde::{Deserialize, Serialize};

/// Rotation appliquée à l'image avant la lecture, dans le sens des aiguilles d'une montre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    #[default]
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl Orientation {
    pub const TOUTES: [Orientation; 4] = [Orientation::Deg0, Orientation::Deg90, Orientation::Deg180, Orientation::Deg270];

    pub fn degres(&self) -> u32 {
        match self {
            Orientation::Deg0 => 0,
            Orientation::Deg90 => 90,
            Orientation::Deg180 => 180,
            Orientation::Deg270 => 270,
        }
    }
}

/// Un mot lu dans une image.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotLu {
    pub texte: String,
    /// Place du mot, en pixels de l'image REÇUE par l'OCR (avant rotation et redressement).
    /// La crate de format peut donc noircir l'image d'origine sans autre calcul.
    pub quad: Quad,
    /// Confiance de 0 à 100. `None` si le moteur n'en donne pas.
    pub confiance: Option<f32>,
    /// Numéro de bloc, dans l'ordre de lecture. Deux colonnes sont deux blocs.
    pub bloc: u32,
    /// Numéro de ligne dans la page, dans l'ordre de lecture.
    pub ligne: u32,
}

/// Lecture d'une image entière.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LectureImage {
    /// Taille de l'image reçue, en pixels.
    pub largeur: u32,
    pub hauteur: u32,
    /// Mots dans l'ordre de lecture : bloc, puis ligne, puis position dans la ligne.
    pub mots: Vec<MotLu>,
    /// Orientation retenue pour la lecture.
    pub orientation: Orientation,
    /// Angle de redressement appliqué, en degrés.
    pub inclinaison_degres: f32,
}

impl LectureImage {
    /// Confiance moyenne des mots, de 0 à 100. `None` s'il n'y a aucun mot avec une confiance.
    pub fn confiance_moyenne(&self) -> Option<f32> {
        let v: Vec<f32> = self.mots.iter().filter_map(|m| m.confiance).collect();
        if v.is_empty() {
            None
        } else {
            Some(v.iter().sum::<f32>() / v.len() as f32)
        }
    }

    /// Le texte de l'image et la place de chaque mot dans ce texte.
    ///
    /// Un espace sépare deux mots d'une ligne. Un saut de ligne sépare deux lignes.
    /// Une ligne vide sépare deux blocs.
    /// `page` est recopiée dans chaque boîte (page PDF à partir de 1, ou `None`).
    pub fn texte_et_boites(&self, page: Option<u32>) -> (String, Vec<BoiteTexte>) {
        let mut texte = String::new();
        let mut boites = Vec::with_capacity(self.mots.len());
        let mut precedent: Option<(u32, u32)> = None;
        for m in &self.mots {
            if let Some((bloc, ligne)) = precedent {
                if bloc != m.bloc {
                    texte.push_str("\n\n");
                } else if ligne != m.ligne {
                    texte.push('\n');
                } else {
                    texte.push(' ');
                }
            }
            let debut = texte.len();
            texte.push_str(&m.texte);
            boites.push(BoiteTexte {
                debut,
                fin: texte.len(),
                page,
                repere: Repere::Pixels,
                quad: m.quad,
            });
            precedent = Some((m.bloc, m.ligne));
        }
        (texte, boites)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometrie::Boite;

    fn mot(t: &str, bloc: u32, ligne: u32, x: f64, conf: Option<f32>) -> MotLu {
        MotLu {
            texte: t.into(),
            quad: Boite::nouvelle(x, 10.0 * ligne as f64, 30.0, 8.0).into(),
            confiance: conf,
            bloc,
            ligne,
        }
    }

    fn lecture() -> LectureImage {
        LectureImage {
            largeur: 200,
            hauteur: 100,
            mots: vec![
                mot("Hélène", 0, 0, 0.0, Some(90.0)),
                mot("Marchetti", 0, 0, 40.0, Some(80.0)),
                mot("31400", 0, 1, 0.0, None),
                mot("Toulouse", 1, 2, 100.0, Some(70.0)),
            ],
            orientation: Orientation::Deg0,
            inclinaison_degres: 0.0,
        }
    }

    #[test]
    fn texte_avec_boites() {
        let (t, b) = lecture().texte_et_boites(Some(3));
        assert_eq!(t, "Hélène Marchetti\n31400\n\nToulouse");
        assert_eq!(b.len(), 4);
        for (boite, m) in b.iter().zip(&lecture().mots) {
            assert_eq!(&t[boite.debut..boite.fin], m.texte);
            assert_eq!(boite.page, Some(3));
            assert_eq!(boite.repere, Repere::Pixels);
        }
    }

    #[test]
    fn confiance() {
        assert_eq!(lecture().confiance_moyenne(), Some(80.0));
        let vide = LectureImage {
            largeur: 1,
            hauteur: 1,
            mots: vec![],
            orientation: Orientation::Deg90,
            inclinaison_degres: 0.0,
        };
        assert_eq!(vide.confiance_moyenne(), None);
        assert_eq!(vide.texte_et_boites(None), (String::new(), vec![]));
        assert_eq!(Orientation::Deg270.degres(), 270);
    }

    #[test]
    fn json() {
        let l = lecture();
        let s = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<LectureImage>(&s).unwrap(), l);
        assert!(s.contains(r#""orientation":"deg0""#));
    }
}
