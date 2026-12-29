//! Propagation : une valeur trouvée une fois est cherchée dans toutes les zones.
//!
//! - Nom de personne : ses autres formes (« prénom nom », « nom prénom », « initiale. nom », nom seul, prénom seul).
//! - Société : le nom sans forme juridique.
//! - Date de naissance : la même date sous une autre écriture.
//! - Référence : la même référence, dans le titre, le pied ou un rappel. Le séparateur d'origine peut changer.
//! - Autre valeur : la même valeur, avec d'autres séparateurs pour un numéro.
//!
//! Garde-fous contre le sur-caviardage (risque 8 de l'architecture) :
//! - la forme trouvée doit être bordée par des limites de mot ;
//! - un trait d'union collé à une lettre n'est pas une limite : « Martin » n'est pas pris dans « Saint-Martin » ;
//! - un nom de personne commence par une majuscule dans le texte ;
//! - un nom placé après un type de voie est un nom de rue : « la rue Rose » reste.
//!
//! Portage de `spikes/detection/src/fusion.rs::propager`, étendu à plusieurs zones.

use crate::fusion::{CIVILITES, FORMES_JURIDIQUES, VOIES};
use crate::listes::Listes;
use crate::regles::{tout_majuscules, trouver_dates, Date};
use noyau::texte::{bornes_de_mot, plier, Plie};
use noyau::{Categorie, Detection, IdZone, Source};
use regex::Regex;

/// Le texte d'une zone lue.
pub(crate) struct TexteZone<'a> {
    pub id: &'a IdZone,
    pub texte: &'a str,
    /// Vrai si le texte vient de l'OCR.
    pub ocr: bool,
}

/// Un nom séparé en prénoms et nom de famille.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct NomDecompose {
    pub prenoms: Vec<String>,
    pub famille: Vec<String>,
}

fn est_initiale(mot: &str) -> bool {
    let c: Vec<char> = mot.chars().collect();
    c.len() == 2 && c[0].is_uppercase() && c[1] == '.'
}

/// Sépare prénom et nom de famille. `familles_sures` : noms de famille déjà vus en majuscules ou seuls.
pub(crate) fn decomposer(nom: &str, familles_sures: &[String]) -> NomDecompose {
    let mots: Vec<&str> = nom
        .split_whitespace()
        .map(|m| m.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '(' | ')')))
        .filter(|m| !m.is_empty() && !est_initiale(m) && !CIVILITES.contains(&plier(m).as_str()))
        .collect();
    let mut r = NomDecompose::default();
    if mots.iter().any(|m| tout_majuscules(m)) && !mots.iter().all(|m| tout_majuscules(m)) {
        for m in &mots {
            if tout_majuscules(m) {
                r.famille.push(m.to_string());
            } else {
                r.prenoms.push(m.to_string());
            }
        }
    } else if mots.len() >= 2 {
        if familles_sures.contains(&plier(mots[0])) && !familles_sures.contains(&plier(mots[mots.len() - 1])) {
            r.famille.push(mots[0].to_string());
            r.prenoms = mots[1..].iter().map(|m| m.to_string()).collect();
        } else {
            r.prenoms.push(mots[0].to_string());
            r.famille = mots[1..].iter().map(|m| m.to_string()).collect();
        }
    } else if let Some(m) = mots.first() {
        r.famille.push(m.to_string());
    }
    r
}

/// Motif plié d'une suite de mots : tiret et espace sont équivalents (« Dupont-Martin », « Dupont Martin »).
fn motif(mots: &[String]) -> String {
    mots.iter().flat_map(|m| plier(m).split('-').map(regex::escape).collect::<Vec<_>>()).filter(|m| !m.is_empty()).collect::<Vec<_>>().join(r"[\s\-]+")
}

/// Genre de borne exigé autour d'une forme trouvée.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Borne {
    /// Nom de personne ou de société : limite de mot, pas de trait d'union collé à une lettre, majuscule au début.
    NomPropre,
    /// Nom de personne : comme `NomPropre`, et pas après un type de voie.
    Personne,
    /// Numéro : limite de mot, et pas de signe « - . / _ » collé à une lettre ou à un chiffre.
    Numero,
    /// Autre texte : limite de mot.
    Mot,
}

/// Une forme à chercher dans toutes les zones.
struct Forme {
    re: Regex,
    categorie: Categorie,
    score: f32,
    detail: &'static str,
    borne: Borne,
}

fn est_trait_d_union(c: char) -> bool {
    matches!(c, '-' | '‐' | '‑' | '‒')
}

/// Vrai si `t[a..b]` est collé par un trait d'union à une lettre ou à un chiffre : « Saint-Martin », « Jean-Marc ».
fn colle_par_trait_d_union(t: &str, a: usize, b: usize) -> bool {
    let mut avant = t[..a].chars().rev();
    let mut apres = t[b..].chars();
    let gauche = avant.next().is_some_and(est_trait_d_union) && avant.next().is_some_and(char::is_alphanumeric);
    let droite = apres.next().is_some_and(est_trait_d_union) && apres.next().is_some_and(char::is_alphanumeric);
    gauche || droite
}

/// Vrai si `t[a..b]` est collé à une lettre ou à un chiffre par un signe d'identifiant : « 2026-0612345678 ».
fn colle_a_un_identifiant(t: &str, a: usize, b: usize) -> bool {
    let signe = |c: char| est_trait_d_union(c) || matches!(c, '.' | '/' | '_');
    let mut avant = t[..a].chars().rev();
    let mut apres = t[b..].chars();
    let gauche = avant.next().is_some_and(signe) && avant.next().is_some_and(char::is_alphanumeric);
    let droite = apres.next().is_some_and(signe) && apres.next().is_some_and(char::is_alphanumeric);
    gauche || droite
}

/// Vrai si le nom à la position `a` suit un type de voie dans le même groupe de mots : « rue Rose »,
/// « avenue du Général Leclerc ». Une ponctuation, un saut de ligne ou une civilité coupent le groupe.
fn apres_un_type_de_voie(t: &str, a: usize) -> bool {
    let mut d = a.saturating_sub(48);
    while !t.is_char_boundary(d) {
        d += 1;
    }
    let avant = &t[d..a];
    let groupe = avant.rsplit(['.', ',', ';', ':', '!', '?', '(', ')', '\n']).next().unwrap_or("");
    // « l'avenue » compte comme « avenue »
    let mots: Vec<String> = groupe.split_whitespace().map(|m| plier(m).rsplit('\'').next().unwrap_or("").to_string()).collect();
    match mots.iter().rposition(|m| VOIES.contains(&m.as_str())) {
        Some(i) => !mots[i + 1..].iter().any(|m| CIVILITES.contains(&m.as_str())),
        None => false,
    }
}

fn borne_respectee(t: &str, a: usize, b: usize, borne: Borne) -> bool {
    if a >= b || !bornes_de_mot(t, a, b) {
        return false;
    }
    let majuscule = t[a..].chars().next().is_some_and(char::is_uppercase);
    match borne {
        Borne::Mot => true,
        Borne::Numero => !colle_a_un_identifiant(t, a, b),
        Borne::NomPropre => majuscule && !colle_par_trait_d_union(t, a, b),
        Borne::Personne => majuscule && !colle_par_trait_d_union(t, a, b) && !apres_un_type_de_voie(t, a),
    }
}

fn forme(motif: &str, categorie: Categorie, score: f32, detail: &'static str, borne: Borne) -> Option<Forme> {
    Regex::new(motif).ok().map(|re| Forme { re, categorie, score, detail, borne })
}

/// Formes des noms de personne.
fn formes_des_noms(graines: &[Detection], listes: &Listes, seuil_graine: f32, formes: &mut Vec<Forme>) {
    let noms: Vec<&Detection> = graines.iter().filter(|d| d.categorie == Categorie::Nom && (d.source != Source::Modele || d.score >= seuil_graine)).collect();
    // 1er passage : noms de famille sûrs (écrits en majuscules, ou seuls après une civilité)
    let mut sures: Vec<String> = Vec::new();
    for d in &noms {
        let n = decomposer(&d.valeur, &[]);
        let sur = d.valeur.split_whitespace().any(tout_majuscules) || (n.prenoms.is_empty() && d.source == Source::RegleContexte);
        if sur {
            for f in &n.famille {
                let p = plier(f);
                if !sures.contains(&p) {
                    sures.push(p);
                }
            }
        }
    }
    let mut vus: Vec<(Vec<String>, Vec<String>)> = Vec::new();
    for d in &noms {
        let n = decomposer(&d.valeur, &sures);
        let cle = (n.prenoms.iter().map(|m| plier(m)).collect::<Vec<_>>(), n.famille.iter().map(|m| plier(m)).collect::<Vec<_>>());
        if n.famille.is_empty() || vus.contains(&cle) {
            continue;
        }
        vus.push(cle);
        let fam = motif(&n.famille);
        if fam.is_empty() || plier(&n.famille.join(" ")).chars().filter(|c| c.is_alphabetic()).count() < 3 || n.famille.iter().all(|m| listes.est_mot_commun(m)) {
            continue;
        }
        // Un nom de famille égal à un chef-lieu (« Laval ») n'est pas cherché seul : ce serait souvent la ville.
        let fam_seul = !n.famille.iter().all(|m| listes.est_mot_protege(m));
        let score = (d.score * 0.9).min(0.9);
        if let Some(p) = n.prenoms.first() {
            let pre = motif(&n.prenoms);
            if pre.is_empty() {
                continue;
            }
            let ini = regex::escape(&plier(p).chars().take(1).collect::<String>());
            let seul = if fam_seul { format!("|{fam}") } else { String::new() };
            formes.extend(forme(&format!(r"\b(?:{pre}[\s,]+{fam}|{fam}[\s,]+{pre}|{ini}\.\s*{fam}{seul})\b"), Categorie::Nom, score, "nom_autre_forme", Borne::Personne));
            if plier(p).chars().count() >= 3 && !listes.est_mot_protege(p) {
                formes.extend(forme(&format!(r"\b{pre}\b"), Categorie::Nom, 0.6, "prenom_seul", Borne::Personne));
            }
        } else if fam_seul {
            formes.extend(forme(&format!(r"\b{fam}\b"), Categorie::Nom, score, "nom_autre_forme", Borne::Personne));
        }
    }
}

/// Formes des sociétés : le nom sans forme juridique.
fn formes_des_societes(graines: &[Detection], formes: &mut Vec<Forme>) {
    let mut vues: Vec<String> = Vec::new();
    for d in graines.iter().filter(|d| d.categorie == Categorie::Societe) {
        let mut mots: Vec<String> = d.valeur.split_whitespace().map(|m| m.to_string()).collect();
        while mots.last().is_some_and(|m| FORMES_JURIDIQUES.contains(&plier(m).as_str())) {
            mots.pop();
        }
        let cle = plier(&mots.join(" "));
        if mots.len() < 2 || cle.len() < 8 || vues.contains(&cle) {
            continue;
        }
        vues.push(cle);
        let score = (d.score * 0.9).min(0.9);
        formes.extend(forme(&format!(r"\b{}\b", motif(&mots)), Categorie::Societe, score, "societe_autre_occurrence", Borne::NomPropre));
    }
}

/// Nombre minimal de lettres et de chiffres d'une valeur pour la chercher telle quelle ailleurs.
const TAILLE_MINIMALE: usize = 5;

/// Formes des autres valeurs : la même valeur, ailleurs.
fn formes_des_valeurs(graines: &[Detection], formes: &mut Vec<Forme>) {
    let mut vues: Vec<(Categorie, String)> = Vec::new();
    for d in graines {
        // Une date et un montant ne se propagent pas : leur règle les trouve déjà partout où ils sont écrits.
        if matches!(d.categorie, Categorie::Nom | Categorie::Societe | Categorie::DateNaissance | Categorie::Date | Categorie::Montant) {
            continue;
        }
        let plie = plier(&d.valeur);
        let utiles: Vec<char> = plie.chars().filter(|c| c.is_alphanumeric()).collect();
        let cle: String = utiles.iter().collect();
        if utiles.len() < TAILLE_MINIMALE || vues.contains(&(d.categorie, cle.clone())) {
            continue;
        }
        vues.push((d.categorie, cle));
        let score = (d.score * 0.9).min(0.9);
        let f = if matches!(d.categorie, Categorie::Reference | Categorie::PieceIdentite) {
            // une référence : mêmes groupes de lettres et de chiffres ; le séparateur est libre seulement
            // là où la référence en a un. « 12345 » ne doit pas être trouvé dans le montant « 12 345 ».
            let m = plie.split(|c: char| !c.is_alphanumeric()).filter(|g| !g.is_empty()).map(regex::escape).collect::<Vec<_>>().join(r"[ ./_\-]?");
            forme(&m, d.categorie, score, "reference_autre_occurrence", Borne::Numero)
        } else if d.categorie.est_compacte() {
            // un numéro : mêmes lettres et chiffres, séparateurs libres
            let m = utiles.iter().map(|c| regex::escape(&c.to_string())).collect::<Vec<_>>().join(r"[ .\-]?");
            forme(&m, d.categorie, score, "valeur_autre_occurrence", Borne::Numero)
        } else {
            // un texte : mêmes mots, blancs libres
            let m = plie.split_whitespace().map(regex::escape).collect::<Vec<_>>().join(r"\s+");
            forme(&m, d.categorie, score, "valeur_autre_occurrence", Borne::Mot)
        };
        formes.extend(f);
    }
}

/// Dates de naissance déjà trouvées.
fn dates_de_naissance(graines: &[Detection]) -> Vec<Date> {
    let mut dates: Vec<Date> = Vec::new();
    for d in graines.iter().filter(|d| d.categorie == Categorie::DateNaissance) {
        if let Some(&(_, _, date)) = trouver_dates(&d.valeur).first() {
            if !dates.contains(&date) {
                dates.push(date);
            }
        }
    }
    dates
}

/// Cherche dans toutes les zones les autres formes des valeurs déjà détectées.
///
/// Rend des CANDIDATS de source `Propagation`. Un candidat peut recouvrir une graine :
/// c'est `fusion::ajouter` qui tranche.
pub(crate) fn candidats(zones: &[TexteZone], graines: &[Detection], listes: &Listes, seuil_graine: f32) -> Vec<Detection> {
    let mut formes: Vec<Forme> = Vec::new();
    formes_des_noms(graines, listes, seuil_graine, &mut formes);
    formes_des_societes(graines, &mut formes);
    formes_des_valeurs(graines, &mut formes);
    let dates = dates_de_naissance(graines);
    let mut out: Vec<Detection> = Vec::new();
    for z in zones {
        let t = z.texte;
        if !formes.is_empty() {
            let plie = Plie::nouveau(t);
            for f in &formes {
                for m in f.re.find_iter(&plie.texte) {
                    let (a, b) = (plie.origine(m.start()), plie.fin_origine(m.end()));
                    if borne_respectee(t, a, b, f.borne) {
                        if let Ok(d) = Detection::nouvelle(z.id, t, a, b, f.categorie, Source::Propagation, f.score, f.detail) {
                            out.push(d);
                        }
                    }
                }
            }
        }
        if !dates.is_empty() {
            for (a, b, date) in trouver_dates(t) {
                if dates.contains(&date) {
                    if let Ok(d) = Detection::nouvelle(z.id, t, a, b, Categorie::DateNaissance, Source::Propagation, 0.8, "date_naissance_repetee") {
                        out.push(d);
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decompose_les_noms() {
        let n = decomposer("Jean DUPONT-MARTIN", &[]);
        assert_eq!((n.prenoms, n.famille), (vec!["Jean".to_string()], vec!["DUPONT-MARTIN".to_string()]));
        let n = decomposer("LEFÈVRE Camille", &[]);
        assert_eq!((n.prenoms, n.famille), (vec!["Camille".to_string()], vec!["LEFÈVRE".to_string()]));
        let n = decomposer("Lefèvre Camille", &["lefevre".to_string()]);
        assert_eq!(n.famille, vec!["Lefèvre".to_string()]);
        let n = decomposer("J. Dupont-Martin", &[]);
        assert_eq!((n.prenoms.len(), n.famille), (0, vec!["Dupont-Martin".to_string()]));
    }

    #[test]
    fn bornes() {
        let t = "Saint-Martin, Martin, martin, Jean-Marc et Jean. La rue Rose, puis Rose. Avenue du Général Leclerc ; Mme Leclerc.";
        let pos = |s: &str, n: usize| t.match_indices(s).nth(n).map(|(i, _)| (i, i + s.len())).unwrap();
        let (a, b) = pos("Martin", 0);
        assert!(!borne_respectee(t, a, b, Borne::Personne), "Saint-Martin");
        let (a, b) = pos("Martin", 1);
        assert!(borne_respectee(t, a, b, Borne::Personne));
        let (a, b) = pos("martin", 0);
        assert!(!borne_respectee(t, a, b, Borne::Personne), "minuscule");
        let (a, b) = pos("Jean", 0);
        assert!(!borne_respectee(t, a, b, Borne::Personne), "Jean-Marc");
        let (a, b) = pos("Jean", 1);
        assert!(borne_respectee(t, a, b, Borne::Personne));
        let (a, b) = pos("Rose", 0);
        assert!(!borne_respectee(t, a, b, Borne::Personne), "rue Rose");
        assert!(borne_respectee(t, a, b, Borne::NomPropre));
        let (a, b) = pos("Rose", 1);
        assert!(borne_respectee(t, a, b, Borne::Personne));
        let (a, b) = pos("Leclerc", 0);
        assert!(!borne_respectee(t, a, b, Borne::Personne), "avenue du Général Leclerc");
        let (a, b) = pos("Leclerc", 1);
        assert!(borne_respectee(t, a, b, Borne::Personne), "une civilité coupe le groupe");
    }

    #[test]
    fn numero_colle_a_un_identifiant() {
        let t = "commande 2026-0612345678, tél. 0612345678.";
        let (a, _) = t.match_indices("0612345678").next().unwrap();
        assert!(!borne_respectee(t, a, a + 10, Borne::Numero));
        let (a, _) = t.match_indices("0612345678").nth(1).unwrap();
        assert!(borne_respectee(t, a, a + 10, Borne::Numero));
    }
}
