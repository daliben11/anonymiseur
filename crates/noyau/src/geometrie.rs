//! Géométrie : point, boîte droite, quadrilatère, repère.

use serde::{Deserialize, Serialize};

/// Repère d'une boîte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repere {
    /// Points PDF (1/72 de pouce). Origine en bas à gauche de la page, y vers le haut.
    /// C'est l'espace utilisateur de la page, avant `/Rotate`.
    PointsPdf,
    /// Pixels d'une image. Origine en haut à gauche, y vers le bas.
    Pixels,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// Boîte droite. `(x, y)` est le coin de plus petites coordonnées.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Boite {
    pub x: f64,
    pub y: f64,
    pub largeur: f64,
    pub hauteur: f64,
}

impl Boite {
    pub fn nouvelle(x: f64, y: f64, largeur: f64, hauteur: f64) -> Boite {
        Boite { x, y, largeur, hauteur }
    }

    /// Boîte à partir de deux coins opposés, dans n'importe quel ordre.
    pub fn depuis_coins(x0: f64, y0: f64, x1: f64, y1: f64) -> Boite {
        Boite {
            x: x0.min(x1),
            y: y0.min(y1),
            largeur: (x1 - x0).abs(),
            hauteur: (y1 - y0).abs(),
        }
    }

    pub fn x_max(&self) -> f64 {
        self.x + self.largeur
    }

    pub fn y_max(&self) -> f64 {
        self.y + self.hauteur
    }

    pub fn aire(&self) -> f64 {
        self.largeur.max(0.0) * self.hauteur.max(0.0)
    }

    pub fn est_vide(&self) -> bool {
        self.largeur <= 0.0 || self.hauteur <= 0.0
    }

    /// Partie commune aux deux boîtes. `None` si elles ne se touchent pas.
    pub fn intersection(&self, autre: &Boite) -> Option<Boite> {
        let (x0, y0) = (self.x.max(autre.x), self.y.max(autre.y));
        let (x1, y1) = (self.x_max().min(autre.x_max()), self.y_max().min(autre.y_max()));
        if x1 > x0 && y1 > y0 {
            Some(Boite {
                x: x0,
                y: y0,
                largeur: x1 - x0,
                hauteur: y1 - y0,
            })
        } else {
            None
        }
    }

    /// Plus petite boîte qui contient les deux.
    pub fn union(&self, autre: &Boite) -> Boite {
        Boite::depuis_coins(
            self.x.min(autre.x),
            self.y.min(autre.y),
            self.x_max().max(autre.x_max()),
            self.y_max().max(autre.y_max()),
        )
    }

    /// Part de `self` couverte par `autre`, de 0 à 1.
    pub fn part_couverte_par(&self, autre: &Boite) -> f64 {
        let a = self.aire();
        if a <= 0.0 {
            return 0.0;
        }
        self.intersection(autre).map_or(0.0, |i| i.aire() / a)
    }

    /// Boîte agrandie de `marge` de chaque côté.
    pub fn dilatee(&self, marge: f64) -> Boite {
        Boite {
            x: self.x - marge,
            y: self.y - marge,
            largeur: self.largeur + 2.0 * marge,
            hauteur: self.hauteur + 2.0 * marge,
        }
    }

    pub fn contient_point(&self, p: Point) -> bool {
        p.x >= self.x && p.x <= self.x_max() && p.y >= self.y && p.y <= self.y_max()
    }
}

/// Quadrilatère : 4 coins dans l'ordre du tour. Sert au texte tourné ou penché.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Quad {
    pub points: [Point; 4],
}

impl Quad {
    pub fn nouveau(points: [(f64, f64); 4]) -> Quad {
        Quad {
            points: points.map(|(x, y)| Point { x, y }),
        }
    }

    /// Les 4 coins d'une boîte droite.
    pub fn depuis_boite(b: &Boite) -> Quad {
        Quad::nouveau([(b.x, b.y), (b.x_max(), b.y), (b.x_max(), b.y_max()), (b.x, b.y_max())])
    }

    /// Plus petite boîte droite qui contient le quadrilatère.
    pub fn englobante(&self) -> Boite {
        let xs = self.points.map(|p| p.x);
        let ys = self.points.map(|p| p.y);
        let min = |v: [f64; 4]| v.iter().copied().fold(f64::INFINITY, f64::min);
        let max = |v: [f64; 4]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        Boite::depuis_coins(min(xs), min(ys), max(xs), max(ys))
    }

    pub fn coins(&self) -> [(f64, f64); 4] {
        self.points.map(|p| (p.x, p.y))
    }
}

impl From<Boite> for Quad {
    fn from(b: Boite) -> Quad {
        Quad::depuis_boite(&b)
    }
}

/// Plus petite boîte droite qui contient toutes les boîtes. `None` si la liste est vide.
pub fn englobante_de(boites: &[Boite]) -> Option<Boite> {
    let mut it = boites.iter();
    let premiere = *it.next()?;
    Some(it.fold(premiere, |acc, b| acc.union(b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boite() {
        let a = Boite::nouvelle(0.0, 0.0, 10.0, 4.0);
        let b = Boite::depuis_coins(15.0, 6.0, 5.0, 2.0);
        assert_eq!(b, Boite::nouvelle(5.0, 2.0, 10.0, 4.0));
        assert_eq!(a.intersection(&b), Some(Boite::nouvelle(5.0, 2.0, 5.0, 2.0)));
        assert_eq!(a.union(&b), Boite::nouvelle(0.0, 0.0, 15.0, 6.0));
        assert_eq!(a.part_couverte_par(&b), 0.25);
        assert_eq!(a.intersection(&Boite::nouvelle(10.0, 0.0, 1.0, 1.0)), None);
        assert_eq!(a.dilatee(1.0), Boite::nouvelle(-1.0, -1.0, 12.0, 6.0));
        assert!(a.contient_point(Point { x: 10.0, y: 4.0 }));
        assert!(Boite::nouvelle(0.0, 0.0, 0.0, 3.0).est_vide());
    }

    #[test]
    fn quad() {
        // losange
        let q = Quad::nouveau([(5.0, 0.0), (10.0, 5.0), (5.0, 10.0), (0.0, 5.0)]);
        assert_eq!(q.englobante(), Boite::nouvelle(0.0, 0.0, 10.0, 10.0));
        let b = Boite::nouvelle(1.0, 2.0, 3.0, 4.0);
        assert_eq!(Quad::from(b).englobante(), b);
        assert_eq!(englobante_de(&[]), None);
        assert_eq!(
            englobante_de(&[b, Boite::nouvelle(0.0, 0.0, 1.0, 1.0)]),
            Some(Boite::nouvelle(0.0, 0.0, 4.0, 6.0))
        );
    }

    #[test]
    fn json() {
        let q = Quad::depuis_boite(&Boite::nouvelle(0.0, 0.0, 1.0, 1.0));
        let s = serde_json::to_string(&q).unwrap();
        assert_eq!(serde_json::from_str::<Quad>(&s).unwrap(), q);
        assert_eq!(serde_json::to_string(&Repere::PointsPdf).unwrap(), r#""points_pdf""#);
    }
}
