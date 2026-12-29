//! Termes de l'utilisateur : termes à caviarder et termes à garder.
//!
//! Recherche d'un terme dans un texte :
//! - la casse et les accents ne comptent pas (pliage commun de `noyau::texte`) ;
//! - les espaces ne comptent pas : « 06 12 34 56 78 » et « 0612345678 » sont le même terme,
//!   « Jean  Dupont » et « Jean\nDupont » aussi ;
//! - le terme doit être bordé par des limites de mot, du côté où il commence ou finit par une lettre
//!   ou un chiffre : « Martin » n'est pas trouvé dans « Martinique ».
//!
//! Termes à caviarder : chaque occurrence devient une détection de source `Manuelle`, catégorie `Autre`.
//! Une autre détection qui la touche est coupée autour d'elle : rien de ce qui était caviardé ne redevient lisible.
//!
//! Termes à garder. Décision :
//! - Sur une détection du modèle, de la propagation ou d'une règle de contexte : le terme gagne.
//!   La partie de la détection qui touche le terme est retirée. Le reste de la détection est gardé.
//! - Sur une détection d'une règle validée (clé, Luhn, mod 97, format strict : source `Regle`) :
//!   le terme ne gagne PAS s'il ne couvre qu'une partie de la valeur. Il gagne s'il couvre la valeur
//!   entière, c'est-à-dire si l'utilisateur a écrit la valeur telle quelle (casse et espaces à part).
//!
//! Justification : un terme à garder est souvent un mot courant ou un nom (« Martin », « Lyon »).
//! Il peut se trouver par hasard dans un e-mail, une adresse ou un IBAN. Couper un identifiant validé
//! autour de ce mot laisserait lisible le reste de l'identifiant (« @exemple.fr »). Quand l'utilisateur
//! écrit l'identifiant entier (le téléphone du standard, le SIRET de sa propre société), son intention
//! est claire : la valeur reste.
//!
//! Si un terme est dans les deux listes, « à caviarder » gagne.

use noyau::texte::Plie;
use noyau::{Categorie, Detection, IdZone, Source, TermesUtilisateur};
use regex::Regex;

/// Détail d'une détection qui vient d'un terme à caviarder.
pub const DETAIL_TERME_UTILISATEUR: &str = "terme_utilisateur";

/// Un terme prêt pour la recherche.
struct Terme {
    re: Regex,
    /// Le terme commence par une lettre ou un chiffre : une limite de mot est exigée à gauche.
    borne_gauche: bool,
    /// Le terme finit par une lettre ou un chiffre : une limite de mot est exigée à droite.
    borne_droite: bool,
}

fn compiler(terme: &str) -> Option<Terme> {
    let plie: Vec<char> = noyau::texte::plier(terme).chars().filter(|c| !c.is_whitespace()).collect();
    let (premier, dernier) = (*plie.first()?, *plie.last()?);
    let motif = plie.iter().map(|c| regex::escape(&c.to_string())).collect::<Vec<_>>().join(r"\s*");
    Regex::new(&motif).ok().map(|re| Terme { re, borne_gauche: premier.is_alphanumeric(), borne_droite: dernier.is_alphanumeric() })
}

/// Les termes de l'utilisateur, compilés une fois pour un document.
pub(crate) struct Termes {
    a_caviarder: Vec<Terme>,
    a_garder: Vec<Terme>,
}

/// Intervalle `[debut, fin)` en octets dans le texte d'origine.
pub(crate) type Occurrence = (usize, usize);

fn occurrences(termes: &[Terme], t: &str, plie: &Plie) -> Vec<Occurrence> {
    let mut v: Vec<Occurrence> = Vec::new();
    for terme in termes {
        let mut pos = 0;
        while pos <= plie.texte.len() {
            let Some(m) = terme.re.find_at(&plie.texte, pos) else { break };
            let (a, b) = (plie.origine(m.start()), plie.fin_origine(m.end()));
            let gauche = !terme.borne_gauche || !t[..a].chars().next_back().is_some_and(char::is_alphanumeric);
            let droite = !terme.borne_droite || !t[b..].chars().next().is_some_and(char::is_alphanumeric);
            if a < b && gauche && droite {
                v.push((a, b));
            }
            // repart du caractère suivant : une occurrence peut commencer dans une occurrence rejetée
            pos = m.start() + plie.texte[m.start()..].chars().next().map_or(1, char::len_utf8);
        }
    }
    v.sort();
    v.dedup();
    v
}

/// Réunit les intervalles qui se touchent ou se recouvrent.
fn reunir(mut v: Vec<Occurrence>) -> Vec<Occurrence> {
    v.sort();
    let mut out: Vec<Occurrence> = Vec::new();
    for (a, b) in v {
        match out.last_mut() {
            Some(p) if a <= p.1 => p.1 = p.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// Caractères retirés aux bords d'un morceau de détection après une coupe.
fn est_bord(c: char) -> bool {
    c.is_whitespace() || matches!(c, ',' | ';' | ':' | '(' | ')' | '«' | '»' | '"' | '—' | '–' | '|')
}

/// Retire les `trous` d'une détection. Rend les morceaux qui restent, sans blanc ni ponctuation aux bords.
/// Un morceau sans lettre ni chiffre est abandonné.
fn couper(t: &str, d: &Detection, trous: &[Occurrence]) -> Vec<Detection> {
    let mut morceaux: Vec<Occurrence> = Vec::new();
    let mut pos = d.debut;
    for &(a, b) in trous.iter().filter(|(a, b)| *a < d.fin && d.debut < *b) {
        if a > pos {
            morceaux.push((pos, a));
        }
        pos = pos.max(b);
    }
    if pos < d.fin {
        morceaux.push((pos, d.fin));
    }
    let mut out = Vec::new();
    for (a, b) in morceaux {
        let Some(s) = t.get(a..b) else { continue };
        let s2 = s.trim_start_matches(est_bord);
        let a2 = a + (s.len() - s2.len());
        let s3 = s2.trim_end_matches(est_bord);
        if !s3.chars().any(char::is_alphanumeric) {
            continue;
        }
        let mut n = d.clone();
        n.debut = a2;
        n.fin = a2 + s3.len();
        n.valeur = s3.to_string();
        out.push(n);
    }
    out
}

impl Termes {
    pub(crate) fn compiler(termes: &TermesUtilisateur) -> Termes {
        Termes { a_caviarder: termes.a_caviarder.iter().filter_map(|t| compiler(t)).collect(), a_garder: termes.a_garder.iter().filter_map(|t| compiler(t)).collect() }
    }

    pub(crate) fn a_des_termes_a_garder(&self) -> bool {
        !self.a_garder.is_empty()
    }

    /// Applique les termes à garder aux détections d'une zone.
    pub(crate) fn garder(&self, t: &str, detections: Vec<Detection>) -> Vec<Detection> {
        if self.a_garder.is_empty() || detections.is_empty() {
            return detections;
        }
        let trous = reunir(occurrences(&self.a_garder, t, &Plie::nouveau(t)));
        if trous.is_empty() {
            return detections;
        }
        let mut out = Vec::with_capacity(detections.len());
        for d in detections {
            let touche = trous.iter().any(|(a, b)| *a < d.fin && d.debut < *b);
            if !touche || d.source == Source::Manuelle {
                out.push(d);
            } else if d.source == Source::Regle {
                // règle validée : le terme gagne seulement s'il couvre la valeur entière
                if !trous.iter().any(|(a, b)| *a <= d.debut && d.fin <= *b) {
                    out.push(d);
                }
            } else {
                out.extend(couper(t, &d, &trous));
            }
        }
        out
    }

    /// Vrai si un terme à garder touche l'intervalle.
    pub(crate) fn garde_touche(&self, t: &str, debut: usize, fin: usize) -> bool {
        !self.a_garder.is_empty() && occurrences(&self.a_garder, t, &Plie::nouveau(t)).iter().any(|(a, b)| *a < fin && debut < *b)
    }

    /// Applique les termes à caviarder aux détections d'une zone : chaque occurrence devient une
    /// détection `Manuelle`. Les autres détections sont coupées autour. Le résultat est trié par début.
    pub(crate) fn caviarder(&self, zone: &IdZone, t: &str, detections: Vec<Detection>) -> Vec<Detection> {
        if self.a_caviarder.is_empty() {
            return detections;
        }
        let trous = reunir(occurrences(&self.a_caviarder, t, &Plie::nouveau(t)));
        if trous.is_empty() {
            return detections;
        }
        let mut out: Vec<Detection> = Vec::with_capacity(detections.len() + trous.len());
        for d in detections {
            if trous.iter().any(|(a, b)| *a < d.fin && d.debut < *b) {
                out.extend(couper(t, &d, &trous));
            } else {
                out.push(d);
            }
        }
        for (a, b) in trous {
            if let Ok(d) = Detection::nouvelle(zone, t, a, b, Categorie::Autre, Source::Manuelle, 1.0, DETAIL_TERME_UTILISATEUR) {
                out.push(d);
            }
        }
        out.sort_by_key(|d| (d.debut, d.fin));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn z() -> IdZone {
        IdZone::from("z")
    }

    fn termes(c: &[&str], g: &[&str]) -> Termes {
        Termes::compiler(&TermesUtilisateur { a_caviarder: c.iter().map(|s| s.to_string()).collect(), a_garder: g.iter().map(|s| s.to_string()).collect() })
    }

    fn det(t: &str, v: &str, c: Categorie, s: Source) -> Detection {
        let d = t.find(v).unwrap();
        Detection::nouvelle(&z(), t, d, d + v.len(), c, s, 0.9, "test").unwrap()
    }

    fn vus(v: &[Detection]) -> Vec<(&str, Categorie, Source)> {
        v.iter().map(|d| (d.valeur.as_str(), d.categorie, d.source)).collect()
    }

    #[test]
    fn casse_accents_espaces_et_bornes() {
        let t = "Le projet ALBATROS, puis Projet  albatros et projet\nAlbatros. Les albatrosses volent. Projetalbatros.";
        let v = termes(&["Projet Albatros"], &[]).caviarder(&z(), t, vec![]);
        let valeurs: Vec<&str> = v.iter().map(|d| d.valeur.as_str()).collect();
        assert_eq!(valeurs, vec!["projet ALBATROS", "Projet  albatros", "projet\nAlbatros", "Projetalbatros"]);
        assert!(v.iter().all(|d| d.source == Source::Manuelle && d.categorie == Categorie::Autre && d.score == 1.0 && d.detail == DETAIL_TERME_UTILISATEUR));
        for d in &v {
            assert_eq!(&t[d.debut..d.fin], d.valeur);
        }
        // accents
        let t = "Dossier Kerouédan et KEROUEDAN.";
        assert_eq!(termes(&["kerouedan"], &[]).caviarder(&z(), t, vec![]).len(), 2);
        // pas au milieu d'un mot
        let t = "Martin habite en Martinique, rue Saint-Martin.";
        let v = termes(&["Martin"], &[]).caviarder(&z(), t, vec![]);
        assert_eq!(v.iter().map(|d| d.debut).collect::<Vec<_>>(), vec![0, t.rfind("Martin").unwrap()]);
        // un numéro avec ou sans espaces
        let t = "Appelez le 06 12 34 56 78 ou le 0612345678.";
        assert_eq!(termes(&["0612345678"], &[]).caviarder(&z(), t, vec![]).len(), 2);
        assert_eq!(termes(&["06 12 34 56 78"], &[]).caviarder(&z(), t, vec![]).len(), 2);
        // un terme vide ne fait rien
        assert!(termes(&["", "   "], &[]).caviarder(&z(), t, vec![]).is_empty());
    }

    #[test]
    fn terme_qui_commence_par_un_signe() {
        let t = "Écrire à jean@exemple.fr ou voir #4512.";
        let v = termes(&["@exemple.fr", "#4512"], &[]).caviarder(&z(), t, vec![]);
        assert_eq!(v.iter().map(|d| d.valeur.as_str()).collect::<Vec<_>>(), vec!["@exemple.fr", "#4512"]);
    }

    #[test]
    fn une_detection_est_coupee_autour_d_un_terme_a_caviarder() {
        let t = "Reçu par Jean Dupont, puis par Dupont seul.";
        let nom = det(t, "Jean Dupont", Categorie::Nom, Source::Modele);
        let v = termes(&["Dupont"], &[]).caviarder(&z(), t, vec![nom]);
        assert_eq!(
            vus(&v),
            vec![("Jean", Categorie::Nom, Source::Modele), ("Dupont", Categorie::Autre, Source::Manuelle), ("Dupont", Categorie::Autre, Source::Manuelle)]
        );
        // une détection entièrement couverte par le terme disparaît : le terme la remplace
        let nom = det(t, "Dupont", Categorie::Nom, Source::Modele);
        let v = termes(&["Jean Dupont"], &[]).caviarder(&z(), t, vec![nom]);
        assert_eq!(vus(&v), vec![("Jean Dupont", Categorie::Autre, Source::Manuelle)]);
    }

    #[test]
    fn garder_gagne_sur_le_modele_et_sur_le_contexte() {
        let t = "La chaudière Saunier Duval de M. Jean Duval, dossier n° 2026-0314-77.";
        let d = vec![
            det(t, "Saunier Duval", Categorie::Nom, Source::Modele),
            det(t, "Jean Duval", Categorie::Nom, Source::RegleContexte),
            det(t, "2026-0314-77", Categorie::Reference, Source::RegleContexte),
        ];
        let v = termes(&[], &["Saunier Duval", "2026-0314-77"]).garder(t, d.clone());
        assert_eq!(vus(&v), vec![("Jean Duval", Categorie::Nom, Source::RegleContexte)]);
        // le terme ne couvre qu'une partie : le reste de la détection est gardé
        let v = termes(&[], &["Duval"]).garder(t, d);
        assert_eq!(
            vus(&v),
            vec![("Saunier", Categorie::Nom, Source::Modele), ("Jean", Categorie::Nom, Source::RegleContexte), ("2026-0314-77", Categorie::Reference, Source::RegleContexte)]
        );
    }

    #[test]
    fn garder_ne_gagne_pas_sur_une_regle_validee_sauf_valeur_ecrite_telle_quelle() {
        let t = "Écrire à martin@exemple.fr ou appeler le 06 12 34 56 78. M. Martin.";
        let d = vec![
            det(t, "martin@exemple.fr", Categorie::Email, Source::Regle),
            det(t, "06 12 34 56 78", Categorie::Tel, Source::Regle),
            det(t, "Martin", Categorie::Nom, Source::RegleContexte),
        ];
        // « Martin » est dans l'e-mail par hasard : l'e-mail reste caviardé en entier ; le nom seul est gardé
        let v = termes(&[], &["Martin"]).garder(t, d.clone());
        assert_eq!(vus(&v), vec![("martin@exemple.fr", Categorie::Email, Source::Regle), ("06 12 34 56 78", Categorie::Tel, Source::Regle)]);
        // un morceau du téléphone ne suffit pas
        let v = termes(&[], &["06 12"]).garder(t, d.clone());
        assert_eq!(v.len(), 3);
        // la valeur entière, écrite telle quelle ou sans espaces : elle reste lisible
        let v = termes(&[], &["0612345678", "MARTIN@exemple.fr"]).garder(t, d.clone());
        assert_eq!(vus(&v), vec![("Martin", Categorie::Nom, Source::RegleContexte)]);
        // un terme plus large que la valeur la couvre aussi
        let v = termes(&[], &["le 06 12 34 56 78"]).garder(t, d);
        assert_eq!(v.len(), 2);
    }

    #[test]
    fn garder_ne_touche_pas_un_ajout_manuel() {
        let t = "Projet Albatros.";
        let manuel = det(t, "Albatros", Categorie::Autre, Source::Manuelle);
        assert_eq!(termes(&[], &["Albatros"]).garder(t, vec![manuel]).len(), 1);
    }
}
