//! Règle des références : un libellé de la liste, puis un identifiant.
//!
//! Formes prises (la détection couvre l'IDENTIFIANT seul, jamais le libellé) :
//!
//! | Forme | Exemple | Force |
//! |---|---|---|
//! | libellé + marqueur fort + identifiant | « Facture n° FA-2026-0042 », « contrat numéro 12 » | forte |
//! | marqueur fort + libellé + identifiant | « N° de commande 45871236 », « code client 4512 » | forte |
//! | libellé + « : » + identifiant | « Dossier : 2026-0314-77 » | moyenne |
//! | libellé + identifiant | « commande 45871236 », « facture FA-2026-0042 » | directe |
//!
//! Entre le libellé et le marqueur, 3 mots au plus sont acceptés : « Référence à rappeler : »,
//! « contrat de travail n° ». Sans marqueur, ces mots font échouer la règle.
//!
//! L'identifiant : des lettres et des chiffres, avec « - / . _ » à l'intérieur. Il porte au moins un chiffre.
//! Plus la forme est faible, plus l'identifiant doit être long :
//! - forte : 1 chiffre suffit ;
//! - moyenne : 4 caractères et 2 chiffres au moins ; pas une année seule ;
//! - directe : 5 caractères et 4 chiffres au moins, sans minuscule ; 6 chiffres s'il n'a que des chiffres.
//!   Interdite pour un libellé marqué « ! » dans la liste.
//!
//! Ne sont jamais pris : une date, un nombre suivi de « € », « euros », « % » ou d'une décimale.
//!
//! La source est `RegleContexte`. Un téléphone, un SIRET ou un IBAN valide au même endroit garde donc
//! sa catégorie : la règle validée gagne (voir `regles::sans_chevauchement`).
//!
//! La liste des libellés est un fichier de données : `donnees/libelles_reference.txt`.

use crate::listes::Listes;
use crate::regles::trouver_dates;
use noyau::texte::Plie;
use noyau::{Categorie, Detection, IdZone, Source};
use regex::Regex;
use std::sync::OnceLock;

fn re(cellule: &'static OnceLock<Regex>, motif: &str) -> &'static Regex {
    cellule.get_or_init(|| Regex::new(motif).expect("motif valide"))
}

/// Marqueur fort, au début de la chaîne pliée : « n° », « nº », « no », « n. », « numéro », « num. », « # ».
fn re_marqueur() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^(?:n[°º]\.?|no\.?|n\.|numeros?|num\.?|#)")
}

/// Marqueur fort juste AVANT le libellé : « n° de », « numéro d' », « code », « identifiant », « référence ».
fn re_marqueur_avant() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"(?:^|[^\p{L}\p{N}])(?:n[°º]\.?|no\.?|numeros?|num\.?|#|codes?|identifiants?|references?|refs?\.?)[ \t]*(?:de[ \t]+la[ \t]+|de[ \t]+l'|des[ \t]+|de[ \t]+|du[ \t]+|d')?$")
}

/// Un mot sans chiffre, entre le libellé et le marqueur.
fn re_mot() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^[\p{L}][\p{L}'\-]*")
}

/// L'identifiant, sur le texte plié (donc en minuscules).
fn re_identifiant() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^[a-z0-9]+(?:[\-/._][a-z0-9]+)*")
}

/// Un groupe de chiffres de plus, après une espace : « 73829 46150 0027 ».
fn re_groupe_suivant() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^ \d{3,}")
}

/// Ce qui suit un nombre qui n'est PAS une référence : décimale, monnaie, pourcentage.
fn re_suite_de_nombre() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^(?:[.,]\d|[ ]?(?:€|euros?\b|eur\b|k€|m€|%|‰))")
}

/// Force de la forme trouvée. L'ordre compte : la plus forte est la plus grande.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Force {
    Directe,
    Moyenne,
    Forte,
}

/// Avance sur les espaces et les tabulations. Avec `saut`, accepte aussi UN saut de ligne.
fn sauter_blancs(s: &str, mut i: usize, saut: bool) -> usize {
    let mut sauts = 0;
    while let Some(c) = s[i..].chars().next() {
        match c {
            ' ' | '\t' => i += 1,
            '\r' if saut => i += 1,
            '\n' if saut && sauts == 0 => {
                sauts += 1;
                i += 1;
            }
            _ => break,
        }
    }
    i
}

/// Lit les marqueurs à partir de `i` : « n° », « numéro », « : », dans n'importe quel ordre.
/// Rend la position après les marqueurs et la force trouvée.
fn lire_marqueurs(s: &str, mut i: usize) -> (usize, Option<Force>) {
    let mut force: Option<Force> = None;
    loop {
        let j = sauter_blancs(s, i, force.is_some());
        let reste = &s[j..];
        if let Some(m) = re_marqueur().find(reste) {
            // « no » et « num » ne doivent pas être le début d'un mot : « notre », « nombre »
            let suivant = reste[m.end()..].chars().next();
            let colle_a_un_mot = m.as_str().chars().last().is_some_and(char::is_alphabetic) && suivant.is_some_and(char::is_alphabetic);
            // « no » sans rien après n'est pas un marqueur sûr : il faut un blanc ou un chiffre ensuite
            if !colle_a_un_mot && suivant.is_some() {
                force = Some(Force::Forte);
                i = j + m.end();
                continue;
            }
        }
        if reste.starts_with(':') {
            force = Some(force.unwrap_or(Force::Moyenne).max(Force::Moyenne));
            i = j + 1;
            continue;
        }
        return (if force.is_some() { j } else { i }, force);
    }
}

/// Un identifiant lu dans le texte plié : `[debut, fin)`.
struct Identifiant {
    debut: usize,
    fin: usize,
}

/// Lit un identifiant à la position `i` du texte plié. `origine` : le même morceau dans le texte d'origine.
fn lire_identifiant(plie: &Plie, texte: &str, i: usize, force: Force) -> Option<Identifiant> {
    let s = &plie.texte;
    let m = re_identifiant().find(&s[i..])?;
    let mut fin = i + m.end();
    // l'identifiant ne finit pas au milieu d'un mot (lettre accentuée hors du motif, par exemple)
    if s[fin..].chars().next().is_some_and(char::is_alphanumeric) {
        return None;
    }
    // des groupes de chiffres séparés par une espace : « 73829 46150 0027 »
    let premier = fin;
    if s[i..fin].bytes().all(|b| b.is_ascii_digit()) {
        while let Some(g) = re_groupe_suivant().find(&s[fin..]) {
            let f = fin + g.end();
            if s[f..].chars().next().is_some_and(char::is_alphanumeric) {
                break;
            }
            fin = f;
        }
    }
    // un montant, un pourcentage ou un nombre à décimales n'est pas une référence
    if re_suite_de_nombre().is_match(&s[fin..]) {
        if fin == premier || re_suite_de_nombre().is_match(&s[premier..]) {
            return None;
        }
        fin = premier;
    }
    let valeur = &s[i..fin];
    let chiffres = valeur.bytes().filter(u8::is_ascii_digit).count();
    let utiles = valeur.bytes().filter(u8::is_ascii_alphanumeric).count();
    if chiffres == 0 {
        return None;
    }
    // une date n'est pas une référence : « Facture : 12/03/2026 »
    if trouver_dates(valeur).iter().any(|(d, f, _)| *d == 0 && *f == valeur.len()) {
        return None;
    }
    let que_des_chiffres = chiffres == utiles;
    let annee_seule = que_des_chiffres && chiffres == 4 && (valeur.starts_with("19") || valeur.starts_with("20"));
    let (o1, o2) = (plie.origine(i), plie.fin_origine(fin));
    let minuscule = texte.get(o1..o2).is_some_and(|v| v.chars().any(char::is_lowercase));
    let assez = match force {
        Force::Forte => true,
        Force::Moyenne => utiles >= 4 && chiffres >= 2 && !annee_seule && (!minuscule || chiffres >= 4),
        Force::Directe => utiles >= 5 && chiffres >= 4 && !minuscule && (!que_des_chiffres || chiffres >= 6),
    };
    assez.then_some(Identifiant { debut: i, fin })
}

/// Cherche l'identifiant qui suit un libellé fini à la position `fin_libelle` du texte plié.
fn apres_le_libelle(plie: &Plie, texte: &str, fin_libelle: usize, marqueur_avant: bool, marqueur_obligatoire: bool) -> Option<(Identifiant, Force)> {
    let s = &plie.texte;
    let mut i = fin_libelle;
    // « réf. », « Réf : »
    if s[i..].starts_with('.') {
        i += 1;
    }
    let depart = i;
    let (mut pos, mut force) = lire_marqueurs(s, i);
    if force.is_none() {
        // des mots entre le libellé et le marqueur : « à rappeler : », « de travail n° », « client »
        let max_mots = if marqueur_avant { 2 } else { 3 };
        let mut j = i;
        for _ in 0..max_mots {
            let k = sauter_blancs(s, j, false);
            if k == j {
                break;
            }
            let Some(m) = re_mot().find(&s[k..]) else { break };
            j = k + m.end();
            let (p, f) = lire_marqueurs(s, j);
            if f.is_some() {
                pos = p;
                force = f;
                break;
            }
            // après « n° de commande d'achat », l'identifiant peut suivre sans autre marqueur
            if marqueur_avant {
                let apres = sauter_blancs(s, j, false);
                if apres > j && s[apres..].chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    pos = apres;
                    force = Some(Force::Forte);
                    break;
                }
            }
        }
    }
    let (pos, force) = match force {
        Some(f) => (pos, if marqueur_avant { Force::Forte } else { f }),
        None => {
            // forme directe : une seule espace entre le libellé et l'identifiant
            let apres = sauter_blancs(s, depart, false);
            if apres == depart {
                return None;
            }
            (apres, if marqueur_avant { Force::Forte } else { Force::Directe })
        }
    };
    if force == Force::Directe && marqueur_obligatoire {
        return None;
    }
    let pos = sauter_blancs(s, pos, force != Force::Directe);
    lire_identifiant(plie, texte, pos, force).map(|id| (id, force))
}

/// Applique la règle des références à un texte. Les détections peuvent se recouvrir entre elles
/// et avec d'autres règles : l'appelant tranche.
pub(crate) fn regle_references(zone: &IdZone, t: &str, listes: &Listes, out: &mut Vec<Detection>) {
    if listes.libelles_reference().is_empty() {
        return;
    }
    let plie = Plie::nouveau(t);
    let s = &plie.texte;
    let mut prises: Vec<(usize, usize, Categorie, Force)> = Vec::new();
    for (debut, fin, libelle) in listes.trouver_libelles_reference(s) {
        let marqueur_avant = re_marqueur_avant().is_match(&s[debut_de_fenetre(s, debut)..debut]);
        let Some((id, force)) = apres_le_libelle(&plie, t, fin, marqueur_avant, libelle.marqueur_obligatoire) else { continue };
        let (a, b) = (plie.origine(id.debut), plie.fin_origine(id.fin));
        // le même identifiant vu par deux libellés (« référence contrat : X ») : la forme la plus forte reste,
        // puis la catégorie la plus précise (autre que REF)
        match prises.iter_mut().find(|p| p.0 == a && p.1 == b) {
            Some(p) => {
                if force > p.3 || (force == p.3 && p.2 == Categorie::Reference) {
                    p.2 = libelle.categorie;
                    p.3 = p.3.max(force);
                }
            }
            None => prises.push((a, b, libelle.categorie, force)),
        }
    }
    for (a, b, categorie, force) in prises {
        let (score, detail) = match force {
            Force::Forte => (0.8, "reference_libelle_numero"),
            Force::Moyenne => (0.75, "reference_libelle_deux_points"),
            Force::Directe => (0.7, "reference_libelle_direct"),
        };
        if let Ok(d) = Detection::nouvelle(zone, t, a, b, categorie, Source::RegleContexte, score, detail) {
            out.push(d);
        }
    }
}

/// Début de la fenêtre lue avant un libellé : 40 octets au plus, sur la même ligne.
fn debut_de_fenetre(s: &str, pos: usize) -> usize {
    let ligne = s[..pos].rfind('\n').map_or(0, |i| i + 1);
    let mut d = pos.saturating_sub(40).max(ligne);
    while !s.is_char_boundary(d) {
        d += 1;
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refs(t: &str) -> Vec<(String, Categorie)> {
        let mut out = Vec::new();
        regle_references(&IdZone::from("z"), t, &Listes::incluses(), &mut out);
        out.sort_by_key(|d| d.debut);
        out.into_iter().map(|d| (d.valeur, d.categorie)).collect()
    }

    fn valeurs(t: &str) -> Vec<String> {
        refs(t).into_iter().map(|x| x.0).collect()
    }

    #[test]
    fn marqueur_fort() {
        assert_eq!(valeurs("Facture n° FA-2026-0042 du mois."), vec!["FA-2026-0042"]);
        assert_eq!(valeurs("FACTURE N° 2027110400387"), vec!["2027110400387"]);
        assert_eq!(valeurs("Sinistre n°2026-DDE-004518, survenu hier."), vec!["2026-DDE-004518"]);
        assert_eq!(valeurs("contrat numéro 12 signé"), vec!["12"]);
        assert_eq!(valeurs("Devis No 2026/118 accepté"), vec!["2026/118"]);
        assert_eq!(valeurs("Commande # A7B9 reçue"), vec!["A7B9"]);
        assert_eq!(valeurs("Dossier n° :\n2026-0314-77"), vec!["2026-0314-77"]);
        // le point final ne fait pas partie de l'identifiant
        assert_eq!(valeurs("Voir le dossier n° 2026-0314-77."), vec!["2026-0314-77"]);
    }

    #[test]
    fn marqueur_avant_le_libelle() {
        assert_eq!(valeurs("N° de commande : 45871236"), vec!["45871236"]);
        assert_eq!(valeurs("Le numéro de commande 73829 46150 0027 figure sur le bon."), vec!["73829 46150 0027"]);
        assert_eq!(valeurs("n° d'adhérent 4512"), vec!["4512"]);
        assert_eq!(valeurs("Numéro d'allocataire : 1234567 K"), vec!["1234567"]);
        assert_eq!(valeurs("N° de suivi 6A12345678901"), vec!["6A12345678901"]);
        assert_eq!(valeurs("code client 4512, merci"), vec!["4512"]);
        assert_eq!(valeurs("N° de police d'assurance 778-A"), vec!["778-A"]);
        assert_eq!(valeurs("le numéro de client est 4512"), vec!["4512"]);
        assert_eq!(valeurs("N° RG 25/04127"), vec!["25/04127"]);
    }

    #[test]
    fn deux_points() {
        assert_eq!(valeurs("Dossier : 2026-0314-77"), vec!["2026-0314-77"]);
        assert_eq!(valeurs("Référence à rappeler : 2027110400387"), vec!["2027110400387"]);
        assert_eq!(valeurs("Référence contrat : 2027041500421 Entre"), vec!["2027041500421"]);
        assert_eq!(valeurs("Réf. : AB/2026/17"), vec!["AB/2026/17"]);
        assert_eq!(valeurs("N/Réf : 2026-118 ; V/Réf : C-0045"), vec!["2026-118", "C-0045"]);
        assert_eq!(valeurs("Client : C00412"), vec!["C00412"]);
        // trop court, ou une année seule
        assert!(valeurs("Dossier : 12 pages").is_empty());
        assert!(valeurs("Contrat : 2026").is_empty());
        assert!(valeurs("Facture : 3 semaines de retard").is_empty());
    }

    #[test]
    fn forme_directe() {
        assert_eq!(valeurs("La commande 45871236 est partie."), vec!["45871236"]);
        assert_eq!(valeurs("Facture 2027110400387 - prestation"), vec!["2027110400387"]);
        assert_eq!(valeurs("facture FA-2026-0042"), vec!["FA-2026-0042"]);
        assert_eq!(valeurs("réf. 2026-0314-77"), vec!["2026-0314-77"]);
        assert_eq!(valeurs("RG 25/04127"), vec!["25/04127"]);
        // trop court pour une forme sans marqueur
        assert!(valeurs("le dossier 12 est clos").is_empty());
        assert!(valeurs("le contrat 2026 est signé").is_empty());
        assert!(valeurs("dossier A380").is_empty());
        // un libellé marqué « ! » exige un marqueur
        assert!(valeurs("doit avoir 150000 points").is_empty());
        assert!(valeurs("le client 45871236 appelle").is_empty());
        assert_eq!(valeurs("le client n° 45871236 appelle"), vec!["45871236"]);
        assert_eq!(valeurs("Avoir n° AV-2026-003"), vec!["AV-2026-003"]);
    }

    #[test]
    fn un_mot_ordinaire_n_est_pas_pris() {
        assert!(valeurs("Dossier complet remis ce jour.").is_empty());
        assert!(valeurs("Dossier suivi par M. Tessandier.").is_empty());
        assert!(valeurs("dossier : complet").is_empty());
        assert!(valeurs("Dossier n° complet").is_empty());
        assert!(valeurs("Le contrat de travail est signé par les deux parties.").is_empty());
        assert!(valeurs("contrat de travail à durée indéterminée").is_empty());
        assert!(valeurs("La commande sera expédiée mardi. Notre client a payé la facture.").is_empty());
        assert!(valeurs("notre référence commune").is_empty());
        // « no » et « num » au début d'un mot ne sont pas des marqueurs
        assert!(valeurs("commande notre 45871236").is_empty());
        // avec un numéro, le contrat de travail est pris
        assert_eq!(valeurs("contrat de travail n° 2026-CDI-014"), vec!["2026-CDI-014"]);
    }

    #[test]
    fn ni_date_ni_montant() {
        assert!(valeurs("Facture : 12/03/2026").is_empty());
        assert!(valeurs("Commande : 2026-11-04").is_empty());
        assert!(valeurs("Facture du 12/03/2026").is_empty());
        assert!(valeurs("Total facture : 2 766,00 €").is_empty());
        assert!(valeurs("Devis : 18400 euros").is_empty());
        assert!(valeurs("Acompte n° 1 : 1500,00 €").len() <= 1);
        assert!(valeurs("Remise : 15 %").is_empty());
        assert!(valeurs("Remise n° 15 %").is_empty());
        // le groupe suivi d'un montant n'est pas collé à l'identifiant
        assert_eq!(valeurs("Commande n° 458712 150 € payés"), vec!["458712"]);
    }

    #[test]
    fn categorie_du_libelle() {
        assert_eq!(refs("Matricule : AB12-3456"), vec![("AB12-3456".to_string(), Categorie::Matricule)]);
        assert_eq!(refs("Passeport n° 19AB34567"), vec![("19AB34567".to_string(), Categorie::PieceIdentite)]);
        assert_eq!(refs("Facture n° 12"), vec![("12".to_string(), Categorie::Reference)]);
        // deux libellés pour le même identifiant : une seule détection
        assert_eq!(refs("Référence dossier : 2026-0314-77").len(), 1);
    }

    #[test]
    fn positions_avec_accents_et_majuscules() {
        let t = "RÉFÉRENCE À RAPPELER : ÉB-2026-07, merci";
        let mut out = Vec::new();
        regle_references(&IdZone::from("z"), t, &Listes::incluses(), &mut out);
        // « É » n'est pas dans le motif de l'identifiant plié en « e » : il l'est, la valeur rendue est celle du texte
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(&t[out[0].debut..out[0].fin], out[0].valeur);
        assert_eq!(out[0].valeur, "ÉB-2026-07");
    }

    #[test]
    fn liste_vide() {
        let l = Listes::default();
        let mut out = Vec::new();
        regle_references(&IdZone::from("z"), "Facture n° 12", &l, &mut out);
        assert!(out.is_empty());
    }
}
