//! PDF : extraction par zone avec boîtes, caviardage, rendu de page.
//!
//! Porté depuis le prototype `spikes/pdf/spike-pdf` (lopdf pour l'édition, hayro pour le rendu).
//!
//! Règles de la crate :
//! - Dépend de `noyau` et de `ocr`. N'appelle pas `detection`.
//! - Le fichier est réécrit en entier : anciennes révisions, `/Info`, `/Metadata`, pièces jointes
//!   retirés ; annotations et champs qui portent une valeur retirés ; nouvel `/ID`.
//! - Une page que l'interprète ne comprend pas passe par le repli image (rendu, OCR, pavés).
//! - Les boîtes de texte sont en points PDF, dans l'espace de la page. Les boîtes d'une image
//!   sont en pixels de cette image.
//!
//! Zones rendues par [`extraire_zones`] :
//!
//! | Identifiant | Genre | Contenu |
//! |---|---|---|
//! | `info` | métadonnées | dictionnaire `/Info` |
//! | `xmp` | métadonnées | paquets XMP (`/Metadata`) |
//! | `page:N/corps` | corps | texte de la page N, dans l'ordre du flux |
//! | `page:N/image:K` | image ou scan | image de l'objet K, lue par l'OCR |
//! | `page:N/annot:R` | annotation | annotation de rang R dans `/Annots` |
//! | `page:N/champ:R` | champ | champ de formulaire de rang R dans `/Annots` |
//! | `champ:K` | champ | champ de formulaire sans place sur une page (objet K) |
//! | `structure` | structure | signets, noms, textes de remplacement, actions |
//!
//! États de lecture : une page non comprise sans OCR, une image sans OCR et une lecture OCR
//! refusée donnent `Illisible`, avec la raison. Un PDF chiffré est une erreur
//! [`noyau::Erreur::DocumentChiffre`] : aucune zone n'est rendue.

mod caviardage;
mod document;
mod images;
mod interprete;
mod police;
mod recherche;
mod relecture;
mod std14;

use document::{PageLue, ZONE_INFO, ZONE_STRUCTURE, ZONE_XMP};
use interprete::{app, inverse, quad_de};
use lopdf::ObjectId;
use noyau::{BoiteTexte, DemandeCaviardage, Erreur, GenreZone, Quad, Repere, Resultat, SortieCaviardage, Zone};
pub use ocr::{DynamicImage, LecteurOcr};
use std::collections::HashSet;

/// Résolution du rendu d'une page non comprise, à l'extraction. Même valeur que
/// `OptionsCaviardage::dpi` par défaut : les positions lues restent valables au caviardage.
const DPI_EXTRACTION: f32 = 200.0;

/// Lit toutes les zones du fichier.
///
/// - Chaque endroit qui porte du texte devient une [`Zone`] : corps de page (avec boîtes), métadonnées, annotations, champs, signets et structure, images, pages scannées.
/// - Une zone que la crate ne sait pas lire est rendue avec l'état `Illisible` et une raison.
///   Elle n'est JAMAIS passée sous silence : police sans table de caractères, image dans un
///   format non géré, page dont l'OCR échoue.
/// - Une page non comprise est rendue en image puis lue par l'OCR : sa zone `page:N/corps` porte
///   alors le texte lu (origine `Ocr`).
/// - Les images sont lues avec `ocr`. Si `ocr` vaut `None`, chaque image est une zone
///   `Illisible` (« OCR absent »).
/// - Les identifiants de zone sont stables : [`caviarder`] sur les mêmes octets retrouve les mêmes zones.
/// - Erreur seulement si le fichier entier est illisible (pas un PDF, ou PDF chiffré : [`noyau::Erreur::DocumentChiffre`]).
pub fn extraire_zones(octets: &[u8], ocr: Option<&dyn LecteurOcr>) -> Resultat<Vec<Zone>> {
    let doc = document::ouvrir(octets)?;
    let mut zones: Vec<Zone> = Vec::new();
    if let Some(t) = document::texte_info(&doc).filter(|t| !t.is_empty()) {
        zones.push(Zone::lue(ZONE_INFO, GenreZone::Metadonnee, t).avec_partie("/Info"));
    }
    if let Some(t) = document::texte_xmp(&doc).filter(|t| !t.is_empty()) {
        zones.push(Zone::lue(ZONE_XMP, GenreZone::Metadonnee, t).avec_partie("métadonnées XMP"));
    }
    let pages: Vec<PageLue> = document::lire_pages(&doc, octets, ocr);
    let mut rendu: Option<images::Rendu> = None;
    let mut textes_caches: Vec<String> = Vec::new();
    for (rang, p) in pages.iter().enumerate() {
        let partie = format!("page {}", p.numero);
        textes_caches.extend(p.a.textes_caches.iter().cloned());
        if p.comprise() {
            let boites: Vec<BoiteTexte> = p
                .texte
                .mots
                .iter()
                .map(|(a, b)| BoiteTexte {
                    debut: p.texte.portees[*a].0,
                    fin: p.texte.portees[*b].1,
                    page: Some(p.numero),
                    repere: Repere::PointsPdf,
                    quad: Quad::nouveau(quad_de(&p.a.glyphes, *a, *b)),
                })
                .collect();
            zones.push(
                Zone::lue(p.zone.clone(), GenreZone::Corps, p.texte.texte.clone())
                    .avec_page(p.numero)
                    .avec_partie(&partie)
                    .avec_boites(boites),
            );
            for im in &p.images {
                let genre = if im.page_entiere { GenreZone::Scan } else { GenreZone::Image };
                let partie_i = format!("{partie}, image {} ({} × {} pixels)", im.id.0, im.largeur, im.hauteur);
                let zone = match ocr {
                    None => Zone::illisible(im.zone.clone(), genre, "OCR absent : l'image n'est pas lue"),
                    Some(lecteur) => match lecteur.lire(&im.decodee) {
                        Err(e) => Zone::illisible(im.zone.clone(), genre, format!("l'OCR a échoué ({e})")),
                        Ok(lecture) => match lecteur.juger(&lecture, &im.decodee, im.page_entiere) {
                            Err(raison) => Zone::illisible(im.zone.clone(), genre, raison),
                            Ok(()) => {
                                let (texte, boites) = lecture.texte_et_boites(Some(p.numero));
                                Zone::lue(im.zone.clone(), genre, texte)
                                    .avec_boites(boites)
                                    .avec_ocr(lecture.confiance_moyenne())
                            }
                        },
                    },
                };
                let mut zone = zone.avec_page(p.numero).avec_partie(partie_i);
                zone.poses = im.ctms.iter().map(|c| caviardage::image_vers_page(*c, im.largeur, im.hauteur)).collect();
                zones.push(zone);
            }
        } else {
            let raisons = format!("page non comprise ({})", p.raisons.join(" ; "));
            let zone = match ocr {
                None => Zone::illisible(p.zone.clone(), GenreZone::Corps, format!("{raisons} ; OCR absent")),
                Some(lecteur) => {
                    if rendu.is_none() {
                        rendu = Some(images::Rendu::ouvrir(octets)?);
                    }
                    match rendu.as_ref().expect("ouvert").page(rang, DPI_EXTRACTION / 72.0) {
                        Err(e) => Zone::illisible(p.zone.clone(), GenreZone::Corps, format!("{raisons} ; rendu en échec ({e})")),
                        Ok((img, m)) => match lecteur.lire(&img) {
                            Err(e) => Zone::illisible(p.zone.clone(), GenreZone::Corps, format!("{raisons} ; l'OCR a échoué ({e})")),
                            Ok(lecture) => match lecteur.juger(&lecture, &img, true) {
                                Err(raison) => Zone::illisible(p.zone.clone(), GenreZone::Corps, format!("{raisons} ; {raison}")),
                                Ok(()) => {
                                    let (texte, mut boites) = lecture.texte_et_boites(Some(p.numero));
                                    // boîtes ramenées des pixels du rendu aux points de la page
                                    match inverse(m) {
                                        Some(inv) => {
                                            for b in boites.iter_mut() {
                                                b.repere = Repere::PointsPdf;
                                                b.quad = Quad::nouveau(b.quad.coins().map(|(x, y)| app(inv, x, y)));
                                            }
                                        }
                                        None => boites.clear(),
                                    }
                                    Zone::lue(p.zone.clone(), GenreZone::Corps, texte)
                                        .avec_boites(boites)
                                        .avec_ocr(lecture.confiance_moyenne())
                                }
                            },
                        },
                    }
                }
            };
            zones.push(zone.avec_page(p.numero).avec_partie(format!("{partie}, lue sur son image")));
        }
        for a in &p.annots {
            if a.texte.trim().is_empty() {
                continue;
            }
            let (genre, nom) = if a.champ {
                (GenreZone::Champ, "champ de formulaire")
            } else {
                (GenreZone::Annotation, "annotation")
            };
            let mut zone = Zone::lue(a.zone.clone(), genre, a.texte.clone())
                .avec_page(p.numero)
                .avec_partie(format!("{partie}, {nom} /{}", String::from_utf8_lossy(&a.sous_type)));
            if let Some(r) = a.rect {
                zone = zone.avec_boites(vec![BoiteTexte {
                    debut: 0,
                    fin: a.texte.len(),
                    page: Some(p.numero),
                    repere: Repere::PointsPdf,
                    quad: Quad::nouveau([(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])]),
                }]);
            }
            zones.push(zone);
        }
    }
    let ids_annots: HashSet<ObjectId> = pages.iter().flat_map(|p| p.annots.iter().filter_map(|a| a.id)).collect();
    let champs = document::champs_hors_page(&doc, &ids_annots);
    for c in &champs {
        zones.push(Zone::lue(c.zone.clone(), GenreZone::Champ, c.texte.clone()).avec_partie(format!("champ de formulaire, objet {}", c.id.0)));
    }
    let mut exclus: HashSet<ObjectId> = ids_annots;
    exclus.extend(champs.iter().map(|c| c.id));
    exclus.extend(document::flux_xmp(&doc));
    if let Ok(lopdf::Object::Reference(id)) = doc.trailer.get(b"Info") {
        exclus.insert(*id);
    }
    let structure = document::texte_structure(&doc, &exclus, &textes_caches);
    if !structure.is_empty() {
        zones.push(Zone::lue(ZONE_STRUCTURE, GenreZone::Structure, structure).avec_partie("signets, noms, textes de remplacement, actions"));
    }
    for z in &zones {
        z.verifier()?;
    }
    Ok(zones)
}

/// Écrit le fichier caviardé.
///
/// - Retire chaque valeur de `demande.remplacements` dans les zones de sa portée, sous toutes ses formes.
/// - Retire chaque détection de `demande.detections` à sa position.
/// - Pose chaque pavé de `demande.paves`. Un pavé en points retire aussi le texte qu'il couvre.
/// - Applique chaque action de `demande.actions` (retirer ou couvrir une zone) et la note dans
///   `actions_appliquees`.
/// - Réécrit tout le fichier ; remplace l'image d'un scan, ne la recouvre pas ; applique le repli image si `demande.options.tout_en_image` ou si une page n'est pas comprise.
/// - Ne fait aucun contrôle de sortie : c'est le rôle de la crate `controle`.
/// - Une image ou une page que l'outil n'a pas pu relire (OCR absent ou en échec) est notée dans
///   `parties_non_traitees`.
/// - Erreur [`noyau::Erreur::DemandeInvalide`] si la demande vise une zone inconnue.
pub fn caviarder(octets: &[u8], demande: &DemandeCaviardage, ocr: Option<&dyn LecteurOcr>) -> Resultat<SortieCaviardage> {
    caviardage::caviarder(octets, demande, ocr)
}

/// Signes qu'un PDF est abîmé et que la lecture l'a réparé (défaut M6). Vide pour un fichier sain.
///
/// Chaque signe est une phrase en français, sans donnée du document : table des objets refaite,
/// marque de fin absente, objet annoncé mais illisible, flux compressé abîmé.
/// L'appelant DOIT montrer ces signes : un PDF réparé peut avoir perdu du texte.
/// Erreur dans les mêmes cas que [`extraire_zones`].
pub fn signes_de_dommage(octets: &[u8]) -> Resultat<Vec<String>> {
    let doc = document::ouvrir(octets)?;
    Ok(document::dommages(&doc, octets))
}

/// Nombre de pages du PDF.
pub fn nombre_de_pages(octets: &[u8]) -> Resultat<u32> {
    Ok(document::ouvrir(octets)?.get_pages().len() as u32)
}

/// Rend une page en image. `page` commence à 1. `dpi` : 200 dans le prototype.
/// Sert au repli image et à la vue de l'appli. La crate `controle` a son propre rendu.
pub fn rendre_page(octets: &[u8], page: u32, dpi: f32) -> Resultat<DynamicImage> {
    if page == 0 {
        return Err(Erreur::demande("le numéro de page commence à 1"));
    }
    if !(dpi.is_finite() && (8.0..=1200.0).contains(&dpi)) {
        return Err(Erreur::demande(format!("résolution {dpi} hors limites (8 à 1200 dpi)")));
    }
    // même refus qu'à l'extraction : pas un PDF, PDF chiffré
    document::ouvrir(octets)?;
    let rendu = images::Rendu::ouvrir(octets)?;
    Ok(rendu.page(page as usize - 1, dpi / 72.0)?.0)
}

/// Mesure de la relecture d'une page entière (outil de mesure, pas de décision).
#[derive(Clone, Debug, PartialEq)]
pub struct MesureRelecture {
    /// Numéro de page, à partir de 1.
    pub page: u32,
    /// Raisons de structure, avant toute relecture (police sans table, image avec masque...).
    pub raisons_de_structure: Vec<String>,
    /// Nombre de glyphes de texte, de tracés peints et de petites images non lues une à une.
    pub glyphes: usize,
    pub traces: usize,
    pub petites_images: usize,
    /// Mots sûrs lus sur l'image de la page. `None` : la page n'a pas été relue.
    pub mots_surs: Option<usize>,
    /// Mots lus sur l'image et absents du texte extrait.
    pub mots_inexpliques: Vec<String>,
    /// Raison de passer au repli image, si la relecture en trouve une.
    pub raison: Option<String>,
}

/// Compare, page par page, ce que la page montre avec ce que l'extraction lit.
/// Sert aux mesures : [`extraire_zones`] et [`caviarder`] font déjà cette comparaison.
pub fn mesurer_relecture(octets: &[u8], ocr: &dyn LecteurOcr) -> Resultat<Vec<MesureRelecture>> {
    let doc = document::ouvrir(octets)?;
    let pages: Vec<PageLue> = doc.get_pages().into_iter().map(|(n, pid)| document::lire_page(&doc, n, pid)).collect();
    let bilans = relecture::mesurer(octets, &pages, ocr);
    Ok(pages
        .iter()
        .map(|p| {
            let bilan = bilans.iter().find(|(n, _)| *n == p.numero).map(|(_, b)| b.clone());
            let (mots_surs, mots_inexpliques, raison) = match bilan {
                None => (None, Vec::new(), None),
                Some(Ok(b)) => (Some(b.surs), b.inexpliques.clone(), b.raison()),
                Some(Err(e)) => (None, Vec::new(), Some(e)),
            };
            MesureRelecture {
                page: p.numero,
                raisons_de_structure: p.raisons.clone(),
                glyphes: p.a.glyphes.len(),
                traces: p.a.traces,
                petites_images: p.petites_images,
                mots_surs,
                mots_inexpliques,
                raison,
            }
        })
        .collect())
}
