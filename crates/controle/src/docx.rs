//! Contrôle d'un DOCX : toutes les parties de l'archive, leurs noms, les contenus encodés.
//!
//! Le contrôle ne passe pas par la crate `docx`. Il lit l'archive avec `zip`, puis chaque partie
//! comme des octets : XML lu sans analyseur strict, image décodée par `image`, le reste à l'inventaire.
//! L'extension d'une partie ne décide de rien : seuls ses octets comptent.

use crate::octets::{classer, fouiller, magie, texte_de, Magie, Sorte, TAILLE_MAX_DECODEE};
use crate::recherche::{Chercheur, Niveau, TextePlie};
use noyau::{Erreur, PartieNonLue, Resultat};
use std::io::{Cursor, Read};

/// Une partie de l'archive.
pub(crate) struct Partie {
    pub nom: String,
    pub donnees: Vec<u8>,
    /// Commentaire et champ supplémentaire de l'entrée dans l'archive.
    pub commentaire: Vec<u8>,
    pub supplement: Vec<u8>,
    /// La partie est plus grande que la limite : elle est lue en partie.
    pub coupee: bool,
}

pub(crate) struct Archive {
    pub parties: Vec<Partie>,
    pub commentaire: Vec<u8>,
}

pub(crate) fn lire(octets: &[u8]) -> Resultat<Archive> {
    let mut z = zip::ZipArchive::new(Cursor::new(octets)).map_err(|e| Erreur::illisible(format!("contrôle : archive ZIP illisible ({e})")))?;
    let commentaire = z.comment().to_vec();
    let mut parties = Vec::with_capacity(z.len());
    for i in 0..z.len() {
        let mut f = z
            .by_index(i)
            .map_err(|e| Erreur::illisible(format!("contrôle : partie {i} de l'archive illisible ({e})")))?;
        let nom = match f.name() {
            Ok(n) => n.to_string(),
            Err(_) => String::from_utf8_lossy(f.name_raw()).into_owned(),
        };
        let commentaire = f.comment_raw().to_vec();
        let supplement = f.extra_data().unwrap_or_default();
        let mut donnees = Vec::new();
        (&mut f)
            .take(TAILLE_MAX_DECODEE as u64 + 1)
            .read_to_end(&mut donnees)
            .map_err(|e| Erreur::illisible(format!("contrôle : partie {i} de l'archive illisible ({e})")))?;
        let coupee = donnees.len() > TAILLE_MAX_DECODEE;
        donnees.truncate(TAILLE_MAX_DECODEE);
        parties.push(Partie {
            nom,
            donnees,
            commentaire,
            supplement,
            coupee,
        });
    }
    Ok(Archive { parties, commentaire })
}

/// Nom d'une partie pour un message. Si le nom porte une valeur cherchée, il n'est pas écrit.
pub(crate) fn nom_pour_message(chercheur: &Chercheur, rang: usize, nom: &str) -> String {
    if chercheur.contient(nom) || chercheur.contient(&decoder_pourcent(nom)) {
        format!("partie n° {} de l'archive", rang + 1)
    } else {
        format!("partie « {nom} »")
    }
}

fn decoder_pourcent(s: &str) -> String {
    match crate::octets::decoder_hexa_marque(s.as_bytes(), b'%') {
        Some(d) => String::from_utf8_lossy(&d).into_owned(),
        None => s.to_string(),
    }
}

/// Une image trouvée dans l'archive : une partie, ou un contenu base64 d'une partie XML.
pub(crate) struct ImageTrouvee {
    pub emplacement: String,
    pub octets: Vec<u8>,
}

pub(crate) struct AnalyseDocx {
    /// (emplacement, rangs des valeurs trouvées)
    pub fuites: Vec<(String, Vec<usize>)>,
    pub images: Vec<ImageTrouvee>,
    pub non_lues: Vec<PartieNonLue>,
}

fn rangs(trouvees: &[bool]) -> Vec<usize> {
    trouvees.iter().enumerate().filter(|(_, t)| **t).map(|(i, _)| i).collect()
}

/// Fouille l'archive entière. `chercheur` peut être vide : l'inventaire et les images sont rendus quand même.
pub(crate) fn analyser(octets: &[u8], chercheur: &Chercheur) -> Resultat<AnalyseDocx> {
    let archive = lire(octets)?;
    let n = chercheur.nombre_valeurs();
    let mut a = AnalyseDocx {
        fuites: Vec::new(),
        images: Vec::new(),
        non_lues: Vec::new(),
    };
    let noter = |a: &mut AnalyseDocx, emplacement: String, trouvees: &[bool]| {
        let r = rangs(trouvees);
        if !r.is_empty() {
            a.fuites.push((emplacement, r));
        }
    };

    // 1. l'archive elle-même : son commentaire, puis ses octets bruts (noms, champs, données ajoutées)
    let mut t = vec![false; n];
    fouiller(chercheur, &archive.commentaire, classer(&archive.commentaire), &mut t);
    noter(&mut a, "commentaire de l'archive".to_string(), &t);
    let mut t = vec![false; n];
    fouiller(chercheur, octets, Sorte::Binaire, &mut t);
    noter(&mut a, "octets bruts de l'archive".to_string(), &t);

    for (rang, p) in archive.parties.iter().enumerate() {
        let libelle = nom_pour_message(chercheur, rang, &p.nom);
        // 2. le nom de la partie
        let mut t = vec![false; n];
        chercheur.chercher(&TextePlie::nouveau(&p.nom), Niveau::Texte, &mut t);
        chercheur.chercher(&TextePlie::nouveau(&decoder_pourcent(&p.nom)), Niveau::Texte, &mut t);
        noter(&mut a, format!("nom de la partie n° {} de l'archive", rang + 1), &t);
        // 3. le commentaire et le champ supplémentaire de l'entrée
        for (quoi, donnees) in [("commentaire", &p.commentaire), ("champ supplémentaire", &p.supplement)] {
            if !donnees.is_empty() {
                let mut t = vec![false; n];
                fouiller(chercheur, donnees, classer(donnees), &mut t);
                fouiller(chercheur, donnees, Sorte::Binaire, &mut t);
                noter(&mut a, format!("{quoi} de la {libelle}"), &t);
            }
        }
        if p.nom.ends_with('/') || p.donnees.is_empty() {
            continue;
        }
        if p.coupee {
            a.non_lues.push(PartieNonLue {
                partie: libelle.clone(),
                raison: "partie trop grande : lue en partie".to_string(),
            });
        }
        // 4. le contenu
        let genre = magie(&p.donnees);
        let sorte = match genre {
            Magie::Image | Magie::Conteneur(_) => Sorte::Binaire,
            Magie::Autre => classer(&p.donnees),
        };
        let mut t = vec![false; n];
        let incorpores = fouiller(chercheur, &p.donnees, sorte, &mut t);
        noter(&mut a, libelle.clone(), &t);
        match genre {
            Magie::Image => a.images.push(ImageTrouvee {
                emplacement: libelle.clone(),
                octets: p.donnees.clone(),
            }),
            Magie::Conteneur(quoi) => a.non_lues.push(PartieNonLue {
                partie: libelle.clone(),
                raison: format!("{quoi} : son contenu n'est pas lu"),
            }),
            Magie::Autre => match sorte {
                Sorte::Binaire => a.non_lues.push(PartieNonLue {
                    partie: libelle.clone(),
                    raison: "partie binaire de genre inconnu : son contenu n'est pas lu".to_string(),
                }),
                Sorte::Texte if est_courriel_mime(&p.donnees) => a.non_lues.push(PartieNonLue {
                    partie: libelle.clone(),
                    raison: "document MIME (MHT) : son contenu encodé n'est pas lu".to_string(),
                }),
                _ => {}
            },
        }
        // 5. les contenus encodés en base64 dans une partie XML
        for (k, inc) in incorpores.into_iter().enumerate() {
            let ou = format!("{libelle}, contenu base64 n° {}", k + 1);
            let genre = magie(&inc.octets);
            let sorte = match genre {
                Magie::Image | Magie::Conteneur(_) => Sorte::Binaire,
                Magie::Autre => classer(&inc.octets),
            };
            let mut t = vec![false; n];
            fouiller(chercheur, &inc.octets, sorte, &mut t);
            noter(&mut a, ou.clone(), &t);
            match genre {
                Magie::Image => a.images.push(ImageTrouvee {
                    emplacement: ou,
                    octets: inc.octets,
                }),
                Magie::Conteneur(quoi) => a.non_lues.push(PartieNonLue {
                    partie: ou,
                    raison: format!("{quoi}, encodé en base64 : son contenu n'est pas lu"),
                }),
                // Texte décodé : il vient d'être fouillé. Octets sans genre connu : un mot long
                // du document décodé par erreur donne aussi cela. Ils ne bloquent pas.
                Magie::Autre => {}
            }
        }
    }
    Ok(a)
}

fn est_courriel_mime(octets: &[u8]) -> bool {
    let debut = texte_de(&octets[..octets.len().min(2048)]);
    debut.contains("MIME-Version:") && debut.contains("Content-Type:")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use noyau::{Categorie, ValeurACaviarder};
    use std::io::Write;

    pub(crate) fn archive(parties: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (nom, donnees) in parties {
            z.start_file(*nom, options).unwrap();
            z.write_all(donnees).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    pub(crate) fn chercheur(v: &[&str]) -> Chercheur {
        let valeurs: Vec<ValeurACaviarder> = v.iter().map(|s| ValeurACaviarder::nouvelle(Categorie::Nom, *s)).collect();
        Chercheur::nouveau(&valeurs)
    }

    const DOCUMENT: &str = r#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:t>Dossier de Barn</w:t></w:r><w:r><w:t>abé Quintrec.</w:t></w:r></w:p></w:body></w:document>"#;

    #[test]
    fn valeur_coupee_entre_deux_balises() {
        let z = archive(&[("word/document.xml", DOCUMENT.as_bytes())]);
        let a = analyser(&z, &chercheur(&["Barnabé Quintrec"])).unwrap();
        assert_eq!(a.fuites, vec![("partie « word/document.xml »".to_string(), vec![0])]);
        assert!(a.non_lues.is_empty() && a.images.is_empty());
    }

    #[test]
    fn nom_de_partie_et_cible_de_relation() {
        let rels = r#"<Relationships><Relationship Id="rId7" Type="t/image" Target="media/photo_Barnabe%5FQuintrec.png"/></Relationships>"#;
        let z = archive(&[
            ("word/document.xml", b"<w:document/>"),
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            ("word/media/photo_Barnabe_Quintrec.png", b"\x89PNG\r\n\x1a\n pas une vraie image"),
        ]);
        let a = analyser(&z, &chercheur(&["Barnabé Quintrec"])).unwrap();
        let ou: Vec<&str> = a.fuites.iter().map(|(e, _)| e.as_str()).collect();
        assert!(ou.contains(&"nom de la partie n° 3 de l'archive"), "{ou:?}");
        assert!(ou.contains(&"partie « word/_rels/document.xml.rels »"), "{ou:?}");
        assert!(ou.contains(&"octets bruts de l'archive"), "{ou:?}");
        // le nom qui porte la valeur n'est écrit dans aucun message
        assert!(a.fuites.iter().all(|(e, _)| !e.to_lowercase().contains("quintrec")));
        assert_eq!(a.images.len(), 1);
        assert_eq!(a.images[0].emplacement, "partie n° 3 de l'archive");
    }

    #[test]
    fn base64_dans_une_partie_xml() {
        // « Responsable : M. Barnabé Quintrec » en base64
        let xml = r#"<fiche xmlns="urn:essai"><piece encodage="base64">UmVzcG9uc2FibGUgOiBNLiBCYXJuYWLDqSBRdWludHJlYw==</piece></fiche>"#;
        let z = archive(&[("word/document.xml", b"<w:document/>"), ("customXml/item9.xml", xml.as_bytes())]);
        let a = analyser(&z, &chercheur(&["Barnabé Quintrec"])).unwrap();
        assert_eq!(a.fuites, vec![("partie « customXml/item9.xml », contenu base64 n° 1".to_string(), vec![0])]);
    }

    #[test]
    fn inventaire_des_parties_non_lues() {
        let z = archive(&[
            ("word/document.xml", b"<w:document/>"),
            ("word/embeddings/Classeur1.xlsx", b"PK\x03\x04 un classeur"),
            ("word/embeddings/oleObject1.bin", &[0xD0, 0xCF, 0x11, 0xE0, 1, 2, 3]),
            ("word/media/image1.png", &[0x01, 0x00, 0x09, 0x00, 0, 0, 0, 0]),
            ("word/afchunk.htm", b"<html><body><p>Barnab&eacute; puis Barnab&#233; Quintrec</p></body></html>"),
            ("word/inconnu.dat", &[0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]),
            ("word/notes.txt", b"un texte simple"),
        ]);
        let a = analyser(&z, &chercheur(&["Barnabé Quintrec"])).unwrap();
        let non_lues: Vec<&str> = a.non_lues.iter().map(|p| p.partie.as_str()).collect();
        assert_eq!(
            non_lues,
            vec![
                "partie « word/embeddings/Classeur1.xlsx »",
                "partie « word/embeddings/oleObject1.bin »",
                "partie « word/media/image1.png »",
                "partie « word/inconnu.dat »"
            ]
        );
        assert!(a.non_lues[2].raison.contains("EMF ou WMF"), "une image vectorielle nommée .png");
        // la partie HTML est lue : la valeur y est trouvée
        assert!(a.fuites.iter().any(|(e, _)| e == "partie « word/afchunk.htm »"));
    }

    #[test]
    fn fichier_qui_n_est_pas_une_archive() {
        assert!(analyser(b"pas un zip", &chercheur(&["x"])).is_err());
    }
}
