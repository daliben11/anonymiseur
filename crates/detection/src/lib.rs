//! Détection des données personnelles dans un texte.
//!
//! Trois étages :
//! 1. règles à clé (NIR, SIRET, SIREN, TVA, IBAN, RPPS) et règles de format (téléphone, e-mail, plaque,
//!    code postal + ville) : source `Regle` ;
//! 2. règles de contexte (date de naissance, matricule, nom après une civilité, numéro + voie,
//!    numéro à clé fausse précédé de son libellé, référence après son libellé, date, montant) :
//!    source `RegleContexte` ;
//! 3. modèle local de classification de tokens : source `Modele`.
//!
//! Puis la fusion (la règle gagne sur le modèle, mots protégés), la propagation entre zones,
//! et les choix de l'utilisateur :
//! - [`noyau::ChoixCategories`] : seules les catégories cochées sont rendues. Le profil par défaut est
//!   « Masquage » : données personnelles et références, sans les dates ni les montants.
//! - [`noyau::TermesUtilisateur`] : termes à caviarder (source `Manuelle`) et termes à garder.
//!
//! Règles de la crate :
//! - Dépend de `noyau` seulement, parmi les crates du workspace. Aucune crate réseau.
//! - Toute règle est générale. Aucune règle n'est ajustée sur une valeur du corpus.
//! - Les listes (communes, institutions, mots protégés, libellés de référence) sont des fichiers de
//!   données : voir [`listes`].
//! - Les positions sont en octets dans le texte de la zone.
//!
//! Fonction Cargo `modele` : ONNX Runtime (`ort`) et `tokenizers`. Coupée par défaut.
//! Sans elle, la crate est du Rust pur et [`charger_modele`] rend une erreur.
//!
//! Limite : la détection ne trouve pas tout. Une personne doit relire chaque document.

mod fusion;
pub mod listes;
#[cfg(feature = "modele")]
mod modele;
mod normalisation;
mod propagation;
mod references;
mod regles;
mod termes;
pub mod validateurs;

use listes::Listes;
use noyau::{Categorie, ChoixCategories, Detection, Erreur, IdZone, OrigineTexte, Profil, Resultat, TermesUtilisateur, Zone};
use propagation::TexteZone;
use regles::Reglages;
use std::path::{Path, PathBuf};
use termes::Termes;

pub use regles::{DETAIL_NIR_A_VERIFIER, DETAIL_NIR_SUITE_A_VERIFIER};
pub use termes::DETAIL_TERME_UTILISATEUR;

/// Nom du dossier du modèle par défaut, dans le dossier `modeles/` du produit.
/// Modèle : `bardsai/eu-pii-anonimization-multilang` (ONNX, Apache-2.0).
pub const DOSSIER_MODELE_PAR_DEFAUT: &str = "eu-pii-anonimization-multilang";

/// Réglages de la détection.
#[derive(Clone, Debug, PartialEq)]
pub struct OptionsDetection {
    /// Règles de contexte (étage 2). Les règles à clé et de format tournent toujours.
    pub regles_de_contexte: bool,
    /// Score minimal d'une détection du modèle, de 0 à 1.
    pub seuil_modele: f32,
    /// Chercher chaque valeur trouvée dans toutes les autres zones, et les autres formes d'un nom.
    pub propagation: bool,
    /// Dossier des listes (communes, institutions, mots protégés, libellés de référence).
    /// `None` : listes incluses dans le binaire.
    /// Un fichier absent de ce dossier garde sa version incluse. Voir [`listes`].
    pub dossier_listes: Option<PathBuf>,
    /// Catégories cochées. Défaut : profil « Masquage ».
    /// Les règles `Date` et `Montant` ne tournent que si leur catégorie est cochée.
    pub categories: ChoixCategories,
    /// Termes à caviarder et termes à garder. Défaut : aucun.
    pub termes: TermesUtilisateur,
}

impl Default for OptionsDetection {
    fn default() -> OptionsDetection {
        OptionsDetection {
            regles_de_contexte: true,
            seuil_modele: 0.5,
            propagation: true,
            dossier_listes: None,
            categories: ChoixCategories::default(),
            termes: TermesUtilisateur::default(),
        }
    }
}

impl OptionsDetection {
    /// Les réglages par défaut, avec les catégories d'un profil.
    pub fn pour_profil(profil: Profil) -> OptionsDetection {
        OptionsDetection { categories: ChoixCategories::depuis_profil(profil), ..OptionsDetection::default() }
    }
}

/// Résultat d'une détection.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResultatDetection {
    /// Ce qui doit être caviardé. Sans chevauchement, trié par zone puis par début.
    pub detections: Vec<Detection>,
    /// Ce qui n'est PAS caviardé, mais que l'utilisateur doit regarder : un numéro qui a la forme d'un
    /// NIR et qui suit le libellé « sécurité sociale », avec une clé fausse (voir [`DETAIL_NIR_A_VERIFIER`]).
    /// Aucun de ces numéros ne touche une détection. Trié par zone puis par début.
    pub a_verifier: Vec<Detection>,
}

/// Un modèle local de reconnaissance d'entités. Interchangeable.
pub trait ModeleNer: Send + Sync {
    /// Nom du modèle, recopié dans `Detection::detail`.
    fn nom(&self) -> &str;

    /// Détecte dans un texte. Rend des détections de source `Modele`, rattachées à `zone`,
    /// avec des positions en octets. Le modèle découpe lui-même un texte long en fenêtres.
    fn detecter(&self, zone: &IdZone, texte: &str) -> Resultat<Vec<Detection>>;
}

/// Réglages du chargement d'un modèle.
#[derive(Clone, Debug, PartialEq)]
pub struct OptionsModele {
    /// Nombre de fils d'exécution. 0 : choix du moteur.
    pub fils: usize,
    /// Lancer le test de fumée après le chargement (risque 16).
    pub test_de_fumee: bool,
}

impl Default for OptionsModele {
    fn default() -> OptionsModele {
        OptionsModele { fils: 0, test_de_fumee: true }
    }
}

/// Charge un modèle de classification de tokens depuis un dossier
/// (`onnx/model_quantized.onnx` ou `model.onnx`, `tokenizer.json`, `config.json` avec `id2label`).
///
/// Modèle par défaut du produit : `bardsai/eu-pii-anonimization-multilang`, dans
/// `modeles/`[`DOSSIER_MODELE_PAR_DEFAUT`]. Un fichier `categories.json` facultatif donne la
/// catégorie de chaque étiquette d'un autre modèle.
///
/// Erreur [`noyau::Erreur::Modele`] si un fichier manque, si la fonction Cargo `modele` est
/// coupée, ou si le test de fumée échoue. Ne télécharge jamais rien.
pub fn charger_modele(dossier: &Path, options: &OptionsModele) -> Resultat<Box<dyn ModeleNer>> {
    #[cfg(feature = "modele")]
    {
        let m = modele::ModeleTokens::charger(dossier, options.fils)?;
        if options.test_de_fumee {
            test_de_fumee(&m)?;
        }
        Ok(Box::new(m))
    }
    #[cfg(not(feature = "modele"))]
    {
        let _ = options;
        Err(Erreur::modele(format!("{} : ce programme est compilé sans la fonction « modele » ; seules les règles sont disponibles", dossier.display())))
    }
}

/// Phrase témoin du test de fumée. Les noms sont inventés.
const PHRASE_TEMOIN: &str = "Madame Camille Durand habite à Lyon et travaille pour la société Durand Logistique.";
const NOM_TEMOIN: &str = "Camille Durand";

/// Test de fumée : dans une phrase connue, le modèle doit trouver le nom de la personne.
/// Protège d'un export quantifié cassé, qui rend 0 détection sans erreur.
///
/// Le test n'exige pas la société : un modèle faible sur les sociétés reste utilisable avec les règles.
pub fn test_de_fumee(modele: &dyn ModeleNer) -> Resultat<()> {
    let zone = IdZone::from("test-de-fumee");
    let detections = modele.detecter(&zone, PHRASE_TEMOIN)?;
    let debut = PHRASE_TEMOIN.find(NOM_TEMOIN).unwrap_or(0);
    let fin = debut + NOM_TEMOIN.len();
    let trouve = detections.iter().any(|d| d.categorie == Categorie::Nom && d.score >= 0.5 && d.debut < fin && debut < d.fin);
    if trouve {
        Ok(())
    } else {
        Err(Erreur::modele(format!(
            "test de fumée : le modèle « {} » ne trouve pas le nom de personne de la phrase témoin ({} détection(s)). Le fichier du modèle est peut-être cassé.",
            modele.nom(),
            detections.len()
        )))
    }
}

fn reglages(options: &OptionsDetection, categories: &ChoixCategories, ocr: bool) -> Reglages {
    Reglages { contexte: options.regles_de_contexte, ocr, dates: categories.est_cochee(Categorie::Date), montants: categories.est_cochee(Categorie::Montant) }
}

/// Détecte par les règles seules (étages 1 et 2), sans fusion ni propagation.
/// Le résultat est sans chevauchement, trié par début.
///
/// Fonction de bas niveau :
/// - le texte est pris pour un texte natif (pas d'OCR) ;
/// - les règles `Date` et `Montant` tournent seulement si `options.categories` les coche ;
/// - les AUTRES catégories ne sont pas filtrées, et les termes de l'utilisateur ne sont pas appliqués :
///   voir [`filtrer_categories`] et [`Detecteur`].
///
/// Si `options.dossier_listes` ne se lit pas, les listes incluses sont utilisées.
/// [`Detecteur`] rend une erreur dans ce cas.
pub fn detecter_regles(zone: &IdZone, texte: &str, options: &OptionsDetection) -> Vec<Detection> {
    analyser_regles(zone, texte, false, options).detections
}

/// Comme [`detecter_regles`], avec les numéros « à vérifier ».
/// `ocr` : vrai si le texte vient de l'OCR. Un NIR à clé fausse placé après son libellé est alors
/// une détection ; dans un texte natif, il est rendu dans `a_verifier`.
pub fn analyser_regles(zone: &IdZone, texte: &str, ocr: bool, options: &OptionsDetection) -> ResultatDetection {
    let listes = Listes::charger_ou_incluses(options.dossier_listes.as_deref());
    let (detections, a_verifier) = regles_sur(zone, texte, &listes, reglages(options, &options.categories, ocr));
    ResultatDetection { detections, a_verifier }
}

/// Marque interne d'un numéro « à vérifier », le temps de traverser la mise en forme composée.
fn est_a_verifier(d: &Detection) -> bool {
    d.detail == DETAIL_NIR_A_VERIFIER || d.detail == DETAIL_NIR_SUITE_A_VERIFIER
}

fn regles_sur(zone: &IdZone, texte: &str, listes: &Listes, r: Reglages) -> (Vec<Detection>, Vec<Detection>) {
    let tout: Result<Vec<Detection>, std::convert::Infallible> = normalisation::sur_forme_composee(texte, |t| {
        let (mut d, v) = regles::appliquer(zone, t, listes, r);
        d.extend(v);
        Ok(d)
    });
    tout.unwrap_or_default().into_iter().partition(|d| !est_a_verifier(d))
}

/// Garde les détections de la zone dont l'intervalle tombe bien dans le texte.
fn valides(zone: &IdZone, texte: &str, detections: Vec<Detection>) -> Vec<Detection> {
    detections
        .into_iter()
        .filter(|d| &d.zone == zone && d.debut < d.fin && d.fin <= texte.len() && texte.is_char_boundary(d.debut) && texte.is_char_boundary(d.fin))
        .collect()
}

/// Garde les détections dont la catégorie est cochée. Une détection de source `Manuelle` est toujours gardée.
pub fn filtrer_categories(detections: Vec<Detection>, categories: &ChoixCategories) -> Vec<Detection> {
    detections.into_iter().filter(|d| categories.garde(d.categorie, d.source)).collect()
}

/// Applique les termes de l'utilisateur aux détections d'UN texte.
///
/// 1. Termes à garder : ils retirent une détection du modèle, de la propagation ou d'une règle de
///    contexte, en entier ou en partie. Ils ne retirent une détection d'une règle validée (`Source::Regle`)
///    que s'ils couvrent sa valeur entière.
/// 2. Termes à caviarder : chaque occurrence devient une détection `Manuelle`, catégorie `Autre`,
///    détail [`DETAIL_TERME_UTILISATEUR`]. Une autre détection qui la touche est coupée autour d'elle.
///
/// La recherche ignore la casse, les accents et les espaces, et exige des limites de mot.
/// Le résultat est trié par début. Les détections d'une autre zone sont rendues telles quelles.
pub fn appliquer_termes(zone: &IdZone, texte: &str, detections: Vec<Detection>, termes: &TermesUtilisateur) -> Vec<Detection> {
    let t = Termes::compiler(termes);
    let (ici, mut ailleurs): (Vec<Detection>, Vec<Detection>) = detections.into_iter().partition(|d| &d.zone == zone);
    let mut out = t.caviarder(zone, texte, t.garder(texte, valides(zone, texte, ici)));
    out.append(&mut ailleurs);
    out
}

/// Fusionne les détections des règles et du modèle pour UN texte : la règle gagne, les mots
/// protégés et les numéros ne sont pas pris par le modèle, civilités rognées, voie et code
/// postal collés. Le résultat est sans chevauchement, trié par début.
///
/// Une détection du modèle sous `options.seuil_modele` est écartée.
/// Une détection d'une autre zone, ou hors du texte, est écartée.
/// Cette fonction ne propage pas : voir [`propager`]. Elle ne filtre pas les catégories et
/// n'applique pas les termes de l'utilisateur : voir [`filtrer_categories`] et [`appliquer_termes`].
pub fn fusionner(zone: &IdZone, texte: &str, regles: Vec<Detection>, modele: Vec<Detection>, options: &OptionsDetection) -> Vec<Detection> {
    let listes = Listes::charger_ou_incluses(options.dossier_listes.as_deref());
    let base = fusion::poser(texte, valides(zone, texte, regles), valides(zone, texte, modele), &listes, options.seuil_modele);
    fusion::finaliser(texte, base)
}

/// Ajoute les candidats de la propagation aux détections de chaque zone, les formes longues d'abord.
/// `par_zone[i]` : détections de `zones[i]`. Rend les listes complétées, adresses collées, triées par début.
fn completer(zones: &[TexteZone], par_zone: Vec<Vec<Detection>>, listes: &Listes, options: &OptionsDetection) -> Vec<Vec<Detection>> {
    let graines: Vec<Detection> = par_zone.iter().flatten().cloned().collect();
    let mut candidats = if options.propagation { propagation::candidats(zones, &graines, listes, options.seuil_modele) } else { Vec::new() };
    candidats.sort_by_key(|d| std::cmp::Reverse(d.fin - d.debut));
    zones
        .iter()
        .zip(par_zone)
        .map(|(z, mut base)| {
            for c in candidats.iter().filter(|c| &c.zone == z.id) {
                fusion::ajouter(z.texte, &mut base, c.clone());
            }
            fusion::finaliser(z.texte, base)
        })
        .collect()
}

/// Propage les détections : cherche chaque valeur, et les autres formes d'un nom, dans toutes
/// les zones lues. Exige des bornes de mot (risque 8). Rend seulement les NOUVELLES détections,
/// de source `Propagation`.
///
/// Cas particulier : une forme trouvée qui prolonge une graine de la même catégorie rend une
/// détection élargie. Elle garde la source de la graine si cette source est plus forte.
/// Une forme qui touche une graine d'une autre catégorie n'est pas rendue.
pub fn propager(zones: &[Zone], graines: &[Detection], options: &OptionsDetection) -> Vec<Detection> {
    if !options.propagation {
        return Vec::new();
    }
    let listes = Listes::charger_ou_incluses(options.dossier_listes.as_deref());
    let textes: Vec<TexteZone> = zones.iter().filter(|z| z.est_lue()).map(texte_de).collect();
    let par_zone: Vec<Vec<Detection>> = textes.iter().map(|z| regles::sans_chevauchement(valides(z.id, z.texte, graines.to_vec()))).collect();
    let avant = par_zone.clone();
    let apres = completer(&textes, par_zone, &listes, options);
    let mut nouvelles: Vec<Detection> = Vec::new();
    for ((z, a), b) in textes.iter().zip(avant).zip(apres) {
        // une adresse collée par la finition n'est pas une propagation : comparer aux graines finies
        let finies = fusion::finaliser(z.texte, a);
        nouvelles.extend(b.into_iter().filter(|d| !finies.contains(d)));
    }
    nouvelles.sort_by(|a, b| a.zone.cmp(&b.zone).then(a.debut.cmp(&b.debut)));
    nouvelles
}

fn texte_de(z: &Zone) -> TexteZone<'_> {
    TexteZone { id: &z.id, texte: &z.texte, ocr: z.origine == OrigineTexte::Ocr }
}

/// Une date trouvée par la règle `Date` et égale à une date de naissance du document devient une
/// date de naissance : la même date, répétée ailleurs, garde ainsi sa catégorie dans les deux profils.
fn requalifier_les_dates_de_naissance(par_zone: &mut [Vec<Detection>]) {
    let naissances: Vec<regles::Date> =
        par_zone.iter().flatten().filter(|d| d.categorie == Categorie::DateNaissance).filter_map(|d| regles::trouver_dates(&d.valeur).first().map(|x| x.2)).collect();
    if naissances.is_empty() {
        return;
    }
    for d in par_zone.iter_mut().flatten().filter(|d| d.categorie == Categorie::Date) {
        if regles::trouver_dates(&d.valeur).first().is_some_and(|x| x.0 == 0 && x.1 == d.valeur.len() && naissances.contains(&x.2)) {
            d.categorie = Categorie::DateNaissance;
            d.detail = "date_naissance_repetee".to_string();
        }
    }
}

/// Le détecteur complet : règles, modèle s'il y en a un, fusion, propagation, choix de l'utilisateur.
pub struct Detecteur {
    modele: Option<Box<dyn ModeleNer>>,
    options: OptionsDetection,
}

impl Detecteur {
    /// Mode « règles seules », sans modèle (environ 15 Mo de mémoire).
    pub fn regles_seules(options: OptionsDetection) -> Detecteur {
        Detecteur { modele: None, options }
    }

    /// Règles et modèle. Le modèle est chargé une fois pour toute la file de documents.
    pub fn avec_modele(modele: Box<dyn ModeleNer>, options: OptionsDetection) -> Detecteur {
        Detecteur { modele: Some(modele), options }
    }

    /// Charge le modèle du dossier. Si le modèle est absent ou ne se charge pas, rend un détecteur
    /// « règles seules » et la raison. L'appelant DOIT montrer cette raison à l'utilisateur :
    /// sans modèle, les noms sans civilité et les sociétés ne sont pas trouvés.
    pub fn depuis_dossier(dossier_modele: &Path, options_modele: &OptionsModele, options: OptionsDetection) -> (Detecteur, Option<Erreur>) {
        match charger_modele(dossier_modele, options_modele) {
            Ok(m) => (Detecteur::avec_modele(m, options), None),
            Err(e) => (Detecteur::regles_seules(options), Some(e)),
        }
    }

    /// Nom du modèle, s'il y en a un.
    pub fn nom_du_modele(&self) -> Option<&str> {
        self.modele.as_deref().map(|m| m.nom())
    }

    pub fn options(&self) -> &OptionsDetection {
        &self.options
    }

    /// Les réglages, pour les changer sans recharger le modèle (catégories cochées, termes).
    pub fn options_mut(&mut self) -> &mut OptionsDetection {
        &mut self.options
    }

    /// Règles, modèle et fusion pour un texte, sans propagation ni collage des adresses.
    /// Rend (détections, numéros à vérifier).
    fn poser(&self, z: &TexteZone, listes: &Listes, r: Reglages) -> Resultat<(Vec<Detection>, Vec<Detection>)> {
        let (regles, a_verifier) = regles_sur(z.id, z.texte, listes, r);
        let modele = match &self.modele {
            Some(m) if !z.texte.trim().is_empty() => normalisation::sur_forme_composee(z.texte, |t| m.detecter(z.id, t))?,
            _ => Vec::new(),
        };
        Ok((fusion::poser(z.texte, regles, valides(z.id, z.texte, modele), listes, self.options.seuil_modele), a_verifier))
    }

    fn analyser_textes(&self, textes: &[TexteZone], categories: &ChoixCategories, termes: &TermesUtilisateur) -> Resultat<ResultatDetection> {
        let listes = Listes::charger(self.options.dossier_listes.as_deref())?;
        let termes = Termes::compiler(termes);
        let mut par_zone = Vec::with_capacity(textes.len());
        let mut a_verifier: Vec<Detection> = Vec::new();
        for z in textes {
            let (d, v) = self.poser(z, &listes, reglages(&self.options, categories, z.ocr))?;
            // un terme à garder ne doit pas servir de graine à la propagation
            par_zone.push(termes.garder(z.texte, d));
            a_verifier.extend(v);
        }
        let mut par_zone = completer(textes, par_zone, &listes, &self.options);
        requalifier_les_dates_de_naissance(&mut par_zone);
        let mut toutes: Vec<Detection> = Vec::new();
        for (z, d) in textes.iter().zip(par_zone) {
            // une catégorie décochée a servi jusqu'ici à bloquer le modèle au même endroit ; elle sort maintenant
            let d = filtrer_categories(termes.garder(z.texte, d), categories);
            toutes.extend(termes.caviarder(z.id, z.texte, d));
        }
        toutes.sort_by(|a, b| a.zone.cmp(&b.zone).then(a.debut.cmp(&b.debut)));
        let texte_de_zone = |id: &IdZone| textes.iter().find(|z| z.id == id).map(|z| z.texte);
        a_verifier.retain(|v| {
            categories.est_cochee(v.categorie)
                && !toutes.iter().any(|d| d.chevauche(v))
                && !texte_de_zone(&v.zone).is_some_and(|t| termes.a_des_termes_a_garder() && termes.garde_touche(t, v.debut, v.fin))
        });
        a_verifier.sort_by(|a, b| a.zone.cmp(&b.zone).then(a.debut.cmp(&b.debut)));
        Ok(ResultatDetection { detections: toutes, a_verifier })
    }

    /// Détecte dans un seul texte natif : règles, modèle, fusion, propagation à l'intérieur de ce texte
    /// si `options.propagation` est vrai, puis catégories cochées et termes de `options`.
    /// Sans propagation vers d'autres zones. Le résultat est sans chevauchement, trié par début.
    pub fn detecter_texte(&self, zone: &IdZone, texte: &str) -> Resultat<Vec<Detection>> {
        Ok(self.analyser_texte(zone, texte)?.detections)
    }

    /// Comme [`Detecteur::detecter_texte`], avec les numéros « à vérifier ».
    pub fn analyser_texte(&self, zone: &IdZone, texte: &str) -> Resultat<ResultatDetection> {
        self.analyser_textes(&[TexteZone { id: zone, texte, ocr: false }], &self.options.categories, &self.options.termes)
    }

    /// Détecte dans toutes les zones lues d'un document, puis propage entre les zones, puis applique
    /// les catégories cochées et les termes de `options`.
    /// Une zone non lue est ignorée : c'est la règle de blocage qui la traite.
    /// Le résultat est sans chevauchement, trié par zone puis par début.
    pub fn detecter_zones(&self, zones: &[Zone]) -> Resultat<Vec<Detection>> {
        Ok(self.analyser_zones(zones)?.detections)
    }

    /// Comme [`Detecteur::detecter_zones`], avec les numéros « à vérifier ».
    pub fn analyser_zones(&self, zones: &[Zone]) -> Resultat<ResultatDetection> {
        self.analyser_zones_avec(zones, &self.options.categories, &self.options.termes)
    }

    /// Comme [`Detecteur::analyser_zones`], avec les catégories et les termes donnés à la place de ceux
    /// de `options`. Pour l'interface : l'utilisateur change ses choix d'un document à l'autre, et le
    /// modèle reste chargé.
    pub fn analyser_zones_avec(&self, zones: &[Zone], categories: &ChoixCategories, termes: &TermesUtilisateur) -> Resultat<ResultatDetection> {
        let textes: Vec<TexteZone> = zones.iter().filter(|z| z.est_lue()).map(texte_de).collect();
        self.analyser_textes(&textes, categories, termes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyau::{GenreZone, Source};

    fn z() -> IdZone {
        IdZone::from("z1")
    }

    fn det(t: &str, v: &str, c: Categorie, s: Source) -> Detection {
        let d = t.find(v).unwrap();
        Detection::nouvelle(&z(), t, d, d + v.len(), c, s, 0.9, "test").unwrap()
    }

    fn valeurs(v: &[Detection]) -> Vec<&str> {
        v.iter().map(|d| d.valeur.as_str()).collect()
    }

    /// Faux modèle : rend les valeurs données, là où elles sont dans le texte.
    struct FauxModele(Vec<(&'static str, Categorie, f32)>);

    impl ModeleNer for FauxModele {
        fn nom(&self) -> &str {
            "faux"
        }
        fn detecter(&self, zone: &IdZone, texte: &str) -> Resultat<Vec<Detection>> {
            let mut out = Vec::new();
            for (v, c, score) in &self.0 {
                for (i, _) in texte.match_indices(v) {
                    out.push(Detection::nouvelle(zone, texte, i, i + v.len(), *c, Source::Modele, *score, "faux")?);
                }
            }
            Ok(out)
        }
    }

    #[test]
    fn la_regle_gagne_sur_le_modele() {
        let t = "Contact : jean.dupont@exemple.fr";
        let o = OptionsDetection::default();
        let regles = detecter_regles(&z(), t, &o);
        let modele = vec![det(t, "jean.dupont", Categorie::Nom, Source::Modele)];
        let v = fusionner(&z(), t, regles, modele, &o);
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].categorie, v[0].source), (Categorie::Email, Source::Regle));
    }

    #[test]
    fn le_modele_ne_prend_pas_un_numero_valide_par_une_regle() {
        let t = "NIR 2 91 03 44 109 087 62 de Mme Jeanne Martin.";
        let o = OptionsDetection::default();
        let regles = detecter_regles(&z(), t, &o);
        let modele = vec![det(t, "91 03 44 109", Categorie::Adresse, Source::Modele), det(t, "Jeanne Martin", Categorie::Nom, Source::Modele)];
        let v = fusionner(&z(), t, regles, modele, &o);
        assert_eq!(valeurs(&v), vec!["2 91 03 44 109 087 62", "Jeanne Martin"]);
        assert_eq!(v[0].categorie, Categorie::Nir);
    }

    #[test]
    fn le_modele_ne_prend_pas_les_mots_proteges() {
        let t = "La Salariée cotise à l'URSSAF Rhône-Alpes, site de Saint-Denis, devant le Tribunal judiciaire de Bobigny. TVA et SIRET. Usine de Blagnac.";
        let modele = vec![
            det(t, "La Salariée", Categorie::Nom, Source::Modele),
            det(t, "URSSAF Rhône-Alpes", Categorie::Societe, Source::Modele),
            det(t, "Saint-Denis", Categorie::Adresse, Source::Modele),
            det(t, "Saint-Denis", Categorie::Nom, Source::Modele),
            det(t, "Tribunal judiciaire de Bobigny", Categorie::Societe, Source::Modele),
            det(t, "TVA", Categorie::Societe, Source::Modele),
            det(t, "SIRET", Categorie::Nom, Source::Modele),
            det(t, "Blagnac", Categorie::Societe, Source::Modele),
        ];
        let v = fusionner(&z(), t, vec![], modele, &OptionsDetection::default());
        assert!(v.is_empty(), "rien ne doit rester : {v:?}");
    }

    #[test]
    fn le_modele_ne_prend_ni_les_numeros_ni_les_lieux() {
        let t = "Bordereau n° 2026120000457 du site, plateforme de Saint-Denis, la Caisse d’allocations familiales, EH, Courrier.";
        let mut modele = vec![
            det(t, "Bordereau n° 2026120000457", Categorie::Adresse, Source::Modele),
            det(t, "plateforme de Saint-Denis", Categorie::Societe, Source::Modele),
            det(t, "Caisse d", Categorie::Societe, Source::Modele),
            det(t, "EH", Categorie::Nom, Source::Modele),
            det(t, "Courrier", Categorie::Nom, Source::Modele),
        ];
        modele[4].score = 0.6;
        let v = fusionner(&z(), t, vec![], modele, &OptionsDetection::default());
        assert!(v.is_empty(), "rien ne doit rester : {v:?}");
    }

    #[test]
    fn seuil_du_modele() {
        let t = "Reçu par Jeanne Martin hier.";
        let mut d = det(t, "Jeanne Martin", Categorie::Nom, Source::Modele);
        d.score = 0.4;
        assert!(fusionner(&z(), t, vec![], vec![d.clone()], &OptionsDetection::default()).is_empty());
        let bas = OptionsDetection { seuil_modele: 0.3, ..OptionsDetection::default() };
        assert_eq!(fusionner(&z(), t, vec![], vec![d], &bas).len(), 1);
    }

    #[test]
    fn retire_la_civilite_d_un_nom_du_modele() {
        let t = "Reçu par Mme Jeanne Martin, hier.";
        let v = fusionner(&z(), t, vec![], vec![det(t, "Mme Jeanne Martin,", Categorie::Nom, Source::Modele)], &OptionsDetection::default());
        assert_eq!(valeurs(&v), vec!["Jeanne Martin"]);
    }

    #[test]
    fn colle_voie_et_code_postal() {
        let t = "demeurant 12 rue des Forges-Neuves, 69008 Lyon, téléphone";
        let o = OptionsDetection::default();
        let v = fusionner(&z(), t, detecter_regles(&z(), t, &o), vec![], &o);
        assert_eq!(valeurs(&v), vec!["12 rue des Forges-Neuves, 69008 Lyon"]);
    }

    #[test]
    fn fusionner_ecarte_une_detection_hors_du_texte_ou_d_une_autre_zone() {
        let t = "Reçu par Jeanne Martin hier.";
        let autre = Detection::nouvelle(&IdZone::from("z2"), t, 9, 22, Categorie::Nom, Source::Modele, 0.9, "test").unwrap();
        let mut hors = det(t, "Jeanne Martin", Categorie::Nom, Source::Modele);
        hors.fin = 999;
        assert!(fusionner(&z(), t, vec![], vec![autre, hors], &OptionsDetection::default()).is_empty());
    }

    #[test]
    fn propage_les_formes_du_nom() {
        let t = "M. Jean DUPONT-MARTIN conteste. J. Dupont-Martin a signé. Dupont Martin sollicite. Puis Jean seul. DUPONT-MARTIN Jean. Le martin-pêcheur vole.";
        let v = Detecteur::regles_seules(OptionsDetection::default()).detecter_texte(&z(), t).unwrap();
        assert_eq!(valeurs(&v), vec!["Jean DUPONT-MARTIN", "J. Dupont-Martin", "Dupont Martin", "Jean", "DUPONT-MARTIN Jean"]);
        let sans = OptionsDetection { propagation: false, ..OptionsDetection::default() };
        let v = Detecteur::regles_seules(sans).detecter_texte(&z(), t).unwrap();
        assert_eq!(valeurs(&v), vec!["Jean DUPONT-MARTIN"]);
    }

    /// Risque 8 de l'architecture : pas de nom au milieu d'un mot, pas de nom de rue.
    #[test]
    fn la_propagation_exige_des_bornes_de_mot() {
        let t = "Mme Rose TESSAND signe. La tessandière, Tessandier et la rue Rose restent. Saint-Tessand aussi. Rose et Tessand partent.";
        let v = Detecteur::regles_seules(OptionsDetection::default()).detecter_texte(&z(), t).unwrap();
        assert_eq!(valeurs(&v), vec!["Rose TESSAND", "Rose", "Tessand"]);
        assert_eq!(v[1].debut, t.rfind("Rose").unwrap());
        assert_eq!(v[2].debut, t.rfind("Tessand").unwrap());
    }

    /// Un chef-lieu est aussi un nom de famille : le nom reste entier, la ville seule reste.
    #[test]
    fn un_nom_de_famille_egal_a_une_ville() {
        let t = "Mme Jeanne Laval signe. M. Thiers aussi. Jeanne Laval habite à Laval. LAVAL Jeanne.";
        let v = Detecteur::regles_seules(OptionsDetection::default()).detecter_texte(&z(), t).unwrap();
        assert_eq!(valeurs(&v), vec!["Jeanne Laval", "Thiers", "Jeanne Laval", "LAVAL Jeanne"]);
        // le modèle propose « Pierre Laval » : le nom n'est pas coupé
        let t = "Reçu par Pierre Laval hier.";
        let v = fusionner(&z(), t, vec![], vec![det(t, "Pierre Laval", Categorie::Nom, Source::Modele)], &OptionsDetection::default());
        assert_eq!(valeurs(&v), vec!["Pierre Laval"]);
        // le modèle propose une ville seule comme personne : rejetée
        let t = "Fait à Laval hier.";
        assert!(fusionner(&z(), t, vec![], vec![det(t, "Laval", Categorie::Nom, Source::Modele)], &OptionsDetection::default()).is_empty());
    }

    #[test]
    fn propage_entre_les_zones() {
        let zones = vec![
            Zone::lue("corps", GenreZone::Corps, "Mme Jeanne MARTIN, née le 14 mars 1991, IBAN : FR76 3000 6000 0112 3456 7890 188."),
            Zone::lue("pied", GenreZone::Pied, "Dossier de J. Martin (14/03/1991). Compte FR7630006000011234567890188. Martinique."),
            Zone::illisible("image", GenreZone::Image, "essai"),
        ];
        let d = Detecteur::regles_seules(OptionsDetection::default());
        let v = d.detecter_zones(&zones).unwrap();
        let pied: Vec<(&str, Categorie, Source)> = v.iter().filter(|x| x.zone.as_str() == "pied").map(|x| (x.valeur.as_str(), x.categorie, x.source)).collect();
        assert_eq!(
            pied,
            vec![
                ("J. Martin", Categorie::Nom, Source::Propagation),
                ("14/03/1991", Categorie::DateNaissance, Source::Propagation),
                ("FR7630006000011234567890188", Categorie::Iban, Source::Propagation),
            ]
        );
        // trié par zone puis par début, sans chevauchement, valeurs exactes
        for w in v.windows(2) {
            assert!(w[0].zone < w[1].zone || (w[0].zone == w[1].zone && w[0].fin <= w[1].debut), "{w:?}");
        }
        for x in &v {
            let zone = zones.iter().find(|z| z.id == x.zone).unwrap();
            assert!(x.verifier(zone).is_ok());
        }
        // la fonction publique rend seulement les nouvelles détections
        let graines: Vec<Detection> = zones.iter().filter(|z| z.est_lue()).flat_map(|z| detecter_regles(&z.id, &z.texte, d.options())).collect();
        let nouvelles = propager(&zones, &graines, d.options());
        assert_eq!(valeurs(&nouvelles), vec!["J. Martin", "14/03/1991", "FR7630006000011234567890188"]);
        assert!(nouvelles.iter().all(|x| x.source == Source::Propagation));
        let sans = OptionsDetection { propagation: false, ..OptionsDetection::default() };
        assert!(propager(&zones, &graines, &sans).is_empty());
    }

    #[test]
    fn detecteur_avec_un_modele() {
        let modele = FauxModele(vec![("Jeanne Martin", Categorie::Nom, 0.95), ("Garage Martin Frères", Categorie::Societe, 0.9), ("Lyon", Categorie::Societe, 0.9)]);
        let d = Detecteur::avec_modele(Box::new(modele), OptionsDetection::default());
        assert_eq!(d.nom_du_modele(), Some("faux"));
        let t = "Jeanne Martin dirige Garage Martin Frères à Lyon. Martin a signé le 06 12 34 56 78.";
        let v = d.detecter_texte(&z(), t).unwrap();
        let vus: Vec<(&str, Categorie, Source)> = v.iter().map(|x| (x.valeur.as_str(), x.categorie, x.source)).collect();
        assert_eq!(
            vus,
            vec![
                ("Jeanne Martin", Categorie::Nom, Source::Modele),
                ("Garage Martin Frères", Categorie::Societe, Source::Modele),
                ("Martin", Categorie::Nom, Source::Propagation),
                ("06 12 34 56 78", Categorie::Tel, Source::Regle),
            ]
        );
        assert!(test_de_fumee(&FauxModele(vec![("Camille Durand", Categorie::Nom, 0.9)])).is_ok());
        // un modèle cassé ne trouve rien : le test de fumée le dit
        let e = test_de_fumee(&FauxModele(vec![])).unwrap_err();
        assert!(matches!(e, Erreur::Modele { .. }), "{e:?}");
        assert!(test_de_fumee(&FauxModele(vec![("Camille Durand", Categorie::Nom, 0.2)])).is_err());
    }

    #[test]
    fn regles_seules_si_le_modele_est_absent() {
        let (d, raison) = Detecteur::depuis_dossier(Path::new("/dossier/absent"), &OptionsModele::default(), OptionsDetection::default());
        assert!(d.nom_du_modele().is_none());
        assert!(matches!(raison, Some(Erreur::Modele { .. })));
        assert_eq!(valeurs(&d.detecter_texte(&z(), "tél. 06 12 34 56 78").unwrap()), vec!["06 12 34 56 78"]);
    }

    #[test]
    fn dossier_de_listes_illisible() {
        let o = OptionsDetection { dossier_listes: Some(PathBuf::from("/dossier/absent")), ..OptionsDetection::default() };
        let e = Detecteur::regles_seules(o.clone()).detecter_texte(&z(), "texte").unwrap_err();
        assert!(matches!(e, Erreur::Donnees { .. }), "{e:?}");
        // la fonction sans erreur garde les listes incluses
        assert_eq!(detecter_regles(&z(), "tél. 06 12 34 56 78", &o).len(), 1);
    }

    #[test]
    fn texte_en_forme_decomposee() {
        // « é » et « è » en deux caractères, comme dans certains PDF
        let t = "Mme He\u{301}le\u{300}ne DURAND, ne\u{301}e le 14 mars 1991.";
        let v = Detecteur::regles_seules(OptionsDetection::default()).detecter_texte(&z(), t).unwrap();
        assert_eq!(valeurs(&v), vec!["He\u{301}le\u{300}ne DURAND", "14 mars 1991"]);
        for x in &v {
            assert_eq!(&t[x.debut..x.fin], x.valeur);
        }
    }

    #[test]
    fn texte_vide() {
        let d = Detecteur::regles_seules(OptionsDetection::default());
        assert!(d.detecter_texte(&z(), "").unwrap().is_empty());
        assert!(d.detecter_zones(&[]).unwrap().is_empty());
    }
}
