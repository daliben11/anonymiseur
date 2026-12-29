//! DOCX : extraction par zone et caviardage par édition directe du XML.
//!
//! Porté depuis `spikes/docx` (xmlmod, partie, motifs, images).
//!
//! Règles de la crate :
//! - Dépend de `noyau` et de `ocr`. N'appelle pas `detection`.
//! - Un nœud XML non modifié est recopié octet pour octet. Aucun run n'est créé, fusionné ni supprimé.
//! - Une partie non modifiée est recopiée sans décompression.
//! - Une valeur coupée entre plusieurs runs est retirée en entier.
//! - Un nom exige des bornes de mot (risque 8).
//! - Classeur incorporé, partie `altChunk`, objet OLE, image EMF ou WMF, police, partie inconnue :
//!   zone `NonPriseEnCharge`. L'inventaire couvre toutes les parties du paquet.
//!
//! Identifiants de zone :
//! - texte d'une partie XML : `<partie>#<suffixe>`, par exemple `word/document.xml#corps`,
//!   `word/document.xml#revisions_supprimees`, `docProps/core.xml#proprietes`,
//!   `word/_rels/document.xml.rels#liens` ;
//! - image, objet incorporé ou partie non lue : le nom de la partie, par exemple `word/media/image1.png`.

mod images;
mod motifs;
mod paquet;
mod partie;
mod xmlmod;

use images::{ConsigneImage, DetectionImage, ResultatImage};
use motifs::{Moteur, ValeurMoteur};
use noyau::texte::cle_valeur;
use noyau::{
    retirer_chevauchements, ActionSurZone, ActionZone, Categorie, DemandeCaviardage, Detection, Erreur, IdZone, PorteeValeur, Repere, Resultat,
    SortieCaviardage, ValeurACaviarder, Zone,
};
pub use ocr::LecteurOcr;
use paquet::{Paquet, Sorte, Sortie};
use partie::{base_partie, caviarder_partie, id_zone, lire_partie, Consignes, EditionDetection, Etat, PartieLue};
use std::collections::{HashMap, HashSet};

/// Lit toutes les zones du fichier.
///
/// - Chaque endroit qui porte du texte devient une [`Zone`] : corps, en-têtes, pieds, notes, commentaires,
///   révisions supprimées et insérées, auteurs de révision, propriétés, liens, champs, zones de texte, images.
/// - Une zone que la crate ne sait pas lire est rendue avec l'état `Illisible` ou
///   `NonPriseEnCharge` et une raison. Elle n'est JAMAIS passée sous silence :
///   toute partie du paquet qui n'est ni du XML lu ni une image lue devient une zone.
/// - Les images sont lues avec `ocr`. Si `ocr` vaut `None`, chaque image est une zone
///   `Illisible` (« OCR absent »).
/// - Les identifiants de zone sont stables : [`caviarder`] sur les mêmes octets retrouve les mêmes zones.
/// - Erreur seulement si le fichier entier est illisible (pas une archive ZIP, ou pas de partie `word/document.xml`).
///
/// Seule exception à l'inventaire : la miniature (`docProps/thumbnail.*`) n'a pas de zone.
/// [`caviarder`] la retire toujours.
pub fn extraire_zones(octets: &[u8], ocr: Option<&dyn LecteurOcr>) -> Resultat<Vec<Zone>> {
    let paquet = Paquet::lire(octets)?;
    let mut zones = Vec::new();
    for e in &paquet.entrees {
        match paquet.sorte(&e.nom) {
            Sorte::Miniature => {}
            Sorte::Xml => match lire_xml(&paquet, &e.nom, &e.donnees)? {
                Ok(p) => {
                    let internes = zones_internes(&p);
                    zones.extend(p.zones.into_iter().map(|z| z.zone));
                    zones.extend(internes);
                }
                Err(raison) => zones.push(Zone::illisible(e.nom.as_str(), base_partie(&e.nom, false).genre, raison).avec_partie(e.nom.as_str())),
            },
            Sorte::Image => zones.push(images::lire_zone(&e.nom, &e.donnees, ocr)),
            Sorte::NonLue { genre, raison } => zones.push(Zone::non_prise_en_charge(e.nom.as_str(), genre, raison).avec_partie(e.nom.as_str())),
        }
    }
    Ok(zones)
}

/// Lit une partie XML. Une partie mal formée donne `Ok(Err(raison))` : elle devient une zone illisible.
/// Erreur si c'est le document principal : le fichier entier est alors illisible.
fn lire_xml(paquet: &Paquet, nom: &str, donnees: &[u8]) -> Resultat<Result<PartieLue, String>> {
    let principal = paquet.est_principal(nom);
    match lire_partie(nom, donnees, principal) {
        Ok(p) => Ok(Ok(p)),
        Err(e) if principal => Err(Erreur::illisible(format!("{nom} : {e}"))),
        Err(e) => Ok(Err(format!("XML illisible : {e}"))),
    }
}

/// Zones des contenus qu'une partie XML porte et que l'outil ne sait pas lire (données binaires encodées...).
fn zones_internes(p: &PartieLue) -> Vec<Zone> {
    p.non_lus
        .iter()
        .map(|nl| Zone::non_prise_en_charge(id_zone(&p.nom, nl.suffixe), nl.genre, nl.raison.as_str()).avec_partie(p.nom.as_str()))
        .collect()
}

/// Ce que désigne un identifiant de zone.
#[derive(Clone, Debug, PartialEq)]
enum Ref {
    /// Texte lu d'une partie XML : (rang de la partie, suffixe).
    Texte(usize, String),
    /// Contenu non lu à l'intérieur d'une partie XML.
    Interne(usize, String),
    /// Image matricielle.
    Image(usize),
    /// Partie entière non lue (objet incorporé, image vectorielle, XML mal formé).
    Partie(usize),
}

/// État d'une partie pendant le caviardage.
enum Lue {
    Xml(Box<PartieLue>),
    XmlIllisible,
    Image,
    Miniature,
    NonLue,
}

/// La valeur de la demande qui correspond à une détection, pour lui donner son jeton.
fn valeur_de_detection(demande: &DemandeCaviardage, d: &Detection) -> ValeurMoteur {
    let cle = cle_valeur(&d.valeur);
    let jeton = demande
        .remplacements
        .iter()
        .filter(|r| r.valeur.categorie == d.categorie && r.concerne(&d.zone))
        .find(|r| r.valeur.formes().any(|f| cle_valeur(f) == cle))
        .and_then(|r| r.valeur.jeton);
    ValeurMoteur::nouvelle(d.categorie, jeton)
}

/// Extension d'un nom de partie, si elle est courte et simple. Sinon `bin`.
fn extension_sure(nom: &str) -> String {
    let court = nom.rsplit('/').next().unwrap_or(nom);
    match court.rfind('.') {
        Some(p) if p + 1 < court.len() && court.len() - p - 1 <= 8 && court[p + 1..].chars().all(|c| c.is_ascii_alphanumeric()) => court[p + 1..].to_string(),
        _ => "bin".to_string(),
    }
}

/// Nouveau nom de chaque partie dont le nom n'est pas un nom habituel de Word.
/// Clé : ancien nom, en minuscules. Valeur : nouveau nom.
///
/// - Le nouveau nom garde les dossiers habituels du début du chemin et l'extension : `word/media/partie1.png`.
/// - La partie `.rels` d'une partie renommée suit sa partie.
/// - Une cible de relation ou un nom déclaré dans `[Content_Types].xml` sans partie dans l'archive reçoit aussi un
///   nom neutre : ce texte ne doit pas rester dans la sortie.
/// - La règle ne regarde aucune valeur : elle vaut pour tout document.
fn plan_des_noms(paquet: &Paquet, retirees_bas: &HashSet<String>) -> HashMap<String, String> {
    let mut pris: HashSet<String> = paquet.entrees.iter().map(|e| e.nom.to_lowercase()).collect();
    let mut plan: HashMap<String, String> = HashMap::new();
    let mut rang = 0usize;
    let mut neutre = |nom: &str, pris: &mut HashSet<String>| {
        let dossiers: Vec<&str> = nom.split('/').collect();
        let dossiers = &dossiers[..dossiers.len() - 1];
        let gardes: Vec<&str> = dossiers.iter().copied().take_while(|d| paquet::nom_ordinaire(&format!("{d}/"))).collect();
        let ext = extension_sure(nom);
        loop {
            rang += 1;
            let mut n = gardes.join("/");
            if !n.is_empty() {
                n.push('/');
            }
            n.push_str(&format!("partie{rang}.{ext}"));
            if pris.insert(n.to_lowercase()) {
                return n;
            }
        }
    };
    let est_rels = |nom: &str| paquet::source_de_rels(nom).is_some();
    // 1. les parties, sauf les `.rels`
    for e in paquet.entrees.iter().filter(|e| !est_rels(&e.nom)) {
        let bas = e.nom.to_lowercase();
        if !retirees_bas.contains(&bas) && !paquet::nom_ordinaire(&e.nom) {
            let n = neutre(&e.nom, &mut pris);
            plan.insert(bas, n);
        }
    }
    // 2. les `.rels` : elles suivent leur partie
    for e in paquet.entrees.iter().filter(|e| est_rels(&e.nom)) {
        let bas = e.nom.to_lowercase();
        let source = paquet::source_de_rels(&e.nom).unwrap_or_default();
        if let Some(nouvelle) = plan.get(&source).cloned() {
            let (dossier, court) = match nouvelle.rfind('/') {
                Some(p) => (&nouvelle[..=p], &nouvelle[p + 1..]),
                None => ("", nouvelle.as_str()),
            };
            let n = format!("{dossier}_rels/{court}.rels");
            pris.insert(n.to_lowercase());
            plan.insert(bas, n);
        } else if !retirees_bas.contains(&source) && !paquet::nom_ordinaire(&e.nom) {
            let n = neutre(&e.nom, &mut pris);
            plan.insert(bas, n);
        }
    }
    // 3. les noms écrits dans les relations et les types, sans partie dans l'archive
    let existe: HashSet<String> = paquet.entrees.iter().map(|e| e.nom.to_lowercase()).collect();
    let cibles = paquet.relations.iter().filter(|r| !r.externe).map(|r| r.cible_brute.clone());
    for nom in cibles.chain(paquet.types_declares.iter().cloned()) {
        let bas = nom.to_lowercase();
        if !existe.contains(&bas) && !plan.contains_key(&bas) && !nom.is_empty() && !paquet::nom_ordinaire(&nom) {
            let n = neutre(&nom, &mut pris);
            plan.insert(bas, n);
        }
    }
    plan
}

/// Cible d'une relation, relative au dossier de la partie source. `source` vide : la racine du paquet.
fn cible_relative(source: &str, cible: &str) -> String {
    let mut de: Vec<&str> = source.split('/').collect();
    de.pop();
    let vers: Vec<&str> = cible.split('/').collect();
    let commun = de.iter().zip(&vers[..vers.len() - 1]).take_while(|(a, b)| a == b).count();
    let mut o: Vec<&str> = vec![".."; de.len() - commun];
    o.extend(&vers[commun..]);
    o.join("/")
}

/// Écrit le fichier caviardé.
///
/// - Donne un nom neutre à chaque partie dont le nom n'est pas un nom habituel de Word, et met à jour les
///   relations et `[Content_Types].xml`. Un nom de partie peut porter une donnée.
/// - Retire chaque valeur de `demande.remplacements` dans les zones de sa portée, sous toutes ses formes.
/// - Retire chaque détection de `demande.detections` à sa position.
/// - Pose chaque pavé de `demande.paves` (sur une image, en pixels).
/// - Applique chaque action de `demande.actions` et la note dans `actions_appliquees` :
///   `Retirer` une image, un objet incorporé ou une partie non lue ; `Couvrir` une image matricielle.
/// - Remplace par le jeton de la valeur ; traite les révisions selon `demande.options.revisions` ; remplace les
///   champs toujours personnels (`author`, `creator`, `lastModifiedBy`, `Manager`, `Company`, `initials`) ;
///   retire les `rsid` et la miniature ; remplace une image par un pavé après `tours_ocr_max` tours.
/// - Une partie non lue et sans action est recopiée telle quelle et listée dans `parties_non_traitees`.
/// - Ne fait aucun contrôle de sortie : c'est le rôle de la crate `controle`.
/// - Erreur [`noyau::Erreur::DemandeInvalide`] si la demande vise une zone inconnue.
pub fn caviarder(octets: &[u8], demande: &DemandeCaviardage, ocr: Option<&dyn LecteurOcr>) -> Resultat<SortieCaviardage> {
    let paquet = Paquet::lire(octets)?;

    // 1. Lecture de toutes les parties et index des zones.
    let mut lues: Vec<Lue> = Vec::with_capacity(paquet.entrees.len());
    let mut index: HashMap<String, Ref> = HashMap::new();
    for (rang, e) in paquet.entrees.iter().enumerate() {
        lues.push(match paquet.sorte(&e.nom) {
            Sorte::Miniature => Lue::Miniature,
            Sorte::Xml => match lire_xml(&paquet, &e.nom, &e.donnees)? {
                Ok(p) => {
                    for z in &p.zones {
                        index.insert(z.zone.id.0.clone(), Ref::Texte(rang, z.suffixe.to_string()));
                    }
                    for nl in &p.non_lus {
                        index.insert(id_zone(&e.nom, nl.suffixe), Ref::Interne(rang, nl.suffixe.to_string()));
                    }
                    Lue::Xml(Box::new(p))
                }
                Err(_) => {
                    index.insert(e.nom.clone(), Ref::Partie(rang));
                    Lue::XmlIllisible
                }
            },
            Sorte::Image => {
                index.insert(e.nom.clone(), Ref::Image(rang));
                Lue::Image
            }
            Sorte::NonLue { .. } => {
                index.insert(e.nom.clone(), Ref::Partie(rang));
                Lue::NonLue
            }
        });
    }
    let chercher = |zone: &IdZone, quoi: &str| {
        index
            .get(zone.as_str())
            .ok_or_else(|| Erreur::demande(format!("{quoi} : zone inconnue « {zone} »")))
    };

    // 2. Contrôle de la demande.
    let detections = retirer_chevauchements(demande.detections.clone());
    let mut det_xml: HashMap<usize, Vec<EditionDetection>> = HashMap::new();
    let mut det_images: HashMap<usize, Vec<DetectionImage>> = HashMap::new();
    for d in &detections {
        let valeur = valeur_de_detection(demande, d);
        match chercher(&d.zone, "détection")? {
            Ref::Texte(rang, suffixe) => det_xml.entry(*rang).or_default().push(EditionDetection {
                suffixe: suffixe.clone(),
                debut: d.debut,
                fin: d.fin,
                attendu: d.valeur.clone(),
                valeur,
            }),
            Ref::Image(rang) => det_images.entry(*rang).or_default().push(DetectionImage {
                debut: d.debut,
                fin: d.fin,
                attendu: d.valeur.clone(),
                valeur,
            }),
            _ => return Err(Erreur::demande(format!("détection : la zone « {} » n'a pas de texte lu", d.zone))),
        }
    }
    let mut paves: HashMap<usize, Vec<noyau::Boite>> = HashMap::new();
    for p in &demande.paves {
        let zone = p
            .zone
            .as_ref()
            .ok_or_else(|| Erreur::demande("pavé : dans un DOCX, un pavé doit viser la zone d'une image"))?;
        match chercher(zone, "pavé")? {
            Ref::Image(rang) if p.repere == Repere::Pixels => paves.entry(*rang).or_default().push(p.boite),
            Ref::Image(_) => return Err(Erreur::demande(format!("pavé : la boîte de la zone « {zone} » doit être en pixels"))),
            _ => return Err(Erreur::demande(format!("pavé : la zone « {zone} » n'est pas une image"))),
        }
    }
    // (rang de la partie) -> action sur la partie entière ; (rang, suffixe) pour un contenu interne
    let mut retirer: HashSet<usize> = HashSet::new();
    let mut couvrir: HashSet<usize> = HashSet::new();
    let mut internes: HashMap<usize, Vec<String>> = HashMap::new();
    let mut actions_appliquees: Vec<ActionSurZone> = Vec::new();
    let mut zones_vues: HashSet<&IdZone> = HashSet::new();
    for a in demande.actions.iter().rev() {
        // la dernière action sur une zone gagne
        if !zones_vues.insert(&a.zone) {
            continue;
        }
        match (chercher(&a.zone, "action")?, a.action) {
            (Ref::Image(rang), ActionZone::Couvrir) => {
                couvrir.insert(*rang);
            }
            (Ref::Image(rang) | Ref::Partie(rang), ActionZone::Retirer) => {
                retirer.insert(*rang);
            }
            (Ref::Interne(rang, suffixe), ActionZone::Retirer) => internes.entry(*rang).or_default().push(suffixe.clone()),
            (Ref::Partie(_) | Ref::Interne(..), ActionZone::Couvrir) => {
                return Err(Erreur::demande(format!(
                    "action : la zone « {} » ne peut pas être couverte. Retirez-la.",
                    a.zone
                )));
            }
            (Ref::Texte(..), _) => {
                return Err(Erreur::demande(format!(
                    "action : la zone « {} » est un texte lu. Seuls une image, un objet incorporé ou une partie non lue se retirent ou se couvrent.",
                    a.zone
                )));
            }
        }
        actions_appliquees.push(a.clone());
    }
    actions_appliquees.reverse();

    // 3. Valeurs : celles de tout le document, et celles limitées à des zones.
    let globales: Vec<&ValeurACaviarder> = demande
        .remplacements
        .iter()
        .filter(|r| r.portee == PorteeValeur::Document)
        .map(|r| &r.valeur)
        .collect();
    let global = Moteur::nouveau(&globales);
    let mut par_zone: HashMap<&IdZone, Vec<&ValeurACaviarder>> = HashMap::new();
    for r in &demande.remplacements {
        if let PorteeValeur::Zones(zones) = &r.portee {
            for z in zones {
                match chercher(z, "valeur")? {
                    Ref::Texte(..) | Ref::Image(_) => par_zone.entry(z).or_default().push(&r.valeur),
                    _ => return Err(Erreur::demande(format!("valeur : la zone « {z} » n'a pas de texte lu"))),
                }
            }
        }
    }
    // (rang de la partie XML) -> [(suffixe, moteur)]
    let mut restreints: HashMap<usize, Vec<(String, Moteur)>> = HashMap::new();
    // (rang de l'image) -> moteur des valeurs du document et de la zone
    let mut moteurs_images: HashMap<usize, Moteur> = HashMap::new();
    for (zone, valeurs) in &par_zone {
        match &index[zone.as_str()] {
            Ref::Texte(rang, suffixe) => restreints.entry(*rang).or_default().push((suffixe.clone(), Moteur::nouveau(valeurs))),
            Ref::Image(rang) => {
                let toutes: Vec<&ValeurACaviarder> = globales.iter().copied().chain(valeurs.iter().copied()).collect();
                moteurs_images.insert(*rang, Moteur::nouveau(&toutes));
            }
            _ => {}
        }
    }

    // 4. Parties retirées : la miniature, et les parties que l'utilisateur retire. Leurs relations partent aussi.
    let nom_bas = |rang: usize| paquet.entrees[rang].nom.to_lowercase();
    let mut parties_retirees_bas: HashSet<String> = retirer.iter().map(|r| nom_bas(*r)).collect();
    for (rang, l) in lues.iter().enumerate() {
        if matches!(l, Lue::Miniature) {
            parties_retirees_bas.insert(nom_bas(rang));
        }
    }
    let mut relations_a_retirer: HashMap<String, HashSet<String>> = HashMap::new();
    let mut rids_a_retirer: HashMap<String, HashSet<String>> = HashMap::new();
    for r in paquet.relations.iter().filter(|r| !r.externe && parties_retirees_bas.contains(&r.cible)) {
        relations_a_retirer.entry(r.rels.clone()).or_default().insert(r.id.clone());
        rids_a_retirer.entry(r.source.clone()).or_default().insert(r.id.clone());
    }
    let types_a_retirer: HashSet<String> = parties_retirees_bas.iter().map(|n| format!("/{n}")).collect();

    // 4 bis. Noms des parties. Un nom que Word ne donne pas lui-même peut porter une donnée
    // (`word/media/photo_camille_lefevre.png`). Une partie gardée dont le nom n'est pas habituel est renommée.
    let renommages = plan_des_noms(&paquet, &parties_retirees_bas);
    let nom_de_sortie = |bas: &str, d_origine: &str| renommages.get(bas).cloned().unwrap_or_else(|| d_origine.to_string());
    // (partie .rels) -> (identifiant de relation -> nouvelle cible)
    let mut cibles_a_reecrire: HashMap<String, HashMap<String, String>> = HashMap::new();
    if !renommages.is_empty() {
        let casse: HashMap<String, &str> = paquet.entrees.iter().map(|e| (e.nom.to_lowercase(), e.nom.as_str())).collect();
        for r in paquet.relations.iter().filter(|r| !r.externe) {
            let source_bouge = renommages.contains_key(&r.source);
            if !source_bouge && !renommages.contains_key(&r.cible) {
                continue;
            }
            let source = nom_de_sortie(&r.source, casse.get(&r.source).copied().unwrap_or(r.source.as_str()));
            let cible = nom_de_sortie(&r.cible, casse.get(&r.cible).copied().unwrap_or(r.cible_brute.as_str()));
            cibles_a_reecrire
                .entry(r.rels.clone())
                .or_default()
                .insert(r.id.clone(), cible_relative(&source, &cible));
        }
    }
    let types_a_renommer: HashMap<String, String> = renommages.iter().map(|(a, n)| (format!("/{a}"), format!("/{n}"))).collect();

    // 5. Écriture, partie par partie.
    let mut etat = Etat::default();
    let rang_max = |c: Categorie| {
        let demandes = demande.remplacements.iter().filter_map(|r| r.valeur.jeton);
        demandes.filter(|j| j.categorie == c).map(|j| j.rang).max().unwrap_or(0)
    };
    etat.rang_auteur = rang_max(Categorie::Auteur);
    etat.rang_societe = rang_max(Categorie::Societe);
    let mut sortie = SortieCaviardage::nouvelle(Vec::new());
    let mut plan: HashMap<usize, Sortie> = HashMap::new();
    for (rang, (e, lue)) in paquet.entrees.iter().zip(lues).enumerate() {
        let bas = e.nom.to_lowercase();
        // les relations d'une partie retirée partent avec elle
        let orpheline = paquet::source_de_rels(&e.nom).is_some_and(|s| parties_retirees_bas.contains(&s));
        if parties_retirees_bas.contains(&bas) || orpheline {
            sortie.parties_retirees.push(e.nom.clone());
            plan.insert(e.index, Sortie::Retirer);
            continue;
        }
        let nouveau: Option<Vec<u8>> = match lue {
            Lue::Miniature => None,
            Lue::Xml(p) => {
                let consignes = Consignes {
                    global: &global,
                    restreints: restreints
                        .get(&rang)
                        .map(|v| v.iter().map(|(s, m)| (s.clone(), m)).collect())
                        .unwrap_or_default(),
                    detections: det_xml.remove(&rang).unwrap_or_default(),
                    revisions: demande.options.revisions,
                    rids_a_retirer: rids_a_retirer.get(&bas).cloned().unwrap_or_default(),
                    relations_a_retirer: relations_a_retirer.get(&e.nom).cloned().unwrap_or_default(),
                    types_a_retirer: if bas == "[content_types].xml" {
                        types_a_retirer.clone()
                    } else {
                        HashSet::new()
                    },
                    internes_a_retirer: internes.get(&rang).cloned().unwrap_or_default(),
                    cibles_a_reecrire: cibles_a_reecrire.get(&e.nom).cloned().unwrap_or_default(),
                    types_a_renommer: if bas == "[content_types].xml" {
                        types_a_renommer.clone()
                    } else {
                        HashMap::new()
                    },
                };
                // les contenus non lus que l'utilisateur ne retire pas restent dans la sortie
                for nl in p.non_lus.iter().filter(|nl| !consignes.internes_a_retirer.iter().any(|s| s == nl.suffixe)) {
                    sortie.parties_non_traitees.push(id_zone(&e.nom, nl.suffixe));
                }
                caviarder_partie(*p, &e.donnees, &consignes, &mut etat)?
            }
            Lue::Image => {
                let consigne = ConsigneImage {
                    mode: demande.options.images,
                    tours_max: demande.options.tours_ocr_max,
                    moteur: moteurs_images.get(&rang).unwrap_or(&global),
                    valeurs: {
                        let id = IdZone::from(e.nom.as_str());
                        let mut v: Vec<ValeurACaviarder> = demande.valeurs_pour(&id).cloned().collect();
                        for d in demande.detections_pour(&id) {
                            if !v.iter().any(|x| x.formes().any(|f| f == d.valeur)) {
                                v.push(ValeurACaviarder::nouvelle(d.categorie, d.valeur.clone()));
                            }
                        }
                        v
                    },
                    paves: paves.remove(&rang).unwrap_or_default(),
                    detections: det_images.remove(&rang).unwrap_or_default(),
                    couvrir: couvrir.contains(&rang),
                };
                match images::traiter(&e.nom, &e.donnees, &consigne, ocr, &mut etat)? {
                    ResultatImage::Remplacee(d) => Some(d),
                    ResultatImage::NonTraitee(raison) => {
                        sortie.parties_non_traitees.push(e.nom.clone());
                        etat.avertissements
                            .push(format!("{} : {raison}. L'image reste telle quelle dans la sortie.", e.nom));
                        None
                    }
                }
            }
            Lue::XmlIllisible | Lue::NonLue => {
                sortie.parties_non_traitees.push(e.nom.clone());
                None
            }
        };
        if let Some(d) = nouveau {
            plan.insert(e.index, Sortie::Remplacer(d));
        }
    }
    let nouveaux_noms: HashMap<usize, String> = paquet
        .entrees
        .iter()
        .filter_map(|e| renommages.get(&e.nom.to_lowercase()).map(|n| (e.index, n.clone())))
        .collect();
    sortie.octets = paquet::ecrire(octets, |i| plan.remove(&i).unwrap_or(Sortie::Copier), |i| nouveaux_noms.get(&i).cloned())?;
    if !nouveaux_noms.is_empty() {
        // le message ne répète pas les anciens noms : ils peuvent porter une donnée
        etat.avertissements.push(format!(
            "{} partie(s) du fichier avaient un nom inhabituel. L'outil leur a donné un nom neutre.",
            nouveaux_noms.len()
        ));
    }
    sortie.remplacements = etat.remplacements_faits();
    sortie.actions_appliquees = actions_appliquees;
    if paquet.entrees.iter().any(|e| e.nom.to_lowercase().starts_with("_xmlsignatures/")) {
        sortie
            .avertissements
            .push("Le document porte une signature numérique. Elle n'est plus valide après le caviardage.".to_string());
    }
    for a in etat.avertissements {
        if !sortie.avertissements.contains(&a) {
            sortie.avertissements.push(a);
        }
    }
    Ok(sortie)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::images::tests::{mots_de_test, png_blanc, FauxOcr};
    use crate::paquet::tests::archive;
    use noyau::{Boite, EtatLecture, GenreZone, ModeRevisions, PaveDemande, RemplacementDemande, Source, TableJetons};

    const TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="a"/><Override PartName="/word/embeddings/classeur1.xlsx" ContentType="b"/><Override PartName="/docProps/thumbnail.jpeg" ContentType="image/jpeg"/></Types>"#;
    const RACINE: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail" Target="docProps/thumbnail.jpeg"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#;
    const DOCUMENT: &str = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:r><w:t>Dossier de Cam</w:t></w:r><w:r><w:t>ille Lefèvre, SIREN 813 479 268.</w:t></w:r></w:p><w:altChunk r:id="rId3"/><w:p><w:r><w:object><o:OLEObject r:id="rId2"/></w:object></w:r><w:r><w:drawing><a:blip r:embed="rId4"/></w:drawing></w:r><w:r><w:drawing><a:blip r:embed="rId5"/></w:drawing></w:r></w:p></w:body></w:document>"#;
    const RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://x/relationships/hyperlink" Target="mailto:camille.lefevre@exemple.fr" TargetMode="External"/><Relationship Id="rId2" Type="http://x/relationships/package" Target="embeddings/classeur1.xlsx"/><Relationship Id="rId3" Type="http://x/relationships/aFChunk" Target="import.html"/><Relationship Id="rId4" Type="http://x/relationships/image" Target="media/image1.png"/><Relationship Id="rId5" Type="http://x/relationships/image" Target="media/image2.emf"/></Relationships>"#;
    const CORE: &str = r#"<cp:coreProperties xmlns:cp="a" xmlns:dc="b"><dc:creator>Camille Lefèvre</dc:creator></cp:coreProperties>"#;

    fn docx() -> Vec<u8> {
        let png = png_blanc(200, 60);
        archive(&[
            ("[Content_Types].xml", TYPES.as_bytes()),
            ("_rels/.rels", RACINE.as_bytes()),
            ("word/document.xml", DOCUMENT.as_bytes()),
            ("word/_rels/document.xml.rels", RELS.as_bytes()),
            ("docProps/core.xml", CORE.as_bytes()),
            ("docProps/thumbnail.jpeg", b"miniature"),
            ("word/embeddings/classeur1.xlsx", b"PK classeur avec Camille Lefevre"),
            ("word/import.html", b"<html><body>Camille Lefevre</body></html>"),
            ("word/media/image1.png", &png),
            ("word/media/image2.emf", b"EMF"),
        ])
    }

    fn demande() -> (DemandeCaviardage, TableJetons) {
        let mut table = TableJetons::nouvelle();
        let d = DemandeCaviardage::depuis_valeurs(crate::motifs::tests::valeurs_de_test(), &mut table);
        (d, table)
    }

    fn partie(octets: &[u8], nom: &str) -> Option<String> {
        let p = Paquet::lire(octets).unwrap();
        p.entrees.iter().find(|e| e.nom == nom).map(|e| String::from_utf8_lossy(&e.donnees).to_string())
    }

    #[test]
    fn nom_de_partie_qui_porte_une_donnee() {
        let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="a"/><Override PartName="/customXml/Camille_Lef%C3%A8vre.xml" ContentType="b"/></Types>"#;
        let document = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:r><w:t>Bonjour.</w:t></w:r><w:r><w:drawing><a:blip r:embed="rId1"/></w:drawing></w:r></w:p></w:body></w:document>"#;
        let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://x/relationships/image" Target="media/photo_camille_lefevre.png"/><Relationship Id="rId2" Type="http://x/relationships/customXml" Target="../customXml/Camille_Lef%C3%A8vre.xml"/></Relationships>"#;
        let rels_donnees = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://x/relationships/customXmlProps" Target="itemProps1.xml"/></Relationships>"#;
        let png = png_blanc(200, 60);
        let a = archive(&[
            ("[Content_Types].xml", types.as_bytes()),
            ("_rels/.rels", RACINE.as_bytes()),
            ("word/document.xml", document.as_bytes()),
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            ("word/media/photo_camille_lefevre.png", &png),
            ("customXml/Camille_Lefèvre.xml", b"<donnees>rien</donnees>"),
            ("customXml/_rels/Camille_Lefèvre.xml.rels", rels_donnees.as_bytes()),
            ("customXml/itemProps1.xml", b"<p/>"),
        ]);
        let ocr = FauxOcr::nouveau(vec![]);
        let (d, _) = demande();
        let s = caviarder(&a, &d, Some(&ocr)).unwrap();
        let p = Paquet::lire(&s.octets).unwrap();
        let noms: Vec<&str> = p.entrees.iter().map(|e| e.nom.as_str()).collect();
        assert_eq!(
            noms,
            vec![
                "[Content_Types].xml",
                "_rels/.rels",
                "word/document.xml",
                "word/_rels/document.xml.rels",
                "word/media/partie1.png",
                "customXml/partie2.xml",
                "customXml/_rels/partie2.xml.rels",
                "customXml/itemProps1.xml"
            ]
        );
        // les relations et les types suivent le nouveau nom
        let rels_sortie = partie(&s.octets, "word/_rels/document.xml.rels").unwrap();
        assert!(rels_sortie.contains(r#"Target="media/partie1.png""#), "{rels_sortie}");
        assert!(rels_sortie.contains(r#"Target="../customXml/partie2.xml""#), "{rels_sortie}");
        assert!(partie(&s.octets, "[Content_Types].xml").unwrap().contains(r#"PartName="/customXml/partie2.xml""#));
        let hors_racine = p.relations.iter().filter(|r| !r.externe && !r.source.is_empty());
        assert_eq!(hors_racine.clone().count(), 3);
        assert!(hors_racine.clone().all(|r| p.entrees.iter().any(|e| e.nom.to_lowercase() == r.cible)));
        // le nom n'est plus nulle part dans le fichier
        let bas = String::from_utf8_lossy(&s.octets).to_lowercase();
        assert!(!bas.contains("lefevre") && !bas.contains("lef%c3%a8vre") && !bas.contains("lefèvre"));
        assert!(s.avertissements.iter().any(|m| m.contains("nom inhabituel")));
        assert!(s.avertissements.iter().all(|m| !m.to_lowercase().contains("lefevre")));
    }

    #[test]
    fn contenu_encode_en_base64() {
        // « Camille Lefèvre, SIREN 813 479 268 » en base64
        let encode = "Q2FtaWxsZSBMZWbDqHZyZSwgU0lSRU4gODEzIDQ3OSAyNjg=";
        let item = format!(r#"<donnees><bloc>{encode}</bloc><note>Texte simple</note><empreinte>d41d8cd98f00b204e9800998ecf8427e</empreinte></donnees>"#);
        let a = archive(&[
            ("[Content_Types].xml", TYPES.as_bytes()),
            ("_rels/.rels", RACINE.as_bytes()),
            ("word/document.xml", DOCUMENT.as_bytes()),
            ("customXml/item1.xml", item.as_bytes()),
        ]);
        let zones = extraire_zones(&a, None).unwrap();
        let z = zones.iter().find(|z| z.id.as_str() == "customXml/item1.xml#donnees_binaires").unwrap();
        assert!(matches!(z.etat, EtatLecture::NonPriseEnCharge { .. }));
        // le texte simple et l'empreinte restent lus
        let lue = zones.iter().find(|z| z.id.as_str().starts_with("customXml/item1.xml") && z.etat == EtatLecture::Lue).unwrap();
        assert!(lue.texte.contains("Texte simple") && lue.texte.contains("d41d8cd9"));
        // sans action : le contenu reste, et la sortie le dit
        let (mut d, _) = demande();
        let s = caviarder(&a, &d, None).unwrap();
        assert!(s.parties_non_traitees.contains(&"customXml/item1.xml#donnees_binaires".to_string()));
        // l'utilisateur le retire
        d.actions.push(ActionSurZone {
            zone: IdZone::from("customXml/item1.xml#donnees_binaires"),
            action: ActionZone::Retirer,
        });
        let s = caviarder(&a, &d, None).unwrap();
        let sortie = partie(&s.octets, "customXml/item1.xml").unwrap();
        assert_eq!(
            sortie,
            r#"<donnees><bloc></bloc><note>Texte simple</note><empreinte>d41d8cd98f00b204e9800998ecf8427e</empreinte></donnees>"#
        );
    }

    #[test]
    fn inventaire_de_toutes_les_parties() {
        let ocr = FauxOcr::nouveau(mots_de_test());
        let zones = extraire_zones(&docx(), Some(&ocr)).unwrap();
        let etat = |id: &str| {
            zones
                .iter()
                .find(|z| z.id.as_str() == id)
                .unwrap_or_else(|| panic!("zone {id} absente"))
                .etat
                .clone()
        };
        assert_eq!(etat("word/document.xml#corps"), EtatLecture::Lue);
        assert_eq!(etat("docProps/core.xml#proprietes"), EtatLecture::Lue);
        assert_eq!(etat("word/_rels/document.xml.rels#liens"), EtatLecture::Lue);
        assert_eq!(etat("word/media/image1.png"), EtatLecture::Lue);
        for id in ["word/embeddings/classeur1.xlsx", "word/import.html", "word/media/image2.emf"] {
            assert!(matches!(etat(id), EtatLecture::NonPriseEnCharge { .. }), "{id}");
        }
        // la miniature n'a pas de zone : elle est toujours retirée
        assert!(!zones.iter().any(|z| z.id.as_str().contains("thumbnail")));
        let corps = zones.iter().find(|z| z.genre == GenreZone::Corps).unwrap();
        assert_eq!(corps.texte, "Dossier de Camille Lefèvre, SIREN 813 479 268.");
        for z in &zones {
            z.verifier().unwrap();
        }
        // sans OCR : l'image est illisible, pas « lue »
        let zones = extraire_zones(&docx(), None).unwrap();
        assert!(matches!(
            zones
                .iter()
                .find(|z| z.genre == GenreZone::Image && z.id.as_str().ends_with(".png"))
                .unwrap()
                .etat,
            EtatLecture::Illisible { .. }
        ));
    }

    #[test]
    fn caviardage_par_valeurs() {
        let ocr = FauxOcr::nouveau(mots_de_test());
        let (d, _) = demande();
        let s = caviarder(&docx(), &d, Some(&ocr)).unwrap();
        let document = partie(&s.octets, "word/document.xml").unwrap();
        assert!(
            document.contains("Dossier de [NOM_1]</w:t>") && document.contains(", SIREN [SIREN_1].</w:t>"),
            "{document}"
        );
        assert_eq!(partie(&s.octets, "docProps/core.xml").unwrap(), CORE.replace("Camille Lefèvre", "[NOM_1]"));
        assert!(partie(&s.octets, "word/_rels/document.xml.rels")
            .unwrap()
            .contains(r#"Target="mailto:EMAIL_1""#));
        // la miniature part, avec sa relation et son type
        assert_eq!(s.parties_retirees, vec!["docProps/thumbnail.jpeg".to_string()]);
        assert!(partie(&s.octets, "docProps/thumbnail.jpeg").is_none());
        assert!(!partie(&s.octets, "_rels/.rels").unwrap().contains("thumbnail"));
        assert!(!partie(&s.octets, "[Content_Types].xml").unwrap().contains("thumbnail"));
        // les parties non lues restent et sont annoncées
        assert_eq!(
            s.parties_non_traitees,
            vec!["word/embeddings/classeur1.xlsx", "word/import.html", "word/media/image2.emf"]
        );
        // elles reçoivent un nom neutre : « classeur1 » et « import » ne sont pas des noms que Word donne
        assert!(partie(&s.octets, "word/import.html").is_none());
        assert!(partie(&s.octets, "word/partie2.html").unwrap().contains("Camille"));
        assert!(partie(&s.octets, "word/_rels/document.xml.rels").unwrap().contains(r#"Target="embeddings/partie1.xlsx""#));
        assert!(partie(&s.octets, "[Content_Types].xml").unwrap().contains(r#"PartName="/word/embeddings/partie1.xlsx""#));
        // 4 zones touchées : corps (2 jetons), propriété, lien, image
        assert_eq!(s.remplacements.len(), 5);
        assert_eq!(s.total_remplacements(), 5);
        // les zones de la sortie se relisent, avec les mêmes identifiants
        let apres = extraire_zones(&s.octets, Some(&ocr)).unwrap();
        assert!(apres
            .iter()
            .any(|z| z.id.as_str() == "word/document.xml#corps" && z.texte == "Dossier de [NOM_1], SIREN [SIREN_1]."));
    }

    #[test]
    fn actions_sur_les_zones_non_lues() {
        let ocr = FauxOcr::nouveau(mots_de_test());
        let (mut d, _) = demande();
        for (zone, action) in [
            ("word/embeddings/classeur1.xlsx", ActionZone::Retirer),
            ("word/import.html", ActionZone::Retirer),
            ("word/media/image2.emf", ActionZone::Retirer),
            ("word/media/image1.png", ActionZone::Couvrir),
        ] {
            d.actions.push(ActionSurZone { zone: zone.into(), action });
        }
        let s = caviarder(&docx(), &d, Some(&ocr)).unwrap();
        assert_eq!(s.actions_appliquees.len(), 4);
        assert!(s.parties_non_traitees.is_empty());
        for nom in ["word/embeddings/classeur1.xlsx", "word/import.html", "word/media/image2.emf"] {
            assert!(partie(&s.octets, nom).is_none(), "{nom}");
        }
        let document = partie(&s.octets, "word/document.xml").unwrap();
        assert!(
            !document.contains("altChunk") && !document.contains("OLEObject") && !document.contains("rId5"),
            "{document}"
        );
        assert!(document.contains(r#"r:embed="rId4""#));
        let rels = partie(&s.octets, "word/_rels/document.xml.rels").unwrap();
        assert!(
            !rels.contains("rId2\"") && !rels.contains("rId3\"") && !rels.contains("rId5\"") && rels.contains("rId4\""),
            "{rels}"
        );
        assert!(!partie(&s.octets, "[Content_Types].xml").unwrap().contains("classeur1"));
        // plus aucune zone non lue dans la sortie
        let apres = extraire_zones(&s.octets, Some(&FauxOcr::nouveau(vec![]))).unwrap();
        assert!(apres.iter().all(|z| z.est_lue()), "{apres:?}");
    }

    #[test]
    fn demandes_invalides() {
        let (mut d, _) = demande();
        d.actions.push(ActionSurZone {
            zone: "zone/inconnue".into(),
            action: ActionZone::Retirer,
        });
        assert!(matches!(caviarder(&docx(), &d, None), Err(Erreur::DemandeInvalide { .. })));
        let (mut d, _) = demande();
        d.actions.push(ActionSurZone {
            zone: "word/media/image2.emf".into(),
            action: ActionZone::Couvrir,
        });
        assert!(matches!(caviarder(&docx(), &d, None), Err(Erreur::DemandeInvalide { .. })));
        let (mut d, _) = demande();
        d.actions.push(ActionSurZone {
            zone: "word/document.xml#corps".into(),
            action: ActionZone::Retirer,
        });
        assert!(matches!(caviarder(&docx(), &d, None), Err(Erreur::DemandeInvalide { .. })));
        let (mut d, _) = demande();
        d.paves.push(PaveDemande {
            zone: Some("word/document.xml#corps".into()),
            page: None,
            repere: Repere::Pixels,
            boite: Boite::nouvelle(0.0, 0.0, 1.0, 1.0),
        });
        assert!(matches!(caviarder(&docx(), &d, None), Err(Erreur::DemandeInvalide { .. })));
        let (mut d, _) = demande();
        d.remplacements.push(RemplacementDemande {
            valeur: ValeurACaviarder::nouvelle(Categorie::Nom, "Rose"),
            portee: PorteeValeur::Zones(vec!["nulle part".into()]),
        });
        assert!(matches!(caviarder(&docx(), &d, None), Err(Erreur::DemandeInvalide { .. })));
        assert!(matches!(
            caviarder(b"pas un docx", &DemandeCaviardage::default(), None),
            Err(Erreur::DocumentIllisible { .. })
        ));
    }

    #[test]
    fn detections_avec_jeton_de_la_table() {
        let ocr = FauxOcr::nouveau(mots_de_test());
        let zones = extraire_zones(&docx(), Some(&ocr)).unwrap();
        let corps = zones.iter().find(|z| z.genre == GenreZone::Corps).unwrap();
        let image = zones.iter().find(|z| z.id.as_str() == "word/media/image1.png").unwrap();
        let pos = |z: &Zone, v: &str| {
            let d = z.texte.find(v).unwrap();
            (d, d + v.len())
        };
        let (a, b) = pos(corps, "Camille Lefèvre");
        let (c, e) = pos(image, "responsable");
        let detections = vec![
            Detection::dans_zone(corps, a, b, Categorie::Nom, Source::Modele, 0.9, "test").unwrap(),
            Detection::dans_zone(image, c, e, Categorie::Autre, Source::Manuelle, 1.0, "test").unwrap(),
        ];
        let mut table = TableJetons::nouvelle();
        let mut d = DemandeCaviardage::depuis_detections(&detections, &mut table);
        // seules les positions comptent ici : les valeurs sont limitées à une zone sans rapport
        for r in d.remplacements.iter_mut() {
            r.portee = PorteeValeur::Zones(vec!["docProps/core.xml#proprietes".into()]);
        }
        d.options.revisions = ModeRevisions::Garder;
        let s = caviarder(&docx(), &d, Some(&ocr)).unwrap();
        let document = partie(&s.octets, "word/document.xml").unwrap();
        // le jeton vient de la demande : aucune valeur n'a de portée sur le corps, donc jeton sans rang
        assert!(
            document.contains("Dossier de [NOM]</w:t>") && document.contains(", SIREN 813 479 268."),
            "{document}"
        );
        // la valeur limitée à la zone des propriétés y est retirée
        assert!(partie(&s.octets, "docProps/core.xml").unwrap().contains("[NOM_1]"));
        let img = image::load_from_memory(&partie_octets(&s.octets, "word/media/image1.png")).unwrap().to_rgba8();
        assert_eq!(img.get_pixel(50, 46).0, [0, 0, 0, 255]);
        assert_ne!(img.get_pixel(75, 16).0, [0, 0, 0, 255]);
        // une détection hors du texte est refusée
        let mut fausse = detections[0].clone();
        fausse.valeur = "autre chose".into();
        let d = DemandeCaviardage {
            detections: vec![fausse],
            ..Default::default()
        };
        assert!(matches!(caviarder(&docx(), &d, Some(&ocr)), Err(Erreur::PositionInvalide { .. })));
    }

    fn partie_octets(octets: &[u8], nom: &str) -> Vec<u8> {
        Paquet::lire(octets).unwrap().entrees.into_iter().find(|e| e.nom == nom).unwrap().donnees
    }

    #[test]
    fn partie_xml_mal_formee() {
        let a = archive(&[
            ("word/document.xml", DOCUMENT.as_bytes()),
            ("word/header1.xml", b"<w:hdr><w:p>"),
            ("customXml/item1.xml", b"<racine><nom>Camille Lefevre</nom></racine>"),
        ]);
        let zones = extraire_zones(&a, None).unwrap();
        let entete = zones.iter().find(|z| z.id.as_str() == "word/header1.xml").unwrap();
        assert!(matches!(entete.etat, EtatLecture::Illisible { .. }));
        assert_eq!(entete.genre, GenreZone::EnTete);
        // une partie customXml en XML est lue en entier
        assert!(zones
            .iter()
            .any(|z| z.id.as_str() == "customXml/item1.xml#texte" && z.texte == "Camille Lefevre"));
        let (d, _) = demande();
        let s = caviarder(&a, &d, None).unwrap();
        assert_eq!(s.parties_non_traitees, vec!["word/header1.xml"]);
        assert_eq!(partie(&s.octets, "customXml/item1.xml").unwrap(), "<racine><nom>[NOM_1]</nom></racine>");
        // document principal mal formé : le fichier entier est refusé
        let a = archive(&[("word/document.xml", b"<w:document>")]);
        assert!(matches!(extraire_zones(&a, None), Err(Erreur::DocumentIllisible { .. })));
    }
}
