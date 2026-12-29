//! Moteur : enchaîne extraction, détection, caviardage et contrôle. Applique la règle de blocage.
//!
//! API EN DEUX TEMPS, pour l'appli :
//! 1. [`Moteur::analyser`] : lit le fichier, rend les zones, les détections (positions et boîtes),
//!    les numéros à vérifier et les avertissements. [`Analyse::vue`] donne la forme JSON pour l'écran.
//! 2. L'utilisateur revoit : il décoche une détection, il en ajoute une, il agit sur une zone non lue.
//!    Ses choix sont une [`Selection`].
//! 3. [`Moteur::produire`] (ou [`Moteur::produire_analyse`]) : caviarde, contrôle la sortie, rend le
//!    fichier de sortie en mémoire et le rapport. [`exporter`] écrit le fichier si le rapport l'autorise.
//!
//! Chaîne sans revue, pour la `cli` : [`Moteur::traiter`].
//!
//! Réglages de l'utilisateur ([`Reglages`]) : catégories cochées (profil « Masquage » par défaut),
//! termes à caviarder, termes à garder, options du caviardage.
//!
//! CONTRÔLE DE SORTIE : après le caviardage, la crate `controle` relit le fichier écrit par un autre
//! chemin (fouille des octets, puis rendu de chaque page et OCR). Elle cherche TOUTES les valeurs
//! détectées et ajoutées. Une valeur retrouvée, ou une partie non lue, bloque l'export.
//!
//! RÈGLE DE BLOCAGE : [`exporter`] n'écrit AUCUN fichier si le rapport est bloqué.
//! Un document est bloqué si une zone n'est pas `Lue` et n'a reçu aucune action, si le contrôle
//! retrouve une valeur, ou si une partie de la sortie n'a pas pu être relue.
//! Le blocage d'une zone se lève zone par zone : [`ActionZone::Retirer`] ou [`ActionZone::Couvrir`].
//!
//! Choix : un fichier bloqué n'est pas écrit du tout, même dans un dossier à part.
//! Un fichier qui fuit et qui existe sur le disque finit par être envoyé par erreur.
//! Le rapport dit pourquoi le document est bloqué, sans aucune valeur.
//!
//! Règles de la crate :
//! - Dépend des crates du workspace, de `serde` et de `image` (encodage PNG des vues).
//! - La sortie de `facture.pdf` se nomme `facture.anonymise.pdf` ([`nom_de_sortie`]).
//! - Un export n'écrase jamais un fichier (`create_new`, suffixe `-2`, `-3`...).
//! - Un fichier nommé `*.anonymise.*` n'est jamais repris en entrée ([`est_une_sortie`]).
//! - La table jeton → valeur n'est pas écrite par défaut (risque 17).
//!
//! L'outil travaille PAR VALEUR : une valeur retenue une fois est retirée partout dans le document
//! (corps, métadonnées, images). Pour garder une valeur, il faut décocher toutes ses détections
//! ([`Selection::decocher_valeur`]) ou la mettre dans les termes à garder.

pub use detection::{Detecteur, OptionsDetection, OptionsModele};
pub use noyau::{ChoixCategories, Profil, TermesUtilisateur};
pub use ocr::{LecteurOcr, OptionsOcr};

use noyau::texte::cle_valeur;
use noyau::{
    ActionSurZone, ActionZone, Boite, Categorie, DemandeCaviardage, Detection, Erreur, FormatDocument, GenreZone, IdZone, Intervalle, IntervalleUtf16,
    OptionsCaviardage, OrigineTexte, PartieNonLue, PaveDemande, Quad, RapportDocument, Repere, Resultat, ResultatControle, Source, TableJetons,
    ValeurACaviarder, Zone,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Marque ajoutée au nom d'un fichier de sortie, avant l'extension.
pub const MARQUE_DE_SORTIE: &str = "anonymise";

/// Nom du fichier de sortie : `facture.pdf` devient `facture.anonymise.pdf`.
/// Un nom sans extension reçoit la marque à la fin.
pub fn nom_de_sortie(nom_d_entree: &str) -> String {
    match nom_d_entree.rsplit_once('.') {
        Some((base, ext)) if !base.is_empty() => format!("{base}.{MARQUE_DE_SORTIE}.{ext}"),
        _ => format!("{nom_d_entree}.{MARQUE_DE_SORTIE}"),
    }
}

/// Vrai si le nom du fichier est celui d'une sortie de l'outil : `x.anonymise.pdf`, `x.anonymise-2.docx`.
/// La casse ne compte pas. Un tel fichier n'est jamais repris en entrée.
pub fn est_une_sortie(chemin: &Path) -> bool {
    let Some(nom) = chemin.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let nom = nom.to_lowercase();
    let Some((base, _ext)) = nom.rsplit_once('.') else {
        return false;
    };
    let marque = format!(".{MARQUE_DE_SORTIE}");
    if base.ends_with(&marque) {
        return true;
    }
    match base.rsplit_once('-') {
        Some((avant, rang)) => avant.ends_with(&marque) && !rang.is_empty() && rang.chars().all(|c| c.is_ascii_digit()),
        None => false,
    }
}

/// Résultat du tri des chemins reçus.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tri {
    /// Fichiers `.pdf` et `.docx` à traiter, sans doublon. Un dossier est lu dans l'ordre des noms.
    pub retenus: Vec<PathBuf>,
    /// Fichiers ignorés, avec la raison en français (format non pris en charge, doublon).
    pub ignores: Vec<(PathBuf, String)>,
}

/// Trie des chemins de fichiers et de dossiers. Un dossier est parcouru en profondeur.
///
/// - Garde les `.pdf` et les `.docx` (sans tenir compte de la casse de l'extension).
/// - Refuse les doublons (même fichier donné deux fois, ou par deux chemins).
/// - Ignore un fichier dont le nom est celui d'une sortie de l'outil ([`est_une_sortie`]), même donné seul.
/// - Ne suit pas un lien symbolique vers un dossier.
/// - Ne lit pas les dossiers de `exclus` (le dossier de sortie, s'il est dans un dossier d'entrée).
/// - Passe sous silence les fichiers cachés et les verrous de Word (`~$...`) d'un dossier.
/// - Erreur si un chemin donné n'existe pas.
pub fn trier(chemins: &[PathBuf], exclus: &[PathBuf]) -> Resultat<Tri> {
    let exclus: Vec<PathBuf> = exclus.iter().filter_map(|e| e.canonicalize().ok()).collect();
    let mut tri = Tri::default();
    let mut vus: HashSet<PathBuf> = HashSet::new();
    for c in chemins {
        let meta = std::fs::metadata(c).map_err(|e| Erreur::fichier(c, e))?;
        if meta.is_dir() {
            parcourir(c, &exclus, &mut tri, &mut vus)?;
        } else {
            retenir(c, true, &mut tri, &mut vus);
        }
    }
    Ok(tri)
}

fn parcourir(dossier: &Path, exclus: &[PathBuf], tri: &mut Tri, vus: &mut HashSet<PathBuf>) -> Resultat<()> {
    if dossier.canonicalize().is_ok_and(|d| exclus.contains(&d)) {
        return Ok(());
    }
    let mut entrees: Vec<PathBuf> = std::fs::read_dir(dossier)
        .map_err(|e| Erreur::fichier(dossier, e))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entrees.sort();
    for e in entrees {
        let nom = e.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        if nom.starts_with('.') || nom.starts_with("~$") {
            continue;
        }
        let meta = match std::fs::symlink_metadata(&e) {
            Ok(m) => m,
            Err(err) => {
                tri.ignores.push((e, format!("illisible ({err})")));
                continue;
            }
        };
        if meta.is_dir() {
            parcourir(&e, exclus, tri, vus)?;
        } else if meta.file_type().is_symlink() && e.is_dir() {
            tri.ignores.push((e, "lien vers un dossier : non suivi".to_string()));
        } else {
            retenir(&e, false, tri, vus);
        }
    }
    Ok(())
}

fn retenir(chemin: &Path, donne_par_l_utilisateur: bool, tri: &mut Tri, vus: &mut HashSet<PathBuf>) {
    if FormatDocument::depuis_chemin(chemin).is_ok() && est_une_sortie(chemin) {
        tri.ignores
            .push((chemin.to_path_buf(), format!("déjà une sortie de l'outil (nom en .{MARQUE_DE_SORTIE}.) : jamais reprise en entrée")));
        return;
    }
    if FormatDocument::depuis_chemin(chemin).is_err() {
        // Dans un dossier, un fichier d'un autre format est listé aussi : l'utilisateur voit ce qui n'est pas traité.
        let _ = donne_par_l_utilisateur;
        tri.ignores
            .push((chemin.to_path_buf(), "format non pris en charge (ni .pdf ni .docx)".to_string()));
        return;
    }
    let cle = chemin.canonicalize().unwrap_or_else(|_| chemin.to_path_buf());
    if vus.insert(cle) {
        tri.retenus.push(chemin.to_path_buf());
    } else {
        tri.ignores.push((chemin.to_path_buf(), "doublon : fichier déjà dans la liste".to_string()));
    }
}

/// Les réglages de l'utilisateur pour un document ou pour toute une file.
///
/// JSON : `{"categories":["NOM","TEL",...],"termes":{"a_caviarder":[],"a_garder":[]},"caviardage":{...}}`.
/// Chaque champ absent prend sa valeur par défaut : profil « Masquage », aucun terme.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reglages {
    /// Catégories cochées. Défaut : profil « Masquage » (données personnelles directes et références).
    pub categories: ChoixCategories,
    /// Termes à caviarder et termes à garder.
    pub termes: TermesUtilisateur,
    /// Options du caviardage (images, révisions, repli image).
    pub caviardage: OptionsCaviardage,
}

impl Reglages {
    /// Les réglages par défaut, avec les catégories d'un profil.
    pub fn pour_profil(profil: Profil) -> Reglages {
        Reglages {
            categories: ChoixCategories::depuis_profil(profil),
            ..Reglages::default()
        }
    }
}

/// Temps passé dans chaque étape, en secondes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Durees {
    /// Lecture du fichier et extraction des zones (OCR compris).
    pub extraction: f64,
    pub detection: f64,
    pub caviardage: f64,
    /// Contrôle de sortie : fouille des octets, rendu des pages, OCR.
    pub controle: f64,
}

impl Durees {
    pub fn total(&self) -> f64 {
        self.extraction + self.detection + self.caviardage + self.controle
    }
}

/// Un document après extraction et détection, avant la revue.
///
/// En JSON, les octets du fichier ne sont pas écrits. Une `Analyse` relue depuis du JSON ne peut
/// donc pas servir à [`Moteur::produire_analyse`] : utiliser [`Moteur::produire`], qui relit le fichier.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Analyse {
    pub chemin: PathBuf,
    pub format: FormatDocument,
    /// Octets du fichier d'entrée.
    #[serde(skip)]
    pub octets: Vec<u8>,
    /// Nombre de pages d'un PDF. `None` pour un DOCX.
    #[serde(default)]
    pub pages: Option<u32>,
    pub zones: Vec<Zone>,
    /// Ce que l'outil propose de retirer. Sans chevauchement, trié par zone puis par début.
    pub detections: Vec<Detection>,
    /// Numéros que l'outil ne retire PAS mais que l'utilisateur doit regarder
    /// (numéro de sécurité sociale à clé fausse). L'appli les montre ; l'utilisateur peut les ajouter.
    #[serde(default)]
    pub a_verifier: Vec<Detection>,
    /// Avertissements de la lecture, en français, sans donnée personnelle (PDF abîmé puis réparé).
    #[serde(default)]
    pub avertissements: Vec<String>,
    #[serde(default)]
    pub durees: Durees,
}

/// Place d'une détection sur une page ou dans une image.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoiteVue {
    /// Page, à partir de 1. `None` pour une image d'un DOCX.
    pub page: Option<u32>,
    /// `points_pdf` : origine en bas à gauche, y vers le haut. `pixels` : origine en haut à gauche.
    pub repere: Repere,
    /// Les 4 coins, dans l'ordre du texte (une boîte peut être penchée).
    pub quad: Quad,
    /// Boîte droite qui contient le quadrilatère.
    pub englobante: Boite,
}

/// Une détection, prête pour l'écran.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DetectionVue {
    /// Rang dans `Analyse::detections` (ou dans `Analyse::a_verifier`).
    pub rang: usize,
    /// La détection telle qu'il faut la rendre dans [`Selection::detections`].
    /// Positions `debut` et `fin` en octets dans le texte de la zone.
    pub detection: Detection,
    /// Les mêmes positions en unités UTF-16 (indices d'une chaîne JavaScript).
    pub debut_utf16: usize,
    pub fin_utf16: usize,
    /// Libellé de la catégorie pour l'utilisateur (« Noms de personnes »).
    pub libelle: String,
    /// Clé de regroupement : deux détections de même clé portent la même valeur.
    /// L'outil travaille par valeur : décocher une valeur, c'est décocher toutes les détections de cette clé.
    pub cle: String,
    /// Page de la zone, à partir de 1 (PDF).
    pub page: Option<u32>,
    /// Places sur la page ou dans l'image. Vide si le format ne donne pas de place (texte d'un DOCX, métadonnée).
    pub boites: Vec<BoiteVue>,
}

/// Une zone, prête pour l'écran.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoneVue {
    pub zone: Zone,
    /// Libellé du genre de zone (« corps », « commentaire », « image »...).
    pub libelle: String,
    /// Vrai si la zone n'est pas lue : elle bloque l'export tant qu'elle n'a pas d'action.
    pub bloque: bool,
    /// Raison, si la zone n'est pas lue.
    pub raison: Option<String>,
}

/// La forme JSON d'une [`Analyse`], pour l'écran « avant ».
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnalyseVue {
    pub chemin: String,
    pub format: FormatDocument,
    pub pages: Option<u32>,
    pub zones: Vec<ZoneVue>,
    pub detections: Vec<DetectionVue>,
    pub a_verifier: Vec<DetectionVue>,
    pub avertissements: Vec<String>,
    pub durees: Durees,
}

/// Clé de regroupement d'une valeur : catégorie et valeur pliée.
pub fn cle_de_groupe(categorie: Categorie, valeur: &str) -> String {
    format!("{}:{}", categorie.etiquette(), cle_valeur(valeur))
}

impl Analyse {
    /// Les zones qui ne sont pas lues : elles bloquent l'export tant qu'elles n'ont pas d'action.
    pub fn zones_non_lues(&self) -> impl Iterator<Item = &Zone> {
        self.zones.iter().filter(|z| !z.est_lue())
    }

    pub fn zone(&self, id: &IdZone) -> Option<&Zone> {
        self.zones.iter().find(|z| &z.id == id)
    }

    /// Les mots de toutes les zones lues qui ont une place sur une page de PDF. Pour la sélection à l'écran.
    /// Le texte n'est pas donné : l'interface rend `zone`, `debut` et `fin` à [`Analyse::detection_manuelle`].
    pub fn mots(&self) -> Vec<MotVue> {
        let mut mots = Vec::new();
        for z in self.zones.iter().filter(|z| z.est_lue()) {
            for b in &z.boites {
                for v in places_de(z, b) {
                    if let (Repere::PointsPdf, Some(page)) = (v.repere, v.page) {
                        mots.push(MotVue { zone: z.id.clone(), debut: b.debut, fin: b.fin, page, quad: v.quad });
                    }
                }
            }
        }
        mots
    }

    /// Détection manuelle sur un passage choisi à l'écran. La ponctuation des deux bords n'est pas prise :
    /// « Dupont, » donne « Dupont », qui se retrouve alors partout dans le document.
    pub fn detection_de_passage(&self, zone: &IdZone, debut: usize, fin: usize) -> Resultat<Detection> {
        let d = self.detection_manuelle(zone, debut, fin, Categorie::Autre)?;
        let bord = |c: char| !c.is_alphanumeric();
        let sans_debut = d.valeur.trim_start_matches(bord);
        if sans_debut.is_empty() {
            return Ok(d);
        }
        let debut = d.fin - sans_debut.len();
        self.detection_manuelle(zone, debut, debut + sans_debut.trim_end_matches(bord).len(), Categorie::Autre)
    }

    /// Cherche un texte choisi dans la vue d'un DOCX, sans tenir compte des espaces ni des sauts de ligne.
    /// Rend une détection par zone de texte qui le contient, à sa première place. Mots entiers seulement.
    /// Les parties cachées (propriétés, structure, liens) sont traitées par valeur, comme pour toute détection.
    pub fn detections_de_texte(&self, texte: &str) -> Vec<Detection> {
        let compact = |t: &str| -> Vec<(usize, char)> { t.char_indices().filter(|(_, c)| !c.is_whitespace()).collect() };
        let bord = |c: char| !c.is_alphanumeric();
        let cherche: Vec<char> = compact(texte.trim_matches(bord)).into_iter().map(|(_, c)| c).collect();
        if cherche.is_empty() {
            return Vec::new();
        }
        self.zones
            .iter()
            .filter(|z| z.est_lue())
            .filter(|z| !matches!(z.genre, GenreZone::Propriete | GenreZone::Structure | GenreZone::Lien | GenreZone::AuteurRevision | GenreZone::Autre))
            .filter_map(|z| {
                compact(&z.texte).windows(cherche.len()).find_map(|f| {
                    if !f.iter().map(|(_, c)| c).eq(cherche.iter()) {
                        return None;
                    }
                    let (dernier, c) = f[f.len() - 1];
                    let (debut, fin) = (f[0].0, dernier + c.len_utf8());
                    noyau::texte::bornes_de_mot(&z.texte, debut, fin)
                        .then(|| self.detection_manuelle(&z.id, debut, fin, Categorie::Autre).ok())
                        .flatten()
                })
            })
            .collect()
    }

    /// Une détection avec ses positions et ses boîtes, pour l'écran.
    pub fn vue_de(&self, rang: usize, d: &Detection) -> DetectionVue {
        let zone = self.zone(&d.zone);
        let utf16 = zone
            .and_then(|z| d.intervalle_utf16(&z.texte).ok())
            .unwrap_or(IntervalleUtf16 { debut: 0, fin: 0 });
        let boites = zone
            .map(|z| {
                z.boites_de(d.debut, d.fin)
                    .into_iter()
                    .flat_map(|b| places_de(z, b))
                    .collect()
            })
            .unwrap_or_default();
        DetectionVue {
            rang,
            detection: d.clone(),
            debut_utf16: utf16.debut,
            fin_utf16: utf16.fin,
            libelle: d.categorie.libelle().to_string(),
            cle: cle_de_groupe(d.categorie, &d.valeur),
            page: zone.and_then(|z| z.page),
            boites,
        }
    }

    /// La forme JSON de l'analyse, pour l'écran : zones avec leur texte, détections avec positions
    /// UTF-16 et boîtes. ATTENTION : données personnelles en clair. Ne pas écrire sur le disque.
    pub fn vue(&self) -> AnalyseVue {
        AnalyseVue {
            chemin: self.chemin.display().to_string(),
            format: self.format,
            pages: self.pages,
            zones: self
                .zones
                .iter()
                .map(|z| ZoneVue {
                    zone: z.clone(),
                    libelle: z.genre.libelle().to_string(),
                    bloque: !z.est_lue(),
                    raison: z.etat.raison().map(|r| r.to_string()),
                })
                .collect(),
            detections: self.detections.iter().enumerate().map(|(i, d)| self.vue_de(i, d)).collect(),
            a_verifier: self.a_verifier.iter().enumerate().map(|(i, d)| self.vue_de(i, d)).collect(),
            avertissements: self.avertissements.clone(),
            durees: self.durees,
        }
    }

    /// Crée une détection manuelle sur `texte[debut..fin]` d'une zone lue. Positions en octets.
    /// Erreur si la zone n'existe pas, n'est pas lue, ou si l'intervalle sort du texte.
    pub fn detection_manuelle(&self, zone: &IdZone, debut: usize, fin: usize, categorie: Categorie) -> Resultat<Detection> {
        let z = self
            .zone(zone)
            .ok_or_else(|| Erreur::demande(format!("la zone « {zone} » n'existe pas dans ce document")))?;
        if !z.est_lue() {
            return Err(Erreur::demande(format!("la zone « {zone} » n'est pas lue : aucune détection n'y est possible")));
        }
        if debut >= fin {
            return Err(Erreur::demande("la sélection est vide"));
        }
        Detection::dans_zone(z, debut, fin, categorie, Source::Manuelle, 1.0, "ajout_manuel")
    }

    /// Comme [`Analyse::detection_manuelle`], avec des positions en unités UTF-16 (sélection dans l'interface).
    pub fn detection_manuelle_utf16(&self, zone: &IdZone, debut: usize, fin: usize, categorie: Categorie) -> Resultat<Detection> {
        let z = self
            .zone(zone)
            .ok_or_else(|| Erreur::demande(format!("la zone « {zone} » n'existe pas dans ce document")))?;
        let i: Intervalle = IntervalleUtf16 { debut, fin }.vers_octets(&z.texte)?;
        self.detection_manuelle(zone, i.debut, i.fin, categorie)
    }
}

/// Un mot placé sur une page de PDF. Positions en octets dans le texte de la zone.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MotVue {
    pub zone: IdZone,
    pub debut: usize,
    pub fin: usize,
    pub page: u32,
    pub quad: Quad,
}

/// Les places d'une boîte à l'écran. Image d'un PDF : une place par endroit où l'image est dessinée.
fn places_de(z: &Zone, b: &noyau::BoiteTexte) -> Vec<BoiteVue> {
    let vue = |repere: Repere, quad: Quad| BoiteVue { page: b.page, repere, quad, englobante: quad.englobante() };
    if b.repere != Repere::Pixels || z.poses.is_empty() {
        return vec![vue(b.repere, b.quad)];
    }
    let place = |m: &[f64; 6], (x, y): (f64, f64)| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
    z.poses
        .iter()
        .map(|m| vue(Repere::PointsPdf, Quad::nouveau(b.quad.coins().map(|c| place(m, c)))))
        .collect()
}

/// Une valeur ajoutée par l'utilisateur, sans position : elle est cherchée dans tout le document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ajout {
    pub valeur: String,
    /// Catégorie du jeton. Défaut : `AUTRE`.
    #[serde(default = "categorie_autre")]
    pub categorie: Categorie,
}

fn categorie_autre() -> Categorie {
    Categorie::Autre
}

/// Les choix de l'utilisateur après la revue : ce que [`Moteur::produire`] retire.
///
/// JSON : `{"detections":[...],"ajouts":[{"valeur":"...","categorie":"AUTRE"}],"paves":[...],"actions":[{"zone":"...","action":"retirer"}]}`.
/// Chaque champ absent est vide.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Selection {
    /// Les détections retenues : celles de l'analyse que l'utilisateur garde cochées, et ses ajouts
    /// à une position ([`Analyse::detection_manuelle`]). Chaque valeur est aussi cherchée dans tout le document.
    pub detections: Vec<Detection>,
    /// Valeurs ajoutées sans position, cherchées dans tout le document.
    pub ajouts: Vec<Ajout>,
    /// Pavés dessinés sur une page ou sur une image.
    pub paves: Vec<PaveDemande>,
    /// Actions sur les zones non lues : retirer ou couvrir.
    pub actions: Vec<ActionSurZone>,
}

impl Selection {
    /// Tout ce que l'analyse propose, sans action ni ajout.
    pub fn tout(analyse: &Analyse) -> Selection {
        Selection {
            detections: analyse.detections.clone(),
            ..Selection::default()
        }
    }

    /// Décoche une détection (même zone, mêmes positions). Rend vrai si elle était cochée.
    /// ATTENTION : si la même valeur reste cochée ailleurs, elle est quand même retirée partout.
    pub fn decocher(&mut self, detection: &Detection) -> bool {
        let avant = self.detections.len();
        self.detections
            .retain(|d| !(d.zone == detection.zone && d.debut == detection.debut && d.fin == detection.fin));
        avant != self.detections.len()
    }

    /// Décoche toutes les détections d'une valeur (même catégorie, même valeur pliée), et l'ajout de même valeur.
    /// Rend le nombre de détections décochées.
    pub fn decocher_valeur(&mut self, categorie: Categorie, valeur: &str) -> usize {
        let cle = cle_valeur(valeur);
        let avant = self.detections.len();
        self.detections.retain(|d| !(d.categorie == categorie && cle_valeur(&d.valeur) == cle));
        self.ajouts.retain(|a| !(a.categorie == categorie && cle_valeur(&a.valeur) == cle));
        avant - self.detections.len()
    }

    /// Ajoute une détection (ajout manuel à une position, ou numéro « à vérifier » que l'utilisateur retient).
    /// Une détection déjà présente au même endroit n'est pas ajoutée deux fois.
    pub fn ajouter_detection(&mut self, detection: Detection) -> bool {
        let presente = self
            .detections
            .iter()
            .any(|d| d.zone == detection.zone && d.debut == detection.debut && d.fin == detection.fin);
        if !presente {
            self.detections.push(detection);
        }
        !presente
    }

    /// Ajoute une valeur à chercher dans tout le document. Une valeur vide, ou déjà présente, n'est pas ajoutée.
    pub fn ajouter_valeur(&mut self, valeur: &str, categorie: Categorie) -> bool {
        let valeur = valeur.trim();
        let cle = cle_valeur(valeur);
        if valeur.is_empty() || self.ajouts.iter().any(|a| a.categorie == categorie && cle_valeur(&a.valeur) == cle) {
            return false;
        }
        self.ajouts.push(Ajout {
            valeur: valeur.to_string(),
            categorie,
        });
        true
    }

    /// Demande une action sur une zone non lue. Remplace l'action déjà demandée sur cette zone.
    pub fn agir_sur_zone(&mut self, zone: &IdZone, action: ActionZone) {
        self.actions.retain(|a| &a.zone != zone);
        self.actions.push(ActionSurZone { zone: zone.clone(), action });
    }
}

/// Un document après caviardage et contrôle.
#[derive(Clone, Debug, PartialEq)]
pub struct DocumentTraite {
    /// Rapport avec la décision d'export. `rapport.sortie` vaut `None` avant [`exporter`].
    /// Pour l'écrire ou l'envoyer hors du programme : `rapport.sans_valeurs()`.
    pub rapport: RapportDocument,
    /// Octets du fichier caviardé. La vue « après » de l'appli affiche ces octets, jamais un calque.
    /// Ces octets existent même si le document est bloqué : seul [`exporter`] écrit sur le disque.
    pub octets: Vec<u8>,
    /// Table jeton → valeur. Données personnelles en clair : ne pas l'écrire par défaut.
    pub table: TableJetons,
    pub durees: Durees,
}

/// Le lecteur OCR du produit : Tesseract lié en statique, modèle français dans le binaire.
/// Erreur si le binaire est compilé sans la fonction Cargo `tesseract`.
pub fn lecteur_ocr_du_produit() -> Resultat<Box<dyn LecteurOcr>> {
    Ok(Box::new(ocr::Tesseract::nouveau(OptionsOcr::default())?))
}

/// Nombre de pages d'un PDF. Pour les vues de l'appli.
pub fn nombre_de_pages(octets: &[u8]) -> Resultat<u32> {
    pdf::nombre_de_pages(octets)
}

/// Rend une page d'un PDF en image PNG. `page` commence à 1. `dpi` : 100 à 150 suffit pour l'écran.
/// Sert aux vues AVANT (octets d'entrée) et APRÈS (`DocumentTraite::octets`) de l'appli.
/// Un DOCX n'est pas mis en page par l'outil : sa vue est le texte de ses zones ([`Moteur::zones_de`]).
pub fn rendre_page_png(octets: &[u8], page: u32, dpi: f32) -> Resultat<Vec<u8>> {
    let image = pdf::rendre_page(octets, page, dpi)?;
    let mut png = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| Erreur::interne(format!("encodage PNG de la page {page} en échec ({e})")))?;
    Ok(png.into_inner())
}

/// Le moteur. Le détecteur et le lecteur OCR sont créés une fois pour toute la file.
pub struct Moteur {
    detecteur: Detecteur,
    ocr: Option<Box<dyn LecteurOcr>>,
    reglages: Reglages,
}

impl Moteur {
    /// `ocr` vaut `None` : chaque image et chaque scan devient une zone illisible, et le contrôle par
    /// rendu ne tourne pas. L'export est alors toujours bloqué.
    ///
    /// Les catégories et les termes de départ sont ceux du détecteur (`OptionsDetection`).
    pub fn nouveau(detecteur: Detecteur, ocr: Option<Box<dyn LecteurOcr>>, options: OptionsCaviardage) -> Moteur {
        let reglages = Reglages {
            categories: detecteur.options().categories.clone(),
            termes: detecteur.options().termes.clone(),
            caviardage: options,
        };
        Moteur { detecteur, ocr, reglages }
    }

    /// Comme [`Moteur::nouveau`], avec les réglages par défaut du moteur donnés en entier.
    pub fn avec_reglages(detecteur: Detecteur, ocr: Option<Box<dyn LecteurOcr>>, reglages: Reglages) -> Moteur {
        Moteur { detecteur, ocr, reglages }
    }

    pub fn detecteur(&self) -> &Detecteur {
        &self.detecteur
    }

    /// Les réglages par défaut du moteur : ceux de [`Moteur::analyser`] et de [`Moteur::traiter`].
    pub fn reglages(&self) -> &Reglages {
        &self.reglages
    }

    pub fn reglages_mut(&mut self) -> &mut Reglages {
        &mut self.reglages
    }

    /// Nom du lecteur OCR, s'il y en a un.
    pub fn nom_ocr(&self) -> Option<&str> {
        self.ocr.as_deref().map(|o| o.nom())
    }

    fn ocr(&self) -> Option<&dyn LecteurOcr> {
        self.ocr.as_deref()
    }

    /// Extrait les zones d'un fichier donné par ses octets, sans détection.
    /// Sert à la vue « après » d'un DOCX : le texte des zones de `DocumentTraite::octets`.
    pub fn zones_de(&self, octets: &[u8], format: FormatDocument) -> Resultat<Vec<Zone>> {
        match format {
            FormatDocument::Pdf => pdf::extraire_zones(octets, self.ocr()),
            FormatDocument::Docx => docx::extraire_zones(octets, self.ocr()),
        }
    }

    /// Lit le fichier et extrait ses zones, sans détection.
    fn lire(&self, chemin: &Path) -> Resultat<Analyse> {
        let octets = std::fs::read(chemin).map_err(|e| Erreur::fichier(chemin, e))?;
        self.lire_octets(chemin, octets)
    }

    fn lire_octets(&self, chemin: &Path, octets: Vec<u8>) -> Resultat<Analyse> {
        let debut = Instant::now();
        let format = FormatDocument::depuis_chemin(chemin)?;
        if FormatDocument::depuis_octets(&octets) != Some(format) {
            return Err(Erreur::illisible(format!("le contenu du fichier n'est pas celui d'un .{}", format.extension())));
        }
        let zones = self.zones_de(&octets, format)?;
        let mut avertissements = Vec::new();
        let mut pages = None;
        if format == FormatDocument::Pdf {
            pages = pdf::nombre_de_pages(&octets).ok();
            let signes = pdf::signes_de_dommage(&octets)?;
            if !signes.is_empty() {
                avertissements.push(format!(
                    "{AVERTISSEMENT_PDF_ABIME} ({}). Une partie du texte est peut-être perdue : comparez la sortie avec l'original.",
                    signes.join(" ; ")
                ));
            }
        }
        Ok(Analyse {
            chemin: chemin.to_path_buf(),
            format,
            octets,
            pages,
            zones,
            detections: Vec::new(),
            a_verifier: Vec::new(),
            avertissements,
            durees: Durees {
                extraction: debut.elapsed().as_secs_f64(),
                ..Durees::default()
            },
        })
    }

    fn detecter(&self, mut analyse: Analyse, reglages: &Reglages) -> Resultat<Analyse> {
        let debut = Instant::now();
        let resultat = self.detecteur.analyser_zones_avec(&analyse.zones, &reglages.categories, &reglages.termes)?;
        for d in resultat.detections.iter().chain(&resultat.a_verifier) {
            match analyse.zone(&d.zone) {
                Some(z) => d.verifier(z)?,
                None => return Err(Erreur::interne(format!("une détection vise la zone inconnue « {} »", d.zone))),
            }
        }
        analyse.detections = resultat.detections;
        analyse.a_verifier = resultat.a_verifier;
        analyse.durees.detection = debut.elapsed().as_secs_f64();
        Ok(analyse)
    }

    /// TEMPS 1. Lit le fichier, extrait les zones (`pdf` ou `docx`, OCR compris), détecte et propage,
    /// avec les réglages par défaut du moteur.
    ///
    /// Une zone non lue n'a pas de détection : elle bloque l'export tant qu'elle n'a pas d'action.
    pub fn analyser(&self, chemin: &Path) -> Resultat<Analyse> {
        self.analyser_avec(chemin, &self.reglages)
    }

    /// Comme [`Moteur::analyser`], avec les réglages donnés (catégories cochées, termes).
    /// Le modèle reste chargé : l'appli appelle cette fonction à chaque changement de réglage.
    pub fn analyser_avec(&self, chemin: &Path, reglages: &Reglages) -> Resultat<Analyse> {
        self.detecter(self.lire(chemin)?, reglages)
    }

    /// Comme [`Moteur::analyser_avec`], pour un fichier donné par ses octets (glisser-déposer sans chemin).
    /// `nom` donne le format par son extension ; il sert aussi de nom dans le rapport.
    pub fn analyser_octets(&self, nom: &Path, octets: Vec<u8>, reglages: &Reglages) -> Resultat<Analyse> {
        self.detecter(self.lire_octets(nom, octets)?, reglages)
    }

    /// Refait la détection d'une analyse avec d'autres réglages, sans relire le fichier ni refaire l'OCR.
    pub fn redetecter(&self, analyse: &Analyse, reglages: &Reglages) -> Resultat<Analyse> {
        self.detecter(analyse.clone(), reglages)
    }

    /// Demande par défaut : toutes les détections de l'analyse, réglages du moteur.
    pub fn demande_par_defaut(&self, analyse: &Analyse, table: &mut TableJetons) -> Resultat<DemandeCaviardage> {
        self.demande(analyse, &Selection::tout(analyse), &self.reglages, table)
    }

    /// Construit la demande de caviardage d'une sélection.
    ///
    /// - Chaque détection retenue est retirée à sa position. Deux détections qui se chevauchent :
    ///   la plus forte reste (un ajout manuel gagne).
    /// - Chaque valeur retenue, chaque ajout et chaque terme à caviarder des réglages sont aussi
    ///   cherchés dans TOUTES les zones du document (métadonnées, propriétés, images comprises).
    ///
    /// Erreur `DemandeInvalide` ou `Position` si une détection ne tombe pas dans une zone lue du document.
    pub fn demande(&self, analyse: &Analyse, selection: &Selection, reglages: &Reglages, table: &mut TableJetons) -> Resultat<DemandeCaviardage> {
        for d in &selection.detections {
            let z = analyse
                .zone(&d.zone)
                .ok_or_else(|| Erreur::demande(format!("une détection vise la zone « {} », absente de ce document", d.zone)))?;
            if !z.est_lue() {
                return Err(Erreur::demande(format!("une détection vise la zone « {} », qui n'est pas lue", d.zone)));
            }
            d.verifier(z)?;
        }
        let gardees = noyau::retirer_chevauchements(selection.detections.clone());
        let mut demande = DemandeCaviardage::depuis_detections(&gardees, table);
        // Une détection écartée pour chevauchement garde sa valeur : elle est cherchée dans tout le document.
        for d in selection.detections.iter().filter(|d| !gardees.contains(d)) {
            demande.ajouter_valeur(ValeurACaviarder::nouvelle(d.categorie, d.valeur.clone()), table);
        }
        for a in &selection.ajouts {
            if !a.valeur.trim().is_empty() {
                demande.ajouter_valeur(valeur_de_l_utilisateur(a.categorie, &a.valeur), table);
            }
        }
        for t in &reglages.termes.a_caviarder {
            if !t.trim().is_empty() {
                demande.ajouter_valeur(valeur_de_l_utilisateur(Categorie::Autre, t), table);
            }
        }
        demande.paves = selection.paves.clone();
        demande.actions = selection.actions.clone();
        demande.options = reglages.caviardage.clone();
        Ok(demande)
    }

    /// TEMPS 2, à partir du fichier. Relit le fichier, refait l'extraction (OCR compris, sans détection),
    /// puis fait comme [`Moteur::produire_analyse`].
    ///
    /// Les identifiants de zone sont stables : les détections de [`Moteur::analyser`] restent valables.
    /// Erreur si le fichier a changé depuis l'analyse (une détection ne retrouve pas son texte).
    /// Si l'appli garde l'[`Analyse`] en mémoire, [`Moteur::produire_analyse`] évite ce second OCR.
    pub fn produire(&self, chemin: &Path, selection: &Selection, reglages: &Reglages) -> Resultat<DocumentTraite> {
        let analyse = self.lire(chemin)?;
        self.produire_analyse(&analyse, selection, reglages)
    }

    /// TEMPS 2, à partir d'une analyse gardée en mémoire. Caviarde ce que la sélection retient,
    /// contrôle la sortie, construit le rapport et la décision d'export. N'écrit aucun fichier.
    ///
    /// - `selection.detections` : détections retenues (décocher = ne pas la rendre ; ajouter = en rendre une de plus).
    /// - `reglages.termes.a_caviarder` : cherchés dans tout le document, même hors des zones lues.
    /// - Le contrôle cherche toutes ces valeurs dans le fichier écrit. Une fuite bloque l'export.
    pub fn produire_analyse(&self, analyse: &Analyse, selection: &Selection, reglages: &Reglages) -> Resultat<DocumentTraite> {
        let mut table = TableJetons::nouvelle();
        let demande = self.demande(analyse, selection, reglages, &mut table)?;
        self.caviarder(analyse, &demande, table)
    }

    /// Caviarde, contrôle la sortie, construit le rapport et la décision. N'écrit aucun fichier.
    /// Fonction de bas niveau : [`Moteur::produire_analyse`] construit la demande et appelle celle-ci.
    pub fn caviarder(&self, analyse: &Analyse, demande: &DemandeCaviardage, table: TableJetons) -> Resultat<DocumentTraite> {
        let debut = Instant::now();
        let sortie = match analyse.format {
            FormatDocument::Pdf => pdf::caviarder(&analyse.octets, demande, self.ocr())?,
            FormatDocument::Docx => docx::caviarder(&analyse.octets, demande, self.ocr())?,
        };
        let mut durees = analyse.durees;
        durees.caviardage = debut.elapsed().as_secs_f64();
        let debut = Instant::now();
        // Valeurs qui ne doivent plus être lisibles : celles de la demande, et le texte exact de chaque détection.
        let mut valeurs: Vec<ValeurACaviarder> = demande.toutes_les_valeurs();
        for d in &demande.detections {
            if !valeurs.iter().any(|v| v.formes().any(|f| f == d.valeur)) {
                valeurs.push(ValeurACaviarder::nouvelle(d.categorie, d.valeur.clone()));
            }
        }
        // Contrôle indépendant : fouille des octets, rendu de chaque page puis OCR, inventaire.
        let mut controle = match controle::controler(&sortie.octets, analyse.format, &valeurs, self.ocr()) {
            Ok(c) => c,
            Err(e) => ResultatControle {
                parties_non_lues: vec![PartieNonLue {
                    partie: "fichier de sortie".to_string(),
                    raison: format!("le contrôle n'a pas pu le relire ({e})"),
                }],
                ..ResultatControle::default()
            },
        };
        // Zones d'entrée qui bloquent déjà : non lues, sans action appliquée. Le rapport les nomme une seule fois.
        let deja_bloquantes: Vec<&Zone> = analyse
            .zones
            .iter()
            .filter(|z| !z.est_lue() && !sortie.actions_appliquees.iter().any(|a| a.zone == z.id))
            .collect();
        let deja = |texte: &str| {
            deja_bloquantes
                .iter()
                .any(|z| texte == z.id.as_str() || texte.starts_with(&format!("zone {} (", z.id)))
        };
        // Une partie recopiée sans être lue bloque.
        for p in &sortie.parties_non_traitees {
            if !deja(p) && !controle.parties_non_lues.iter().any(|x| &x.partie == p) {
                controle.parties_non_lues.push(PartieNonLue {
                    partie: p.clone(),
                    raison: "recopiée dans la sortie sans avoir été lue".to_string(),
                });
            }
        }
        durees.controle = debut.elapsed().as_secs_f64();
        let mut rapport = RapportDocument::construire(
            analyse.chemin.display().to_string(),
            analyse.format,
            &analyse.zones,
            demande.detections.clone(),
            Some(&sortie),
            Some(controle),
        );
        rapport.a_verifier = analyse.a_verifier.clone();
        rapport.avertissements.extend(self.avertissements(analyse, demande));
        Ok(DocumentTraite {
            rapport,
            octets: sortie.octets,
            table,
            durees,
        })
    }

    /// Avertissements du moteur, en français simple. Aucune donnée personnelle.
    fn avertissements(&self, analyse: &Analyse, demande: &DemandeCaviardage) -> Vec<String> {
        let mut a = analyse.avertissements.clone();
        if !analyse.a_verifier.is_empty() {
            a.push(format!(
                "{AVERTISSEMENT_A_VERIFIER} : {} numéro(s) ressemblent à un numéro de sécurité sociale, mais leur clé est fausse. L'outil ne les a PAS retirés. Regardez-les (zones : {}).",
                analyse.a_verifier.len(),
                zones_de_detections(&analyse.a_verifier)
            ));
        }
        if self.detecteur.nom_du_modele().is_none() {
            a.push("Détection par les règles seules, sans modèle : les noms sans civilité et les sociétés ne sont pas trouvés.".to_string());
        }
        if analyse.zones.iter().any(|z| z.est_lue() && z.origine == OrigineTexte::Ocr) {
            a.push("Une partie du texte est lue par OCR. L'OCR peut manquer un mot : regardez chaque image et chaque page scannée de la sortie.".to_string());
        }
        for z in &analyse.zones {
            let sans_action = demande.action_pour(&z.id).is_none();
            if z.genre == GenreZone::Image && z.est_lue() && z.texte.trim().is_empty() && sans_action {
                a.push(format!(
                    "Image « {} » : l'OCR ne lit aucun mot. L'outil ne peut pas dire qu'elle est sans texte : regardez-la, ou couvrez-la.",
                    z.id
                ));
            }
        }
        a.push("L'outil ne trouve pas toutes les données personnelles. Une personne doit relire le document de sortie.".to_string());
        a
    }

    /// Chaîne entière sans revue : analyser, tout retenir, actions, caviarder, contrôler. Pour la `cli`.
    ///
    /// `actions` lève le blocage de zones non lues. Une action sur une zone absente de ce
    /// document est une erreur `DemandeInvalide` de la crate de format.
    pub fn traiter(&self, chemin: &Path, actions: &[ActionSurZone]) -> Resultat<DocumentTraite> {
        let analyse = self.analyser(chemin)?;
        self.traiter_analyse(&analyse, actions)
    }

    /// Comme [`Moteur::traiter`], à partir d'une analyse déjà faite.
    pub fn traiter_analyse(&self, analyse: &Analyse, actions: &[ActionSurZone]) -> Resultat<DocumentTraite> {
        let mut selection = Selection::tout(analyse);
        selection.actions = actions.to_vec();
        self.produire_analyse(analyse, &selection, &self.reglages)
    }

    /// Chaîne sans détection : les valeurs viennent d'une liste (vérité terrain, liste de l'utilisateur).
    /// C'est la mesure « avec la liste de verite.json » de l'étape 2 du plan.
    pub fn traiter_avec_valeurs(&self, chemin: &Path, valeurs: Vec<ValeurACaviarder>, actions: &[ActionSurZone]) -> Resultat<DocumentTraite> {
        let analyse = self.lire(chemin)?;
        let mut table = TableJetons::nouvelle();
        let mut demande = DemandeCaviardage::depuis_valeurs(valeurs, &mut table);
        demande.options = self.reglages.caviardage.clone();
        demande.actions = actions.to_vec();
        self.caviarder(&analyse, &demande, table)
    }
}

/// Valeur donnée par l'utilisateur (terme à caviarder, ajout sans position), avec ses écritures collées.
///
/// Un terme de 2 à 4 mots est aussi cherché avec un point, un tiret bas ou un trait d'union entre
/// ses mots : « Jean Dupont » couvre « jean.dupont », « Jean_Dupont » et « jean-dupont » (nom d'un
/// dossier, adresse, nom de fichier). Règle générale, sans liste : l'utilisateur a demandé ce terme.
pub fn valeur_de_l_utilisateur(categorie: Categorie, terme: &str) -> ValeurACaviarder {
    let mots: Vec<&str> = terme.split_whitespace().collect();
    let valeur = ValeurACaviarder::nouvelle(categorie, mots.join(" "));
    if (2..=4).contains(&mots.len()) {
        valeur.avec_variantes([".", "_", "-"].iter().map(|s| mots.join(s)))
    } else {
        valeur
    }
}

/// Début de l'avertissement d'un PDF abîmé puis réparé à la lecture. La `cli` le recopie dans son résumé.
pub const AVERTISSEMENT_PDF_ABIME: &str = "PDF abîmé, réparé à la lecture";

/// Début de l'avertissement des numéros à vérifier. La `cli` le recopie dans son résumé.
pub const AVERTISSEMENT_A_VERIFIER: &str = "À vérifier";

fn zones_de_detections(detections: &[Detection]) -> String {
    let mut zones: Vec<&str> = Vec::new();
    for d in detections {
        if !zones.contains(&d.zone.as_str()) {
            zones.push(d.zone.as_str());
        }
    }
    zones.join(", ")
}

/// Actions qui lèvent tous les blocages de zone d'une analyse, avec la même action partout.
/// `Couvrir` n'existe pas pour un objet incorporé : la crate de format le refuse.
pub fn actions_sur_zones_non_lues(analyse: &Analyse, action: ActionZone) -> Vec<ActionSurZone> {
    analyse.zones_non_lues().map(|z| ActionSurZone { zone: z.id.clone(), action }).collect()
}

/// Écrit le fichier caviardé dans `dossier`. `facture.pdf` devient `facture.anonymise.pdf`.
///
/// - Erreur [`noyau::Erreur::Export`] si le rapport est bloqué : AUCUN fichier n'est écrit.
/// - N'écrase jamais : si le nom existe, ajoute le suffixe `-2`, `-3`... (`facture.anonymise-2.pdf`).
/// - `dossier` peut être le dossier du fichier d'entrée : le nom de la sortie est toujours différent.
/// - Remplit `rapport.sortie` et rend le chemin écrit.
pub fn exporter(document: &mut DocumentTraite, dossier: &Path) -> Resultat<PathBuf> {
    if document.rapport.est_bloque() {
        return Err(Erreur::export(format!(
            "le document « {} » est bloqué ({} raison(s)) : aucun fichier n'est écrit",
            document.rapport.entree,
            document.rapport.decision.raisons().len()
        )));
    }
    let nom = Path::new(&document.rapport.entree)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| format!("document.{}", document.rapport.format.extension()));
    std::fs::create_dir_all(dossier).map_err(|e| Erreur::fichier(dossier, e))?;
    let chemin = ecrire_sans_ecraser(dossier, &nom_de_sortie(&nom), &document.octets)?;
    document.rapport.sortie = Some(chemin.display().to_string());
    Ok(chemin)
}

/// Écrit `octets` dans `dossier/nom`. Si le nom existe, essaie `nom-2`, `nom-3`... avant l'extension.
/// N'écrase jamais un fichier : l'ouverture se fait avec `create_new`.
pub fn ecrire_sans_ecraser(dossier: &Path, nom: &str, octets: &[u8]) -> Resultat<PathBuf> {
    let (base, extension) = match nom.rsplit_once('.') {
        Some((b, e)) if !b.is_empty() => (b.to_string(), format!(".{e}")),
        _ => (nom.to_string(), String::new()),
    };
    for rang in 1..=9999u32 {
        let candidat = if rang == 1 {
            dossier.join(nom)
        } else {
            dossier.join(format!("{base}-{rang}{extension}"))
        };
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&candidat) {
            Ok(mut f) => {
                f.write_all(octets).and_then(|_| f.flush()).map_err(|e| Erreur::fichier(&candidat, e))?;
                return Ok(candidat);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Erreur::fichier(&candidat, e)),
        }
    }
    Err(Erreur::export(format!("trop de fichiers nommés « {nom} » dans « {} »", dossier.display())))
}
