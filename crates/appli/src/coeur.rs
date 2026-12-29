//! Cœur de l'appli, sans fenêtre : file de documents, réglages, tâches de fond, export.
//!
//! Règles :
//! - UN seul fil de travail possède le moteur. Le modèle est chargé une seule fois.
//! - Les fonctions publiques ne font aucun calcul long : elles changent l'état et posent une tâche.
//!   L'interface n'attend jamais le moteur.
//! - L'interface ne donne jamais de chemin. Elle donne un identifiant de document.
//! - La vue « après » est le fichier produit par le moteur. Si le document n'est pas bloqué, ce
//!   fichier est écrit dans le dossier temporaire de l'appli, puis relu pour l'aperçu.
//!   Un document bloqué n'est jamais écrit sur le disque : son aperçu vient de la mémoire.
//! - L'export passe par `moteur::exporter` : il refuse un document bloqué et n'écrase aucun fichier.

use moteur::{cle_de_groupe, Analyse, AnalyseVue, DetectionVue, MotVue, DocumentTraite, Durees, Moteur, Profil, Reglages, Selection};
use noyau::{ActionSurZone, ActionZone, Boite, Categorie, Detection, Erreur, FormatDocument, GenreZone, IdZone, PaveDemande, RaisonBlocage, Repere};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Taille maximale d'un document : 200 Mo.
pub const TAILLE_MAX: u64 = 200 * 1024 * 1024;
/// Nombre maximal de documents dans la file.
pub const FICHIERS_MAX: usize = 5000;
/// Rappel affiché en permanence. L'appli n'écrit jamais « 100 % anonymisé ».
pub const RAPPEL: &str = "Relisez chaque document : l'outil ne trouve pas tout.";

/// État d'un document dans la file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EtatDoc {
    EnAttente,
    Analyse,
    ARelire,
    Exporte,
    Bloque,
    Erreur,
}

/// Une ligne de la file, pour l'interface. Aucun chemin complet : un nom et un chemin relatif.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DocVue {
    pub id: u32,
    pub nom: String,
    /// Chemin relatif au dossier importé (égal au nom pour un fichier isolé).
    pub relatif: String,
    pub format: FormatDocument,
    pub taille: u64,
    pub etat: EtatDoc,
    pub message: Option<String>,
    /// Vrai si une tâche travaille ou attend pour ce document.
    pub occupe: bool,
    /// Change à chaque nouvelle analyse et à chaque changement de choix.
    pub revision: u64,
    /// Révision de l'aperçu prêt. `None` : pas encore d'aperçu.
    pub revision_apercu: Option<u64>,
    /// Détections retenues, et détections proposées.
    pub retenues: usize,
    pub proposees: usize,
    /// Nombre de raisons de blocage.
    pub raisons: usize,
    /// Nom du fichier exporté, s'il y en a un.
    pub exporte: Option<String>,
}

/// Résultat d'un import (dépôt, dialogue).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct BilanAjout {
    pub origine: String,
    pub ajoutes: usize,
    pub doublons: usize,
    pub ignores: usize,
    /// Les premières raisons d'un fichier ignoré (10 au plus), nom du fichier seulement.
    pub details: Vec<String>,
    pub erreurs: Vec<String>,
    pub tronque: bool,
}

/// État du moteur.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "etat", rename_all = "snake_case")]
pub enum EtatMoteur {
    /// Le modèle se charge.
    Chargement,
    /// Le moteur est prêt. `modele` vaut `None` en règles seules.
    Pret { modele: Option<String>, ocr: Option<String>, source: Option<String>, avertissement: Option<String> },
    /// Le modèle est introuvable ou ne se charge pas. L'appli attend le choix de l'utilisateur.
    ModeleAbsent { raison: String },
}

/// Une catégorie, pour sa case à cocher.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CategorieVue {
    pub categorie: Categorie,
    pub libelle: String,
    pub cochee: bool,
    /// Vrai si la catégorie est cochée dans le profil « Masquage ».
    pub masquage: bool,
}

/// Tout ce qui ne dépend pas d'un document.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct General {
    pub moteur: EtatMoteur,
    /// Profil dont les catégories cochées sont la copie exacte. `None` : choix personnalisé.
    pub profil: Option<Profil>,
    pub categories: Vec<CategorieVue>,
    pub termes_a_caviarder: Vec<String>,
    pub termes_a_garder: Vec<String>,
    /// Dossier de sortie choisi, pour l'affichage.
    pub dossier_sortie: Option<String>,
    pub rappel: &'static str,
    pub docs: Vec<DocVue>,
}

/// Une raison de blocage, avec les actions possibles.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RaisonVue {
    pub message: String,
    /// Zone en cause, si la raison est une zone non lue.
    pub zone: Option<String>,
    /// Actions possibles sur cette zone.
    pub actions: Vec<ActionZone>,
}

/// Le résultat du caviardage et du contrôle, pour l'interface.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProduitVue {
    pub revision: u64,
    pub bloque: bool,
    pub raisons: Vec<RaisonVue>,
    pub avertissements: Vec<String>,
    pub remplacements: usize,
    pub pages_relues: u32,
    pub images_relues: u32,
    pub durees: Durees,
    /// Vrai si l'aperçu est un fichier du dossier temporaire. Faux : document bloqué, aperçu en mémoire.
    pub sur_disque: bool,
}

/// Tout ce que l'interface sait d'un document.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DocDetail {
    pub doc: DocVue,
    /// Détections avec positions et boîtes. Le texte des zones n'est pas envoyé.
    pub analyse: Option<AnalyseVue>,
    /// Clés de groupe des valeurs décochées.
    pub decochees: Vec<String>,
    /// Rangs des numéros « à vérifier » que l'utilisateur retient.
    pub verifier_retenus: Vec<usize>,
    /// Passages choisis à la main dans le document. Leur clé sert à les annuler.
    pub manuels: Vec<DetectionVue>,
    /// Rectangles dessinés à la main sur un PDF.
    pub rectangles: Vec<Rectangle>,
    pub actions: Vec<ActionSurZone>,
    pub produit: Option<ProduitVue>,
}

/// Ce que le cœur dit à l'interface.
#[derive(Clone, Debug)]
pub enum Evenement {
    /// Un document a changé.
    Document(DocVue),
    /// La file a changé (import, retrait).
    File(BilanAjout),
    /// Le moteur, les réglages ou le dossier de sortie ont changé.
    General,
}

pub type Diffuseur = Arc<dyn Fn(Evenement) + Send + Sync>;

/// Un passage choisi à l'écran : positions en octets, données par [`Coeur::mots`].
#[derive(Clone, Debug, Deserialize)]
pub struct Passage {
    pub zone: String,
    pub debut: usize,
    pub fin: usize,
}

/// Un rectangle dessiné sur une page de PDF, en points de la page.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Rectangle {
    pub numero: u32,
    pub page: u32,
    pub boite: Boite,
}

/// Ajoute des passages sans doublon. Rend vrai si la liste change.
fn ajouter_manuels(d: &mut Doc, nouveaux: Vec<Detection>) -> bool {
    let avant = d.manuels.len();
    for n in nouveaux {
        if !d.manuels.iter().any(|m| m.zone == n.zone && m.debut == n.debut && m.fin == n.fin) {
            d.manuels.push(n);
        }
    }
    avant != d.manuels.len()
}

struct Produit {
    revision: u64,
    document: DocumentTraite,
    /// Fichier d'aperçu dans le dossier temporaire. `None` si le document est bloqué.
    fichier: Option<PathBuf>,
}

struct Doc {
    id: u32,
    chemin: PathBuf,
    racine: Option<PathBuf>,
    format: FormatDocument,
    taille: u64,
    etat: EtatDoc,
    message: Option<String>,
    analyse: Option<Arc<Analyse>>,
    decochees: BTreeSet<String>,
    verifier_retenus: BTreeSet<usize>,
    /// Passages choisis à la main. Leurs positions restent valables : les zones ne changent pas.
    manuels: Vec<Detection>,
    rectangles: Vec<Rectangle>,
    actions: Vec<ActionSurZone>,
    revision: u64,
    produit: Option<Produit>,
    exporte: Option<PathBuf>,
}

impl Doc {
    fn nom(&self) -> String {
        self.chemin.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
    }

    /// Chemin relatif au dossier importé : l'export garde l'arborescence.
    fn relatif(&self) -> PathBuf {
        self.racine
            .as_ref()
            .and_then(|r| self.chemin.strip_prefix(r).ok())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(self.nom()))
    }

    fn selection(&self) -> Selection {
        let mut s = Selection::default();
        if let Some(a) = &self.analyse {
            for d in &a.detections {
                if !self.decochees.contains(&cle_de_groupe(d.categorie, &d.valeur)) {
                    s.detections.push(d.clone());
                }
            }
            for rang in &self.verifier_retenus {
                if let Some(d) = a.a_verifier.get(*rang) {
                    s.ajouter_detection(d.clone());
                }
            }
        }
        for d in &self.manuels {
            s.ajouter_detection(d.clone());
        }
        s.paves = self
            .rectangles
            .iter()
            .map(|r| PaveDemande { zone: None, page: Some(r.page), repere: Repere::PointsPdf, boite: r.boite })
            .collect();
        s.actions = self.actions.clone();
        s
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tache {
    Analyser(u32),
    Redetecter(u32),
    Produire(u32),
    Exporter(u32, PathBuf),
}

impl Tache {
    fn id(&self) -> u32 {
        match self {
            Tache::Analyser(i) | Tache::Redetecter(i) | Tache::Produire(i) | Tache::Exporter(i, _) => *i,
        }
    }
}

struct Etat {
    docs: Vec<Doc>,
    prochain: u32,
    reglages: Reglages,
    moteur: EtatMoteur,
    sans_modele: bool,
    taches: VecDeque<Tache>,
    en_cours: Option<u32>,
    dossier_sortie: Option<PathBuf>,
    arret: bool,
}

impl Etat {
    fn doc(&mut self, id: u32) -> Option<&mut Doc> {
        self.docs.iter_mut().find(|d| d.id == id)
    }

    fn occupe(&self, id: u32) -> bool {
        self.en_cours == Some(id) || self.taches.iter().any(|t| t.id() == id)
    }

    fn vue(&self, d: &Doc) -> DocVue {
        let proposees = d.analyse.as_ref().map_or(0, |a| a.detections.len()) + d.manuels.len() + d.rectangles.len();
        let retenues = d.analyse.as_ref().map_or(0, |a| {
            a.detections
                .iter()
                .filter(|x| !d.decochees.contains(&cle_de_groupe(x.categorie, &x.valeur)))
                .count()
                + d.verifier_retenus.len()
                + d.manuels.len()
                + d.rectangles.len()
        });
        DocVue {
            id: d.id,
            nom: d.nom(),
            relatif: d.relatif().display().to_string(),
            format: d.format,
            taille: d.taille,
            etat: d.etat,
            message: d.message.clone(),
            occupe: self.occupe(d.id),
            revision: d.revision,
            revision_apercu: d.produit.as_ref().map(|p| p.revision),
            retenues,
            proposees,
            raisons: d.produit.as_ref().map_or(0, |p| p.document.rapport.decision.raisons().len()),
            exporte: d.exporte.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()),
        }
    }

    fn vue_de(&self, id: u32) -> Option<DocVue> {
        self.docs.iter().find(|d| d.id == id).map(|d| self.vue(d))
    }

    /// Pose une tâche. `devant` : avant les autres (action de l'utilisateur sur le document affiché).
    fn poser(&mut self, tache: Tache, devant: bool) {
        if self.taches.contains(&tache) {
            return;
        }
        if devant {
            self.taches.push_front(tache);
        } else {
            self.taches.push_back(tache);
        }
    }
}

struct Interne {
    etat: Mutex<Etat>,
    reveil: Condvar,
    diffuseur: Diffuseur,
    temp: PathBuf,
}

impl Interne {
    fn verrou(&self) -> MutexGuard<'_, Etat> {
        // Un fil qui panique ne doit pas figer l'appli : on reprend l'état tel quel.
        self.etat.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn dire_doc(&self, id: u32) {
        let vue = self.verrou().vue_de(id);
        if let Some(v) = vue {
            (self.diffuseur)(Evenement::Document(v));
        }
    }

    fn dire_general(&self) {
        (self.diffuseur)(Evenement::General);
    }
}

/// Le cœur de l'appli. Se clone : chaque copie parle au même état.
#[derive(Clone)]
pub struct Coeur {
    interne: Arc<Interne>,
}

fn erreur_doc(id: u32) -> String {
    format!("document {id} inconnu")
}

impl Coeur {
    /// `temp` : dossier temporaire de l'appli, propre à ce lancement. Il reçoit les aperçus.
    pub fn nouveau(diffuseur: Diffuseur, temp: PathBuf) -> Coeur {
        Coeur {
            interne: Arc::new(Interne {
                etat: Mutex::new(Etat {
                    docs: Vec::new(),
                    prochain: 0,
                    reglages: Reglages::pour_profil(Profil::Masquage),
                    moteur: EtatMoteur::Chargement,
                    sans_modele: false,
                    taches: VecDeque::new(),
                    en_cours: None,
                    dossier_sortie: None,
                    arret: false,
                }),
                reveil: Condvar::new(),
                diffuseur,
                temp,
            }),
        }
    }

    /// Lance le fil de travail. Il charge le modèle du premier dossier de `candidats` qui existe.
    /// Si aucun modèle ne se charge, l'état passe à `ModeleAbsent` : l'appli ne passe jamais seule en règles seules.
    pub fn demarrer(&self, candidats: Vec<PathBuf>) {
        let interne = self.interne.clone();
        std::thread::Builder::new()
            .name("moteur".to_string())
            .spawn(move || travail::boucle(interne, candidats))
            .expect("le fil de travail ne démarre pas");
    }

    /// Arrête le fil de travail et vide le dossier temporaire.
    pub fn arreter(&self) {
        self.interne.verrou().arret = true;
        self.interne.reveil.notify_all();
        let _ = std::fs::remove_dir_all(&self.interne.temp);
    }

    /// L'utilisateur accepte de travailler sans modèle (règles seules).
    pub fn continuer_sans_modele(&self) {
        self.interne.verrou().sans_modele = true;
        self.interne.reveil.notify_all();
    }

    // ------------------------------------------------------------------ file

    /// Point d'entrée unique des imports : dépôt natif, dialogue de fichiers, dialogue de dossier.
    /// Un dossier est parcouru en entier (`moteur::trier`).
    pub fn ingerer(&self, chemins: Vec<PathBuf>, origine: &str) -> BilanAjout {
        let mut bilan = BilanAjout { origine: origine.to_string(), ..BilanAjout::default() };
        let mut candidats: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
        for c in chemins {
            let c = match std::fs::canonicalize(&c) {
                Ok(c) => c,
                Err(e) => {
                    bilan.erreurs.push(format!("{} : {e}", nom_de(&c)));
                    continue;
                }
            };
            let racine = c.is_dir().then(|| c.clone());
            match moteur::trier(std::slice::from_ref(&c), &[]) {
                Ok(tri) => {
                    for (p, raison) in tri.ignores {
                        bilan.ignores += 1;
                        if bilan.details.len() < 10 {
                            bilan.details.push(format!("{} : {raison}", nom_de(&p)));
                        }
                    }
                    candidats.extend(tri.retenus.into_iter().map(|p| (p, racine.clone())));
                }
                Err(e) => bilan.erreurs.push(format!("{} : {e}", nom_de(&c))),
            }
        }
        let mut ajoutes = Vec::new();
        {
            let mut e = self.interne.verrou();
            for (chemin, racine) in candidats {
                let chemin = chemin.canonicalize().unwrap_or(chemin);
                if e.docs.iter().any(|d| d.chemin == chemin) {
                    bilan.doublons += 1;
                    continue;
                }
                if e.docs.len() >= FICHIERS_MAX {
                    bilan.tronque = true;
                    break;
                }
                let Ok(format) = FormatDocument::depuis_chemin(&chemin) else { continue };
                let taille = std::fs::metadata(&chemin).map(|m| m.len()).unwrap_or(0);
                let (etat, message) = if taille > TAILLE_MAX {
                    (EtatDoc::Erreur, Some("Le fichier fait plus de 200 Mo.".to_string()))
                } else if taille == 0 {
                    (EtatDoc::Erreur, Some("Le fichier est vide.".to_string()))
                } else {
                    (EtatDoc::EnAttente, None)
                };
                e.prochain += 1;
                let id = e.prochain;
                e.docs.push(Doc {
                    id,
                    chemin,
                    racine,
                    format,
                    taille,
                    etat,
                    message,
                    analyse: None,
                    decochees: BTreeSet::new(),
                    verifier_retenus: BTreeSet::new(),
                    manuels: Vec::new(),
                    rectangles: Vec::new(),
                    actions: Vec::new(),
                    revision: 0,
                    produit: None,
                    exporte: None,
                });
                if etat == EtatDoc::EnAttente {
                    e.poser(Tache::Analyser(id), false);
                }
                ajoutes.push(id);
            }
        }
        bilan.ajoutes = ajoutes.len();
        self.interne.reveil.notify_all();
        (self.interne.diffuseur)(Evenement::File(bilan.clone()));
        bilan
    }

    pub fn docs(&self) -> Vec<DocVue> {
        let e = self.interne.verrou();
        e.docs.iter().map(|d| e.vue(d)).collect()
    }

    pub fn general(&self) -> General {
        let e = self.interne.verrou();
        let masquage = moteur::ChoixCategories::depuis_profil(Profil::Masquage);
        General {
            moteur: e.moteur.clone(),
            profil: e.reglages.categories.profil(),
            categories: Categorie::TOUTES
                .iter()
                .map(|c| CategorieVue {
                    categorie: *c,
                    libelle: c.libelle().to_string(),
                    cochee: e.reglages.categories.est_cochee(*c),
                    masquage: masquage.est_cochee(*c),
                })
                .collect(),
            termes_a_caviarder: e.reglages.termes.a_caviarder.clone(),
            termes_a_garder: e.reglages.termes.a_garder.clone(),
            dossier_sortie: e.dossier_sortie.as_ref().map(|d| d.display().to_string()),
            rappel: RAPPEL,
            docs: e.docs.iter().map(|d| e.vue(d)).collect(),
        }
    }

    /// Retire un document de la file. Son aperçu temporaire est effacé. L'original n'est jamais touché.
    pub fn retirer(&self, id: u32) {
        {
            let mut e = self.interne.verrou();
            e.taches.retain(|t| t.id() != id);
            if let Some(d) = e.doc(id) {
                if let Some(f) = d.produit.as_ref().and_then(|p| p.fichier.clone()) {
                    let _ = std::fs::remove_file(f);
                }
            }
            e.docs.retain(|d| d.id != id);
        }
        (self.interne.diffuseur)(Evenement::File(BilanAjout { origine: "retrait".to_string(), ..BilanAjout::default() }));
    }

    pub fn vider(&self) {
        {
            let mut e = self.interne.verrou();
            e.taches.clear();
            for d in &e.docs {
                if let Some(f) = d.produit.as_ref().and_then(|p| p.fichier.clone()) {
                    let _ = std::fs::remove_file(f);
                }
            }
            e.docs.clear();
        }
        (self.interne.diffuseur)(Evenement::File(BilanAjout { origine: "vidage".to_string(), ..BilanAjout::default() }));
    }

    /// Fait passer les tâches d'un document devant les autres, sans changer leur ordre entre elles.
    /// L'appli l'appelle pour le document affiché : il n'attend pas la fin d'une longue file.
    pub fn prioriser(&self, id: u32) {
        self.interne.verrou().taches.make_contiguous().sort_by_key(|t| t.id() != id);
    }

    // ------------------------------------------------------------------ lecture

    pub fn detail(&self, id: u32) -> Result<DocDetail, String> {
        let e = self.interne.verrou();
        let d = e.docs.iter().find(|d| d.id == id).ok_or_else(|| erreur_doc(id))?;
        let analyse = d.analyse.as_ref().map(|a| {
            let mut v = a.vue();
            // L'interface n'a besoin ni du chemin complet ni du texte des zones.
            v.chemin = d.nom();
            for z in &mut v.zones {
                z.zone.texte.clear();
                z.zone.boites.clear();
            }
            v
        });
        let produit = d.produit.as_ref().map(|p| {
            let r = &p.document.rapport;
            ProduitVue {
                revision: p.revision,
                bloque: r.est_bloque(),
                raisons: r.decision.raisons().iter().map(|x| raison_vue(x, d.format)).collect(),
                avertissements: r.avertissements.clone(),
                remplacements: r.remplacements.iter().map(|x| x.nombre).sum(),
                pages_relues: r.controle.as_ref().map_or(0, |c| c.pages_relues),
                images_relues: r.controle.as_ref().map_or(0, |c| c.images_relues),
                durees: p.document.durees,
                sur_disque: p.fichier.is_some(),
            }
        });
        Ok(DocDetail {
            doc: e.vue(d),
            analyse,
            decochees: d.decochees.iter().cloned().collect(),
            verifier_retenus: d.verifier_retenus.iter().copied().collect(),
            manuels: d.analyse.as_ref().map_or_else(Vec::new, |a| d.manuels.iter().enumerate().map(|(i, x)| a.vue_de(i, x)).collect()),
            rectangles: d.rectangles.clone(),
            actions: d.actions.clone(),
            produit,
        })
    }

    /// Octets de l'original, pour la vue « avant ». Après l'analyse : les octets que le moteur a lus.
    pub fn octets_original(&self, id: u32) -> Result<Vec<u8>, String> {
        let chemin = {
            let e = self.interne.verrou();
            let d = e.docs.iter().find(|d| d.id == id).ok_or_else(|| erreur_doc(id))?;
            if let Some(a) = &d.analyse {
                return Ok(a.octets.clone());
            }
            d.chemin.clone()
        };
        let taille = std::fs::metadata(&chemin).map_err(|e| format!("lecture impossible : {e}"))?.len();
        if taille > TAILLE_MAX {
            return Err("Le fichier fait plus de 200 Mo.".to_string());
        }
        std::fs::read(&chemin).map_err(|e| format!("lecture impossible : {e}"))
    }

    /// Octets du fichier PRODUIT PAR LE MOTEUR, pour la vue « après », et sa révision.
    /// Document non bloqué : relu depuis le fichier du dossier temporaire.
    pub fn octets_apercu(&self, id: u32) -> Result<(u64, Vec<u8>), String> {
        let (revision, fichier, memoire) = {
            let e = self.interne.verrou();
            let d = e.docs.iter().find(|d| d.id == id).ok_or_else(|| erreur_doc(id))?;
            let p = d.produit.as_ref().ok_or("L'aperçu n'est pas encore prêt.")?;
            match &p.fichier {
                Some(f) => (p.revision, Some(f.clone()), Vec::new()),
                None => (p.revision, None, p.document.octets.clone()),
            }
        };
        match fichier {
            Some(f) => std::fs::read(&f).map(|o| (revision, o)).map_err(|e| format!("aperçu illisible : {e}")),
            None => Ok((revision, memoire)),
        }
    }

    /// Chemin du fichier d'aperçu d'un document non bloqué. Pour les tests.
    pub fn fichier_apercu(&self, id: u32) -> Option<PathBuf> {
        let e = self.interne.verrou();
        e.docs.iter().find(|d| d.id == id).and_then(|d| d.produit.as_ref()).and_then(|p| p.fichier.clone())
    }

    /// Chemin du fichier exporté. Pour les tests.
    pub fn fichier_exporte(&self, id: u32) -> Option<PathBuf> {
        let e = self.interne.verrou();
        e.docs.iter().find(|d| d.id == id).and_then(|d| d.exporte.clone())
    }

    // ------------------------------------------------------------------ choix sur un document

    /// Change les choix d'un document, puis demande un nouvel aperçu, avant toute autre tâche.
    fn changer(&self, id: u32, f: impl FnOnce(&mut Doc, &Analyse) -> Result<bool, String>) -> Result<(), String> {
        {
            let mut e = self.interne.verrou();
            let d = e.doc(id).ok_or_else(|| erreur_doc(id))?;
            let analyse = d.analyse.clone().ok_or("Le document n'est pas encore analysé.")?;
            if !f(d, &analyse)? {
                return Ok(());
            }
            d.revision += 1;
            d.message = None;
            e.poser(Tache::Produire(id), true);
        }
        self.interne.reveil.notify_all();
        self.interne.dire_doc(id);
        Ok(())
    }

    /// Coche ou décoche une valeur (toutes ses détections). L'outil travaille par valeur.
    pub fn choisir_valeur(&self, id: u32, cle: &str, cochee: bool) -> Result<(), String> {
        self.changer(id, |d, a| {
            if !a.detections.iter().any(|x| cle_de_groupe(x.categorie, &x.valeur) == cle) {
                return Err("Cette valeur n'est pas dans le document.".to_string());
            }
            Ok(if cochee { d.decochees.remove(cle) } else { d.decochees.insert(cle.to_string()) })
        })
    }

    /// Coche ou décoche toutes les valeurs du document.
    pub fn tout_cocher(&self, id: u32, cochee: bool) -> Result<(), String> {
        self.changer(id, |d, a| {
            let avant = d.decochees.clone();
            d.decochees.clear();
            if !cochee {
                d.decochees.extend(a.detections.iter().map(|x| cle_de_groupe(x.categorie, &x.valeur)));
            }
            Ok(avant != d.decochees)
        })
    }

    /// Retient ou non un numéro « à vérifier » (numéro de sécurité sociale à clé fausse).
    pub fn retenir_a_verifier(&self, id: u32, rang: usize, retenu: bool) -> Result<(), String> {
        self.changer(id, |d, a| {
            if rang >= a.a_verifier.len() {
                return Err("Ce numéro n'est pas dans le document.".to_string());
            }
            Ok(if retenu { d.verifier_retenus.insert(rang) } else { d.verifier_retenus.remove(&rang) })
        })
    }

    /// Les mots du document et leur place, pour la sélection sur un PDF. Vide pour un DOCX.
    pub fn mots(&self, id: u32) -> Result<Vec<MotVue>, String> {
        let analyse = {
            let e = self.interne.verrou();
            let d = e.docs.iter().find(|d| d.id == id).ok_or_else(|| erreur_doc(id))?;
            d.analyse.clone().ok_or("Le document n'est pas encore analysé.")?
        };
        Ok(analyse.mots())
    }

    /// Ajoute des passages choisis sur un PDF. Chaque valeur est retirée à sa place, puis partout dans ce document.
    pub fn ajouter_passages(&self, id: u32, passages: &[Passage]) -> Result<(), String> {
        self.changer(id, |d, a| {
            let nouveaux: Result<Vec<Detection>, _> =
                passages.iter().map(|p| a.detection_de_passage(&IdZone::nouveau(p.zone.as_str()), p.debut, p.fin)).collect();
            Ok(ajouter_manuels(d, nouveaux.map_err(|e| e.to_string())?))
        })
    }

    /// Ajoute un texte choisi dans un DOCX : le retire partout dans ce document.
    pub fn ajouter_texte(&self, id: u32, texte: &str) -> Result<(), String> {
        if texte.chars().filter(|c| c.is_alphanumeric()).count() < 3 {
            return Err("Sélectionnez au moins 3 lettres ou chiffres.".to_string());
        }
        self.changer(id, |d, a| {
            let trouves = a.detections_de_texte(texte);
            if trouves.is_empty() {
                return Err("Ce texte n'est pas retiré : le moteur ne le retrouve pas. Sélectionnez un passage plus court, en mots entiers.".to_string());
            }
            Ok(ajouter_manuels(d, trouves))
        })
    }

    /// Ajoute un rectangle sur une page d'un PDF : tout ce qu'il couvre est retiré, à cette place seulement.
    /// `boite` : en points de la page, origine en bas à gauche.
    pub fn ajouter_rectangle(&self, id: u32, page: u32, boite: Boite) -> Result<(), String> {
        self.changer(id, |d, a| {
            if d.format != FormatDocument::Pdf {
                return Err("Le rectangle se dessine seulement sur un PDF.".to_string());
            }
            if !(1..=a.pages.unwrap_or(0)).contains(&page) {
                return Err("Cette page n'est pas dans le document.".to_string());
            }
            if ![boite.x, boite.y, boite.largeur, boite.hauteur].iter().all(|v| v.is_finite()) || boite.largeur < 2.0 || boite.hauteur < 2.0 {
                return Err("Le rectangle est trop petit.".to_string());
            }
            let numero = d.rectangles.last().map_or(1, |r| r.numero + 1);
            d.rectangles.push(Rectangle { numero, page, boite });
            Ok(true)
        })
    }

    /// Annule un rectangle.
    pub fn retirer_rectangle(&self, id: u32, numero: u32) -> Result<(), String> {
        self.changer(id, |d, _| {
            let avant = d.rectangles.len();
            d.rectangles.retain(|r| r.numero != numero);
            Ok(avant != d.rectangles.len())
        })
    }

    /// Annule les passages ajoutés à la main qui ont cette clé.
    pub fn retirer_ajout(&self, id: u32, cle: &str) -> Result<(), String> {
        self.changer(id, |d, _| {
            let avant = d.manuels.len();
            d.manuels.retain(|x| cle_de_groupe(x.categorie, &x.valeur) != cle);
            Ok(avant != d.manuels.len())
        })
    }

    /// Demande une action sur une zone non lue, ou l'annule (`None`).
    pub fn agir_sur_zone(&self, id: u32, zone: &str, action: Option<ActionZone>) -> Result<(), String> {
        self.changer(id, |d, a| {
            let idz = IdZone::nouveau(zone);
            let z = a.zone(&idz).ok_or("Cette zone n'est pas dans le document.")?;
            if z.est_lue() && z.genre != GenreZone::Image {
                return Err("Cette zone est lue : elle ne se retire pas.".to_string());
            }
            let avant = d.actions.clone();
            d.actions.retain(|x| x.zone != idz);
            if let Some(action) = action {
                d.actions.push(ActionSurZone { zone: idz, action });
            }
            Ok(avant != d.actions)
        })
    }

    // ------------------------------------------------------------------ réglages (toute la file)

    /// Change les réglages, puis refait la détection de chaque document déjà analysé, sans refaire l'OCR.
    /// `prioritaire` : le document affiché, traité en premier.
    fn regler(&self, prioritaire: Option<u32>, f: impl FnOnce(&mut Reglages) -> bool) {
        {
            let mut e = self.interne.verrou();
            if !f(&mut e.reglages) {
                return;
            }
            let ids: Vec<u32> = e
                .docs
                .iter()
                .filter(|d| d.analyse.is_some() || d.etat == EtatDoc::Analyse)
                .map(|d| d.id)
                .collect();
            // Un export qui attend a été demandé avec les anciens réglages : il est annulé, l'utilisateur relit.
            let annules: Vec<u32> = e.taches.iter().filter(|t| matches!(t, Tache::Exporter(..))).map(Tache::id).collect();
            e.taches.retain(|t| !matches!(t, Tache::Exporter(..)));
            for id in ids {
                if let Some(d) = e.doc(id) {
                    d.revision += 1;
                    if annules.contains(&id) {
                        d.message = Some("Export annulé : un réglage a changé. Relisez, puis exportez de nouveau.".to_string());
                    }
                }
                e.poser(Tache::Redetecter(id), false);
            }
            if let Some(p) = prioritaire {
                if let Some(rang) = e.taches.iter().position(|t| *t == Tache::Redetecter(p)) {
                    let t = e.taches.remove(rang).expect("rang valide");
                    e.taches.push_front(t);
                }
            }
        }
        self.interne.reveil.notify_all();
        self.interne.dire_general();
    }

    pub fn regler_profil(&self, profil: Profil, prioritaire: Option<u32>) {
        self.regler(prioritaire, |r| {
            let nouveau = moteur::ChoixCategories::depuis_profil(profil);
            let change = r.categories != nouveau;
            r.categories = nouveau;
            change
        });
    }

    pub fn regler_categorie(&self, categorie: Categorie, cochee: bool, prioritaire: Option<u32>) {
        self.regler(prioritaire, |r| r.categories.regler(categorie, cochee));
    }

    /// Ajoute un terme à caviarder dans tous les documents.
    pub fn ajouter_terme(&self, terme: &str, prioritaire: Option<u32>) -> Result<(), String> {
        let terme = terme.split_whitespace().collect::<Vec<_>>().join(" ");
        if terme.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
            return Err("Le terme doit avoir au moins 2 lettres ou chiffres.".to_string());
        }
        self.regler(prioritaire, |r| r.termes.ajouter_a_caviarder(&terme));
        Ok(())
    }

    /// Ajoute un terme à garder lisible dans tous les documents.
    pub fn garder_terme(&self, terme: &str, prioritaire: Option<u32>) -> Result<(), String> {
        let terme = terme.split_whitespace().collect::<Vec<_>>().join(" ");
        if terme.is_empty() {
            return Err("Le terme est vide.".to_string());
        }
        self.regler(prioritaire, |r| r.termes.ajouter_a_garder(&terme));
        Ok(())
    }

    /// Retire un terme des deux listes.
    pub fn retirer_terme(&self, terme: &str, prioritaire: Option<u32>) {
        self.regler(prioritaire, |r| r.termes.retirer(terme));
    }

    // ------------------------------------------------------------------ export

    pub fn fixer_dossier_sortie(&self, dossier: PathBuf) {
        self.interne.verrou().dossier_sortie = Some(dossier);
        self.interne.dire_general();
    }

    pub fn dossier_sortie(&self) -> Option<PathBuf> {
        self.interne.verrou().dossier_sortie.clone()
    }

    /// Demande l'export de documents vers le dossier de sortie choisi. Rend le nombre de documents posés.
    /// `ids` vide : tous les documents « à relire ». Un document bloqué, en erreur ou déjà exporté
    /// est laissé de côté : un second clic ne crée pas de copie.
    pub fn exporter(&self, ids: &[u32]) -> Result<usize, String> {
        let poses = {
            let mut e = self.interne.verrou();
            let dossier = e.dossier_sortie.clone().ok_or("Choisissez d'abord un dossier de sortie.")?;
            let cibles: Vec<u32> = e
                .docs
                .iter()
                .filter(|d| ids.is_empty() || ids.contains(&d.id))
                .filter(|d| d.etat == EtatDoc::ARelire)
                .map(|d| d.id)
                .collect();
            for id in &cibles {
                e.poser(Tache::Exporter(*id, dossier.clone()), false);
            }
            cibles
        };
        self.interne.reveil.notify_all();
        for id in &poses {
            self.interne.dire_doc(*id);
        }
        Ok(poses.len())
    }

    // ------------------------------------------------------------------ attente (tests, autotest)

    /// Attend que le moteur soit prêt ou déclaré absent.
    pub fn attendre_moteur(&self, delai: Duration) -> EtatMoteur {
        let fin = Instant::now() + delai;
        let mut e = self.interne.verrou();
        while e.moteur == EtatMoteur::Chargement && Instant::now() < fin {
            let (g, _) = self.interne.reveil.wait_timeout(e, Duration::from_millis(100)).unwrap_or_else(|x| x.into_inner());
            e = g;
        }
        e.moteur.clone()
    }

    /// Attend que toutes les tâches soient finies. Rend faux si le délai est dépassé.
    pub fn attendre_repos(&self, delai: Duration) -> bool {
        let fin = Instant::now() + delai;
        let mut e = self.interne.verrou();
        loop {
            if e.taches.is_empty() && e.en_cours.is_none() {
                return true;
            }
            if Instant::now() >= fin {
                return false;
            }
            let (g, _) = self.interne.reveil.wait_timeout(e, Duration::from_millis(50)).unwrap_or_else(|x| x.into_inner());
            e = g;
        }
    }
}

fn nom_de(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string())
}

fn raison_vue(r: &RaisonBlocage, format: FormatDocument) -> RaisonVue {
    match r {
        RaisonBlocage::ZoneNonLue { zone, genre, .. } => {
            let mut actions = vec![ActionZone::Retirer];
            // Dans un DOCX, seule une image se couvre. Dans un PDF, toute zone non lue se couvre.
            if format == FormatDocument::Pdf || *genre == GenreZone::Image {
                actions.push(ActionZone::Couvrir);
            }
            RaisonVue { message: r.message(), zone: Some(zone.to_string()), actions }
        }
        _ => RaisonVue { message: r.message(), zone: None, actions: Vec::new() },
    }
}

/// Le fil de travail : il possède le moteur.
mod travail {
    use super::*;
    use moteur::{Detecteur, OptionsDetection, OptionsModele};
    use std::panic::{catch_unwind, AssertUnwindSafe};

    fn construire(detecteur: Detecteur) -> (Moteur, Option<String>) {
        let (ocr, avertissement) = match moteur::lecteur_ocr_du_produit() {
            Ok(o) => (Some(o), None),
            Err(e) => (None, Some(format!("OCR indisponible ({e}). Chaque image et chaque scan bloque l'export."))),
        };
        (Moteur::avec_reglages(detecteur, ocr, Reglages::default()), avertissement)
    }

    fn pret(interne: &Interne, moteur: &Moteur, source: Option<&Path>, avertissement: Option<String>) {
        interne.verrou().moteur = EtatMoteur::Pret {
            modele: moteur.detecteur().nom_du_modele().map(str::to_string),
            ocr: moteur.nom_ocr().map(str::to_string),
            source: source.map(|s| s.display().to_string()),
            avertissement,
        };
        interne.reveil.notify_all();
        interne.dire_general();
    }

    fn charger(interne: &Interne, candidats: &[PathBuf]) -> Option<Moteur> {
        let mut raisons: Vec<String> = Vec::new();
        for dossier in candidats {
            if !dossier.join("tokenizer.json").is_file() {
                raisons.push(format!("{} : dossier absent ou incomplet", dossier.display()));
                continue;
            }
            let debut = Instant::now();
            let charge = catch_unwind(AssertUnwindSafe(|| Detecteur::depuis_dossier(dossier, &OptionsModele::default(), OptionsDetection::default())));
            match charge {
                Ok((detecteur, None)) => {
                    let (moteur, avertissement) = construire(detecteur);
                    eprintln!("[appli] modèle chargé en {:.1} s depuis {}", debut.elapsed().as_secs_f64(), dossier.display());
                    pret(interne, &moteur, Some(dossier), avertissement);
                    return Some(moteur);
                }
                Ok((_, Some(e))) => raisons.push(format!("{} : {e}", dossier.display())),
                Err(_) => raisons.push(format!("{} : le chargement a échoué (erreur interne)", dossier.display())),
            }
        }
        let raison = if raisons.is_empty() {
            "Aucun dossier de modèle n'est configuré.".to_string()
        } else {
            raisons.join(" ; ")
        };
        eprintln!("[appli] modèle absent : {raison}");
        interne.verrou().moteur = EtatMoteur::ModeleAbsent { raison };
        interne.reveil.notify_all();
        interne.dire_general();
        None
    }

    pub(super) fn boucle(interne: Arc<Interne>, candidats: Vec<PathBuf>) {
        let mut moteur = charger(&interne, &candidats);
        loop {
            let tache = {
                let mut e = interne.verrou();
                loop {
                    if e.arret {
                        return;
                    }
                    if moteur.is_none() {
                        if e.sans_modele {
                            break None;
                        }
                    } else if let Some(t) = e.taches.pop_front() {
                        e.en_cours = Some(t.id());
                        break Some(t);
                    }
                    e = interne.reveil.wait(e).unwrap_or_else(|x| x.into_inner());
                }
            };
            let Some(tache) = tache else {
                let (m, avertissement) = construire(Detecteur::regles_seules(OptionsDetection::default()));
                eprintln!("[appli] règles seules, à la demande de l'utilisateur");
                pret(&interne, &m, None, avertissement);
                moteur = Some(m);
                continue;
            };
            let id = tache.id();
            let m = moteur.as_ref().expect("moteur prêt");
            if catch_unwind(AssertUnwindSafe(|| executer(&interne, m, &tache))).is_err() {
                let mut e = interne.verrou();
                if let Some(d) = e.doc(id) {
                    d.etat = EtatDoc::Erreur;
                    d.message = Some("Erreur interne pendant le traitement. Le document n'est pas exporté.".to_string());
                    d.produit = None;
                }
            }
            interne.verrou().en_cours = None;
            interne.reveil.notify_all();
            interne.dire_doc(id);
        }
    }

    fn executer(interne: &Interne, moteur: &Moteur, tache: &Tache) {
        match tache {
            Tache::Analyser(id) => {
                let (chemin, reglages) = {
                    let mut e = interne.verrou();
                    let reglages = e.reglages.clone();
                    let Some(d) = e.doc(*id) else { return };
                    d.etat = EtatDoc::Analyse;
                    d.message = None;
                    (d.chemin.clone(), reglages)
                };
                interne.dire_doc(*id);
                match moteur.analyser_avec(&chemin, &reglages) {
                    Ok(a) => {
                        ranger_analyse(interne, *id, a);
                        produire(interne, moteur, *id);
                    }
                    Err(err) => echec(interne, *id, err.to_string()),
                }
            }
            Tache::Redetecter(id) => {
                let (analyse, reglages) = {
                    let mut e = interne.verrou();
                    let reglages = e.reglages.clone();
                    let Some(d) = e.doc(*id) else { return };
                    let Some(a) = d.analyse.clone() else { return };
                    d.etat = EtatDoc::Analyse;
                    (a, reglages)
                };
                interne.dire_doc(*id);
                match moteur.redetecter(&analyse, &reglages) {
                    Ok(a) => {
                        ranger_analyse(interne, *id, a);
                        produire(interne, moteur, *id);
                    }
                    Err(err) => echec(interne, *id, err.to_string()),
                }
            }
            Tache::Produire(id) => produire(interne, moteur, *id),
            Tache::Exporter(id, dossier) => exporter(interne, moteur, *id, dossier),
        }
    }

    fn ranger_analyse(interne: &Interne, id: u32, analyse: Analyse) {
        let mut e = interne.verrou();
        if let Some(d) = e.doc(id) {
            // Les valeurs décochées restent décochées : leur clé ne dépend pas de l'analyse.
            // Les rangs « à vérifier » changent avec l'analyse : un choix suit son numéro, à la même place.
            let retenus: Vec<_> = match &d.analyse {
                Some(ancienne) => d.verifier_retenus.iter().filter_map(|r| ancienne.a_verifier.get(*r)).cloned().collect(),
                None => Vec::new(),
            };
            d.verifier_retenus = (0..analyse.a_verifier.len())
                .filter(|r| {
                    let n = &analyse.a_verifier[*r];
                    retenus.iter().any(|a| a.zone == n.zone && a.debut == n.debut && a.valeur == n.valeur)
                })
                .collect();
            d.manuels.retain(|m| analyse.zone(&m.zone).is_some_and(|z| m.verifier(z).is_ok()));
            let zones: Vec<IdZone> = analyse.zones.iter().map(|z| z.id.clone()).collect();
            d.actions.retain(|a| zones.contains(&a.zone));
            d.analyse = Some(Arc::new(analyse));
            d.revision += 1;
        }
    }

    fn echec(interne: &Interne, id: u32, message: String) {
        let mut e = interne.verrou();
        if let Some(d) = e.doc(id) {
            d.etat = EtatDoc::Erreur;
            d.message = Some(message);
        }
    }

    /// Caviarde et contrôle avec les choix du moment. Écrit l'aperçu si le document n'est pas bloqué.
    fn produire(interne: &Interne, moteur: &Moteur, id: u32) {
        let (analyse, selection, reglages, revision, format) = {
            let mut e = interne.verrou();
            let reglages = e.reglages.clone();
            let Some(d) = e.doc(id) else { return };
            let Some(a) = d.analyse.clone() else { return };
            (a, d.selection(), reglages, d.revision, d.format)
        };
        let resultat = moteur.produire_analyse(&analyse, &selection, &reglages);
        let mut e = interne.verrou();
        let Some(d) = e.doc(id) else { return };
        if d.revision != revision {
            // Les choix ont changé pendant le calcul : une autre tâche attend déjà pour ce document.
            return;
        }
        let ancien = d.produit.take().and_then(|p| p.fichier);
        match resultat {
            Ok(document) => {
                let bloque = document.rapport.est_bloque();
                let mut fichier = None;
                let mut message = None;
                if !bloque {
                    let dossier = interne.temp.join("apercus");
                    let chemin = dossier.join(format!("doc{id}-r{revision}.{}", format.extension()));
                    match std::fs::create_dir_all(&dossier).and_then(|_| std::fs::write(&chemin, &document.octets)) {
                        Ok(()) => fichier = Some(chemin),
                        Err(err) => message = Some(format!("Aperçu non écrit dans le dossier temporaire ({err}).")),
                    }
                }
                d.etat = if bloque { EtatDoc::Bloque } else { EtatDoc::ARelire };
                if message.is_some() {
                    d.message = message;
                }
                d.exporte = None;
                d.produit = Some(Produit { revision, document, fichier });
            }
            Err(err) => {
                // Une action refusée par le moteur (zone qui ne se couvre pas) : la dernière action est annulée.
                // Même règle pour un passage choisi à la main que le format ne sait pas retirer à cette place.
                let passage = matches!(err, Erreur::PositionInvalide { .. } | Erreur::DemandeInvalide { .. }) && d.manuels.pop().is_some();
                let annulee = passage || d.actions.pop().is_some();
                d.etat = EtatDoc::Erreur;
                d.message = Some(if passage {
                    "Le dernier texte sélectionné ne peut pas être retiré à cette place. Il est annulé : essayez un passage plus court.".to_string()
                } else if annulee {
                    format!("{err} La dernière action sur une zone est annulée.")
                } else {
                    err.to_string()
                });
                if annulee {
                    d.revision += 1;
                    e.poser(Tache::Produire(id), true);
                }
            }
        }
        if let Some(f) = ancien {
            let _ = std::fs::remove_file(f);
        }
    }

    fn exporter(interne: &Interne, moteur: &Moteur, id: u32, dossier: &Path) {
        let a_jour = {
            let mut e = interne.verrou();
            let Some(d) = e.doc(id) else { return };
            d.produit.as_ref().is_some_and(|p| p.revision == d.revision)
        };
        if !a_jour {
            produire(interne, moteur, id);
        }
        let (mut document, cible, relatif) = {
            let mut e = interne.verrou();
            let Some(d) = e.doc(id) else { return };
            let Some(p) = d.produit.as_ref() else { return };
            if p.revision != d.revision {
                return;
            }
            let relatif = d.relatif();
            let cible = dossier.join(relatif.parent().unwrap_or(Path::new("")));
            (p.document.clone(), cible, relatif)
        };
        // `moteur::exporter` refuse un document bloqué et n'écrase jamais un fichier.
        let ecrit = moteur::exporter(&mut document, &cible);
        let rapport = ecrit.as_ref().ok().map(|_| ecrire_rapport(&document, dossier, &relatif));
        let mut e = interne.verrou();
        let Some(d) = e.doc(id) else { return };
        match ecrit {
            Ok(chemin) => {
                d.etat = EtatDoc::Exporte;
                d.exporte = Some(chemin);
                d.message = match rapport {
                    Some(Err(err)) => Some(format!("Document exporté. Rapport non écrit ({err}).")),
                    _ => None,
                };
            }
            Err(err) => d.message = Some(err.to_string()),
        }
    }

    /// Rapport JSON du document, sans aucune valeur, dans `<sortie>/rapports/`. Comme la ligne de commande.
    fn ecrire_rapport(document: &DocumentTraite, dossier: &Path, relatif: &Path) -> Result<PathBuf, String> {
        let dossier = dossier.join("rapports").join(relatif.parent().unwrap_or(Path::new("")));
        let nom = format!("{}.rapport.json", relatif.file_name().and_then(|n| n.to_str()).unwrap_or("document"));
        std::fs::create_dir_all(&dossier).map_err(|e| e.to_string())?;
        let json = serde_json::to_vec_pretty(&document.rapport.sans_valeurs()).map_err(|e| e.to_string())?;
        moteur::ecrire_sans_ecraser(&dossier, &nom, &json).map_err(|e| e.to_string())
    }
}
