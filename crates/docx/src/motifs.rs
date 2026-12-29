//! Pliage du texte (casse, accents, ligatures) et recherche des valeurs à caviarder dans un flux de texte.
//!
//! Règles de recherche :
//! - e-mail : mêmes caractères, espaces libres entre eux ;
//! - numéro (catégorie compacte, ou forme sans lettre) : lettres et chiffres séparés par 0 à 3 caractères
//!   de ponctuation ; un numéro n'est pas pris au milieu d'une suite de chiffres plus longue ;
//! - nom, adresse, société : mots séparés par 0 à 8 caractères de ponctuation, avec des bornes de mot
//!   des deux côtés (risque 8 : « la tessandière » ne doit pas devenir « la [NOM_1]e ») ;
//! - la forme la plus longue passe en premier (SIRET avant SIREN) ;
//! - un jeton déjà posé est une barrière : aucune valeur ne le traverse.

use noyau::{Categorie, Jeton, ValeurACaviarder};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use unicode_normalization::char::{decompose_compatible, is_combining_mark};

/// Caractère qui remplace un jeton déjà posé dans le texte plié.
const BARRIERE: char = '\u{1}';
// Séparateur : tout caractère qui n'est ni une lettre latine pliée ni un chiffre.
// Mesuré sur contrat-travail.docx : 50 ms avec ces classes ASCII, 939 ms avec `\p{L}\p{N}`.
// Conséquence : une lettre non latine entre deux mots d'une valeur compte comme un séparateur.
const SEP_COURT: &str = r"[^a-z0-9\x01]{0,3}";
const SEP_LONG: &str = r"[^a-z0-9\x01]{0,8}";

/// Plie un caractère : minuscule, sans accent, ligatures ouvertes.
/// `ocr` : les lettres que l'OCR confond avec un chiffre deviennent ce chiffre (o / 0, l / 1...).
pub(crate) fn plier_car(c: char, ocr: bool, out: &mut String) {
    match c {
        'œ' | 'Œ' => return out.push_str(if ocr { "0e" } else { "oe" }),
        'æ' | 'Æ' => return out.push_str("ae"),
        'ß' => return out.push_str(if ocr { "55" } else { "ss" }),
        // espace de largeur nulle, césure invisible, marque d'ordre
        '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}' | '\u{ad}' | '\u{2060}' => return,
        _ => {}
    }
    decompose_compatible(c, |d| {
        if is_combining_mark(d) {
            return;
        }
        for l in d.to_lowercase() {
            out.push(if ocr {
                match l {
                    'o' => '0',
                    'l' | 'i' => '1',
                    's' => '5',
                    'b' => '8',
                    'z' => '2',
                    'g' | 'q' => '9',
                    x => x,
                }
            } else {
                l
            });
        }
    });
}

pub(crate) fn plier(s: &str, ocr: bool) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        plier_car(c, ocr, &mut o);
    }
    o
}

/// Une valeur de la demande, prête pour la recherche.
#[derive(Clone, Debug)]
pub(crate) struct ValeurMoteur {
    pub categorie: Categorie,
    /// Jeton de la demande. `None` : jeton sans rang.
    pub jeton: Option<Jeton>,
    /// Texte posé dans le document : `[NOM_1]`, ou `[NOM]` sans rang.
    pub texte_jeton: String,
}

impl ValeurMoteur {
    pub(crate) fn nouvelle(categorie: Categorie, jeton: Option<Jeton>) -> ValeurMoteur {
        let texte_jeton = match jeton {
            Some(j) => j.to_string(),
            None => format!("[{}]", categorie.etiquette()),
        };
        ValeurMoteur { categorie, jeton, texte_jeton }
    }

    /// Le jeton sans crochets, pour une adresse de lien.
    pub(crate) fn jeton_nu(&self) -> String {
        self.texte_jeton.trim_matches(|x| x == '[' || x == ']').to_string()
    }
}

/// Limite exigée d'un côté d'une correspondance.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Limite {
    Aucune,
    /// Pas de lettre ni de chiffre de ce côté.
    Mot,
    /// Pas de chiffre de ce côté (le numéro n'est pas un morceau d'un numéro plus long).
    Chiffre,
}

struct Motif {
    re: Regex,
    valeur: usize,
    debut: Limite,
    fin: Limite,
    poids: usize,
}

pub(crate) struct Occurrence {
    pub debut: usize,
    pub fin: usize,
    pub valeur: usize,
}

/// Moteur de recherche d'une liste de valeurs.
pub(crate) struct Moteur {
    pub valeurs: Vec<ValeurMoteur>,
    motifs: Vec<Motif>,
    motifs_ocr: Vec<Motif>,
    re_jeton: Regex,
}

/// Expression qui reconnaît un jeton posé par l'outil : `[NOM_1]`, `[DATE_NAISSANCE_2]`, `[NOM]`.
/// Seules les étiquettes de catégorie connues comptent : « [DUPONT] » dans un document n'est pas un jeton.
pub(crate) fn expression_jeton() -> Regex {
    let etiquettes: Vec<&str> = Categorie::TOUTES.iter().map(|c| c.etiquette()).collect();
    Regex::new(&format!(r"\[(?:{})(?:_\d+)?\]", etiquettes.join("|"))).expect("expression des jetons")
}

fn construire(forme: &str, categorie: Categorie, valeur: usize, ocr: bool) -> Option<Motif> {
    let p = plier(forme, ocr);
    let a_lettre = forme.chars().any(|c| c.is_alphabetic());
    if categorie == Categorie::Email {
        let cs: Vec<String> = p.chars().filter(|c| !c.is_whitespace()).map(|c| regex::escape(&c.to_string())).collect();
        if cs.len() < 3 {
            return None;
        }
        let poids = cs.len();
        return Some(Motif {
            re: Regex::new(&cs.join(r"\s*")).ok()?,
            valeur,
            debut: Limite::Aucune,
            fin: Limite::Aucune,
            poids,
        });
    }
    if categorie.est_compacte() || !a_lettre {
        let cs: Vec<char> = p.chars().filter(|c| c.is_alphanumeric()).collect();
        if cs.len() < 4 {
            return None;
        }
        let mut pat = cs.iter().map(|c| regex::escape(&c.to_string())).collect::<Vec<_>>().join(SEP_COURT);
        if forme.trim_start().starts_with('+') {
            pat = format!(r"\+?{pat}");
        }
        let limite = |c: char| if c.is_numeric() { Limite::Chiffre } else { Limite::Aucune };
        return Some(Motif {
            re: Regex::new(&pat).ok()?,
            valeur,
            debut: limite(cs[0]),
            fin: limite(cs[cs.len() - 1]),
            poids: cs.len(),
        });
    }
    let mots: Vec<&str> = p.split(|c: char| !c.is_alphanumeric()).filter(|m| !m.is_empty()).collect();
    let poids: usize = mots.iter().map(|m| m.chars().count()).sum();
    if poids < 3 {
        return None;
    }
    let pat = mots.iter().map(|m| regex::escape(m)).collect::<Vec<_>>().join(SEP_LONG);
    // Texte lu par l'OCR : deux mots voisins sont parfois collés. Une forme longue (8 caractères ou plus)
    // est alors trouvée même collée, sauf du côté d'une initiale.
    let long = ocr && poids >= 8;
    let cote = |mot: &str| if long && mot.chars().count() >= 3 { Limite::Aucune } else { Limite::Mot };
    Some(Motif {
        re: Regex::new(&pat).ok()?,
        valeur,
        debut: cote(mots[0]),
        fin: cote(mots[mots.len() - 1]),
        poids,
    })
}

fn limite_tenue(limite: Limite, voisin: Option<char>) -> bool {
    match (limite, voisin) {
        (_, None) | (Limite::Aucune, _) => true,
        (Limite::Mot, Some(c)) => !c.is_alphanumeric(),
        (Limite::Chiffre, Some(c)) => !c.is_numeric(),
    }
}

impl Moteur {
    /// Prépare la recherche. Chaque valeur garde son rang dans `valeurs`.
    pub(crate) fn nouveau(valeurs: &[&ValeurACaviarder]) -> Moteur {
        let fabrique = |ocr: bool| {
            let mut ms: Vec<Motif> = Vec::new();
            let mut vus = HashSet::new();
            for (i, v) in valeurs.iter().enumerate() {
                for f in v.formes() {
                    if let Some(m) = construire(f, v.categorie, i, ocr) {
                        if vus.insert(m.re.as_str().to_string()) {
                            ms.push(m);
                        }
                    }
                }
            }
            ms.sort_by(|a, b| b.poids.cmp(&a.poids));
            ms
        };
        Moteur {
            valeurs: valeurs.iter().map(|v| ValeurMoteur::nouvelle(v.categorie, v.jeton)).collect(),
            motifs: fabrique(false),
            motifs_ocr: fabrique(true),
            re_jeton: expression_jeton(),
        }
    }

    pub(crate) fn est_vide(&self) -> bool {
        self.motifs.is_empty()
    }

    /// Cherche toutes les valeurs dans un texte déjà plié. Les formes longues passent en premier.
    pub(crate) fn trouver(&self, plie: &str, ocr: bool) -> Vec<Occurrence> {
        let mut pris = vec![false; plie.len()];
        let mut res = Vec::new();
        for m in if ocr { &self.motifs_ocr } else { &self.motifs } {
            let mut pos = 0;
            while pos <= plie.len() {
                let Some(t) = m.re.find_at(plie, pos) else { break };
                let (s, e) = (t.start(), t.end());
                if e == s {
                    break;
                }
                let avant_ok = limite_tenue(m.debut, plie[..s].chars().next_back());
                let apres_ok = limite_tenue(m.fin, plie[e..].chars().next());
                if avant_ok && apres_ok && !pris[s..e].iter().any(|x| *x) {
                    pris[s..e].iter_mut().for_each(|x| *x = true);
                    res.push(Occurrence {
                        debut: s,
                        fin: e,
                        valeur: m.valeur,
                    });
                    pos = e;
                } else {
                    pos = s + plie[s..].chars().next().map_or(1, |c| c.len_utf8());
                }
            }
        }
        res.sort_by_key(|o| o.debut);
        res
    }

    /// Vrai si le texte ne contient plus que des jetons, des espaces et de la ponctuation.
    pub(crate) fn que_des_jetons(&self, s: &str) -> bool {
        !self.re_jeton.replace_all(s, "").chars().any(|c| c.is_alphanumeric())
    }
}

/// Un morceau d'un flux de texte : un texte modifiable (indice) ou un séparateur virtuel (tabulation, saut).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Morceau {
    T(usize),
    V(char),
}

/// Résultat du caviardage d'un flux.
#[derive(Default)]
pub(crate) struct BilanFlux {
    /// (rang de la valeur, indice du texte qui reçoit le jeton).
    pub poses: Vec<(usize, usize)>,
    /// Rangs (dans `ordre`) des séparateurs virtuels avalés par une valeur : l'appelant retire ces éléments.
    pub avales: Vec<usize>,
    /// Indices des textes touchés.
    pub touches: Vec<usize>,
}

/// Caviarde un flux fait de plusieurs textes (les runs d'un paragraphe).
///
/// Le jeton va dans le premier texte touché ; les autres textes perdent seulement les caractères de la valeur.
/// Aucun texte n'est créé ni retiré de la liste.
pub(crate) fn caviarder_flux(m: &Moteur, textes: &mut [String], ordre: &[Morceau], ocr: bool, sans_crochets: bool) -> BilanFlux {
    let mut bilan = BilanFlux::default();
    if m.est_vide() {
        return bilan;
    }
    // unités : (indice de texte ou None, position en caractères ou rang dans `ordre`, caractère)
    let mut unites: Vec<(Option<usize>, usize, char)> = Vec::new();
    for (rang, mc) in ordre.iter().enumerate() {
        match *mc {
            Morceau::T(i) => unites.extend(textes[i].chars().enumerate().map(|(k, c)| (Some(i), k, c))),
            Morceau::V(c) => unites.push((None, rang, c)),
        }
    }
    if unites.is_empty() {
        return bilan;
    }
    // jetons déjà présents -> barrière
    let brut: String = unites.iter().map(|u| u.2).collect();
    let mut barre = vec![false; unites.len()];
    if brut.contains('[') {
        let pos_car: HashMap<usize, usize> = brut.char_indices().enumerate().map(|(k, (b, _))| (b, k)).collect();
        for j in m.re_jeton.find_iter(&brut) {
            let a = pos_car[&j.start()];
            let n = brut[j.start()..j.end()].chars().count();
            barre[a..a + n].iter_mut().for_each(|x| *x = true);
        }
    }
    let mut plie = String::with_capacity(brut.len());
    let mut origine: Vec<u32> = Vec::with_capacity(brut.len());
    for (k, u) in unites.iter().enumerate() {
        let avant = plie.len();
        if barre[k] {
            plie.push(BARRIERE);
        } else {
            plier_car(u.2, ocr, &mut plie);
        }
        origine.extend(std::iter::repeat(k as u32).take(plie.len() - avant));
    }
    let occs = m.trouver(&plie, ocr);
    if occs.is_empty() {
        return bilan;
    }
    // modifications : (texte, début, fin exclue, remplacement), en caractères
    let mut modifs: Vec<(usize, usize, usize, Option<String>)> = Vec::new();
    for o in &occs {
        let (u0, u1) = (origine[o.debut] as usize, origine[o.fin - 1] as usize);
        let mut courant: Option<(usize, usize, usize)> = None;
        let mut premier = true;
        let mut pousser = |c: (usize, usize, usize), modifs: &mut Vec<(usize, usize, usize, Option<String>)>, poses: &mut Vec<(usize, usize)>| {
            let rempl = if premier {
                let v = &m.valeurs[o.valeur];
                poses.push((o.valeur, c.0));
                Some(if sans_crochets { v.jeton_nu() } else { v.texte_jeton.clone() })
            } else {
                None
            };
            premier = false;
            modifs.push((c.0, c.1, c.2, rempl));
        };
        for u in &unites[u0..=u1] {
            let Some(t) = u.0 else {
                bilan.avales.push(u.1);
                continue;
            };
            match courant {
                Some((ct, a, _)) if ct == t => courant = Some((ct, a, u.1 + 1)),
                Some(c) => {
                    pousser(c, &mut modifs, &mut bilan.poses);
                    courant = Some((t, u.1, u.1 + 1));
                }
                None => courant = Some((t, u.1, u.1 + 1)),
            }
        }
        if let Some(c) = courant {
            pousser(c, &mut modifs, &mut bilan.poses);
        }
    }
    modifs.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    for (t, a, b, r) in modifs {
        let mut cs: Vec<char> = textes[t].chars().collect();
        cs.splice(a..b, r.unwrap_or_default().chars());
        textes[t] = cs.into_iter().collect();
        if !bilan.touches.contains(&t) {
            bilan.touches.push(t);
        }
    }
    bilan
}

/// Caviarde une chaîne seule (attribut, propriété). Renvoie `None` si rien ne change.
/// Sinon : la nouvelle chaîne et les rangs des valeurs trouvées.
pub(crate) fn caviarder_chaine(m: &Moteur, s: &str, sans_crochets: bool) -> Option<(String, Vec<usize>)> {
    let mut t = [s.to_string()];
    let b = caviarder_flux(m, &mut t, &[Morceau::T(0)], false, sans_crochets);
    if b.poses.is_empty() {
        None
    } else {
        let [x] = t;
        Some((x, b.poses.into_iter().map(|v| v.0).collect()))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use noyau::TableJetons;

    pub(crate) fn valeurs_de_test() -> Vec<ValeurACaviarder> {
        let mut table = TableJetons::nouvelle();
        let mut v = vec![
            ValeurACaviarder::nouvelle(Categorie::Nom, "Camille Lefèvre").avec_variantes(["Lefèvre Camille", "C. Lefèvre", "Lefèvre"]),
            ValeurACaviarder::nouvelle(Categorie::Nom, "Bertrand Colin").avec_variantes(["Colin"]),
            ValeurACaviarder::nouvelle(Categorie::Nir, "291034410908762").avec_variantes(["2 91 03 44 109 087 62"]),
            ValeurACaviarder::nouvelle(Categorie::Siren, "813479268"),
            ValeurACaviarder::nouvelle(Categorie::Siret, "81347926800019"),
            ValeurACaviarder::nouvelle(Categorie::Email, "camille.lefevre@exemple.fr"),
            ValeurACaviarder::nouvelle(Categorie::Nom, "Odile Tessandier").avec_variantes(["Tessandier"]),
            ValeurACaviarder::nouvelle(Categorie::Iban, "FR76 3000 6000 0112 3456 7890 189"),
        ];
        for x in v.iter_mut() {
            x.jeton = Some(table.jeton_pour(x.categorie, &x.valeur));
        }
        v
    }

    pub(crate) fn moteur() -> Moteur {
        let v = valeurs_de_test();
        Moteur::nouveau(&v.iter().collect::<Vec<_>>())
    }

    fn flux(runs: &[&str]) -> Vec<String> {
        let m = moteur();
        let mut t: Vec<String> = runs.iter().map(|s| s.to_string()).collect();
        let ordre: Vec<Morceau> = (0..t.len()).map(Morceau::T).collect();
        caviarder_flux(&m, &mut t, &ordre, false, false);
        t
    }

    #[test]
    fn valeur_coupee_entre_trois_runs() {
        assert_eq!(
            flux(&["Dossier de Cam", "ille LEF", "ÈVRE", " validé."]),
            ["Dossier de [NOM_1]", "", "", " validé."]
        );
    }

    #[test]
    fn nir_coupe_et_texte_autour_garde() {
        assert_eq!(flux(&["NIR 2 91 03", " 44 109", " 087 62 fin"]), ["NIR [NIR_1]", "", " fin"]);
    }

    #[test]
    fn la_forme_longue_gagne() {
        assert_eq!(flux(&["SIRET 813 479 268 00019 et SIREN 813.479.268"]), ["SIRET [SIRET_1] et SIREN [SIREN_1]"]);
    }

    #[test]
    fn faux_amis() {
        // « Nicolin » contient « colin » ; « avec Lefèvre » contient « c lefevre » (forme « C. Lefèvre »)
        assert_eq!(flux(&["M. Nicolin avec Lefèvre"]), ["M. Nicolin avec [NOM_1]"]);
    }

    #[test]
    fn un_nom_exige_des_bornes_de_mot() {
        // risque 8 : le nom « Tessandier » ne doit pas être pris dans le mot commun « tessandière »
        assert_eq!(flux(&["la tessandière de Mme Tessandier."]), ["la tessandière de Mme [NOM_3]."]);
        // deux mots de la valeur collés entre eux : la valeur reste trouvée
        assert_eq!(flux(&["LEFÈVRECamille née"]), ["[NOM_1] née"]);
    }

    #[test]
    fn un_numero_n_est_pas_pris_dans_un_numero_plus_long() {
        assert_eq!(flux(&["réf. 99813479268123"]), ["réf. 99813479268123"]);
        assert_eq!(flux(&["SIREN:813479268."]), ["SIREN:[SIREN_1]."]);
        assert_eq!(flux(&["IBANFR7630006000011234567890189"]), ["IBAN[IBAN_1]"]);
    }

    #[test]
    fn email_et_casse() {
        assert_eq!(flux(&["CAMILLE.LEFEVRE@Exemple.FR"]), ["[EMAIL_1]"]);
    }

    #[test]
    fn un_jeton_pose_ne_se_recaviarde_pas() {
        let m = moteur();
        let mut t = vec!["813 479".to_string(), " [NOM_1] ".to_string(), "268".to_string()];
        let ordre: Vec<Morceau> = (0..3).map(Morceau::T).collect();
        let b = caviarder_flux(&m, &mut t, &ordre, false, false);
        assert!(b.poses.is_empty());
        // un texte entre crochets qui n'est pas un jeton de l'outil n'est pas une barrière
        assert_eq!(flux(&["[LEFÈVRE]"]), ["[[NOM_1]]"]);
    }

    #[test]
    fn separateur_virtuel_avale() {
        let m = moteur();
        let mut t = vec!["tél 2 91 03 44".to_string(), "109 087 62.".to_string()];
        let b = caviarder_flux(&m, &mut t, &[Morceau::T(0), Morceau::V(' '), Morceau::T(1)], false, false);
        assert_eq!(t, ["tél [NIR_1]", "."]);
        assert_eq!((b.poses.len(), b.avales), (1, vec![1]));
    }

    #[test]
    fn pliage_ocr() {
        let m = moteur();
        let mut t = vec!["B13479Z68".to_string()];
        let b = caviarder_flux(&m, &mut t, &[Morceau::T(0)], true, false);
        assert_eq!((b.poses.len(), t[0].as_str()), (1, "[SIREN_1]"));
    }

    #[test]
    fn jeton_sans_rang_et_sans_crochets() {
        let v = ValeurACaviarder::nouvelle(Categorie::Email, "a.b@exemple.fr");
        let m = Moteur::nouveau(&[&v]);
        assert_eq!(caviarder_chaine(&m, "mailto:a.b@exemple.fr", true).unwrap().0, "mailto:EMAIL");
        assert_eq!(caviarder_chaine(&m, "écrire à A.B@exemple.fr", false).unwrap().0, "écrire à [EMAIL]");
        assert!(m.que_des_jetons(" [EMAIL] ; [NOM_12]"));
        assert!(!m.que_des_jetons("[EMAIL] x"));
        assert!(caviarder_chaine(&m, "rien", false).is_none());
    }
}
