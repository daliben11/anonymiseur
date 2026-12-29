//! Fusion des règles et du modèle, pour un texte.
//!
//! 1. Une règle gagne toujours sur le modèle.
//! 2. Une proposition du modèle passe par les listes de mots protégés.
//! 3. Deux adresses voisines sont collées (« 12 rue X » + « , 69008 Lyon »).
//!
//! Portage de `spikes/detection/src/fusion.rs`. La propagation est dans le module `propagation`.

use crate::listes::Listes;
use crate::regles::sans_chevauchement;
use noyau::texte::plier;
use noyau::{Categorie, Detection};
use regex::Regex;
use std::sync::OnceLock;

/// Score minimal d'un nom d'un seul mot proposé par le modèle, sans civilité devant.
pub(crate) const SEUIL_NOM_UN_MOT: f32 = 0.75;

const BORD: &[char] = &[' ', '\n', '\t', '\u{a0}', ',', ';', ':', '(', ')', '«', '»', '"', '—', '–', '|'];
pub(crate) const CIVILITES: &[&str] =
    &["m.", "mm.", "mme", "mmes", "mlle", "monsieur", "madame", "mademoiselle", "me", "maitre", "dr", "dr.", "docteur", "pr", "pr.", "professeur"];
/// Types de voie, en forme pliée.
pub(crate) const VOIES: &[&str] = &["rue", "avenue", "boulevard", "bd", "impasse", "allee", "chemin", "cours", "place", "quai", "route", "square", "passage"];
pub(crate) const FORMES_JURIDIQUES: &[&str] = &["sas", "sarl", "sa", "sasu", "eurl", "sci", "snc", "scop", "selarl"];

fn re_code_postal() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\b\d{5}\s+\p{Lu}").expect("motif valide"))
}

fn est_trait_d_union(c: char) -> bool {
    matches!(c, '-' | '‐' | '‑' | '‒')
}

/// Étend une proposition du modèle au mot entier (défaut M3 : retrait partiel).
///
/// Le modèle découpe le texte en morceaux de mots. Une proposition peut donc commencer ou finir au
/// milieu d'un mot. Elle est étendue jusqu'aux limites du mot. Pour un nom de personne ou de société,
/// un mot composé avec un trait d'union est pris en entier : « Roche » devient « Roche-Lambert ».
fn etendre_au_mot(t: &str, d: &Detection) -> Detection {
    let (mut a, mut b) = (d.debut, d.fin);
    if b > t.len() || a >= b || !t.is_char_boundary(a) || !t.is_char_boundary(b) {
        return d.clone();
    }
    let compose = matches!(d.categorie, Categorie::Nom | Categorie::Societe);
    let interieur_gauche = t[a..b].chars().next().is_some_and(char::is_alphanumeric);
    let interieur_droit = t[a..b].chars().next_back().is_some_and(char::is_alphanumeric);
    if interieur_gauche {
        loop {
            let mut avant = t[..a].chars().rev();
            match avant.next() {
                Some(c) if c.is_alphanumeric() => a -= c.len_utf8(),
                Some(c) if compose && est_trait_d_union(c) && avant.next().is_some_and(char::is_alphabetic) => a -= c.len_utf8(),
                _ => break,
            }
        }
    }
    if interieur_droit {
        loop {
            let mut apres = t[b..].chars();
            match apres.next() {
                Some(c) if c.is_alphanumeric() => b += c.len_utf8(),
                Some(c) if compose && est_trait_d_union(c) && apres.next().is_some_and(char::is_alphabetic) => b += c.len_utf8(),
                _ => break,
            }
        }
    }
    if (a, b) == (d.debut, d.fin) {
        return d.clone();
    }
    let mut n = d.clone();
    n.debut = a;
    n.fin = b;
    n.valeur = t[a..b].to_string();
    n
}

/// Réduit une détection : retire les bords (espaces, ponctuation) puis les mots donnés par `retirer_*`.
///
/// `retirer_fin` reçoit le dernier mot et `detache` : vrai si ce mot est séparé du reste par une
/// ponctuation ou par un saut de ligne (« LEMOINE. Greffier »), ou s'il est suivi de « : » dans le
/// texte (« Dupont Prénom : »).
fn rogner(t: &str, d: &Detection, retirer_debut: impl Fn(&str) -> bool, retirer_fin: impl Fn(&str, bool) -> bool) -> Option<Detection> {
    let (mut a, mut b) = (d.debut, d.fin);
    if b > t.len() || !t.is_char_boundary(a) || !t.is_char_boundary(b) {
        return None;
    }
    loop {
        let s = &t[a..b];
        let s2 = s.trim_start_matches(BORD);
        a += s.len() - s2.len();
        let s3 = s2.trim_end_matches(BORD).trim_end_matches('.');
        b = a + s3.len();
        if a >= b {
            return None;
        }
        let s = &t[a..b];
        let premier = s.split(char::is_whitespace).next().unwrap_or("");
        let dernier = s.rsplit(char::is_whitespace).next().unwrap_or("");
        if !premier.is_empty() && premier.len() < s.len() && retirer_debut(premier) {
            a += premier.len();
            continue;
        }
        if !dernier.is_empty() && dernier.len() < s.len() {
            let avant = &s[..s.len() - dernier.len()];
            let blancs = &avant[avant.trim_end().len()..];
            let ponctuation = avant.trim_end().chars().next_back().is_some_and(|c| !c.is_alphanumeric() && !matches!(c, '\'' | '’'));
            let libelle = t[b..].trim_start_matches([' ', '\u{a0}']).starts_with(':');
            let detache = blancs.contains('\n') || ponctuation || libelle;
            if retirer_fin(dernier, detache) {
                b -= dernier.len();
                continue;
            }
        }
        break;
    }
    let mut n = d.clone();
    n.debut = a;
    n.fin = b;
    n.valeur = t[a..b].to_string();
    Some(n)
}

/// Filtre les propositions du modèle : mots protégés, institutions, lieux seuls, numéros.
pub(crate) fn nettoyer_modele(t: &str, modele: Vec<Detection>, listes: &Listes) -> Vec<Detection> {
    let mut out = Vec::new();
    for d in modele {
        let d = etendre_au_mot(t, &d);
        let n = match d.categorie {
            // Les mots communs des bords sont retirés. Une ville ne l'est pas : « Pierre Laval » reste entier.
            // Défaut M3 : à la FIN d'un nom, un mot commun écrit avec une majuscule et collé au nom par une
            // simple espace fait partie du nom (« NGUYEN Thi Mai », « Rose Avril »). Il est retiré seulement
            // s'il est détaché : ponctuation, saut de ligne, ou « : » après lui (libellé de formulaire).
            Categorie::Nom => rogner(
                t,
                &d,
                |m| CIVILITES.contains(&plier(m).as_str()) || listes.est_mot_commun(m),
                |m, detache| listes.est_mot_commun(m) && (detache || !m.chars().next().is_some_and(char::is_uppercase) || CIVILITES.contains(&plier(m).as_str())),
            ),
            Categorie::Societe => rogner(t, &d, |m| matches!(plier(m).as_str(), "la" | "le" | "les" | "societe" | "l'entreprise" | "entreprise"), |_, _| false),
            _ => rogner(t, &d, |_| false, |_, _| false),
        };
        let Some(n) = n else { continue };
        let v = n.valeur.as_str();
        let majuscule = v.chars().any(char::is_uppercase);
        // l'institution est cherchée dans le texte à partir du début de la proposition :
        // le modèle coupe parfois un nom d'institution (« Caisse d »)
        let mut fin_ctx = (n.debut + 60).min(t.len());
        while !t.is_char_boundary(fin_ctx) {
            fin_ctx -= 1;
        }
        let institution = listes.est_institution(v) || listes.est_institution(&t[n.debut..fin_ctx]);
        let mots: Vec<&str> = v.split_whitespace().collect();
        // au moins un mot à majuscule qui n'est ni un mot protégé ni un lieu connu
        let mot_propre = mots.iter().any(|m| m.chars().next().is_some_and(char::is_uppercase) && !listes.est_mot_protege(m) && !listes.est_lieu(m));
        let garde = match n.categorie {
            Categorie::Nom => {
                let lettres = v.chars().filter(|c| c.is_alphabetic()).count();
                // un nom d'un seul mot proposé par le modèle : accepté seulement avec un score élevé
                let un_mot_douteux = mots.len() == 1 && (n.score < SEUIL_NOM_UN_MOT || lettres < 3);
                majuscule && mot_propre && !un_mot_douteux && !v.chars().any(|c| c.is_ascii_digit()) && !institution
            }
            Categorie::Societe => majuscule && mot_propre && !institution && !listes.est_lieu_entier(v),
            Categorie::Adresse => {
                let p = plier(v);
                let voie = p.split(|c: char| !c.is_alphanumeric()).any(|m| VOIES.contains(&m));
                let code_postal = re_code_postal().is_match(v);
                (voie || code_postal) && !listes.est_lieu_entier(v) && !institution
            }
            _ => true,
        };
        if garde {
            out.push(n);
        }
    }
    out
}

/// Ajoute `n` à `base` (détections d'une même zone).
///
/// - `n` déjà couvert : rien ne change, la détection en place garde sa source.
/// - Chevauchement avec la même catégorie : union. La source de plus haut rang est gardée.
/// - Chevauchement avec une autre catégorie : `n` est rejeté, la détection en place gagne.
///
/// Rend vrai si `base` a changé.
pub(crate) fn ajouter(t: &str, base: &mut Vec<Detection>, n: Detection) -> bool {
    if n.fin <= n.debut || base.iter().any(|b| b.debut <= n.debut && n.fin <= b.fin) {
        return false;
    }
    let mut essai = base.clone();
    let mut u = n;
    loop {
        let touche: Vec<usize> = essai.iter().enumerate().filter(|(_, b)| b.chevauche(&u)).map(|(i, _)| i).collect();
        if touche.is_empty() {
            break;
        }
        if touche.iter().any(|&i| essai[i].categorie != u.categorie) {
            return false;
        }
        for &i in touche.iter().rev() {
            let b = essai.remove(i);
            if b.source >= u.source {
                u.source = b.source;
                u.score = b.score.max(u.score);
                u.detail = b.detail;
            }
            u.debut = u.debut.min(b.debut);
            u.fin = u.fin.max(b.fin);
        }
    }
    u.valeur = t[u.debut..u.fin].to_string();
    essai.push(u);
    *base = essai;
    true
}

/// Trie par début et colle deux adresses voisines (« 12 rue X » + « , 69008 Lyon »).
pub(crate) fn finaliser(t: &str, mut v: Vec<Detection>) -> Vec<Detection> {
    v.sort_by_key(|d| d.debut);
    let mut out: Vec<Detection> = Vec::new();
    for d in v {
        if let Some(p) = out.last_mut() {
            if p.categorie == Categorie::Adresse && d.categorie == Categorie::Adresse && d.debut >= p.fin {
                let entre = &t[p.fin..d.debut];
                if entre.len() <= 3 && entre.chars().all(|c| c == ',' || c.is_whitespace()) {
                    p.fin = d.fin;
                    p.valeur = t[p.debut..p.fin].to_string();
                    p.score = p.score.min(d.score);
                    if d.source > p.source {
                        p.source = d.source;
                        p.detail = d.detail;
                    }
                    continue;
                }
            }
        }
        out.push(d);
    }
    out
}

/// Mots de liaison acceptés à l'intérieur d'un nom de société, en forme pliée.
const LIAISONS_SOCIETE: &[&str] = &["de", "du", "des", "d'", "la", "le", "les", "l'", "et", "&", "au", "aux", "en", "sur"];

/// Début du nom complet d'une société dont le modèle n'a proposé que la fin (défaut M3).
///
/// « Assurances Maritimes du [Ponant] », « Boulangerie Les [Trois Épis SARL] » : la proposition est
/// étendue vers la gauche, sur la même ligne, tant que les mots sont des mots à majuscule qui ne sont
/// pas des mots communs. Un mot de liaison (« du », « Les », « et ») est accepté s'il est suivi, plus
/// à gauche, d'un tel mot. Une ponctuation ou un mot en minuscules arrêtent l'extension.
fn debut_du_nom_de_societe(t: &str, debut: usize, listes: &Listes) -> usize {
    let ligne = t[..debut].rfind('\n').map_or(0, |i| i + 1);
    let mut retenu = debut;
    let mut pos = debut;
    for _ in 0..6 {
        // une seule espace sépare deux mots du nom
        let Some(avant) = t[ligne..pos].strip_suffix([' ', '\u{a0}']) else { break };
        let d_mot = avant.rfind([' ', '\u{a0}']).map_or(0, |i| i + avant[i..].chars().next().map_or(1, char::len_utf8));
        let mot = &avant[d_mot..];
        if mot.is_empty() || !mot.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '\'' | '’' | '&')) {
            break;
        }
        pos = ligne + d_mot;
        let p = plier(mot);
        if LIAISONS_SOCIETE.contains(&p.as_str()) {
            continue;
        }
        // « d'Épargne », « l'Ouest » : l'élision ne compte pas
        let nu = ["d'", "l'", "d’", "l’"].iter().find_map(|e| mot.strip_prefix(e)).unwrap_or(mot);
        if nu.chars().next().is_some_and(char::is_uppercase) && !listes.est_mot_commun(nu) {
            retenu = pos;
            continue;
        }
        break;
    }
    retenu
}

/// Étend vers la gauche les sociétés proposées par le modèle, quand rien ne s'y oppose :
/// pas de chevauchement avec une autre détection, et le nom étendu n'est ni une institution ni un lieu.
fn etendre_les_societes(t: &str, base: &mut [Detection], listes: &Listes) {
    for i in 0..base.len() {
        if base[i].categorie != Categorie::Societe || base[i].source != noyau::Source::Modele {
            continue;
        }
        let debut = debut_du_nom_de_societe(t, base[i].debut, listes);
        if debut >= base[i].debut {
            continue;
        }
        let fin = base[i].fin;
        let valeur = &t[debut..fin];
        let libre = !base.iter().enumerate().any(|(j, b)| j != i && b.debut < fin && debut < b.fin);
        if libre && !listes.est_institution(valeur) && !listes.est_lieu_entier(valeur) {
            base[i].debut = debut;
            base[i].valeur = valeur.to_string();
        }
    }
}

/// Pose les règles, puis ajoute les propositions du modèle, de la plus sûre à la moins sûre.
/// Sans collage des adresses : voir [`finaliser`].
pub(crate) fn poser(t: &str, regles: Vec<Detection>, modele: Vec<Detection>, listes: &Listes, seuil_modele: f32) -> Vec<Detection> {
    let mut base = sans_chevauchement(regles);
    let modele: Vec<Detection> = modele.into_iter().filter(|d| d.score >= seuil_modele).collect();
    let mut propres = sans_chevauchement(nettoyer_modele(t, modele, listes));
    propres.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    for d in propres {
        ajouter(t, &mut base, d);
    }
    etendre_les_societes(t, &mut base, listes);
    base
}
