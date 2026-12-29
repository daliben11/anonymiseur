//! Listes de mots protégés contre le sur-caviardage.
//!
//! Les listes sont des fichiers de données, dans `crates/detection/donnees/` :
//!
//! | Fichier | Contenu | Origine |
//! |---|---|---|
//! | `mots_communs.txt` | mots qui ne sont jamais un nom de personne à eux seuls | écrit à la main |
//! | `institutions.txt` | débuts de noms d'institutions, de juridictions et de textes | écrit à la main |
//! | `villes.txt` | chefs-lieux de région, de département et d'arrondissement | Insee, COG |
//! | `communes.txt` | toutes les communes | Insee, COG |
//! | `regions_departements.txt` | régions et départements | Insee, COG |
//! | `anciennes_regions.txt` | les 22 régions d'avant 2016 | écrit à la main, complet |
//! | `pas_une_ville.txt` | mots qui suivent 5 chiffres sans être une ville | écrit à la main |
//! | `libelles_reference.txt` | libellés qui annoncent un numéro de référence (« facture », « dossier »...) | écrit à la main |
//!
//! Par défaut, ces fichiers sont inclus dans le binaire à la compilation.
//! Avec `OptionsDetection::dossier_listes`, un fichier du même nom dans ce dossier remplace
//! le fichier inclus. Un fichier absent du dossier garde sa version incluse.
//!
//! Les 7 premières listes servent à rejeter une proposition du MODÈLE ou de la PROPAGATION.
//! Elles ne bloquent jamais une règle à clé.
//! La dernière sert à TROUVER les références : voir le module `references`.

use noyau::texte::plier;
use noyau::{Categorie, Erreur, Resultat};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const MOTS_COMMUNS: &str = include_str!("../donnees/mots_communs.txt");
const INSTITUTIONS: &str = include_str!("../donnees/institutions.txt");
const VILLES: &str = include_str!("../donnees/villes.txt");
const COMMUNES: &str = include_str!("../donnees/communes.txt");
const REGIONS_DEPARTEMENTS: &str = include_str!("../donnees/regions_departements.txt");
const ANCIENNES_REGIONS: &str = include_str!("../donnees/anciennes_regions.txt");
const PAS_UNE_VILLE: &str = include_str!("../donnees/pas_une_ville.txt");
const LIBELLES_REFERENCE: &str = include_str!("../donnees/libelles_reference.txt");

/// Noms des fichiers de listes, dans l'ordre de la table du module.
pub const FICHIERS: [&str; 8] = [
    "mots_communs.txt",
    "institutions.txt",
    "villes.txt",
    "communes.txt",
    "regions_departements.txt",
    "anciennes_regions.txt",
    "pas_une_ville.txt",
    "libelles_reference.txt",
];

/// Les textes inclus dans le binaire, dans l'ordre de [`FICHIERS`].
const INCLUS: [&str; 8] = [MOTS_COMMUNS, INSTITUTIONS, VILLES, COMMUNES, REGIONS_DEPARTEMENTS, ANCIENNES_REGIONS, PAS_UNE_VILLE, LIBELLES_REFERENCE];

/// Un libellé de référence : « facture », « bon de commande », « n° de suivi ».
#[derive(Clone, Debug, PartialEq)]
pub struct LibelleReference {
    /// Le libellé plié, mots séparés par une espace.
    pub texte: String,
    /// Vrai si un marqueur (« n° », « numéro », « : ») est obligatoire entre le libellé et l'identifiant.
    pub marqueur_obligatoire: bool,
    /// Catégorie de la détection. `Reference` sauf mention dans le fichier.
    pub categorie: Categorie,
}

/// Lit le fichier des libellés de référence. Une ligne illisible est ignorée.
fn libelles_reference(contenu: &str) -> Vec<LibelleReference> {
    let mut v: Vec<LibelleReference> = Vec::new();
    for ligne in contenu.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (gauche, categorie) = match ligne.split_once('=') {
            Some((g, c)) => match c.trim().parse::<Categorie>() {
                Ok(c) => (g, c),
                Err(_) => continue,
            },
            None => (ligne, Categorie::Reference),
        };
        let gauche = gauche.trim();
        let (texte, marqueur_obligatoire) = match gauche.strip_prefix('!') {
            Some(r) => (r, true),
            None => (gauche, false),
        };
        let texte = plier(texte).split_whitespace().collect::<Vec<_>>().join(" ");
        if texte.chars().any(char::is_alphanumeric) && !v.iter().any(|l| l.texte == texte) {
            v.push(LibelleReference { texte, marqueur_obligatoire, categorie });
        }
    }
    v
}

/// Motif qui trouve un libellé de la liste, pluriel compris, le plus long d'abord.
fn motif_libelles(libelles: &[LibelleReference]) -> Option<Regex> {
    if libelles.is_empty() {
        return None;
    }
    let mut textes: Vec<&str> = libelles.iter().map(|l| l.texte.as_str()).collect();
    textes.sort_by_key(|t| std::cmp::Reverse(t.len()));
    let alternatives: Vec<String> = textes.iter().map(|t| t.split(' ').map(regex::escape).collect::<Vec<_>>().join(r"[ \t]+")).collect();
    Regex::new(&format!(r"\b(?:{})s?\b", alternatives.join("|"))).ok()
}

/// Un début de nom d'institution. `libre` : le début peut finir au milieu d'un mot.
#[derive(Clone, Debug, PartialEq)]
struct Debut {
    texte: String,
    libre: bool,
}

/// Les listes chargées. Toutes les entrées sont pliées (minuscules, sans accents).
#[derive(Debug, Default)]
pub struct Listes {
    mots_communs: HashSet<String>,
    institutions: Vec<Debut>,
    villes: HashSet<String>,
    communes: HashSet<String>,
    regions_departements: HashSet<String>,
    pas_une_ville: HashSet<String>,
    libelles_reference: Vec<LibelleReference>,
    motif_libelles_reference: Option<Regex>,
}

/// Lit les lignes utiles d'un fichier de liste : sans commentaire, sans ligne vide, pliées.
fn lignes(contenu: &str) -> impl Iterator<Item = String> + '_ {
    contenu.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(plier)
}

fn ensemble(contenu: &str) -> HashSet<String> {
    lignes(contenu).collect()
}

fn debuts(contenu: &str) -> Vec<Debut> {
    lignes(contenu)
        .map(|l| match l.strip_suffix('*') {
            Some(d) => Debut { texte: d.to_string(), libre: true },
            None => Debut { texte: l, libre: false },
        })
        .filter(|d| !d.texte.is_empty())
        .collect()
}

/// Retire les caractères qui ne sont ni lettre ni chiffre aux deux bouts.
fn coeur(plie: &str) -> &str {
    plie.trim_matches(|c: char| !c.is_alphanumeric())
}

const ARTICLES: [&str; 12] = ["le ", "la ", "les ", "l'", "du ", "de la ", "de l'", "des ", "au ", "aux ", "notre ", "votre "];

impl Listes {
    fn depuis_textes(textes: [&str; 8]) -> Listes {
        let mut regions_departements = ensemble(textes[4]);
        regions_departements.extend(ensemble(textes[5]));
        let libelles_reference = libelles_reference(textes[7]);
        Listes {
            motif_libelles_reference: motif_libelles(&libelles_reference),
            libelles_reference,
            mots_communs: ensemble(textes[0]),
            institutions: debuts(textes[1]),
            villes: ensemble(textes[2]),
            communes: ensemble(textes[3]),
            regions_departements,
            pas_une_ville: ensemble(textes[6]),
        }
    }

    /// Les listes incluses dans le binaire.
    pub fn incluses() -> Arc<Listes> {
        static L: OnceLock<Arc<Listes>> = OnceLock::new();
        L.get_or_init(|| Arc::new(Listes::depuis_textes(INCLUS))).clone()
    }

    /// Lit les listes d'un dossier. Un fichier absent garde sa version incluse.
    /// Erreur si le dossier n'existe pas ou si un fichier présent ne se lit pas.
    pub fn depuis_dossier(dossier: &Path) -> Resultat<Listes> {
        if !dossier.is_dir() {
            return Err(Erreur::donnees(format!("le dossier des listes n'existe pas : {}", dossier.display())));
        }
        let incluses = INCLUS;
        let mut lus: Vec<Option<String>> = Vec::with_capacity(FICHIERS.len());
        for nom in FICHIERS {
            let chemin = dossier.join(nom);
            if chemin.exists() {
                let contenu = std::fs::read_to_string(&chemin).map_err(|e| Erreur::donnees(format!("liste illisible : {} : {e}", chemin.display())))?;
                lus.push(Some(contenu));
            } else {
                lus.push(None);
            }
        }
        let mut textes = incluses;
        for (i, lu) in lus.iter().enumerate() {
            if let Some(contenu) = lu {
                textes[i] = contenu.as_str();
            }
        }
        Ok(Listes::depuis_textes(textes))
    }

    /// Les listes à utiliser pour ces réglages. Le résultat est gardé en mémoire par dossier.
    pub fn charger(dossier: Option<&Path>) -> Resultat<Arc<Listes>> {
        let Some(dossier) = dossier else { return Ok(Listes::incluses()) };
        static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<Listes>>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        if let Some(l) = cache.lock().ok().and_then(|c| c.get(dossier).cloned()) {
            return Ok(l);
        }
        let listes = Arc::new(Listes::depuis_dossier(dossier)?);
        if let Ok(mut c) = cache.lock() {
            c.insert(dossier.to_path_buf(), listes.clone());
        }
        Ok(listes)
    }

    /// Comme [`Listes::charger`], mais rend les listes incluses si le dossier ne se lit pas.
    /// Pour les fonctions qui ne peuvent pas rendre d'erreur. [`crate::Detecteur`] vérifie le dossier avant.
    pub fn charger_ou_incluses(dossier: Option<&Path>) -> Arc<Listes> {
        Listes::charger(dossier).unwrap_or_else(|_| Listes::incluses())
    }

    /// Vrai si le mot ne peut pas être un nom de personne à lui seul :
    /// moins de 2 caractères, mot commun, ou chef-lieu.
    ///
    /// Un chef-lieu est aussi parfois un nom de famille (« Laval », « Thiers »). Ce test sert donc
    /// seulement à juger un mot SEUL. Il ne sert pas à couper un nom de plusieurs mots.
    pub fn est_mot_protege(&self, mot: &str) -> bool {
        let p = plier(mot);
        let p = coeur(&p);
        p.chars().count() < 2 || self.mots_communs.contains(p) || self.villes.contains(p)
    }

    /// Vrai si le mot a moins de 2 caractères ou s'il est un mot commun de la liste (sans les villes).
    pub fn est_mot_commun(&self, mot: &str) -> bool {
        let p = plier(mot);
        let p = coeur(&p);
        p.chars().count() < 2 || self.mots_communs.contains(p)
    }

    /// Vrai si le mot est un chef-lieu, un département ou une région.
    pub fn est_lieu(&self, mot: &str) -> bool {
        let p = plier(mot);
        let p = coeur(&p);
        self.villes.contains(p) || self.regions_departements.contains(p)
    }

    /// Vrai si la chaîne ENTIÈRE est un nom de commune, de département ou de région.
    /// Un article ou une préposition devant est ignoré : « de Blagnac », « la Haute-Garonne ».
    pub fn est_lieu_entier(&self, s: &str) -> bool {
        let p = plier(s);
        let p = coeur(&p);
        let connu = |x: &str| self.communes.contains(x) || self.villes.contains(x) || self.regions_departements.contains(x);
        if connu(p) {
            return true;
        }
        ["a ", "de ", "d'", "en "].iter().chain(ARTICLES.iter()).any(|art| p.strip_prefix(art).is_some_and(|r| connu(r.trim_start())))
    }

    /// Vrai si la chaîne commence comme un nom d'institution publique, de juridiction ou de texte de loi.
    pub fn est_institution(&self, s: &str) -> bool {
        let p = plier(s);
        let p = p.trim_start_matches(|c: char| !c.is_alphanumeric());
        let commence = |texte: &str| {
            self.institutions.iter().any(|d| match texte.strip_prefix(d.texte.as_str()) {
                Some(reste) => d.libre || !reste.chars().next().is_some_and(char::is_alphanumeric),
                None => false,
            })
        };
        // avec l'article (« la poste ») puis sans (« le tribunal »)
        commence(p) || ARTICLES.iter().any(|art| p.strip_prefix(art).is_some_and(|r| commence(r)))
    }

    /// Vrai si ce mot, après 5 chiffres, n'est pas une ville (« 12345 Euros »).
    pub fn n_est_pas_une_ville(&self, mot: &str) -> bool {
        let p = plier(mot);
        self.pas_une_ville.contains(coeur(&p))
    }

    /// Les libellés de référence de la liste.
    pub fn libelles_reference(&self) -> &[LibelleReference] {
        &self.libelles_reference
    }

    /// Cherche les libellés de référence dans un texte DÉJÀ PLIÉ.
    /// Rend (début, fin, libellé), positions en octets dans le texte plié. Le « s » du pluriel est dans l'intervalle.
    pub(crate) fn trouver_libelles_reference<'a>(&'a self, plie: &str) -> Vec<(usize, usize, &'a LibelleReference)> {
        let Some(re) = &self.motif_libelles_reference else { return Vec::new() };
        let mut v = Vec::new();
        let mut pos = 0;
        // les libellés peuvent se suivre ou se recouvrir (« référence contrat ») : on repart du caractère suivant
        while pos <= plie.len() {
            let Some(m) = re.find_at(plie, pos) else { break };
            let lu = m.as_str().split_whitespace().collect::<Vec<_>>().join(" ");
            let trouve = self.libelles_reference.iter().find(|l| l.texte == lu).or_else(|| lu.strip_suffix('s').and_then(|sing| self.libelles_reference.iter().find(|l| l.texte == sing)));
            if let Some(l) = trouve {
                v.push((m.start(), m.end(), l));
            }
            pos = m.start() + plie[m.start()..].chars().next().map_or(1, char::len_utf8);
        }
        v
    }

    /// Nombre d'entrées par liste, pour un diagnostic.
    pub fn tailles(&self) -> [(&'static str, usize); 7] {
        [
            ("mots communs", self.mots_communs.len()),
            ("institutions", self.institutions.len()),
            ("villes", self.villes.len()),
            ("communes", self.communes.len()),
            ("régions et départements", self.regions_departements.len()),
            ("pas une ville", self.pas_une_ville.len()),
            ("libellés de référence", self.libelles_reference.len()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listes_incluses_non_vides() {
        let l = Listes::incluses();
        for (nom, n) in l.tailles() {
            assert!(n > 0, "liste vide : {nom}");
        }
        // le COG compte plus de 30 000 communes
        assert!(l.communes.len() > 30_000);
        // 101 départements, 18 régions, 22 anciennes régions, avec des noms communs aux listes
        assert!(l.regions_departements.len() >= 120);
    }

    #[test]
    fn mots_proteges() {
        let l = Listes::incluses();
        for m in ["le", "Mme", "TVA", "SIRET", "Saint-Denis", "Patiente", "Salariée", "x", "Lyon,"] {
            assert!(l.est_mot_protege(m), "{m} doit être protégé");
        }
        for m in ["Lefèvre", "Colin", "Kervadec", "Blagnac"] {
            assert!(!l.est_mot_protege(m), "{m} ne doit pas être protégé");
        }
        assert!(l.est_mot_commun("Greffière") && !l.est_mot_commun("Lyon"));
    }

    #[test]
    fn lieux() {
        let l = Listes::incluses();
        for m in ["Lyon", "Rhône-Alpes", "Finistère", "Occitanie", "Bobigny"] {
            assert!(l.est_lieu(m), "{m} doit être un lieu");
        }
        // une petite commune n'est pas un « lieu » mot à mot, mais elle l'est en entier
        assert!(!l.est_lieu("Blagnac"));
        for s in ["Blagnac", "de Blagnac", "Le Havre", "la Haute-Garonne", "Aix-en-Provence", "L'Abergement-Clémenciat", "Pays de la Loire"] {
            assert!(l.est_lieu_entier(s), "{s} doit être un lieu entier");
        }
        for s in ["Transports Blagnac", "Cabinet Orméa", "Kervadec-Tréguier"] {
            assert!(!l.est_lieu_entier(s), "{s} ne doit pas être un lieu entier");
        }
    }

    #[test]
    fn institutions() {
        let l = Listes::incluses();
        for s in [
            "URSSAF Rhône-Alpes",
            "Tribunal de commerce de Nantes",
            "le Tribunal judiciaire de Bobigny",
            "Caisse d’allocations familiales",
            "Code du travail",
            "Assurance Maladie",
            "Centre hospitalier de Saint-Denis",
            "Convention collective nationale de la métallurgie",
            "Conseil de prud'hommes de Quimper",
            "La Poste",
            "la CAF du Rhône",
            "CHU de Nantes",
        ] {
            assert!(l.est_institution(s), "{s} doit être une institution");
        }
        for s in ["Centre de santé des Mûriers", "Cabinet Orméa Conseil", "Mutuelle Horizon Atlantique", "Atelier Ventoux Mécanique SAS", "Cafés Richard", "Chuard Frères", "Arsenal Conseil"] {
            assert!(!l.est_institution(s), "{s} ne doit pas être une institution");
        }
    }

    #[test]
    fn dossier_de_listes() {
        let dossier = std::env::temp_dir().join(format!("listes-test-{}", std::process::id()));
        std::fs::create_dir_all(&dossier).unwrap();
        std::fs::write(dossier.join("mots_communs.txt"), "# essai\nZorglub\n").unwrap();
        let l = Listes::depuis_dossier(&dossier).unwrap();
        // le fichier du dossier remplace le fichier inclus
        assert!(l.est_mot_commun("zorglub") && !l.est_mot_commun("facture"));
        // un fichier absent garde sa version incluse
        assert!(l.est_lieu("Lyon"));
        std::fs::remove_dir_all(&dossier).unwrap();
        assert!(Listes::depuis_dossier(&dossier).is_err());
        assert!(Listes::charger(Some(&dossier)).is_err());
        assert!(Listes::charger_ou_incluses(Some(&dossier)).est_lieu("Lyon"));
    }
}
