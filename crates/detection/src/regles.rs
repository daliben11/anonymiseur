//! Règles de détection, Rust pur (crate `regex`, sans lookaround : les bornes sont vérifiées à la main).
//!
//! Deux familles :
//! - règles VALIDÉES (`Source::Regle`) : clé NIR mod 97, Luhn (SIREN, SIRET, RPPS), clé TVA, IBAN mod 97,
//!   formats stricts (téléphone, e-mail, plaque SIV, code postal + ville) ;
//! - règles de CONTEXTE (`Source::RegleContexte`) : un mot voisin décide (date de naissance, matricule,
//!   numéro à clé fausse mais précédé de son libellé, nom après une civilité, numéro + type de voie,
//!   référence après son libellé : module `references`), ou le format seul sans clé (date, montant).
//!
//! Portage de `spikes/detection/src/regles.rs`. Aucune règle ne cite une valeur du corpus.

use crate::listes::Listes;
use crate::validateurs::{iban_valide, longueur_iban, nir_valide, rpps_valide, siren_valide, siret_valide, tva_fr_valide};
use noyau::texte::plier;
use noyau::{Categorie, Detection, IdZone, Source};
use regex::Regex;
use std::sync::OnceLock;

macro_rules! re {
    ($nom:ident, $motif:expr) => {
        pub(crate) fn $nom() -> &'static Regex {
            static R: OnceLock<Regex> = OnceLock::new();
            R.get_or_init(|| Regex::new($motif).expect("motif valide"))
        }
    };
}

// Séparateur facultatif entre groupes de chiffres : espace, espace insécable, point, tiret.
re!(
    re_nir,
    r"([1-478])[ \x{a0}\x{202f}.\-]?(\d{2})[ \x{a0}\x{202f}.\-]?(\d{2})[ \x{a0}\x{202f}.\-]?(\d{2}|2[ABab])[ \x{a0}\x{202f}.\-]?(\d{3})[ \x{a0}\x{202f}.\-]?(\d{3})(?:[ \x{a0}\x{202f}.\-]?(\d{2}))?"
);
re!(re_siret, r"\d{3}[ \x{a0}\x{202f}.\-]?\d{3}[ \x{a0}\x{202f}.\-]?\d{3}[ \x{a0}\x{202f}.\-]?\d{5}");
re!(re_siren, r"\d{3}[ \x{a0}\x{202f}.\-]?\d{3}[ \x{a0}\x{202f}.\-]?\d{3}");
re!(re_tva, r"FR[ \x{a0}]?([0-9A-Z]{2})((?:[ \x{a0}]?\d){9})");
re!(re_iban_debut, r"[A-Z]{2}\d{2}");
re!(re_tel, r"(?:(?:\+|00)33[ \x{a0}.\-]?(?:\(0\)[ \x{a0}.\-]?)?[1-9]|0[1-9])(?:[ \x{a0}.\-]?\d{2}){4}");
re!(re_email, r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)+");
re!(re_plaque, r"([A-HJ-NP-TV-Z]{2})([\- \n]?)(\d{3})([\- \n]?)([A-HJ-NP-TV-Z]{2})");
re!(re_onze, r"\d{11}");
re!(re_cp, r"(\d{5})[ \t\x{a0}]+(\p{Lu}[\p{L}'’\-]*)");
re!(re_mot_maj, r"^[ \x{a0}](\p{Lu}[\p{L}'’\-]*)");
re!(re_liaison_ville, r"^[ \x{a0}\-](?:sur|sous|en|lès|les|le|la|de|du|des|aux)[ \x{a0}\-](\p{Lu}[\p{L}'’\-]*)");
re!(re_date_num, r"(\d{1,2})[/.\-](\d{1,2})[/.\-](\d{4})");
re!(re_date_iso, r"(\d{4})-(\d{2})-(\d{2})");
re!(
    re_date_lettres,
    r"(?i)(\d{1,2}|1er)[ \x{a0}]+(janvier|f[ée]vrier|mars|avril|mai|juin|juillet|ao[uû]t|septembre|octobre|novembre|d[ée]cembre)[ \x{a0}]+(\d{4})"
);
// Date avec une année sur 2 chiffres : 12/03/26.
re!(re_date_courte, r"(\d{1,2})[/.](\d{1,2})[/.](\d{2})");
// Date sans jour ou sans année : « mars 2026 », « 12 mars », « 3 janv. 2026 ».
re!(
    re_date_mois,
    r"(?i)(?:(\d{1,2}|1er)[ \x{a0}]+)?(janvier|janv\.?|f[ée]vrier|f[ée]vr\.?|mars|avril|avr\.?|mai|juin|juillet|juil\.?|ao[uû]t|septembre|sept\.?|octobre|oct\.?|novembre|nov\.?|d[ée]cembre|d[ée]c\.?)(?:[ \x{a0}]+(\d{4}))?"
);
// Montant avec sa monnaie après : « 1 560,00 € », « 40 euros », « 12 k€ », « 3 millions d'euros ».
re!(
    re_montant,
    r"(?i)[+\-−]?(?:\d{1,3}(?:[ \x{a0}\x{202f}.]\d{3})+|\d+)(?:[.,]\d{1,2})?[ \x{a0}\x{202f}]?(?:€|euros?\b|eur\b|k€|m€|md€|(?:millions?|milliards?)[ \x{a0}]d['’]euros?\b|centimes?\b)"
);
// Montant avec sa monnaie avant : « € 1 200 », « EUR 1 200,00 ».
re!(re_montant_devise_avant, r"(?:€|EUR)[ \x{a0}\x{202f}]?(?:\d{1,3}(?:[ \x{a0}\x{202f}.]\d{3})+|\d+)(?:[.,]\d{1,2})?");
// Nombre à 2 décimales, sans monnaie : « 1 560,00 » dans une colonne de facture.
re!(re_montant_sans_devise, r"\d{1,3}(?:[ \x{a0}\x{202f}]\d{3})*,\d{2}");
re!(re_ctx_naissance, r"(?i)\b(?:n[ée]e?s?|n[ée]\(e\)|naissance|naiss\.|ddn)\b");
re!(re_matricule, r"(?i:\bmatricule)[ \x{a0}]*(?:n°|no)?[ \x{a0}]*:?[ \x{a0}]*([A-Z]{0,4}[\- ]?\d{3,10})");
re!(re_suite_chiffres, r"\d(?:[ \x{a0}.\-]?\d){11,15}");
re!(re_lib_nir, r"(?i)s[ée]curit[ée][ \x{a0}]+sociale|\bNIR\b|n°[ \x{a0}]?SS\b");
re!(re_civilite, r"(?:MM\.|M\.|Mmes|Mme|Mlle|Monsieur|Madame|Mademoiselle|Me|Ma[îi]tre|Dr\.?|Docteur|Pr\.?|Professeur)[ \t\x{a0}\n]");
re!(re_mot_nom, r"^(?:\p{Lu}\.|\p{Lu}[\p{L}]*(?:[\-'’]\p{L}+)*)");
re!(
    re_voie,
    r"(?i)(\d{1,4})(?:[ ]?(?:bis|ter|quater))?,?[ \x{a0}\n]{1,2}(?:rue|avenue|av\.|boulevard|bd|bld|impasse|all[ée]e|chemin|cours|place|quai|route|square|passage|sentier|villa|r[ée]sidence|faubourg|voie|esplanade|promenade|rond-point|cit[ée]|hameau|mont[ée]e|traverse|parvis)[ \x{a0}\n]"
);
re!(re_liaison_voie, r"^(?:de|du|des|la|le|les|aux|au|en|sur|sous|et|l['’]|d['’])$");
re!(re_mot_voie, r"^[\p{L}\p{N}][\p{L}\p{N}'’\-]*");

// ------------------------------------------------------------------ outils de position

/// Le texte d'une zone, avec de quoi créer des détections.
struct Texte<'a> {
    zone: &'a IdZone,
    t: &'a str,
    listes: &'a Listes,
    /// Vrai si le texte vient de l'OCR : une clé fausse peut alors venir d'une erreur de lecture.
    ocr: bool,
}

impl Texte<'_> {
    fn pousser(&self, out: &mut Vec<Detection>, debut: usize, fin: usize, categorie: Categorie, source: Source, score: f32, detail: &str) {
        // Les positions viennent d'un motif : elles tombent toujours sur une limite de caractère.
        if let Ok(d) = Detection::nouvelle(self.zone, self.t, debut, fin, categorie, source, score, detail) {
            out.push(d);
        }
    }
}

fn avant(t: &str, pos: usize) -> Option<char> {
    t[..pos].chars().next_back()
}

fn apres(t: &str, pos: usize) -> Option<char> {
    t[pos..].chars().next()
}

/// Vrai si le morceau n'est collé ni à une lettre ni à un chiffre.
fn isole(t: &str, d: usize, f: usize) -> bool {
    noyau::texte::bornes_de_mot(t, d, f)
}

fn est_separateur(c: Option<char>) -> bool {
    matches!(c, Some(' ') | Some('\u{a0}') | Some('.') | Some('-'))
}

/// Vrai si un chiffre suit, après un seul séparateur (le numéro continue).
fn chiffre_suit(t: &str, f: usize) -> bool {
    let mut it = t[f..].chars();
    est_separateur(it.next()) && it.next().is_some_and(|c| c.is_ascii_digit())
}

/// Vrai si un chiffre précède, avant un seul séparateur.
fn chiffre_precede(t: &str, d: usize) -> bool {
    let mut it = t[..d].chars().rev();
    est_separateur(it.next()) && it.next().is_some_and(|c| c.is_ascii_digit())
}

/// Les `n` octets avant `pos`, pliés (minuscules, sans accents).
fn contexte(t: &str, pos: usize, n: usize) -> String {
    let mut d = pos.saturating_sub(n);
    while !t.is_char_boundary(d) {
        d += 1;
    }
    plier(&t[d..pos])
}

fn position_suivante(t: &str, pos: usize) -> usize {
    let mut p = pos + 1;
    while p < t.len() && !t.is_char_boundary(p) {
        p += 1;
    }
    p
}

/// Parcourt toutes les correspondances, y compris celles qui commencent dans une correspondance rejetée.
fn parcourir<'t>(re: &Regex, t: &'t str, mut f: impl FnMut(regex::Captures<'t>) -> bool) {
    let mut pos = 0;
    while pos <= t.len() {
        let Some(c) = re.captures_at(t, pos) else { break };
        let m = c.get(0).expect("groupe 0");
        let (d, fin) = (m.start(), m.end());
        pos = if f(c) { fin.max(position_suivante(t, d)) } else { position_suivante(t, d) };
    }
}

// ------------------------------------------------------------------ dates

/// Une date du calendrier, sans contrôle du nombre de jours du mois.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Date {
    pub jour: u32,
    pub mois: u32,
    pub annee: u32,
}

fn mois_en_lettres(m: &str) -> Option<u32> {
    Some(match plier(m).as_str() {
        "janvier" => 1,
        "fevrier" => 2,
        "mars" => 3,
        "avril" => 4,
        "mai" => 5,
        "juin" => 6,
        "juillet" => 7,
        "aout" => 8,
        "septembre" => 9,
        "octobre" => 10,
        "novembre" => 11,
        "decembre" => 12,
        _ => return None,
    })
}

fn date_plausible(j: u32, m: u32, a: u32) -> Option<Date> {
    ((1..=31).contains(&j) && (1..=12).contains(&m) && (1900..=2100).contains(&a)).then_some(Date { jour: j, mois: m, annee: a })
}

/// Toutes les dates du texte : (début, fin, date). Trois écritures : 1984-11-02, 02/11/1984, 2 novembre 1984.
pub fn trouver_dates(t: &str) -> Vec<(usize, usize, Date)> {
    let mut v = Vec::new();
    let n = |s: &str| s.parse::<u32>().unwrap_or(0);
    for c in re_date_iso().captures_iter(t) {
        let m = c.get(0).expect("groupe 0");
        if isole(t, m.start(), m.end()) {
            if let Some(d) = date_plausible(n(&c[3]), n(&c[2]), n(&c[1])) {
                v.push((m.start(), m.end(), d));
            }
        }
    }
    for c in re_date_num().captures_iter(t) {
        let m = c.get(0).expect("groupe 0");
        if isole(t, m.start(), m.end()) && !v.iter().any(|x| x.0 < m.end() && m.start() < x.1) {
            if let Some(d) = date_plausible(n(&c[1]), n(&c[2]), n(&c[3])) {
                v.push((m.start(), m.end(), d));
            }
        }
    }
    for c in re_date_lettres().captures_iter(t) {
        let m = c.get(0).expect("groupe 0");
        let j = if c[1].eq_ignore_ascii_case("1er") { 1 } else { n(&c[1]) };
        if isole(t, m.start(), m.end()) {
            if let Some(d) = mois_en_lettres(&c[2]).and_then(|mo| date_plausible(j, mo, n(&c[3]))) {
                v.push((m.start(), m.end(), d));
            }
        }
    }
    v.sort_by_key(|x| x.0);
    v
}

// ------------------------------------------------------------------ règles

/// Détail d'un numéro « à vérifier » : forme d'un NIR, libellé « sécurité sociale » devant, mais clé fausse.
pub const DETAIL_NIR_A_VERIFIER: &str = "nir_libelle_cle_fausse_a_verifier";
/// Détail d'un numéro « à vérifier » : suite de 12 à 16 chiffres après le libellé « sécurité sociale ».
pub const DETAIL_NIR_SUITE_A_VERIFIER: &str = "nir_libelle_suite_de_chiffres_a_verifier";

/// NIR. Clé juste : détection validée.
///
/// Clé fausse après le libellé « sécurité sociale » ou « NIR » (défaut M2) :
/// - texte natif : le numéro n'est PAS caviardé. Il est rendu dans `a_verifier`, pour que la revue le montre.
///   Raison : dans un texte natif, une clé fausse veut dire que ce n'est pas un NIR (exemple de saisie,
///   numéro d'un autre genre), ou que l'auteur a fait une faute de frappe. La règle ne peut pas trancher.
/// - texte lu par l'OCR : le numéro est caviardé (`RegleContexte`). Une seule erreur de lecture casse la clé.
fn regle_nir(x: &Texte, out: &mut Vec<Detection>, a_verifier: &mut Vec<Detection>) {
    let t = x.t;
    parcourir(re_nir(), t, |c| {
        let m = c.get(0).expect("groupe 0");
        let (d, mut f) = (m.start(), m.end());
        if !isole(t, d, f) {
            // essai sans la clé (13 caractères suivis d'autre chose)
            let (Some(k), Some(g6)) = (c.get(7), c.get(6)) else { return false };
            let f13 = g6.end();
            if isole(t, d, f13) && k.start() > f13 {
                f = f13;
            } else {
                return false;
            }
        }
        let ctx = contexte(t, d, 60);
        let libelle = ctx.contains("securite sociale") || ctx.contains("nir") || ctx.contains("n° ss");
        if f == m.end() && c.get(7).is_some() && nir_valide(&t[d..f]) {
            x.pousser(out, d, f, Categorie::Nir, Source::Regle, 1.0, "nir_cle_97");
            return true;
        }
        if libelle {
            if x.ocr {
                x.pousser(out, d, f, Categorie::Nir, Source::RegleContexte, 0.7, "nir_libelle_sans_cle_valide");
            } else {
                x.pousser(a_verifier, d, f, Categorie::Nir, Source::RegleContexte, 0.4, DETAIL_NIR_A_VERIFIER);
            }
            return true;
        }
        false
    });
    // Repli pour l'OCR : après le libellé, une suite de 12 à 16 chiffres est prise en entier.
    for lib in re_lib_nir().find_iter(t) {
        let mut fin_fenetre = (lib.end() + 100).min(t.len());
        while !t.is_char_boundary(fin_fenetre) {
            fin_fenetre -= 1;
        }
        if let Some(m) = re_suite_chiffres().find(&t[lib.end()..fin_fenetre]) {
            let (d, f) = (lib.end() + m.start(), lib.end() + m.end());
            if !out.iter().chain(a_verifier.iter()).any(|o| o.categorie == Categorie::Nir && o.debut < f && d < o.fin) {
                if x.ocr {
                    x.pousser(out, d, f, Categorie::Nir, Source::RegleContexte, 0.5, "nir_libelle_suite_de_chiffres");
                } else {
                    x.pousser(a_verifier, d, f, Categorie::Nir, Source::RegleContexte, 0.3, DETAIL_NIR_SUITE_A_VERIFIER);
                }
            }
        }
    }
}

fn regle_siret_siren(x: &Texte, out: &mut Vec<Detection>) {
    let t = x.t;
    parcourir(re_siret(), t, |c| {
        let m = c.get(0).expect("groupe 0");
        let (d, f) = (m.start(), m.end());
        if !isole(t, d, f) || chiffre_suit(t, f) || chiffre_precede(t, d) {
            return false;
        }
        if siret_valide(m.as_str()) {
            x.pousser(out, d, f, Categorie::Siret, Source::Regle, 1.0, "siret_luhn");
            true
        } else if contexte(t, d, 30).contains("siret") {
            x.pousser(out, d, f, Categorie::Siret, Source::RegleContexte, 0.6, "siret_libelle_luhn_faux");
            true
        } else {
            false
        }
    });
    parcourir(re_siren(), t, |c| {
        let m = c.get(0).expect("groupe 0");
        let (d, f) = (m.start(), m.end());
        if !isole(t, d, f) || chiffre_suit(t, f) || chiffre_precede(t, d) {
            return false;
        }
        let ctx = contexte(t, d, 60);
        let libelle = ["siren", "rcs", "r.c.s", "immatricul", "numero d'entreprise", "n° d'entreprise"].iter().any(|k| ctx.contains(k));
        // écriture 3-3-3 avec deux séparateurs
        let groupes = m.as_str().chars().count() == 11;
        if siren_valide(m.as_str()) && (libelle || groupes) {
            let score = if libelle { 1.0 } else { 0.6 };
            x.pousser(out, d, f, Categorie::Siren, Source::Regle, score, "siren_luhn");
            true
        } else if contexte(t, d, 20).contains("siren") {
            x.pousser(out, d, f, Categorie::Siren, Source::RegleContexte, 0.6, "siren_libelle_luhn_faux");
            true
        } else {
            false
        }
    });
}

fn regle_tva(x: &Texte, out: &mut Vec<Detection>) {
    let t = x.t;
    parcourir(re_tva(), t, |c| {
        let m = c.get(0).expect("groupe 0");
        let (d, f) = (m.start(), m.end());
        if !isole(t, d, f) || chiffre_suit(t, f) {
            return false;
        }
        if tva_fr_valide(m.as_str()) {
            x.pousser(out, d, f, Categorie::Tva, Source::Regle, 1.0, "tva_fr_cle");
            true
        } else if contexte(t, d, 60).contains("tva") {
            x.pousser(out, d, f, Categorie::Tva, Source::RegleContexte, 0.6, "tva_fr_libelle_cle_non_verifiee");
            true
        } else {
            false
        }
    });
}

fn regle_iban(x: &Texte, out: &mut Vec<Detection>) {
    let t = x.t;
    parcourir(re_iban_debut(), t, |c| {
        let m = c.get(0).expect("groupe 0");
        let d = m.start();
        if avant(t, d).is_some_and(|c| c.is_alphanumeric()) {
            return false;
        }
        // seuls les pays de la table sont cherchés : la longueur attendue borne la lecture
        let Some(longueur) = longueur_iban(&m.as_str()[..2]) else { return false };
        // avance : caractères alphanumériques, un seul espace toléré entre deux
        let mut n = 4;
        let mut f = m.end();
        let mut espace = false;
        for (i, ch) in t[m.end()..].char_indices() {
            if n == longueur {
                break;
            }
            if ch.is_ascii_digit() || ch.is_ascii_uppercase() {
                n += 1;
                f = m.end() + i + ch.len_utf8();
                espace = false;
            } else if (ch == ' ' || ch == '\u{a0}') && !espace {
                espace = true;
            } else {
                break;
            }
        }
        if apres(t, f).is_some_and(|c| c.is_alphanumeric()) {
            return false;
        }
        if n == longueur && iban_valide(&t[d..f]) {
            x.pousser(out, d, f, Categorie::Iban, Source::Regle, 1.0, "iban_mod_97");
            true
        } else if n >= 14 && contexte(t, d, 20).contains("iban") {
            x.pousser(out, d, f, Categorie::Iban, Source::RegleContexte, 0.7, "iban_libelle_mod_97_faux");
            true
        } else {
            false
        }
    });
}

fn regle_tel(x: &Texte, out: &mut Vec<Detection>) {
    let t = x.t;
    parcourir(re_tel(), t, |c| {
        let m = c.get(0).expect("groupe 0");
        let (d, f) = (m.start(), m.end());
        if !isole(t, d, f) || avant(t, d) == Some('+') || (chiffre_precede(t, d) && chiffre_suit(t, f)) {
            return false;
        }
        x.pousser(out, d, f, Categorie::Tel, Source::Regle, 0.95, "telephone_fr");
        true
    });
}

fn regle_email(x: &Texte, out: &mut Vec<Detection>) {
    for m in re_email().find_iter(x.t) {
        x.pousser(out, m.start(), m.end(), Categorie::Email, Source::Regle, 1.0, "email");
    }
}

fn regle_plaque(x: &Texte, out: &mut Vec<Detection>) {
    let t = x.t;
    parcourir(re_plaque(), t, |c| {
        let m = c.get(0).expect("groupe 0");
        let (d, f) = (m.start(), m.end());
        // SIV : pas de I, O, U (dans le motif) ; pas de SS ; pas de WW à gauche
        if !isole(t, d, f) || &c[1] == "SS" || &c[1] == "WW" || &c[5] == "SS" {
            return false;
        }
        let tirets = &c[2] == "-" && &c[4] == "-";
        x.pousser(out, d, f, Categorie::Plaque, Source::Regle, if tirets { 0.95 } else { 0.8 }, "plaque_siv");
        true
    });
}

fn regle_rpps(x: &Texte, out: &mut Vec<Detection>) {
    let t = x.t;
    parcourir(re_onze(), t, |c| {
        let m = c.get(0).expect("groupe 0");
        let (d, f) = (m.start(), m.end());
        if !isole(t, d, f) {
            return false;
        }
        let libelle = contexte(t, d, 40).contains("rpps");
        let ok = rpps_valide(m.as_str());
        if ok && libelle {
            x.pousser(out, d, f, Categorie::Rpps, Source::Regle, 1.0, "rpps_luhn");
        } else if ok && m.as_str().starts_with("10") {
            x.pousser(out, d, f, Categorie::Rpps, Source::Regle, 0.6, "rpps_luhn_sans_libelle");
        } else if libelle {
            x.pousser(out, d, f, Categorie::Rpps, Source::RegleContexte, 0.6, "rpps_libelle_luhn_faux");
        } else {
            return false;
        }
        true
    });
}

fn regle_cp_ville(x: &Texte, out: &mut Vec<Detection>) {
    let t = x.t;
    parcourir(re_cp(), t, |c| {
        let m = c.get(0).expect("groupe 0");
        let d = m.start();
        // le code postal suit un blanc, une virgule, une parenthèse ou un tiret long (jamais « AB-20418 »)
        if !avant(t, d).map_or(true, |c| c.is_whitespace() || matches!(c, ',' | '(' | ':' | '—' | '–')) || chiffre_precede(t, d) {
            return false;
        }
        let dep: u32 = c[1][..2].parse().unwrap_or(0);
        if !((1..=95).contains(&dep) || dep == 97 || dep == 98) {
            return false;
        }
        let premier = c.get(2).expect("groupe 2");
        if x.listes.n_est_pas_une_ville(premier.as_str()) {
            return false;
        }
        let mut f = premier.end();
        // « Le Havre », « Saint Denis » : un second mot à majuscule après un article ou « Saint »
        if matches!(plier(premier.as_str()).as_str(), "le" | "la" | "les" | "saint" | "sainte" | "st" | "ste") {
            if let Some(s) = re_mot_maj().captures(&t[f..]) {
                f += s.get(0).expect("groupe 0").end();
            }
        }
        // « sur-Mer », « en Provence », « lès Avignon »
        while let Some(s) = re_liaison_ville().captures(&t[f..]) {
            f += s.get(0).expect("groupe 0").end();
        }
        while let Some(dernier) = t[d..f].chars().next_back().filter(|c| matches!(c, '-' | '\'' | '’')) {
            f -= dernier.len_utf8();
        }
        x.pousser(out, d, f, Categorie::Adresse, Source::Regle, 0.85, "code_postal_ville");
        true
    });
}

/// Date de naissance : une date valide dont le mot de contexte (« né », « née », « naissance »)
/// est dans les 40 octets avant, sans chiffre entre le mot et la date.
fn regle_date_naissance(x: &Texte, out: &mut Vec<Detection>) {
    let t = x.t;
    for (d, f, _) in trouver_dates(t) {
        let mut dep = d.saturating_sub(40);
        while !t.is_char_boundary(dep) {
            dep += 1;
        }
        let fenetre = &t[dep..d];
        if let Some(m) = re_ctx_naissance().find_iter(fenetre).last() {
            if !fenetre[m.end()..].chars().any(|c| c.is_ascii_digit()) {
                x.pousser(out, d, f, Categorie::DateNaissance, Source::RegleContexte, 0.9, "date_naissance_contexte");
            }
        }
    }
}

/// Vrai si le nom de mois est écrit en entier.
fn mois_entier(m: &str) -> bool {
    mois_en_lettres(m).is_some()
}

fn mois_abrege(m: &str) -> Option<u32> {
    let p = plier(m);
    let p = p.trim_end_matches('.');
    Some(match p {
        "janv" => 1,
        "fevr" => 2,
        "avr" => 4,
        "juil" => 7,
        "sept" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    })
}

/// Toutes les dates du texte, pour la catégorie `Date` : (début, fin).
///
/// En plus de [`trouver_dates`] : année sur 2 chiffres (« 12/03/26 »), date sans jour (« mars 2026 »),
/// date sans année (« 12 mars »), mois abrégé avec son année (« 3 janv. 2026 »).
/// Non pris : un mois seul, une année seule, une heure, une date écrite en toutes lettres.
pub(crate) fn trouver_toutes_les_dates(t: &str) -> Vec<(usize, usize)> {
    let mut v: Vec<(usize, usize)> = trouver_dates(t).into_iter().map(|(d, f, _)| (d, f)).collect();
    let n = |s: &str| s.parse::<u32>().unwrap_or(0);
    let libre = |v: &Vec<(usize, usize)>, d: usize, f: usize| !v.iter().any(|x| x.0 < f && d < x.1);
    for c in re_date_courte().captures_iter(t) {
        let m = c.get(0).expect("groupe 0");
        let (d, f) = (m.start(), m.end());
        let plausible = (1..=31).contains(&n(&c[1])) && (1..=12).contains(&n(&c[2]));
        if plausible && isole(t, d, f) && !chiffre_suit(t, f) && !chiffre_precede(t, d) && !matches!(apres(t, f), Some('/')) && !matches!(avant(t, d), Some('/')) && libre(&v, d, f) {
            v.push((d, f));
        }
    }
    for c in re_date_mois().captures_iter(t) {
        let m = c.get(0).expect("groupe 0");
        let (d, f) = (m.start(), m.end());
        let jour = c.get(1).map(|j| if j.as_str().eq_ignore_ascii_case("1er") { 1 } else { n(j.as_str()) });
        let annee = c.get(3).map(|a| n(a.as_str()));
        let entier = mois_entier(&c[2]);
        if !entier && mois_abrege(&c[2]).is_none() {
            continue;
        }
        // un mois seul n'est pas une date ; un mois abrégé exige son année
        let assez = if entier { jour.is_some() || annee.is_some() } else { annee.is_some() };
        let plausible = jour.map_or(true, |j| (1..=31).contains(&j)) && annee.map_or(true, |a| (1900..=2100).contains(&a));
        if assez && plausible && isole(t, d, f) && libre(&v, d, f) {
            v.push((d, f));
        }
    }
    v.sort();
    v
}

/// Date (profil « Anonymisation stricte ») : toute date qui n'est pas déjà une date de naissance.
///
/// La source est `RegleContexte` et le score est bas : en cas de chevauchement, une adresse
/// (« 12 rue du 8 Mai 1945 ») ou une date de naissance gagne.
fn regle_date(x: &Texte, out: &mut Vec<Detection>) {
    for (d, f) in trouver_toutes_les_dates(x.t) {
        if !out.iter().any(|o| o.categorie == Categorie::DateNaissance && o.debut < f && d < o.fin) {
            x.pousser(out, d, f, Categorie::Date, Source::RegleContexte, 0.6, "date");
        }
    }
}

/// Montant en euros (profil « Anonymisation stricte »).
///
/// Formats français : « 1 560,00 € », « 1.560,00 € », « 95,00 € », « 40 euros », « 12 k€ », « 1,5 M€ »,
/// « 3 millions d'euros », « € 1 200 », « EUR 1 200,00 ». Un nombre à 2 décimales sans monnaie est pris
/// avec un score plus bas (colonne de facture), sauf devant « % » ou devant un mot.
/// Non pris : un montant en toutes lettres, un nombre entier sans monnaie, une autre monnaie.
fn regle_montant(x: &Texte, out: &mut Vec<Detection>) {
    let t = x.t;
    // le nombre ne commence pas au milieu d'un autre nombre ni d'un mot
    let debut_libre = |d: usize| !avant(t, d).is_some_and(|c| c.is_alphanumeric()) && !(matches!(avant(t, d), Some('.' | ',')) && t[..d].chars().rev().nth(1).is_some_and(|c| c.is_ascii_digit()));
    parcourir(re_montant(), t, |c| {
        let m = c.get(0).expect("groupe 0");
        let (d, f) = (m.start(), m.end());
        if !debut_libre(d) || apres(t, f).is_some_and(|c| c.is_alphanumeric()) {
            return false;
        }
        x.pousser(out, d, f, Categorie::Montant, Source::RegleContexte, 0.7, "montant_euros");
        true
    });
    parcourir(re_montant_devise_avant(), t, |c| {
        let m = c.get(0).expect("groupe 0");
        let (d, f) = (m.start(), m.end());
        if avant(t, d).is_some_and(|c| c.is_alphanumeric()) || apres(t, f).is_some_and(|c| c.is_alphanumeric()) || chiffre_suit(t, f) {
            return false;
        }
        x.pousser(out, d, f, Categorie::Montant, Source::RegleContexte, 0.7, "montant_euros");
        true
    });
    parcourir(re_montant_sans_devise(), t, |c| {
        let m = c.get(0).expect("groupe 0");
        let (d, f) = (m.start(), m.end());
        if !debut_libre(d) || apres(t, f).is_some_and(|c| c.is_alphanumeric()) {
            return false;
        }
        // « 12,50 % », « 3,50 m », « 1,25 fois » : pas un montant
        let suite = t[f..].trim_start_matches([' ', '\u{a0}', '\u{202f}']);
        if suite.starts_with(['%', '‰']) || suite.chars().next().is_some_and(char::is_alphabetic) {
            return false;
        }
        if out.iter().any(|o| o.categorie == Categorie::Montant && o.debut < f && d < o.fin) {
            return false;
        }
        x.pousser(out, d, f, Categorie::Montant, Source::RegleContexte, 0.5, "montant_sans_devise");
        true
    });
}

fn regle_matricule(x: &Texte, out: &mut Vec<Detection>) {
    let t = x.t;
    for c in re_matricule().captures_iter(t) {
        let m = c.get(1).expect("groupe 1");
        if !apres(t, m.end()).is_some_and(|c| c.is_alphanumeric()) {
            let d = m.start() + (m.as_str().len() - m.as_str().trim_start().len());
            x.pousser(out, d, m.end(), Categorie::Matricule, Source::RegleContexte, 0.8, "matricule_libelle");
        }
    }
}

pub(crate) fn tout_majuscules(mot: &str) -> bool {
    let lettres: Vec<char> = mot.chars().filter(|c| c.is_alphabetic()).collect();
    lettres.len() >= 2 && lettres.iter().all(|c| c.is_uppercase())
}

/// Nom après une civilité : « M. Jean DUPONT », « Me Dupont », « Dr Martin ».
fn regle_nom_civilite(x: &Texte, out: &mut Vec<Detection>) {
    let t = x.t;
    parcourir(re_civilite(), t, |c| {
        let m = c.get(0).expect("groupe 0");
        if avant(t, m.start()).is_some_and(|c| c.is_alphanumeric()) {
            return false;
        }
        let debut = m.end();
        let mut fin = debut;
        let mut pos = debut;
        let mut mots: Vec<&str> = Vec::new();
        while mots.len() < 4 {
            let Some(w) = re_mot_nom().find(&t[pos..]) else { break };
            let mot = w.as_str();
            // « Monsieur le Président », « Mme la Directrice » : un mot commun n'est pas un nom.
            // Une ville ne coupe pas : après une civilité, « Laval » est un nom de famille.
            if x.listes.est_mot_commun(mot) && !mot.ends_with('.') {
                break;
            }
            // saut de ligne avant ce mot : accepté seulement pour un NOM en majuscules,
            // ou juste après un prénom seul
            if pos > debut && t[..pos].ends_with('\n') {
                let dernier = mots.last().copied().unwrap_or("");
                if !(tout_majuscules(mot) || (mots.len() == 1 && !tout_majuscules(dernier))) {
                    break;
                }
            }
            mots.push(mot);
            fin = pos + w.end();
            pos = fin;
            match apres(t, pos) {
                Some(sep @ (' ' | '\u{a0}' | '\n')) => pos += sep.len_utf8(),
                _ => break,
            }
        }
        // une initiale seule n'est pas un nom
        if mots.is_empty() || mots.iter().all(|m| m.ends_with('.')) {
            return false;
        }
        x.pousser(out, debut, fin, Categorie::Nom, Source::RegleContexte, 0.85, "nom_apres_civilite");
        true
    });
}

/// Adresse : numéro + type de voie + nom de voie.
fn regle_adresse_voie(x: &Texte, out: &mut Vec<Detection>) {
    let t = x.t;
    parcourir(re_voie(), t, |c| {
        let m = c.get(0).expect("groupe 0");
        let d = m.start();
        if avant(t, d).is_some_and(|c| c.is_alphanumeric()) || chiffre_precede(t, d) {
            return false;
        }
        let mut pos = m.end();
        let mut fin = None;
        let mut nb = 0;
        let mut dernier_propre = false;
        let mut mois_precedent = false;
        let mut saut = false;
        while nb < 8 {
            let Some(w) = re_mot_voie().find(&t[pos..]) else { break };
            let mot = w.as_str();
            let majuscule = mot.chars().next().is_some_and(char::is_uppercase);
            let liaison = re_liaison_voie().is_match(&plier(mot)) && !majuscule;
            // « l'Église », « d'Italie » : l'élision compte comme un mot à majuscule
            let elision = mot.char_indices().nth(2).is_some_and(|(i, c)| c.is_uppercase() && matches!(&mot[..i], "l'" | "d'" | "l’" | "d’"));
            // « rue du 8 Mai 1945 », « place du 11 Novembre » : un jour (1 ou 2 chiffres) compte comme un mot
            // de liaison ; une année compte comme un mot à majuscule si elle suit un nom de mois.
            let numerique = mot.bytes().all(|b| b.is_ascii_digit());
            let jour = numerique && mot.len() <= 2;
            let annee = numerique && mot.len() == 4 && mois_precedent;
            let propre = majuscule || elision || annee;
            if !liaison && !propre && !jour {
                break;
            }
            // après un saut de ligne, un mot à majuscule ne continue la voie que s'il suit un mot de liaison
            if saut && propre && dernier_propre {
                break;
            }
            nb += 1;
            pos += w.end();
            if propre {
                fin = Some(pos);
            }
            dernier_propre = propre;
            mois_precedent = mois_en_lettres(mot).is_some();
            match apres(t, pos) {
                Some(sep @ (' ' | '\u{a0}')) => {
                    saut = false;
                    pos += sep.len_utf8();
                }
                Some('\n') => {
                    saut = true;
                    pos += 1;
                }
                _ => break,
            }
        }
        match fin {
            Some(f) => {
                x.pousser(out, d, f, Categorie::Adresse, Source::RegleContexte, 0.85, "adresse_numero_voie");
                true
            }
            None => false,
        }
    });
}

/// Rang d'une détection pour départager deux règles qui se chevauchent : source, score, longueur.
fn rang(d: &Detection) -> (Source, i32, usize) {
    (d.source, (d.score * 100.0) as i32, d.fin - d.debut)
}

/// Garde, parmi des détections qui se chevauchent, celle de plus haut rang. Le résultat est trié par début.
/// Toutes les détections sont supposées dans la même zone.
pub(crate) fn sans_chevauchement(mut v: Vec<Detection>) -> Vec<Detection> {
    v.sort_by(|a, b| rang(b).cmp(&rang(a)).then(a.debut.cmp(&b.debut)));
    let mut garde: Vec<Detection> = Vec::new();
    for d in v {
        if d.fin > d.debut && !garde.iter().any(|g| g.chevauche(&d)) {
            garde.push(d);
        }
    }
    garde.sort_by_key(|d| d.debut);
    garde
}

/// Ce que les règles doivent faire sur un texte.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reglages {
    /// Règles de contexte. À faux : seules les règles validées (`Source::Regle`) tournent.
    pub contexte: bool,
    /// Le texte vient de l'OCR.
    pub ocr: bool,
    /// Chercher toutes les dates (catégorie `Date`).
    pub dates: bool,
    /// Chercher les montants (catégorie `Montant`).
    pub montants: bool,
}

/// Applique les règles à un texte. Rend (détections, numéros à vérifier).
/// Les détections sont triées et sans chevauchement. Un numéro à vérifier ne touche aucune détection.
pub(crate) fn appliquer(zone: &IdZone, t: &str, listes: &Listes, r: Reglages) -> (Vec<Detection>, Vec<Detection>) {
    let x = Texte { zone, t, listes, ocr: r.ocr };
    let mut out = Vec::new();
    let mut a_verifier = Vec::new();
    regle_iban(&x, &mut out);
    regle_nir(&x, &mut out, &mut a_verifier);
    regle_siret_siren(&x, &mut out);
    regle_tva(&x, &mut out);
    regle_rpps(&x, &mut out);
    regle_tel(&x, &mut out);
    regle_email(&x, &mut out);
    regle_plaque(&x, &mut out);
    regle_cp_ville(&x, &mut out);
    if r.contexte {
        regle_date_naissance(&x, &mut out);
        regle_matricule(&x, &mut out);
        regle_nom_civilite(&x, &mut out);
        regle_adresse_voie(&x, &mut out);
        crate::references::regle_references(zone, t, listes, &mut out);
        if r.dates {
            regle_date(&x, &mut out);
        }
        if r.montants {
            regle_montant(&x, &mut out);
        }
    } else {
        out.retain(|d| d.source == Source::Regle);
        a_verifier.clear();
    }
    let out = sans_chevauchement(out);
    a_verifier.retain(|v: &Detection| !out.iter().any(|d| d.chevauche(v)));
    (out, sans_chevauchement(a_verifier))
}
